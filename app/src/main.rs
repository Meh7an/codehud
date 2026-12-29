//! `codehud`, the CodeHUD app. `codehud claude [arguments]` runs Claude Code inside CodeHUD's
//! relay, so the app can type free-text replies and send Esc; `codehud dev` is a console for
//! answering chats before the HUD exists.

#[cfg(unix)]
mod dev;
#[cfg(unix)]
mod relay;

use std::{env, ffi::OsString, process::ExitCode};

fn main() -> anyhow::Result<ExitCode> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    match command.as_ref().and_then(|command| command.to_str()) {
        Some("claude") => claude(args.collect()),
        Some("dev") => dev(),
        _ => Ok(ExitCode::SUCCESS),
    }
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
