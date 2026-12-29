//! `codehud claude`: runs Claude Code inside a pseudo-terminal CodeHUD owns and passes the
//! terminal through unchanged (raw mode, resize, colors, mouse, Ctrl-C, the exit code), so the app
//! can type a free-text reply as the next prompt and send Esc. Claude Code gets the relay's
//! process id in `CODEHUD_RELAY`, which its hooks pass on to the app.
//!
//! `CODEHUD_CLAUDE` names another program to run and `CODEHUD_RELAY_SOCKET` another app socket,
//! for tests.

mod link;
mod typing;

use std::{
    env,
    ffi::OsString,
    io::{self, ErrorKind, IsTerminal, Read, Write},
    path::PathBuf,
    process::{self, ExitCode},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::Duration,
};

use anyhow::Context;
use codehud_shared::{Message, RELAY_ENV, RelayOutcome, RelayRefusal};
use crossterm::terminal;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use signal_hook::{
    consts::{SIGHUP, SIGTERM, SIGWINCH},
    iterator::Signals,
};

use self::typing::Detector;

const CLAUDE_ENV: &str = "CODEHUD_CLAUDE";
const SOCKET_ENV: &str = "CODEHUD_RELAY_SOCKET";
const DEFAULT_PROGRAM: &str = "claude";
/// The pause between a pasted reply and its Enter (M0.3, Mehran's pick).
const ENTER_DELAY: Duration = Duration::from_millis(300);
/// How long the terminal may take to show Claude Code's last output after it exits.
const DRAIN_TIMEOUT: Duration = Duration::from_millis(500);
const PASTE_OPEN: &[u8] = b"\x1b[200~";
const PASTE_CLOSE: &[u8] = b"\x1b[201~";
const ENTER: &[u8] = b"\r";
const ESC: &[u8] = b"\x1b";

/// The relayed terminal, shared by the relay's threads.
///
/// The pty writer is never dropped while Claude Code runs: portable-pty's writer types a newline
/// and end-of-file when dropped, which could submit text or answer a dialog.
struct Terminal {
    writer: Mutex<Box<dyn Write + Send>>,
    typed: AtomicBool,
    exited: AtomicBool,
}

impl Terminal {
    fn has_exited(&self) -> bool {
        self.exited.load(Ordering::Relaxed)
    }

    /// Writes the user's own input through.
    fn pass(&self, bytes: &[u8]) -> io::Result<()> {
        let mut writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        writer.write_all(bytes)?;
        writer.flush()
    }

    /// Writes `bytes` unless Claude Code has exited or, when `needs_clear_box`, the user has
    /// typed since the last Enter, Ctrl-C or Ctrl-U. The check and the write share the writer's
    /// lock, so a key the user types cannot slip in between them.
    fn write_checked(&self, bytes: &[u8], needs_clear_box: bool) -> Result<(), RelayRefusal> {
        let mut writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        if self.has_exited() {
            return Err(RelayRefusal::Exited);
        }
        if needs_clear_box && self.typed.load(Ordering::Relaxed) {
            return Err(RelayRefusal::Typing);
        }
        writer
            .write_all(bytes)
            .and_then(|()| writer.flush())
            .map_err(|_| RelayRefusal::Exited)
    }

    /// Types `text` as one bracketed paste, so a line break inside it cannot submit early, and
    /// presses Enter a moment later unless the user typed meanwhile. A bare Enter is never sent:
    /// Claude Code would submit its own prompt suggestion.
    fn type_reply(&self, text: &str) -> RelayOutcome {
        let text: String = text.chars().filter(|letter| *letter != '\x1b').collect();
        if text.trim().is_empty() {
            return RelayOutcome::Sent;
        }
        let mut paste = Vec::with_capacity(PASTE_OPEN.len() + text.len() + PASTE_CLOSE.len());
        paste.extend_from_slice(PASTE_OPEN);
        paste.extend_from_slice(text.as_bytes());
        paste.extend_from_slice(PASTE_CLOSE);
        let typed = self.write_checked(&paste, true).and_then(|()| {
            thread::sleep(ENTER_DELAY);
            self.write_checked(ENTER, true)
        });
        match typed {
            Ok(()) => RelayOutcome::Sent,
            Err(reason) => RelayOutcome::Refused { reason },
        }
    }

    /// Sends Esc, which stops Claude's turn.
    fn interrupt(&self) -> RelayOutcome {
        match self.write_checked(ESC, false) {
            Ok(()) => RelayOutcome::Sent,
            Err(reason) => RelayOutcome::Refused { reason },
        }
    }
}

