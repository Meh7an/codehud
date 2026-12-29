//! `codehud-hook` fails open: whatever goes wrong, it exits 0 at once with nothing printed, so
//! Claude Code shows its own dialog as if CodeHUD were not there.

mod support;

use std::{
    ffi::OsString,
    io::Write,
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

use support::{TempRoot, hook_stdin};

const QUICK: Duration = Duration::from_secs(5);

fn run_hook(args: &[OsString], stdin: &[u8]) -> (Output, Duration) {
    let started = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_codehud-hook"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("codehud-hook starts");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(stdin)
        .expect("writes the event");
    let output = child.wait_with_output().expect("codehud-hook ends");
    (output, started.elapsed())
}

fn assert_failed_open(output: &Output, took: Duration) {
    assert!(output.status.success(), "exit status {}", output.status);
    assert!(output.stdout.is_empty(), "printed {:?}", output.stdout);
    assert!(took < QUICK, "took {took:?}");
}

fn socket_args(temp: &TempRoot) -> Vec<OsString> {
    vec!["--socket".into(), temp.socket().into()]
}

#[test]
fn test_hook_with_malformed_input_fails_open() {
    let temp = TempRoot::new();

    let (output, took) = run_hook(&socket_args(&temp), b"{\"hook_event_name\": ");

    assert_failed_open(&output, took);
}

#[test]
fn test_hook_permission_request_without_the_app_fails_open_at_once() {
    let temp = TempRoot::new();
    let stdin = hook_stdin("permission-request-write.json", "no-app");

    let (output, took) = run_hook(&socket_args(&temp), &stdin);

    assert_failed_open(&output, took);
}

#[cfg(unix)]
#[test]
fn test_hook_with_a_stale_socket_fails_open_at_once() {
    use std::os::unix::net::UnixListener;

    let temp = TempRoot::new();
    drop(UnixListener::bind(temp.socket()).expect("binds a socket left behind"));
    let stdin = hook_stdin("permission-request-write.json", "stale");

    let (output, took) = run_hook(&socket_args(&temp), &stdin);

    assert_failed_open(&output, took);
}

#[cfg(unix)]
#[test]
fn test_hook_refuses_a_socket_folder_others_can_read() {
    use std::{
        fs::{self, Permissions},
        os::unix::{fs::PermissionsExt, net::UnixListener},
    };

    let temp = TempRoot::new();
    let socket = temp.socket();
    fs::set_permissions(temp.private_dir(), Permissions::from_mode(0o755)).expect("sets mode");
    let listener = UnixListener::bind(&socket).expect("binds");
    let stdin = hook_stdin("permission-request-write.json", "unsafe");

    let (output, took) = run_hook(&socket_args(&temp), &stdin);

    assert_failed_open(&output, took);
    listener
        .set_nonblocking(true)
        .expect("sets the listener non-blocking");
    assert!(listener.accept().is_err(), "the hook connected anyway");
}
