//! `codehud-hook` and the core's engine over a real app socket: events reach the engine, answers
//! reach the hook's stdout after their undo window, and a hook that waits is released by a
//! timeout or by its question being settled elsewhere. A fake relay stands in for
//! `codehud claude`: replies and Esc go to it, and its refusals come back as answer events.

#![cfg(unix)]

mod support;

use std::{
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Output, Stdio},
    time::{Duration, Instant},
};

use codehud_core::{AnswerProblem, Engine, EngineConfig, Error, Subscription};
use codehud_shared::{
    Answer, AnswerFailure, AnswerId, AnswerStatus, ConnectionStatus, ErrorCode, Event, HookOutput,
    Message, QuestionId, QuestionKind, RELAY_ENV, RelayOutcome, RelayRefusal, SessionId,
    SessionState, decode_body, encode_frame, frame_len,
};
use serde_json::{Value, json};
use support::{DEADLINE, TempRoot, fixture, hook_stdin};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    process::{Child, Command},
    time,
};

const CHAT: &str = "00000000-0000-4000-8000-0000000000e1";
const HOUR: Duration = Duration::from_secs(3600);

fn config(temp: &TempRoot, claude: PathBuf, poll_every: Duration) -> EngineConfig {
    EngineConfig {
        socket: temp.socket(),
        claude,
        poll_every,
        pid_check_every: HOUR,
        gone_after: Duration::from_secs(10),
        command_timeout: Duration::from_secs(10),
        undo_window: Duration::from_millis(200),
        relay_timeout: Duration::from_secs(10),
    }
}

/// An engine whose `claude` does not exist, so only hook events drive it.
async fn start_engine(temp: &TempRoot) -> Engine {
    let missing = temp.path().join("no-claude-here");
    Engine::start(config(temp, missing, HOUR))
        .await
        .expect("the engine starts")
}

fn spawn_hook(temp: &TempRoot, wait_ms: u64) -> Child {
    spawn_hook_in(temp, wait_ms, None)
}

/// The hook as Claude Code runs it, inside the relay `relay` when one is given.
fn spawn_hook_in(temp: &TempRoot, wait_ms: u64, relay: Option<u32>) -> Child {
    let mut command = Command::new(env!("CARGO_BIN_EXE_codehud-hook"));
    command
        .arg("--socket")
        .arg(temp.socket())
        .arg("--wait-ms")
        .arg(wait_ms.to_string())
        .env_remove(RELAY_ENV)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(relay) = relay {
        command.env(RELAY_ENV, relay.to_string());
    }
    command.spawn().expect("codehud-hook starts")
}

async fn send_event(child: &mut Child, stdin: &[u8]) {
    let mut pipe = child.stdin.take().expect("piped stdin");
    pipe.write_all(stdin).await.expect("writes the event");
}

async fn hook(temp: &TempRoot, name: &str, wait_ms: u64) -> Child {
    let mut child = spawn_hook(temp, wait_ms);
    send_event(&mut child, &hook_stdin(name, CHAT)).await;
    child
}

async fn finish(child: Child) -> Output {
    time::timeout(DEADLINE, child.wait_with_output())
        .await
        .expect("the hook ends in time")
        .expect("the hook ran")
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

async fn chat_in_state(subscription: &mut Subscription, state: SessionState) -> Event {
    next_matching(subscription, |event| {
        matches!(event, Event::SessionChanged { session }
            if session.id.as_str() == CHAT && session.state == state)
    })
    .await
}

fn first_question(event: &Event) -> (QuestionId, QuestionKind) {
    let Event::SessionChanged { session } = event else {
        panic!("expected a session change, got {event:?}");
    };
    let question = session.questions.first().expect("a question is open");
    (question.id, question.kind.clone())
}

fn deny_output() -> HookOutput {
    serde_json::from_value(fixture("answer-permission-deny.json")).expect("answer parses")
}

#[tokio::test]
async fn test_hook_event_reaches_the_engine_and_the_hook_exits_at_once() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut events = engine.subscribe(None);

    let output = finish(hook(&temp, "session-start.json", 60_000).await).await;
    let applied = engine.sessions();
    let event = chat_in_state(&mut events, SessionState::Done).await;

    assert!(output.status.success());
    assert!(output.stdout.is_empty());
    assert!(
        applied.iter().any(|session| session.id.as_str() == CHAT),
        "the event was applied before the hook exited"
    );
    assert_eq!(
        first_question(&event).1,
        QuestionKind::EndOfTurn { result: None }
    );
    engine.shutdown().await;
}