/// Raw mode on the user's terminal for as long as it lives.
struct RawMode;

impl RawMode {
    /// Raw mode when stdin is a terminal; none when the relay's input is piped.
    fn enable() -> io::Result<Option<Self>> {
        if !io::stdin().is_terminal() {
            return Ok(None);
        }
        terminal::enable_raw_mode()?;
        Ok(Some(Self))
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

/// Runs Claude Code with `args` inside the relay and gives back its exit code.
///
/// # Errors
/// Returns an error when the pseudo-terminal cannot be opened or Claude Code cannot be started.
pub fn run(args: Vec<OsString>) -> anyhow::Result<ExitCode> {
    let program = env::var_os(CLAUDE_ENV).unwrap_or_else(|| DEFAULT_PROGRAM.into());
    let cwd = env::current_dir().context("the current folder cannot be read")?;
    let pty = native_pty_system()
        .openpty(window_size())
        .context("no pseudo-terminal could be opened")?;
    let mut command = CommandBuilder::new(&program);
    command.args(args);
    command.cwd(&cwd);
    command.env(RELAY_ENV, process::id().to_string());
    let mut child = pty
        .slave
        .spawn_command(command)
        .with_context(|| format!("{} could not be started", program.to_string_lossy()))?;
    drop(pty.slave);
    let child_pid = child
        .process_id()
        .context("Claude Code started without a pid")?;
    let reader = pty.master.try_clone_reader()?;
    let terminal = Arc::new(Terminal {
        writer: Mutex::new(pty.master.take_writer()?),
        typed: AtomicBool::new(false),
        exited: AtomicBool::new(false),
    });
    watch_signals(pty.master, child.clone_killer())?;
    let raw_mode = RawMode::enable()?;
    let (drained, output_done) = mpsc::channel();
    thread::spawn(move || pump_output(reader, &drained));
    let input = Arc::clone(&terminal);
    thread::spawn(move || pump_input(&input));
    let hello = Message::RelayHello {
        relay_pid: process::id(),
        child_pid,
        cwd,
    };
    let socket = env::var_os(SOCKET_ENV).map(PathBuf::from);
    let linked = Arc::clone(&terminal);
    thread::spawn(move || link::run(&linked, &hello, socket.as_deref()));
    let status = child.wait()?;
    terminal.exited.store(true, Ordering::Relaxed);
    let _ = output_done.recv_timeout(DRAIN_TIMEOUT);
    drop(raw_mode);
    Ok(ExitCode::from(
        u8::try_from(status.exit_code()).unwrap_or(u8::MAX),
    ))
}

/// The user's terminal size, or the pty default when the relay's output is not a terminal.
fn window_size() -> PtySize {
    terminal::window_size()
        .ok()
        .filter(|size| size.rows > 0 && size.columns > 0)
        .map_or_else(PtySize::default, |size| PtySize {
            rows: size.rows,
            cols: size.columns,
            pixel_width: size.width,
            pixel_height: size.height,
        })
}

/// Resizes the pty with the user's terminal, and stops Claude Code when the relay is told to
/// stop or its terminal closes.
fn watch_signals(
    master: Box<dyn MasterPty + Send>,
    mut killer: Box<dyn ChildKiller + Send + Sync>,
) -> io::Result<()> {
    let mut signals = Signals::new([SIGWINCH, SIGTERM, SIGHUP])?;
    thread::spawn(move || {
        for signal in signals.forever() {
            if signal == SIGWINCH {
                let _ = master.resize(window_size());
            } else {
                let _ = killer.kill();
            }
        }
    });
    Ok(())
}

fn pump_output(mut reader: Box<dyn Read + Send>, drained: &Sender<()>) {
    let mut stdout = io::stdout().lock();
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let written = stdout
            .write_all(&buffer[..count])
            .and_then(|()| stdout.flush());
        if written.is_err() {
            break;
        }
    }
    let _ = drained.send(());
}

fn pump_input(terminal: &Terminal) {
    let mut detector = Detector::default();
    let mut stdin = io::stdin().lock();
    let mut buffer = [0_u8; 4096];
    loop {
        let count = match stdin.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let chunk = &buffer[..count];
        if let Some(typed) = detector.feed(chunk) {
            terminal.typed.store(typed, Ordering::Relaxed);
        }
        if terminal.pass(chunk).is_err() {
            break;
        }
    }
}
