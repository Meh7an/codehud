//! Two processes exchange frames: over the child's stdin and stdout on every system, and over
//! Unix sockets on macOS and Linux. The test runs its own executable as the second process, so
//! it has its own `main`: the test harness would print onto the stdout that carries the frames.

use std::{
    env,
    fmt::{Debug, Display},
    fs,
    io::{Read, Write},
    process::{Child, Command, ExitCode, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use codehud_shared::{ErrorCode, HookEvent, HookOutput, Message, read_frame, write_frame};
use serde_json::{Value, json};

const PEER_STDIO: &str = "--peer-stdio";
#[cfg(unix)]
const PEER_HOOK: &str = "--peer-hook";
#[cfg(unix)]
const PEER_GAME: &str = "--peer-game";
const DEADLINE: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(20);

type Outcome = Result<(), String>;
type Case = (&'static str, fn() -> Outcome);

fn context<E: Display>(what: &'static str) -> impl FnOnce(E) -> String {
    move |error| format!("{what}: {error}")
}

fn expect_eq<T: PartialEq + Debug>(what: &str, got: T, want: T) -> Outcome {
    if got == want {
        Ok(())
    } else {
        Err(format!("{what}: got {got:?}, want {want:?}"))
    }
}

fn fixture(name: &str) -> Result<Value, String> {
    let path = format!(
        "{}/../fixtures/claude-code/2.1.345/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = fs::read_to_string(&path).map_err(context("reading a fixture"))?;
    serde_json::from_str(&text).map_err(context("parsing a fixture"))
}

fn deny_output() -> Result<HookOutput, String> {
    serde_json::from_value(fixture("answer-permission-deny.json")?)
        .map_err(context("parsing the deny answer"))
}

fn raw_frame(body: &Value) -> Vec<u8> {
    let body = body.to_string().into_bytes();
    let len = u32::try_from(body.len()).unwrap_or(u32::MAX);
    let mut frame = len.to_be_bytes().to_vec();
    frame.extend(body);
    frame
}

fn serve(reader: &mut impl Read, writer: &mut impl Write) -> Outcome {
    let output = deny_output()?;
    loop {
        let reply = match read_frame(reader) {
            Ok(None) => return Ok(()),
            Ok(Some(Message::HookEvent { input, wait_ms, .. })) => {
                if !matches!(input.event, HookEvent::PermissionRequest { .. }) {
                    return Err(format!("unexpected event {}", input.event.name()));
                }
                expect_eq("wait", wait_ms, Some(5_000))?;
                Message::HookReply {
                    output: Some(output.clone()),
                }
            }
            Ok(Some(other)) => return Err(format!("unexpected message {other:?}")),
            Err(error) => {
                Message::from_error(&error).ok_or_else(|| format!("unanswerable error: {error}"))?
            }
        };
        write_frame(writer, &reply).map_err(context("writing a reply"))?;
    }
}

fn drive(
    writer: &mut impl Write,
    mut receive: impl FnMut() -> Result<Option<Message>, String>,
) -> Outcome {
    let input = serde_json::from_value(fixture("permission-request-write.json")?)
        .map_err(context("parsing the hook input"))?;
    let event = Message::HookEvent {
        input,
        wait_ms: Some(5_000),
        relay: None,
    };
    write_frame(writer, &event).map_err(context("sending the hook event"))?;
    expect_eq(
        "reply to the hook event",
        receive()?,
        Some(Message::HookReply {
            output: Some(deny_output()?),
        }),
    )?;

    for (body, code) in [
        (
            json!({"v": 1, "type": "game_hello"}),
            ErrorCode::UnknownMessage,
        ),
        (
            json!({"v": 2, "type": "relay_interrupt"}),
            ErrorCode::UnsupportedVersion,
        ),
    ] {
        writer
            .write_all(&raw_frame(&body))
            .map_err(context("sending a raw frame"))?;
        writer.flush().map_err(context("flushing"))?;
        match receive()? {
            Some(Message::Error { code: got, .. }) => expect_eq("error code", got, code)?,
            other => return Err(format!("expected an error frame, got {other:?}")),
        }
    }
    Ok(())
}

struct Peer {
    child: Child,
}

impl Peer {
    fn spawn(args: &[&str], piped: bool) -> Result<Self, String> {
        let exe = env::current_exe().map_err(context("finding the test executable"))?;
        let (stdin, stdout) = if piped {
            (Stdio::piped(), Stdio::piped())
        } else {
            (Stdio::null(), Stdio::inherit())
        };
        let child = Command::new(exe)
            .args(args)
            .stdin(stdin)
            .stdout(stdout)
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(context("starting the peer"))?;
        Ok(Self { child })
    }

    #[cfg(unix)]
    fn id(&self) -> u32 {
        self.child.id()
    }

    fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn finish(mut self) -> Outcome {
        let started = Instant::now();
        while started.elapsed() < DEADLINE {
            match self.child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => return Err(format!("the peer failed: {status}")),
                Ok(None) => thread::sleep(POLL),
                Err(error) => return Err(format!("waiting for the peer: {error}")),
            }
        }
        Err("the peer did not exit in time".to_owned())
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        if self.running() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn stdio_case() -> Outcome {
    let mut peer = Peer::spawn(&[PEER_STDIO], true)?;
    let mut stdin = peer.child.stdin.take().ok_or("the peer has no stdin")?;
    let mut stdout = peer.child.stdout.take().ok_or("the peer has no stdout")?;
    let (sender, frames) = mpsc::channel();
    thread::spawn(move || {
        loop {
            let frame = read_frame(&mut stdout).map_err(|error| error.to_string());
            let done = !matches!(frame, Ok(Some(_)));
            if sender.send(frame).is_err() || done {
                return;
            }
        }
    });
    let receive = || {
        frames
            .recv_timeout(DEADLINE)
            .map_err(context("waiting for a frame from the peer"))?
    };

    drive(&mut stdin, receive)?;
    drop(stdin);
    expect_eq("after closing stdin", receive()?, None)?;
    peer.finish()
}

fn peer_stdio() -> Outcome {
    serve(&mut std::io::stdin().lock(), &mut std::io::stdout().lock())
}

#[cfg(unix)]
mod unix_cases {
    use std::{
        net::Shutdown,
        os::unix::net::UnixStream,
        path::{Path, PathBuf},
        process,
        sync::atomic::{AtomicU32, Ordering},
    };

    use codehud_shared::{
        surface::{
            BackBuffer, Command, GpuId, GraphicsApi, Hello, ImportCaps, InputReport, Report,
            SURFACE_PROTOCOL_VERSION, Size, SlotFormat, SurfaceDesc, SurfaceMemory, TextChunk,
        },
        transport::{Connection, Listener, Transport, unix::UnixTransport},
    };

    use super::*;

    pub(crate) const CASES: [Case; 2] = [
        ("frames_over_unix_socket_between_two_processes", hook_case),
        (
            "surface_frames_over_unix_socket_between_two_processes",
            game_case,
        ),
    ];

    const SOCKETS: [&str; 2] = ["app.sock", "game.sock"];
    const TYPED: &str = "سلام, hi";

    struct TempRoot {
        root: PathBuf,
    }

    impl TempRoot {
        fn new() -> Result<Self, String> {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "codehud-it-{}-{}",
                process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let root = env::temp_dir().join(name);
            fs::create_dir(&root).map_err(context("creating a free temporary folder"))?;
            Ok(Self { root })
        }

        fn socket(&self, name: &str) -> PathBuf {
            self.root.join("codehud").join(name)
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            for name in SOCKETS {
                let _ = fs::remove_file(self.socket(name));
            }
            let _ = fs::remove_dir(self.root.join("codehud"));
            let _ = fs::remove_dir(&self.root);
        }
    }

    fn path_arg(path: Option<&String>) -> Result<&Path, String> {
        path.map(Path::new)
            .ok_or_else(|| "no socket path given".to_owned())
    }

    fn timed(stream: &UnixStream) -> Outcome {
        Connection::set_read_timeout(stream, Some(DEADLINE)).map_err(context("setting a timeout"))
    }

    fn hook_case() -> Outcome {
        let temp = TempRoot::new()?;
        let socket = temp.socket(SOCKETS[0]);
        let endpoint = UnixTransport::new(&socket)
            .listen()
            .map_err(context("serving the app socket"))?;
        let (sender, accepted) = mpsc::channel();
        thread::spawn(move || sender.send(endpoint.accept().map_err(|error| error.to_string())));
        let socket = socket.to_str().ok_or("socket path is not UTF-8")?;
        let peer = Peer::spawn(&[PEER_HOOK, socket], false)?;

        let mut stream = accepted
            .recv_timeout(DEADLINE)
            .map_err(context("waiting for the hook to connect"))??;
        timed(&stream)?;
        let mut writer = stream.try_clone().map_err(context("cloning the stream"))?;
        serve(&mut stream, &mut writer)?;
        drop((stream, writer));
        peer.finish()
    }

    pub(crate) fn peer_hook(path: Option<&String>) -> Outcome {
        let mut stream = UnixTransport::new(path_arg(path)?)
            .connect()
            .map_err(context("connecting to the app socket"))?;
        timed(&stream)?;
        let mut writer = stream.try_clone().map_err(context("cloning the stream"))?;
        let mut reader = stream.try_clone().map_err(context("cloning the stream"))?;
        drive(&mut writer, || {
            reader.receive().map_err(context("reading a reply"))
        })?;
        stream
            .shutdown(Shutdown::Write)
            .map_err(context("closing the write side"))?;
        expect_eq(
            "after closing",
            stream.receive().map_err(context("reading the end"))?,
            None,
        )
    }

    fn surface() -> SurfaceDesc {
        SurfaceDesc {
            plate_pid: process::id(),
            size: Size {
                width: 408,
                height: 408,
            },
            format: SlotFormat::Rgba8Unorm,
            generation: 1,
            mask: true,
            memory: SurfaceMemory::MemFd {
                slot_bytes: 408 * 408 * 2 * 4,
            },
        }
    }

    fn connect_to_game(transport: &UnixTransport, peer: &mut Peer) -> Result<UnixStream, String> {
        let started = Instant::now();
        loop {
            match transport.connect() {
                Ok(stream) => return Ok(stream),
                Err(error) if started.elapsed() > DEADLINE || !peer.running() => {
                    return Err(format!("connecting to the game: {error}"));
                }
                Err(_) => thread::sleep(POLL),
            }
        }
    }

    fn read_report(stream: &mut UnixStream) -> Result<Option<Report>, String> {
        Report::read_from(stream).map_err(context("reading a report"))
    }

    fn game_case() -> Outcome {
        let temp = TempRoot::new()?;
        let socket = temp.socket(SOCKETS[1]);
        let path = socket.to_str().ok_or("socket path is not UTF-8")?;
        let mut peer = Peer::spawn(&[PEER_GAME, path], false)?;
        let mut stream = connect_to_game(&UnixTransport::new(&socket), &mut peer)?;
        timed(&stream)?;

        match read_report(&mut stream)? {
            Some(Report::Hello(hello)) => {
                expect_eq("game pid", hello.pid, peer.id())?;
                expect_eq("api", hello.api, GraphicsApi::Vulkan)?;
                expect_eq("version", hello.version, SURFACE_PROTOCOL_VERSION)?;
            }
            other => return Err(format!("expected Hello, got {other:?}")),
        }
        for command in [
            Command::Surface(surface()),
            Command::Ready { frame: 1, blur: 32 },
            Command::Visible(true),
            Command::InputCapture(true),
        ] {
            command
                .write_to(&mut stream)
                .map_err(context("sending a command"))?;
        }
        expect_eq(
            "release",
            read_report(&mut stream)?,
            Some(Report::Released { frame: 1 }),
        )?;
        let chunk = TextChunk::new(TYPED).ok_or("typed text fits a chunk")?;
        expect_eq(
            "typed text",
            read_report(&mut stream)?,
            Some(Report::Input(InputReport::Text(chunk))),
        )?;
        Command::Detach
            .write_to(&mut stream)
            .map_err(context("sending Detach"))?;
        expect_eq("after Detach", read_report(&mut stream)?, None)?;
        peer.finish()
    }

    fn expect_command(stream: &mut UnixStream, want: Command) -> Outcome {
        let got = Command::read_from(stream).map_err(context("reading a command"))?;
        expect_eq("command", got, Some(want))
    }

    pub(crate) fn peer_game(path: Option<&String>) -> Outcome {
        let endpoint = UnixTransport::new(path_arg(path)?)
            .listen()
            .map_err(context("serving the game endpoint"))?;
        let mut stream = endpoint.accept().map_err(context("accepting the app"))?;
        timed(&stream)?;
        let hello = Report::Hello(Hello {
            version: SURFACE_PROTOCOL_VERSION,
            pid: process::id(),
            api: GraphicsApi::Vulkan,
            back_buffer: BackBuffer {
                size: Size {
                    width: 1920,
                    height: 1080,
                },
                format: 50,
            },
            window: Size {
                width: 1920,
                height: 1080,
            },
            gpu: GpuId::Uuid([7; 16]),
            caps: ImportCaps::OPAQUE_FD | ImportCaps::MEMFD,
        });
        hello
            .write_to(&mut stream)
            .map_err(context("sending Hello"))?;

        match Command::read_from(&mut stream).map_err(context("reading the surface"))? {
            Some(Command::Surface(desc)) => {
                expect_eq("memory", desc.memory, surface().memory)?;
            }
            other => return Err(format!("expected Surface, got {other:?}")),
        }
        expect_command(&mut stream, Command::Ready { frame: 1, blur: 32 })?;
        Report::Released { frame: 1 }
            .write_to(&mut stream)
            .map_err(context("sending Released"))?;
        expect_command(&mut stream, Command::Visible(true))?;
        expect_command(&mut stream, Command::InputCapture(true))?;
        let chunk = TextChunk::new(TYPED).ok_or("typed text fits a chunk")?;
        Report::Input(InputReport::Text(chunk))
            .write_to(&mut stream)
            .map_err(context("sending typed text"))?;
        expect_command(&mut stream, Command::Detach)
    }
}

const STDIO_CASE: Case = ("frames_over_stdio_between_two_processes", stdio_case);
#[cfg(unix)]
const PLATFORM_CASES: &[Case] = &unix_cases::CASES;
#[cfg(not(unix))]
const PLATFORM_CASES: &[Case] = &[];

fn run_cases(args: &[String]) -> ExitCode {
    let filters: Vec<&str> = args
        .iter()
        .filter(|arg| !arg.starts_with('-'))
        .map(String::as_str)
        .collect();
    let selected: Vec<Case> = std::iter::once(STDIO_CASE)
        .chain(PLATFORM_CASES.iter().copied())
        .filter(|(name, _)| filters.is_empty() || filters.iter().any(|f| name.contains(f)))
        .collect();

    println!("\nrunning {} tests", selected.len());
    let mut failures = Vec::new();
    for (name, case) in &selected {
        match case() {
            Ok(()) => println!("test {name} ... ok"),
            Err(message) => {
                println!("test {name} ... FAILED");
                failures.push((name, message));
            }
        }
    }
    for (name, message) in &failures {
        println!("\n---- {name} ----\n{message}");
    }
    let status = if failures.is_empty() { "ok" } else { "FAILED" };
    println!(
        "\ntest result: {status}. {} passed; {} failed\n",
        selected.len() - failures.len(),
        failures.len()
    );
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let peer = match args.first().map(String::as_str) {
        Some(PEER_STDIO) => peer_stdio(),
        #[cfg(unix)]
        Some(PEER_HOOK) => unix_cases::peer_hook(args.get(1)),
        #[cfg(unix)]
        Some(PEER_GAME) => unix_cases::peer_game(args.get(1)),
        _ => return run_cases(&args),
    };
    match peer {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("peer failed: {message}");
            ExitCode::FAILURE
        }
    }
}