#[tokio::test]
async fn test_answer_from_the_engine_is_what_the_hook_prints() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut events = engine.subscribe(None);

    let child = hook(&temp, "permission-request-write.json", 60_000).await;
    let asked = chat_in_state(&mut events, SessionState::NeedsAnswer).await;
    let (question, kind) = first_question(&asked);
    assert!(matches!(kind, QuestionKind::Permission { ref tool_name, .. } if tool_name == "Write"));
    engine
        .reply(question, Some(deny_output()))
        .expect("a hook waits");
    let output = finish(child).await;

    assert!(output.status.success());
    let printed: Value = serde_json::from_slice(&output.stdout).expect("the hook printed JSON");
    assert_eq!(printed, fixture("answer-permission-deny.json"));
    assert_eq!(
        engine.sessions()[0].state,
        SessionState::Running,
        "the answered question closed"
    );
    assert!(matches!(
        engine.reply(question, None),
        Err(Error::NotWaiting { .. })
    ));
    engine.shutdown().await;
}

#[tokio::test]
async fn test_hook_that_times_out_prints_nothing_and_its_question_moves_to_the_terminal() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut events = engine.subscribe(None);

    let started = Instant::now();
    let child = hook(&temp, "permission-request-write.json", 300).await;
    let asked = chat_in_state(&mut events, SessionState::NeedsAnswer).await;
    let (question, _) = first_question(&asked);
    let output = finish(child).await;
    let took = started.elapsed();
    let moved = next_matching(&mut events, |event| {
        matches!(event, Event::SessionChanged { session }
            if matches!(session.questions.first().map(|q| &q.kind),
                Some(QuestionKind::Terminal { .. })))
    })
    .await;

    assert!(output.status.success());
    assert!(output.stdout.is_empty());
    assert!(took >= Duration::from_millis(300), "gave up after {took:?}");
    assert!(took < Duration::from_secs(10), "took {took:?}");
    assert_eq!(first_question(&moved).0, question);
    assert!(matches!(
        engine.reply(question, None),
        Err(Error::NotWaiting { .. })
    ));
    engine.shutdown().await;
}

#[tokio::test]
async fn test_question_settled_elsewhere_releases_the_waiting_hook() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut events = engine.subscribe(None);

    let waiting = hook(&temp, "permission-request-write.json", 60_000).await;
    chat_in_state(&mut events, SessionState::NeedsAnswer).await;
    let started = Instant::now();
    let stop = finish(hook(&temp, "stop.json", 60_000).await).await;
    let released = finish(waiting).await;

    assert!(stop.status.success());
    assert!(released.status.success());
    assert!(released.stdout.is_empty());
    assert!(started.elapsed() < Duration::from_secs(10));
    chat_in_state(&mut events, SessionState::Done).await;
    engine.shutdown().await;
}

#[tokio::test]
async fn test_answer_given_in_the_terminal_closes_the_question_through_post_tool_use() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut events = engine.subscribe(None);

    let waiting = hook(&temp, "permission-request-write.json", 60_000).await;
    chat_in_state(&mut events, SessionState::NeedsAnswer).await;
    let mut ran = fixture("post-tool-use-write.json");
    ran["session_id"] = json!(CHAT);
    ran["tool_input"] = fixture("permission-request-write.json")["tool_input"].clone();
    let mut post = spawn_hook(&temp, 60_000);
    send_event(&mut post, &serde_json::to_vec(&ran).expect("serializes")).await;
    finish(post).await;
    let released = finish(waiting).await;

    assert!(released.stdout.is_empty());
    chat_in_state(&mut events, SessionState::Running).await;
    engine.shutdown().await;
}

