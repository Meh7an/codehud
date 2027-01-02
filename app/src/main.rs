//! `codehud`, the CodeHUD app. With no command it runs the app (macOS so far): the sessions
//! engine, the tray icon, the controller and the keyboard summon. `codehud claude [arguments]`
//! runs Claude Code inside CodeHUD's relay, so the app can type free-text replies and send Esc;
//! `codehud dev` is a console for answering chats before the HUD exists; `codehud corner` shows
//! the corner window with a stand-in plate; `codehud composer [window|panel]` shows the Other
//! composer for typing, input method and screen reader checks; `codehud settings` and
//! `codehud setup` open the Settings window or Setup's frame on their own; `codehud login`
//! turns starting at login on or off from inside an app bundle; `codehud --version` prints the
//! version.

#[cfg(target_os = "macos")]
mod composer;
#[cfg(target_os = "macos")]
mod corner;
#[cfg(unix)]
mod dev;
#[cfg(target_os = "macos")]
mod hud;
#[cfg(target_os = "macos")]
mod login;
#[cfg(unix)]
mod relay;
#[cfg(target_os = "macos")]
mod window_host;

use std::{env, ffi::OsString, process::ExitCode};

fn main() -> anyhow::Result<ExitCode> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    match command.as_ref().and_then(|command| command.to_str()) {
        Some("claude") => claude(args.collect()),
        Some("dev") => dev(),
        Some("corner") => corner(),
        Some("composer") => composer(&args.collect::<Vec<_>>()),
        Some("settings") => window(Window::Settings),
        Some("setup") => window(Window::Setup),
        Some("login") => login(&args.collect::<Vec<_>>()),
        Some("--version") => {
            println!("codehud {}", env!("CARGO_PKG_VERSION"));
            Ok(ExitCode::SUCCESS)
        }
        None => app(),
        _ => Ok(ExitCode::SUCCESS),
    }
}

#[cfg(target_os = "macos")]
fn app() -> anyhow::Result<ExitCode> {
    hud::run()
}

/// The app comes to Windows with M6.1 and to Linux with M7.1.
#[cfg(not(target_os = "macos"))]
fn app() -> anyhow::Result<ExitCode> {
    Ok(ExitCode::SUCCESS)
}

#[cfg(target_os = "macos")]
fn login(args: &[OsString]) -> anyhow::Result<ExitCode> {
    login::run(args)
}

/// Starting at login comes to Windows with M6.1 and to Linux with M7.1.
#[cfg(not(target_os = "macos"))]
fn login(_args: &[OsString]) -> anyhow::Result<ExitCode> {
    anyhow::bail!("codehud login runs only on macOS until the Windows and Linux platform layers")
}

#[cfg(target_os = "macos")]
fn corner() -> anyhow::Result<ExitCode> {
    corner::run()
}

/// The corner window comes to Windows with M6.1 and to Linux with M7.1 and M7.3.
#[cfg(not(target_os = "macos"))]
fn corner() -> anyhow::Result<ExitCode> {
    anyhow::bail!("codehud corner runs only on macOS until the Windows and Linux corner windows")
}

#[cfg(target_os = "macos")]
fn composer(args: &[OsString]) -> anyhow::Result<ExitCode> {
    composer::run(args)
}

/// The composer's dev window comes to Windows and Linux with their platform layers (M6.1, M7.1).
#[cfg(not(target_os = "macos"))]
fn composer(_args: &[OsString]) -> anyhow::Result<ExitCode> {
    anyhow::bail!("codehud composer runs only on macOS until the Windows and Linux platform layers")
}

/// A window the dev commands open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Window {
    Settings,
    Setup,
}

#[cfg(target_os = "macos")]
fn window(which: Window) -> anyhow::Result<ExitCode> {
    window_host::run(match which {
        Window::Settings => window_host::Which::Settings,
        Window::Setup => window_host::Which::Setup,
    })
}

/// The Setup and Settings windows come to Windows with M6.1 and to Linux with M7.1.
#[cfg(not(target_os = "macos"))]
fn window(_which: Window) -> anyhow::Result<ExitCode> {
    anyhow::bail!("codehud settings and setup run only on macOS until the Windows and Linux hosts")
}

#[cfg(unix)]
fn claude(args: Vec<OsString>) -> anyhow::Result<ExitCode> {
    relay::run(args)
}

/// Windows has no relay until its pseudo-console support (M6.1): Claude Code runs in this console
/// as if started directly, a plain chat.
#[cfg(not(unix))]
fn claude(args: Vec<OsString>) -> anyhow::Result<ExitCode> {
    let status = std::process::Command::new("claude").args(args).status()?;
    let code = status.code().and_then(|code| u8::try_from(code).ok());
    Ok(ExitCode::from(code.unwrap_or(1)))
}

#[cfg(unix)]
fn dev() -> anyhow::Result<ExitCode> {
    dev::run()
}

/// The engine serves a Unix socket only until M6.1.
#[cfg(not(unix))]
fn dev() -> anyhow::Result<ExitCode> {
    anyhow::bail!("codehud dev needs the app socket, which comes to Windows with M6.1")
}
