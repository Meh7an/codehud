//! `codehud claude` end to end: the relay runs a fake `claude` (a shell script that records what
//! it is typed), registers with an engine serving a test socket, and types the engine's replies
//! and Esc into the fake's terminal, refusing while something typed is in its input box.

#![cfg(unix)]

use std::{
    env, fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{self, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

use codehud_core::{Engine, EngineConfig, Subscription};
use codehud_shared::{
    Answer, AnswerFailure, AnswerId, AnswerStatus, Event, RELAY_ENV, RelayRefusal, SessionId,
    SessionState, decode_body, frame_len,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    process::{Child, ChildStdin, Command},
    time,
};

const DEADLINE: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(20);
const HOUR: Duration = Duration::from_secs(3600);
const FIXTURE_CHAT: &str = "00000000-0000-4000-8000-000000000009";
const PROMPT_CHAT: &str = "00000000-0000-4000-8000-000000000019";

const RECORDER: &str = "#!/bin/sh
printf '%s' \"$CODEHUD_RELAY\" > \"$1/relay-env\"
stty raw -echo
: > \"$1/ready\"
exec cat > \"$1/typed\"
";

const EXIT_SEVEN: &str = "#!/bin/sh
exit 7
";

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A folder of the test's own under the temporary folder, made with `create_dir`; dropping it
/// removes what the test wrote there, then the folder.
struct TempRoot {
    root: PathBuf,
}

impl TempRoot {
    fn new() -> Self {
        let name = format!(
            "codehud-relay-test-{}-{}",
            process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = env::temp_dir().join(name);
        fs::create_dir(&root).expect("the temporary folder's name is free");
        fs::DirBuilder::new()
            .mode(0o700)
            .create(root.join("codehud"))
            .expect("creates the socket folder");
        Self { root }
    }

    fn path(&self) -> &Path {
        &self.root
    }

    fn socket(&self) -> PathBuf {
        self.root.join("codehud").join("app.sock")
    }

    fn script(&self, name: &str, text: &str) -> PathBuf {
        let path = self.root.join(name);
        fs::write(&path, text).expect("writes the script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("makes it runnable");
        path
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        remove_own_files(&self.root);
    }
}

fn remove_own_files(dir: &Path) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                remove_own_files(&path);
            } else {
                let _ = fs::remove_file(&path);
            }
        }
    }
    let _ = fs::remove_dir(dir);
}

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures/claude-code/2.1.345")
        .join(name);
    fs::read_to_string(path).expect("fixture is readable")
}

async fn start_engine(temp: &TempRoot) -> Engine {
    let config = EngineConfig {
        socket: temp.socket(),
        claude: temp.path().join("no-claude-here"),
        poll_every: HOUR,
        pid_check_every: HOUR,
        gone_after: Duration::from_secs(10),
        command_timeout: Duration::from_secs(10),
        undo_window: Duration::from_millis(100),
        relay_timeout: Duration::from_secs(10),
    };
    Engine::start(config).await.expect("the engine starts")
}

fn spawn_relay(temp: &TempRoot, claude: &Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_codehud"))
        .arg("claude")
        .arg(temp.path())
        .env("CODEHUD_CLAUDE", claude)
        .env("CODEHUD_RELAY_SOCKET", temp.socket())
        .env_remove(RELAY_ENV)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("codehud claude starts")
}

/// Waits until `check` gives a value.
async fn eventually<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(started.elapsed() < DEADLINE, "{what} never happened");
        time::sleep(POLL).await;
    }
}

async fn file_text(path: PathBuf, what: &str) -> Vec<u8> {
    eventually(what, || fs::read(&path).ok()).await
}

/// Waits until the fake has been typed exactly `expected`.
async fn typed_becomes(temp: &TempRoot, expected: &[u8]) {
    let path = temp.path().join("typed");
    let started = Instant::now();
    loop {
        let typed = fs::read(&path).unwrap_or_default();
        if typed == expected {
            return;
        }
        assert!(
            started.elapsed() < DEADLINE,
            "typed {:?}, expected {:?}",
            typed.escape_ascii().to_string(),
            expected.escape_ascii().to_string()
        );
        time::sleep(POLL).await;
    }
}