#[tokio::test]
async fn test_engine_answers_frames_it_cannot_use_and_keeps_the_connection() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut stream = UnixStream::connect(temp.socket()).await.expect("connects");

    let unknown = json!({"v": 1, "type": "game_hello"}).to_string();
    let mut frame = u32::try_from(unknown.len())
        .expect("small")
        .to_be_bytes()
        .to_vec();
    frame.extend(unknown.as_bytes());
    stream.write_all(&frame).await.expect("writes");
    let first = read_reply(&mut stream).await;
    stream
        .write_all(&encode_frame(&Message::RelayInterrupt).expect("encodes"))
        .await
        .expect("writes");
    let second = read_reply(&mut stream).await;

    assert!(matches!(
        first,
        Message::Error {
            code: ErrorCode::UnknownMessage,
            ..
        }
    ));
    assert!(matches!(
        second,
        Message::Error {
            code: ErrorCode::Refused,
            ..
        }
    ));
    engine.shutdown().await;
}

async fn read_reply(stream: &mut UnixStream) -> Message {
    let mut prefix = [0; 4];
    time::timeout(DEADLINE, stream.read_exact(&mut prefix))
        .await
        .expect("a reply comes")
        .expect("reads the prefix");
    let mut body = vec![0; frame_len(prefix).expect("a sane length")];
    stream.read_exact(&mut body).await.expect("reads the body");
    decode_body(&body).expect("a message")
}

#[tokio::test]
async fn test_engine_without_claude_reports_the_connection_lost() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut events = engine.subscribe(None);

    let event = next_matching(&mut events, |event| {
        matches!(event, Event::Connection { .. })
    })
    .await;

    assert_eq!(
        event,
        Event::Connection {
            status: ConnectionStatus::Lost
        }
    );
    assert_eq!(engine.connection(), Some(ConnectionStatus::Lost));
    engine.shutdown().await;
}

fn write_fake_claude(dir: &Path, agents: &Value) -> PathBuf {
    let listing = dir.join("agents.json");
    fs::write(&listing, agents.to_string()).expect("writes the listing");
    let script = dir.join("claude");
    let body = format!(
        "#!/bin/sh\ncase \"$1\" in\n  --version) echo '2.1.345 (Claude Code)' ;;\n  \
         agents) cat '{}' ;;\n  *) exit 1 ;;\nesac\n",
        listing.display()
    );
    fs::write(&script, body).expect("writes the script");
    fs::set_permissions(&script, Permissions::from_mode(0o755)).expect("makes it runnable");
    script
}

#[tokio::test]
async fn test_engine_lists_chats_from_claude_agents_and_reports_the_version() {
    let temp = TempRoot::new();
    let agents = json!([{
        "pid": std::process::id(),
        "cwd": "/Users/dev/api-server",
        "kind": "interactive",
        "startedAt": 1_798_315_805_593_u64,
        "sessionId": CHAT,
        "name": "api-server",
        "status": "waiting",
        "waitingFor": "permission prompt"
    }]);
    let claude = write_fake_claude(temp.path(), &agents);
    let engine = Engine::start(config(&temp, claude, Duration::from_millis(200)))
        .await
        .expect("the engine starts");
    let mut events = engine.subscribe(None);

    let connected = next_matching(&mut events, |event| {
        matches!(
            event,
            Event::Connection {
                status: ConnectionStatus::Connected { .. }
            }
        )
    })
    .await;
    let session = engine
        .sessions()
        .into_iter()
        .find(|session| session.id.as_str() == CHAT)
        .expect("the listed chat is tracked");

    assert_eq!(
        connected,
        Event::Connection {
            status: ConnectionStatus::Connected {
                version: "2.1.345".to_owned()
            }
        }
    );
    assert_eq!(session.state, SessionState::NeedsAnswer);
    assert_eq!(session.pid, Some(std::process::id()));
    assert_eq!(session.name.as_deref(), Some("api-server"));
    assert_eq!(
        session.questions[0].kind,
        QuestionKind::Terminal {
            waiting_for: Some("permission prompt".to_owned())
        }
    );
    engine.shutdown().await;
}

#[tokio::test]
async fn test_engine_refuses_a_socket_another_engine_serves_and_removes_its_own_on_shutdown() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;

    let second = Engine::start(config(&temp, temp.path().join("none"), HOUR)).await;

    assert!(matches!(second, Err(Error::Socket(_))));
    assert!(temp.socket().exists());
    engine.shutdown().await;
    assert!(!temp.socket().exists());
}

