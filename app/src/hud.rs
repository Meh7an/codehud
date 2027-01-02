//! The app on macOS, until the HUD itself exists (M5.1): the sessions engine, the tray icon, the
//! controller read in the background, the keyboard summon, game detection, and the corner window
//! with the renderer's plate, shown while the HUD is open, and the Settings window the tray opens,
//! saving what it changes and applying it at once. The input model aims over a ring of the
//! current chats; every intent goes to the log, and a pick on a chat brings its terminal forward.

mod app;
mod controller;
mod engine;
mod games;
mod log;
mod shortcut;
mod tray;

use std::{mem, process::ExitCode, sync::Arc, time::Instant};

use anyhow::Context;
use codehud_core::{
    ConfigFile, Document, GamesList, InputEvent, LoadNotice, Settings, config_dir, tray::TrayAction,
};
use global_hotkey::GlobalHotKeyEvent;
use winit::{
    event_loop::EventLoop,
    platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS},
};

use self::{app::HudApp, log::Log};
use crate::corner::watch::Signal;

/// What reaches the event loop from outside it.
#[derive(Debug)]
enum UserEvent {
    /// The controller backend read an event at that moment.
    Input(InputEvent, Instant),
    /// The global shortcut was pressed or let go.
    Hotkey(GlobalHotKeyEvent),
    /// The engine sent an event.
    Engine(codehud_shared::Event),
    /// A tray menu item was picked.
    Tray(TrayAction),
    /// The system said something changed.
    Signal(Signal),
    /// An app started or quit.
    Games,
    /// An assistive technology spoke to the Setup or Settings window.
    Access(accesskit_winit::Event),
}

impl From<accesskit_winit::Event> for UserEvent {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Access(event)
    }
}

/// Runs the app until Quit.
///
/// # Errors
/// Fails when the settings or the games list cannot be read, the event loop cannot start, or
/// the corner window or the tray icon cannot be made.
pub fn run() -> anyhow::Result<ExitCode> {
    let background = controller::monitor_in_background();
    let log = Arc::new(Log::open());
    if let Some(path) = log.path() {
        log.line(format_args!("log file {}", path.display()));
    }
    log.line(format_args!(
        "GameController background monitoring reads {background}"
    ));
    let dir = config_dir()?;
    let mut settings_file = ConfigFile::<Settings>::in_dir(&dir);
    let settings = load(&log, &mut settings_file)?;
    let mut games_file = ConfigFile::<GamesList>::in_dir(&dir);
    let games = load(&log, &mut games_file)?;
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    builder
        .with_activation_policy(ActivationPolicy::Accessory)
        .with_default_menu(false)
        .with_activate_ignoring_other_apps(false);
    let event_loop = builder.build()?;
    let files = app::Files {
        settings: settings_file,
        games: games_file,
    };
    let mut app = HudApp::new(log, files, settings, games, event_loop.create_proxy());
    event_loop.run_app(&mut app)?;
    let result = app.take_error();
    // Dropping the app would deallocate the corner panel, which throws (`Panel::adopt`); the
    // process exit reclaims everything instead.
    mem::forget(app);
    result.map(|()| ExitCode::SUCCESS)
}

fn load<T: Document>(log: &Log, file: &mut ConfigFile<T>) -> anyhow::Result<T> {
    let loaded = file
        .load()
        .with_context(|| format!("reading {}", T::FILE_NAME))?;
    match loaded.notice {
        Some(LoadNotice::MovedAside { moved_to, problem }) => log.line(format_args!(
            "{} was not valid ({problem}); moved to {}, using the defaults",
            T::FILE_NAME,
            moved_to.display()
        )),
        Some(notice) => log.line(format_args!("{}: {notice:?}", T::FILE_NAME)),
        None => {}
    }
    Ok(loaded.value)
}