/// Sends a recorded hook event as if `codehud-hook` ran inside the relay `relay`.
async fn hook_event(temp: &TempRoot, name: &str, relay: u32) {
    let input = fixture(name).replace(PROMPT_CHAT, FIXTURE_CHAT);
    let body = format!(r#"{{"v":1,"type":"hook_event","input":{input},"relay":{relay}}}"#);
    let mut frame = u32::try_from(body.len())
        .expect("small")
        .to_be_bytes()
        .to_vec();
    frame.extend(body.as_bytes());
    let mut stream = UnixStream::connect(temp.socket()).await.expect("connects");
    stream.write_all(&frame).await.expect("sends the event");
    let mut prefix = [0; 4];
    time::timeout(DEADLINE, stream.read_exact(&mut prefix))
        .await
        .expect("the engine replies")
        .expect("reads the prefix");
    let mut reply = vec![0; frame_len(prefix).expect("a sane length")];
    stream
        .read_exact(&mut reply)
        .await
        .expect("reads the reply");
    decode_body(&reply).expect("a reply");
}

async fn next_matching(subscription: &mut Subscription, wanted: impl Fn(&Event) -> bool) -> Event {
    let started = Instant::now();
    loop {
        let left = DEADLINE.saturating_sub(started.elapsed());
        let event = time::timeout(left, subscription.recv())
            .await
            .expect("the event comes in time")
            .expect("the engine is running");
        if wanted(&event) {
            return event;
        }
    }
}

async fn relayed_chat(events: &mut Subscription, state: SessionState) {
    next_matching(events, |event| {
        matches!(event, Event::SessionChanged { session }
            if session.id.as_str() == FIXTURE_CHAT && session.relayed && session.state == state)
    })
    .await;
}

async fn final_status(events: &mut Subscription, id: AnswerId) -> AnswerStatus {
    let event = next_matching(events, |event| {
        matches!(event, Event::Answer { id: seen, status, .. }
            if *seen == id && !matches!(status, AnswerStatus::Pending { .. }))
    })
    .await;
    let Event::Answer { status, .. } = event else {
        unreachable!("next_matching gave a non-answer event");
    };
    status
}

async fn type_into(stdin: &mut ChildStdin, bytes: &[u8]) {
    stdin.write_all(bytes).await.expect("types into the relay");
    stdin.flush().await.expect("flushes");
}

#[tokio::test]
async fn test_relay_types_replies_and_esc_and_refuses_while_the_user_typed() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut events = engine.subscribe(None);
    let recorder = temp.script("recorder.sh", RECORDER);
    let mut relay = spawn_relay(&temp, &recorder);
    let relay_pid = relay.id().expect("the relay runs");
    let mut stdin = relay.stdin.take().expect("piped stdin");
    let chat = SessionId::new(FIXTURE_CHAT);

    let seen = file_text(temp.path().join("relay-env"), "the fake starting").await;
    assert_eq!(seen, relay_pid.to_string().into_bytes());
    file_text(temp.path().join("ready"), "the fake going raw").await;
    hook_event(&temp, "session-start.json", relay_pid).await;
    relayed_chat(&mut events, SessionState::Done).await;

    let reply = Answer::Reply {
        text: "first line\nsecond line".to_owned(),
    };
    let replied = engine.answer(&chat, None, reply).expect("at its prompt");
    assert_eq!(final_status(&mut events, replied).await, AnswerStatus::Sent);
    let mut expected = b"\x1b[200~first line\nsecond line\x1b[201~\r".to_vec();
    typed_becomes(&temp, &expected).await;

    type_into(&mut stdin, b"x").await;
    expected.push(b'x');
    typed_becomes(&temp, &expected).await;
    let reply = Answer::Reply {
        text: "refused".to_owned(),
    };
    let refused = engine.answer(&chat, None, reply).expect("at its prompt");
    assert_eq!(
        final_status(&mut events, refused).await,
        AnswerStatus::Failed {
            reason: AnswerFailure::Refused {
                refusal: RelayRefusal::Typing
            }
        }
    );

    type_into(&mut stdin, b"\x15").await;
    expected.push(0x15);
    typed_becomes(&temp, &expected).await;
    hook_event(&temp, "user-prompt-submit.json", relay_pid).await;
    relayed_chat(&mut events, SessionState::Running).await;
    let stopped = engine
        .answer(&chat, None, Answer::Interrupt)
        .expect("Claude is working");
    assert_eq!(final_status(&mut events, stopped).await, AnswerStatus::Sent);
    expected.push(0x1b);
    typed_becomes(&temp, &expected).await;

    let terminated = Command::new("kill")
        .arg("-TERM")
        .arg(relay_pid.to_string())
        .status()
        .await
        .expect("kill runs");
    assert!(terminated.success());
    let status = time::timeout(DEADLINE, relay.wait())
        .await
        .expect("the relay ends after its child")
        .expect("the relay ran");
    assert_eq!(status.code(), Some(1), "the fake died by a signal");
    next_matching(&mut events, |event| {
        matches!(event, Event::SessionChanged { session }
            if session.id.as_str() == FIXTURE_CHAT && !session.relayed)
    })
    .await;
    engine.shutdown().await;
}

#[tokio::test]
async fn test_relay_passes_the_exit_code_through() {
    let temp = TempRoot::new();
    let script = temp.script("exit-seven.sh", EXIT_SEVEN);
    let mut relay = spawn_relay(&temp, &script);
    drop(relay.stdin.take());

    let status = time::timeout(DEADLINE, relay.wait())
        .await
        .expect("the relay ends")
        .expect("the relay ran");

    assert_eq!(status.code(), Some(7));
}