#[tokio::test]
async fn test_subscription_starts_with_every_current_chat() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut first = engine.subscribe(None);
    finish(hook(&temp, "session-start.json", 60_000).await).await;
    chat_in_state(&mut first, SessionState::Done).await;

    let woken = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = std::sync::Arc::clone(&woken);
    let mut late = engine.subscribe(Some(Box::new(move || {
        counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    })));

    let snapshot: Vec<Event> = std::iter::from_fn(|| late.try_recv()).collect();
    assert!(
        snapshot
            .iter()
            .any(|event| matches!(event, Event::SessionChanged { session }
            if session.id.as_str() == CHAT)),
        "{snapshot:?}"
    );
    assert!(woken.load(std::sync::atomic::Ordering::Relaxed) >= 1);
    engine.shutdown().await;
}

const UNDO: Duration = Duration::from_millis(200);

fn chat() -> SessionId {
    SessionId::new(CHAT)
}

async fn start_engine_with_undo(temp: &TempRoot, undo_window: Duration) -> Engine {
    let mut config = config(temp, temp.path().join("no-claude-here"), HOUR);
    config.undo_window = undo_window;
    Engine::start(config).await.expect("the engine starts")
}

/// The next status of answer `id` that `wanted` accepts.
async fn answer_status(
    subscription: &mut Subscription,
    id: AnswerId,
    wanted: impl Fn(&AnswerStatus) -> bool,
) -> AnswerStatus {
    let event = next_matching(subscription, |event| {
        matches!(event, Event::Answer { id: seen, status, .. } if *seen == id && wanted(status))
    })
    .await;
    let Event::Answer { status, .. } = event else {
        unreachable!("next_matching gave a non-answer event");
    };
    status
}

async fn printed(child: Child) -> Value {
    let output = finish(child).await;
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).expect("the hook printed JSON")
}

#[tokio::test]
async fn test_answer_allow_reaches_the_hook_only_after_the_undo_window() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut events = engine.subscribe(None);
    let child = hook(&temp, "permission-request-write.json", 60_000).await;
    let (question, _) =
        first_question(&chat_in_state(&mut events, SessionState::NeedsAnswer).await);

    let sent_at = Instant::now();
    let id = engine
        .answer(&chat(), Some(question), Answer::Allow)
        .expect("the answer fits");
    let pending = answer_status(&mut events, id, |_| true).await;
    let output = printed(child).await;

    assert!(
        matches!(pending, AnswerStatus::Pending { undo_ms } if undo_ms == 200),
        "{pending:?}"
    );
    assert!(
        sent_at.elapsed() >= UNDO,
        "went after {:?}",
        sent_at.elapsed()
    );
    assert_eq!(output, fixture("answer-permission-allow.json"));
    assert_eq!(
        answer_status(&mut events, id, |_| true).await,
        AnswerStatus::Sent
    );
    assert_eq!(engine.sessions()[0].state, SessionState::Running);
    engine.shutdown().await;
}

#[tokio::test]
async fn test_answer_choice_reaches_the_hook_as_the_request_input_with_answers() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut events = engine.subscribe(None);
    let child = hook(&temp, "permission-request-ask-user-question.json", 60_000).await;
    let (question, kind) =
        first_question(&chat_in_state(&mut events, SessionState::NeedsAnswer).await);
    assert!(matches!(kind, QuestionKind::Choice { .. }));

    let green = Answer::Choose {
        answers: [(
            "Which color do you prefer?".to_owned(),
            vec!["Green".to_owned()],
        )]
        .into(),
    };
    engine
        .answer(&chat(), Some(question), green)
        .expect("the picks fit");
    let mut expected = fixture("answer-permission-ask-user-question.json");
    expected["hookSpecificOutput"]["decision"]["updatedInput"]["questions"] =
        fixture("permission-request-ask-user-question.json")["tool_input"]["questions"].clone();

    assert_eq!(printed(child).await, expected);
    engine.shutdown().await;
}

