//! `codehud-hook`: Claude Code runs it for each hook event CodeHUD listens to. It forwards the
//! event to the app over the app socket and, for a PermissionRequest, waits for CodeHUD's answer
//! and prints it. Whatever goes wrong, it exits 0 with nothing printed, so Claude Code carries on
//! as if CodeHUD were not there.
//!
//! A chat started by `codehud claude` has the relay's process id in `CODEHUD_RELAY`, which the
//! hook passes on with each event so the app knows the chat can take free text and Esc.
//!
//! `--socket <path>` and `--wait-ms <n>` point it at another socket and wait, for tests.

use std::{
    env,
    ffi::OsString,
    io::{self, Read, Write},
    path::PathBuf,
    process::ExitCode,
    time::Duration,
};

use codehud_shared::{HookEvent, HookInput, HookOutput, MAX_FRAME_LEN};

/// How long the hook waits for an answer: 10 s under the 600 s `timeout` the installer gives
/// blocking hooks, so it gives up before Claude Code would stop it.
const WAIT: Duration = Duration::from_secs(590);

/// Where to forward events and how long to wait for an answer; Windows has no transport to use
/// them yet.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(unix), allow(dead_code))]
struct Options {
    socket: Option<PathBuf>,
    wait: Duration,
}

impl Options {
    /// Reads `--socket <path>` and `--wait-ms <n>`; anything else is ignored, so a newer
    /// installer's arguments never stop an older hook.
    fn parse(mut args: impl Iterator<Item = OsString>) -> Self {
        let mut options = Self {
            socket: None,
            wait: WAIT,
        };
        while let Some(arg) = args.next() {
            if arg == "--socket" {
                options.socket = args.next().map(PathBuf::from);
            } else if arg == "--wait-ms"
                && let Some(ms) = args
                    .next()
                    .and_then(|value| value.to_str()?.parse::<u64>().ok())
                    .filter(|ms| *ms > 0)
            {
                options.wait = Duration::from_millis(ms);
            }
        }
        options
    }
}

/// Reads the hook input from `reader`, refusing one over the frame limit. PostToolUse's
/// `tool_response` is dropped: the app never reads it, and it can be megabytes.
fn read_input(reader: impl Read) -> anyhow::Result<HookInput> {
    let mut bytes = Vec::new();
    reader
        .take(u64::try_from(MAX_FRAME_LEN)? + 1)
        .read_to_end(&mut bytes)?;
    anyhow::ensure!(
        bytes.len() <= MAX_FRAME_LEN,
        "the event is over the frame limit"
    );
    let mut input: HookInput = serde_json::from_slice(&bytes)?;
    if matches!(input.event, HookEvent::PostToolUse { .. }) {
        input.extra.remove("tool_response");
    }
    Ok(input)
}

/// Whether Claude Code waits for this event's answer.
fn is_blocking(input: &HookInput) -> bool {
    matches!(input.event, HookEvent::PermissionRequest { .. })
}

/// The relay's process id from the value of [`codehud_shared::RELAY_ENV`]; none when unset or
/// not a number.
#[cfg_attr(not(unix), allow(dead_code))]
fn relay_from(value: Option<OsString>) -> Option<u32> {
    value?.to_str()?.trim().parse().ok()
}

/// Sends the event to the app and waits for its reply: a blocking event's answer, or for any
/// other event the word that it was applied, so the next event cannot overtake it.
#[cfg(unix)]
fn forward(
    options: &Options,
    input: HookInput,
    blocking: bool,
) -> anyhow::Result<Option<HookOutput>> {
    use codehud_shared::{
        Message, RELAY_ENV,
        transport::{Connection, Transport, unix::UnixTransport},
    };

    const SEND_TIMEOUT: Duration = Duration::from_secs(2);

    let transport = match &options.socket {
        Some(path) => UnixTransport::new(path),
        None => UnixTransport::app()?,
    };
    let mut stream = transport.connect()?;
    stream.set_write_timeout(Some(SEND_TIMEOUT))?;
    let wait_ms = blocking.then(|| u64::try_from(options.wait.as_millis()).unwrap_or(u64::MAX));
    stream.send(&Message::HookEvent {
        input: Box::new(input),
        wait_ms,
        relay: relay_from(env::var_os(RELAY_ENV)),
    })?;
    let wait = if blocking { options.wait } else { SEND_TIMEOUT };
    Connection::set_read_timeout(&stream, Some(wait))?;
    match stream.receive()? {
        Some(Message::HookReply { output }) if blocking => Ok(output),
        _ => Ok(None),
    }
}

