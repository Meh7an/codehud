//! `codehud corner`: the corner window with the renderer's plate and a sample of the renderer
//! on it, for development and manual checks before the HUD exists. It reads the settings and
//! never saves them; one command per line changes them in memory (`help` lists them), and
//! `game` makes a running app count as a game, since macOS has no game detector before M7.4.

mod app;
pub(crate) mod full_screen;
mod glass;
pub(crate) mod panel;
pub(crate) mod plate;
pub(crate) mod watch;
pub(crate) mod window;

use std::{
    io::{self, BufRead},
    mem,
    process::ExitCode,
    thread,
};

use anyhow::Context;
use codehud_core::{ConfigFile, Corner, LoadNotice, Settings, config_dir};
use winit::{
    event_loop::{EventLoop, EventLoopProxy},
    platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS},
};

pub(crate) use self::app::layout;
use self::{app::CornerApp, watch::Signal};

const HELP: &str = "\
Commands (settings change in memory only):
  corner [tl|tr|bl|br]       move to a corner, or to the next one
  size <percent>             HUD size, a multiple of 10
  couch                      couch size on or off
  compact                    Compact or Comfortable density
  design                     the next design
  solid                      Solid panels on or off
  contrast                   High contrast on or off
  click                      click-through on or off
  game inside <app>          count a running app as a game CodeHUD draws inside
  game backup <app>          count it as a game CodeHUD stays out of
  game end <app>             stop counting it as a game
  info                       print the window, display and look
  help                       print this list
  quit                       stop (Ctrl-C also stops)";

/// A command read from the terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Command {
    Corner(Option<Corner>),
    Size(u16),
    Couch,
    Compact,
    Design,
    Solid,
    Contrast,
    Click,
    Game { role: GameRole, app: String },
    Info,
    Help,
    Quit,
}

/// What `game` makes an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GameRole {
    Inside,
    Backup,
    End,
}

/// What reaches the event loop from outside it.
#[derive(Debug)]
enum UserEvent {
    Command(Command),
    Signal(Signal),
}

/// Runs the corner window until `quit`.
///
/// # Errors
/// Fails when the settings cannot be read, the event loop cannot start, or the window cannot
/// open.
pub fn run() -> anyhow::Result<ExitCode> {
    let settings = load_settings()?;
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    builder
        .with_activation_policy(ActivationPolicy::Accessory)
        .with_default_menu(false)
        .with_activate_ignoring_other_apps(false);
    let event_loop = builder.build()?;
    println!("{HELP}");
    read_commands(event_loop.create_proxy());
    let mut app = CornerApp::new(settings, event_loop.create_proxy());
    event_loop.run_app(&mut app)?;
    let result = app.take_error();
    // Dropping the app would deallocate the panel, which throws (see `Panel::adopt`); the
    // process exit reclaims everything instead.
    mem::forget(app);
    result.map(|()| ExitCode::SUCCESS)
}

fn load_settings() -> anyhow::Result<Settings> {
    let loaded = ConfigFile::<Settings>::in_dir(&config_dir()?)
        .load()
        .context("reading the settings")?;
    match loaded.notice {
        Some(LoadNotice::MovedAside { moved_to, problem }) => println!(
            "settings were not valid ({problem}); moved to {}, using the defaults",
            moved_to.display()
        ),
        Some(notice) => println!("settings: {notice:?}"),
        None => {}
    }
    Ok(loaded.value)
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
    let mut words = line.split_whitespace();
    let Some(name) = words.next() else {
        return Ok(Command::Help);
    };
    let rest: Vec<&str> = words.collect();
    let none = |command: Command| {
        if rest.is_empty() {
            Ok(command)
        } else {
            Err(format!("{name} takes nothing after it"))
        }
    };
    match name {
        "corner" => match rest.as_slice() {
            [] => Ok(Command::Corner(None)),
            [code] => corner(code).map(|corner| Command::Corner(Some(corner))),
            _ => Err("corner takes one of tl, tr, bl, br".to_owned()),
        },
        "size" => match rest.as_slice() {
            [percent] => percent
                .parse()
                .map(Command::Size)
                .map_err(|_| format!("{percent} is not a percent")),
            _ => Err("size takes a percent".to_owned()),
        },
        "game" => {
            let role = match rest.first() {
                Some(&"inside") => GameRole::Inside,
                Some(&"backup") => GameRole::Backup,
                Some(&"end") => GameRole::End,
                _ => return Err("game takes inside, backup or end, then an app".to_owned()),
            };
            let app = rest[1..].join(" ");
            if app.is_empty() {
                return Err("game needs an app's name".to_owned());
            }
            Ok(Command::Game { role, app })
        }
        "couch" => none(Command::Couch),
        "compact" => none(Command::Compact),
        "design" => none(Command::Design),
        "solid" => none(Command::Solid),
        "contrast" => none(Command::Contrast),
        "click" => none(Command::Click),
        "info" => none(Command::Info),
        "help" => none(Command::Help),
        "quit" => none(Command::Quit),
        other => Err(format!("unknown command {other}")),
    }
}

fn corner(code: &str) -> Result<Corner, String> {
    match code {
        "tl" => Ok(Corner::TopLeft),
        "tr" => Ok(Corner::TopRight),
        "bl" => Ok(Corner::BottomLeft),
        "br" => Ok(Corner::BottomRight),
        other => Err(format!("{other} is not tl, tr, bl or br")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_reads_every_command() {
        let cases = [
            ("corner", Command::Corner(None)),
            ("corner tl", Command::Corner(Some(Corner::TopLeft))),
            ("  size 120 ", Command::Size(120)),
            ("couch", Command::Couch),
            ("compact", Command::Compact),
            ("design", Command::Design),
            ("solid", Command::Solid),
            ("contrast", Command::Contrast),
            ("click", Command::Click),
            ("info", Command::Info),
            ("", Command::Help),
            ("quit", Command::Quit),
        ];

        for (line, expected) in cases {
            assert_eq!(parse(line), Ok(expected), "{line:?}");
        }
    }

    #[test]
    fn test_parse_reads_game_with_an_app_name_of_several_words() {
        assert_eq!(
            parse("game inside Visual Studio Code"),
            Ok(Command::Game {
                role: GameRole::Inside,
                app: "Visual Studio Code".to_owned()
            })
        );
        assert_eq!(
            parse("game end Safari"),
            Ok(Command::Game {
                role: GameRole::End,
                app: "Safari".to_owned()
            })
        );
    }

    #[test]
    fn test_parse_refuses_what_it_cannot_read() {
        for line in [
            "corner middle",
            "size big",
            "size",
            "couch now",
            "game",
            "game inside",
            "game pause Safari",
            "fly",
        ] {
            assert!(parse(line).is_err(), "{line:?}");
        }
    }
}