#[tokio::test]
async fn test_undo_takes_the_answer_back_and_the_question_stays_open() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut events = engine.subscribe(None);
    let child = hook(&temp, "permission-request-write.json", 60_000).await;
    let (question, _) =
        first_question(&chat_in_state(&mut events, SessionState::NeedsAnswer).await);

    let allow = engine
        .answer(&chat(), Some(question), Answer::Allow)
        .expect("the answer fits");
    engine.undo(allow).expect("still inside the window");
    answer_status(&mut events, allow, |status| *status == AnswerStatus::Undone).await;
    time::sleep(UNDO * 2).await;

    assert_eq!(engine.sessions()[0].state, SessionState::NeedsAnswer);
    let deny = Answer::Deny {
        message: Some("Not now".to_owned()),
        interrupt: false,
    };
    let denied = engine
        .answer(&chat(), Some(question), deny)
        .expect("the question is still open");
    assert_eq!(printed(child).await, fixture("answer-permission-deny.json"));
    answer_status(&mut events, denied, |status| *status == AnswerStatus::Sent).await;
    assert!(matches!(
        engine.undo(denied),
        Err(Error::UndoTooLate { .. })
    ));
    assert!(matches!(
        engine.undo(AnswerId::new(999)),
        Err(Error::UnknownAnswer { .. })
    ));
    engine.shutdown().await;
}

#[tokio::test]
async fn test_answer_near_the_hook_deadline_goes_a_margin_before_it() {
    let temp = TempRoot::new();
    let engine = start_engine_with_undo(&temp, Duration::from_secs(5)).await;
    let mut events = engine.subscribe(None);
    let child = hook(&temp, "permission-request-write.json", 3_000).await;
    let (question, _) =
        first_question(&chat_in_state(&mut events, SessionState::NeedsAnswer).await);

    let id = engine
        .answer(&chat(), Some(question), Answer::Allow)
        .expect("the answer fits");
    let pending = answer_status(&mut events, id, |_| true).await;

    assert!(
        matches!(pending, AnswerStatus::Pending { undo_ms } if undo_ms <= 2_000),
        "{pending:?}"
    );
    assert_eq!(
        printed(child).await,
        fixture("answer-permission-allow.json")
    );
    engine.shutdown().await;
}

#[tokio::test]
async fn test_answer_that_does_not_fit_is_refused_and_nothing_is_sent() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut events = engine.subscribe(None);
    let child = hook(&temp, "permission-request-write.json", 60_000).await;
    let (question, _) =
        first_question(&chat_in_state(&mut events, SessionState::NeedsAnswer).await);
    let refused = |result: codehud_core::Result<AnswerId>| match result {
        Err(Error::Unanswerable { problem }) => problem,
        other => panic!("expected a refusal, got {other:?}"),
    };

    let always = Answer::AllowAlways {
        updates: Vec::new(),
    };
    let reply = Answer::Reply {
        text: "hi".to_owned(),
    };
    assert_eq!(
        refused(engine.answer(&chat(), Some(question), always)),
        AnswerProblem::NoSuggestions
    );
    assert_eq!(
        refused(engine.answer(&chat(), Some(QuestionId::new(999)), Answer::Allow)),
        AnswerProblem::UnknownQuestion
    );
    assert_eq!(
        refused(engine.answer(&chat(), None, reply)),
        AnswerProblem::NotRelayed
    );
    assert_eq!(
        refused(engine.answer(&SessionId::new("nobody"), None, Answer::Interrupt)),
        AnswerProblem::UnknownChat
    );
    engine
        .answer(&chat(), Some(question), Answer::Allow)
        .expect("fits");
    assert_eq!(
        refused(engine.answer(&chat(), Some(question), Answer::Allow)),
        AnswerProblem::AlreadyPending
    );
    printed(child).await;
    engine.shutdown().await;
}

/// A stand-in for `codehud claude`, connected from this test process, whose pid it names.
struct FakeRelay {
    stream: UnixStream,
}

impl FakeRelay {
    async fn connect(temp: &TempRoot, relay_pid: u32) -> Self {
        let mut stream = UnixStream::connect(temp.socket()).await.expect("connects");
        let hello = Message::RelayHello {
            relay_pid,
            child_pid: 1,
            cwd: PathBuf::from("/Users/dev/scratch"),
        };
        stream
            .write_all(&encode_frame(&hello).expect("encodes"))
            .await
            .expect("says hello");
        Self { stream }
    }

    async fn request(&mut self) -> Message {
        read_reply(&mut self.stream).await
    }

    async fn result(&mut self, outcome: RelayOutcome) {
        let frame = encode_frame(&Message::RelayResult { outcome }).expect("encodes");
        self.stream.write_all(&frame).await.expect("answers");
    }
}

