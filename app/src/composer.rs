//! `codehud composer [window|panel]`: the Other composer drawn with the kit, in a window or in
//! the panel that takes keys while another app stays in front, for development and the manual
//! checks of typing, input methods and screen readers before the HUD shows it (M5.4). It logs
//! what it hears and what it would send; one command per line changes the microphone's state
//! and the motion setting (`help` lists them).

mod app;
mod clipboard;
pub(crate) mod input;

use std::{
    ffi::OsString,
    io::{self, BufRead},
    mem,
    process::ExitCode,
    thread,
};

use anyhow::bail;
use codehud_kit::Mic;
use codehud_render::Motion;
use winit::{
    event_loop::{EventLoop, EventLoopProxy},
    platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS},
};

use self::app::ComposerApp;

const HELP: &str = "\
Commands:
  mic ready|listening|missing|denied|missed   the microphone's state
  motion full|reduced|off                     the motion setting (the caret blinks with full)
  info                                        print the text, selection, composition and focus
  help                                        print this list
  quit                                        stop (Ctrl-C also stops)";

/// Where the composer shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// An ordinary window that activates CodeHUD.
    Window,
    /// The non-activating panel over other apps, taking keys when clicked.
    Panel,
}

/// A command read from the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Mic(Mic),
    Motion(Motion),
    Info,
    Help,
    Quit,
}

/// What reaches the event loop from outside it.
#[derive(Debug)]
enum UserEvent {
    Command(Command),
    Access(accesskit_winit::Event),
}

impl From<accesskit_winit::Event> for UserEvent {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Access(event)
    }
}

/// Runs the composer until `quit`.
///
/// # Errors
/// Fails on an argument other than `window` or `panel`, or when the event loop cannot start or
/// the window cannot open.
pub fn run(args: &[OsString]) -> anyhow::Result<ExitCode> {
    let mode = match args.first().map(|arg| arg.to_string_lossy()) {
        None => Mode::Window,
        Some(arg) if arg == "window" => Mode::Window,
        Some(arg) if arg == "panel" => Mode::Panel,
        Some(arg) => bail!("codehud composer takes window or panel, not {arg}"),
    };
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    match mode {
        Mode::Window => builder.with_activation_policy(ActivationPolicy::Regular),
        Mode::Panel => builder
            .with_activation_policy(ActivationPolicy::Accessory)
            .with_activate_ignoring_other_apps(false),
    };
    builder.with_default_menu(mode == Mode::Window);
    let event_loop = builder.build()?;
    println!("{HELP}");
    read_commands(event_loop.create_proxy());
    let mut app = ComposerApp::new(mode, event_loop.create_proxy());
    event_loop.run_app(&mut app)?;
    let result = app.take_error();
    // The panel must never be deallocated (see `Panel::adopt`); the process exit reclaims it.
    mem::forget(app);
    result.map(|()| ExitCode::SUCCESS)
}

fn read_commands(proxy: EventLoopProxy<UserEvent>) {
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let Ok(line) = line else {
                break;
            };
            match parse(&line) {
                Ok(command) => {
                    if proxy.send_event(UserEvent::Command(command)).is_err() {
                        break;
                    }
                }
                Err(problem) => println!("{problem}; type help for the commands"),
            }
        }
    });
}

fn parse(line: &str) -> Result<Command, String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    match words.as_slice() {
        [] | ["help"] => Ok(Command::Help),
        ["info"] => Ok(Command::Info),
        ["quit"] => Ok(Command::Quit),
        ["mic", state] => match *state {
            "ready" => Ok(Command::Mic(Mic::Ready)),
            "listening" => Ok(Command::Mic(Mic::Listening)),
            "missing" => Ok(Command::Mic(Mic::Missing)),
            "denied" => Ok(Command::Mic(Mic::Denied)),
            "missed" => Ok(Command::Mic(Mic::Missed)),
            other => Err(format!("{other} is not a microphone state")),
        },
        ["motion", setting] => match *setting {
            "full" => Ok(Command::Motion(Motion::Full)),
            "reduced" => Ok(Command::Motion(Motion::Reduced)),
            "off" => Ok(Command::Motion(Motion::Off)),
            other => Err(format!("{other} is not full, reduced or off")),
        },
        [name, ..] => Err(format!("unknown command {name}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_reads_every_command() {
        let cases = [
            ("", Command::Help),
            ("info", Command::Info),
            (" quit ", Command::Quit),
            ("mic denied", Command::Mic(Mic::Denied)),
            ("mic listening", Command::Mic(Mic::Listening)),
            ("motion reduced", Command::Motion(Motion::Reduced)),
        ];

        for (line, expected) in cases {
            assert_eq!(parse(line), Ok(expected), "{line:?}");
        }
    }

    #[test]
    fn test_parse_refuses_what_it_cannot_read() {
        for line in ["mic", "mic loud", "motion slow", "info now", "fly"] {
            assert!(parse(line).is_err(), "{line:?}");
        }
    }
}