/// The app socket on Windows is a named pipe, which comes in M6.1; until then the hook fails
/// open at once.
#[cfg(not(unix))]
fn forward(
    _options: &Options,
    _input: HookInput,
    _blocking: bool,
) -> anyhow::Result<Option<HookOutput>> {
    Ok(None)
}

fn print_output(output: &HookOutput) -> anyhow::Result<()> {
    let mut line = serde_json::to_string(output)?;
    line.push('\n');
    let mut stdout = io::stdout().lock();
    stdout.write_all(line.as_bytes())?;
    stdout.flush()?;
    Ok(())
}

fn run(options: &Options) -> anyhow::Result<()> {
    let input = read_input(io::stdin().lock())?;
    let blocking = is_blocking(&input);
    if let Some(output) = forward(options, input, blocking)? {
        print_output(&output)?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let _ = run(&Options::parse(env::args_os().skip(1)));
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(args: &[&str]) -> Options {
        Options::parse(args.iter().map(OsString::from))
    }

    fn fixture(name: &str) -> Vec<u8> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../fixtures/claude-code/2.1.345")
            .join(name);
        std::fs::read(path).expect("fixture is readable")
    }

    #[test]
    fn test_options_without_arguments_use_the_app_socket_and_590_s() {
        assert_eq!(
            options(&[]),
            Options {
                socket: None,
                wait: Duration::from_secs(590)
            }
        );
    }

    #[test]
    fn test_options_read_socket_and_wait() {
        let parsed = options(&["--socket", "/tmp/x/app.sock", "--wait-ms", "250"]);

        assert_eq!(parsed.socket, Some(PathBuf::from("/tmp/x/app.sock")));
        assert_eq!(parsed.wait, Duration::from_millis(250));
    }

    #[test]
    fn test_options_ignore_unknown_and_bad_values() {
        let parsed = options(&["--future", "--wait-ms", "0", "--wait-ms", "soon"]);

        assert_eq!(parsed, options(&[]));
    }

    #[test]
    fn test_read_input_drops_tool_response_of_post_tool_use_only() {
        let post = read_input(fixture("post-tool-use-write.json").as_slice()).expect("parses");
        let failure =
            read_input(fixture("post-tool-use-failure-interrupted-agent.json").as_slice())
                .expect("parses");

        assert!(!post.extra.contains_key("tool_response"));
        assert!(post.extra.contains_key("duration_ms"));
        assert!(matches!(
            failure.event,
            HookEvent::PostToolUseFailure { .. }
        ));
    }

    #[test]
    fn test_read_input_refuses_malformed_json() {
        assert!(read_input(&b"{oops"[..]).is_err());
        assert!(read_input(&b""[..]).is_err());
    }

    #[test]
    fn test_relay_from_reads_a_pid_and_ignores_anything_else() {
        assert_eq!(relay_from(Some(OsString::from("4242"))), Some(4242));
        assert_eq!(relay_from(Some(OsString::from("abc"))), None);
        assert_eq!(relay_from(Some(OsString::from(""))), None);
        assert_eq!(relay_from(None), None);
    }

    #[test]
    fn test_only_permission_requests_block() {
        let request =
            read_input(fixture("permission-request-write.json").as_slice()).expect("parses");
        let pre_tool =
            read_input(fixture("pre-tool-use-ask-user-question.json").as_slice()).expect("parses");
        let stop = read_input(fixture("stop.json").as_slice()).expect("parses");

        assert!(is_blocking(&request));
        assert!(!is_blocking(&pre_tool));
        assert!(!is_blocking(&stop));
    }
}