async fn relayed_chat(events: &mut Subscription, state: SessionState) {
    next_matching(events, |event| {
        matches!(event, Event::SessionChanged { session }
            if session.id.as_str() == CHAT && session.relayed && session.state == state)
    })
    .await;
}

async fn relayed_hook(temp: &TempRoot, name: &str) {
    let mut child = spawn_hook_in(temp, 60_000, Some(std::process::id()));
    send_event(&mut child, &hook_stdin(name, CHAT)).await;
    finish(child).await;
}

#[tokio::test]
async fn test_reply_and_interrupt_go_through_the_chat_relay() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut events = engine.subscribe(None);
    let mut relay = FakeRelay::connect(&temp, std::process::id()).await;
    relayed_hook(&temp, "session-start.json").await;
    relayed_chat(&mut events, SessionState::Done).await;

    let text = "first line\nsecond line";
    let reply = Answer::Reply {
        text: text.to_owned(),
    };
    let replied = engine
        .answer(&chat(), None, reply)
        .expect("the chat is at its prompt");
    assert_eq!(
        relay.request().await,
        Message::RelaySend {
            text: text.to_owned()
        }
    );
    relay.result(RelayOutcome::Sent).await;
    answer_status(&mut events, replied, |status| *status == AnswerStatus::Sent).await;

    relayed_hook(&temp, "user-prompt-submit.json").await;
    relayed_chat(&mut events, SessionState::Running).await;
    let stopped = engine
        .answer(&chat(), None, Answer::Interrupt)
        .expect("Claude is working");
    assert_eq!(relay.request().await, Message::RelayInterrupt);
    relay
        .result(RelayOutcome::Refused {
            reason: RelayRefusal::Exited,
        })
        .await;

    let failed = answer_status(&mut events, stopped, |status| {
        matches!(status, AnswerStatus::Failed { .. })
    })
    .await;
    assert_eq!(
        failed,
        AnswerStatus::Failed {
            reason: AnswerFailure::Refused {
                refusal: RelayRefusal::Exited
            }
        }
    );
    engine.shutdown().await;
}

#[tokio::test]
async fn test_relay_typing_refusal_comes_back_and_a_closed_relay_unrelays_the_chat() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut events = engine.subscribe(None);
    let mut relay = FakeRelay::connect(&temp, std::process::id()).await;
    relayed_hook(&temp, "session-start.json").await;
    relayed_chat(&mut events, SessionState::Done).await;

    let reply = Answer::Reply {
        text: "hello".to_owned(),
    };
    let id = engine.answer(&chat(), None, reply).expect("fits");
    relay.request().await;
    relay
        .result(RelayOutcome::Refused {
            reason: RelayRefusal::Typing,
        })
        .await;
    let failed = answer_status(&mut events, id, |status| {
        matches!(status, AnswerStatus::Failed { .. })
    })
    .await;
    drop(relay);
    let unrelayed = next_matching(&mut events, |event| {
        matches!(event, Event::SessionChanged { session }
            if session.id.as_str() == CHAT && !session.relayed)
    })
    .await;

    assert_eq!(
        failed,
        AnswerStatus::Failed {
            reason: AnswerFailure::Refused {
                refusal: RelayRefusal::Typing
            }
        }
    );
    assert!(matches!(unrelayed, Event::SessionChanged { .. }));
    engine.shutdown().await;
}

#[tokio::test]
async fn test_relay_hello_naming_another_process_is_refused() {
    let temp = TempRoot::new();
    let engine = start_engine(&temp).await;
    let mut events = engine.subscribe(None);
    let other = std::process::id() + 1;
    let mut relay = FakeRelay::connect(&temp, other).await;

    let reply = relay.request().await;
    let mut child = spawn_hook_in(&temp, 60_000, Some(other));
    send_event(&mut child, &hook_stdin("session-start.json", CHAT)).await;
    finish(child).await;
    let session = chat_in_state(&mut events, SessionState::Done).await;

    assert!(matches!(
        reply,
        Message::Error {
            code: ErrorCode::Refused,
            ..
        }
    ));
    assert!(matches!(session, Event::SessionChanged { session } if !session.relayed));
    engine.shutdown().await;
}
