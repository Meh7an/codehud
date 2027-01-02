use std::{fmt, mem, process::ExitCode, time::Instant};

use anyhow::{Context as _, Result};
use codehud_core::{ConfigFile, Settings, config_dir};
use objc2::{MainThreadMarker, rc::Retained};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS},
    window::WindowId,
};

use super::WindowHost;
use crate::corner::watch::{Signal, Watcher};

/// The window `codehud settings` or `codehud setup` opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// Settings, saving to the real `settings.toml` as the app does.
    Settings,
    /// Setup's frame on its first step.
    Setup,
}

/// What reaches the event loop from outside it.
#[derive(Debug)]
enum UserEvent {
    Access(accesskit_winit::Event),
    Signal(Signal),
}

impl From<accesskit_winit::Event> for UserEvent {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Access(event)
    }
}

/// The dev command's event loop: one window, as the app opens it, logged to the terminal.
struct DevApp {
    which: Which,
    started: Instant,
    file: ConfigFile<Settings>,
    settings: Settings,
    host: WindowHost<UserEvent>,
    proxy: EventLoopProxy<UserEvent>,
    watcher: Option<Retained<Watcher>>,
    error: Option<anyhow::Error>,
}

/// Opens `which` as the app would, in an accessory app with no Dock icon, until the window
/// closes.
///
/// # Errors
/// Fails when the settings cannot be read, or the event loop or the window cannot start.
pub fn run(which: Which) -> Result<ExitCode> {
    let dir = config_dir()?;
    let mut file = ConfigFile::<Settings>::in_dir(&dir);
    let loaded = file.load().context("reading settings.toml")?;
    if let Some(notice) = &loaded.notice {
        println!("settings.toml: {notice:?}");
    }
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    builder
        .with_activation_policy(ActivationPolicy::Accessory)
        .with_default_menu(false)
        .with_activate_ignoring_other_apps(false);
    let event_loop = builder.build()?;
    let started = Instant::now();
    let host = WindowHost::new(event_loop.create_proxy(), move |line| {
        log_line(started, &line);
    });
    let mut app = DevApp {
        which,
        started,
        file,
        settings: loaded.value,
        host,
        proxy: event_loop.create_proxy(),
        watcher: None,
        error: None,
    };
    event_loop.run_app(&mut app)?;
    let result = app.error.take();
    // The watcher observes notifications for the life of the process; the exit reclaims it.
    mem::forget(app);
    result.map_or(Ok(ExitCode::SUCCESS), Err)
}

fn log_line(started: Instant, message: impl fmt::Display) {
    println!("[{:>8.3}s] {message}", started.elapsed().as_secs_f64());
}

impl DevApp {
    fn log(&self, message: impl fmt::Display) {
        log_line(self.started, message);
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: anyhow::Error) {
        if self.error.is_none() {
            self.error = Some(error);
        }
        event_loop.exit();
    }

    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let mtm = MainThreadMarker::new().context("winit resumed off the main thread")?;
        let proxy = self.proxy.clone();
        self.watcher = Some(Watcher::start(
            move |signal| {
                let _ = proxy.send_event(UserEvent::Signal(signal));
            },
            mtm,
        ));
        match self.which {
            Which::Settings => self.host.open_settings(event_loop, &self.settings, None),
            Which::Setup => self.host.open_setup(event_loop, &self.settings),
        }
    }

    fn save(&mut self, settings: Settings) {
        self.settings = settings;
        match self.file.save(&self.settings) {
            Ok(()) => self.log(format_args!(
                "saved {}: {:?}, {:?}",
                self.file.path().display(),
                self.settings.general,
                self.settings.accessibility
            )),
            Err(error) => self.log(format_args!("settings not saved: {error}")),
        }
    }
}

impl ApplicationHandler<UserEvent> for DevApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.watcher.is_none()
            && let Err(error) = self.start(event_loop)
        {
            self.fail(event_loop, error);
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Access(event) => {
                if let Some(settings) = self.host.access_event(event) {
                    self.save(settings);
                }
            }
            UserEvent::Signal(Signal::SystemLook) => self.host.system_changed(),
            UserEvent::Signal(_) => {}
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        match self.host.window_event(id, &event) {
            Ok(Some(settings)) => self.save(settings),
            Ok(None) => {}
            Err(error) => self.fail(event_loop, error),
        }
        if self.host.is_empty() {
            event_loop.exit();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let (next, saved) = self.host.tick(Instant::now());
        if let Some(settings) = saved {
            self.save(settings);
        }
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}
