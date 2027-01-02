use std::{
    collections::HashMap,
    sync::Arc,
    time::{Instant, SystemTime},
};

use anyhow::{Context, Result};
use codehud_core::{
    Bindings, ConfigFile, Depth, DeviceId, GameKey, GameOutcome, GameService, GamesList,
    InputConfig, InputEvent, InputModel, Intent, PadButton, RING_CAPACITY, Ring, RingItem,
    Settings, Slot, StickPosition,
    corner::{CornerWindow, GameFront, Look, Plate, Presence, Rect},
    tray::{self, FrontGame, TrayAction, TrayStatus},
};
use codehud_render::FrameStatus;
use codehud_shared::{ConnectionStatus, Event, GamePolicy, Session, SessionId, SessionState};
use codehud_ui::Section;
use objc2::{MainThreadMarker, rc::Retained};
use winit::{
    application::ApplicationHandler,
    event::{StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy},
    window::WindowId,
};

use super::{
    UserEvent,
    controller::{self, Controllers},
    engine::{EngineThread, Report, Request},
    games::MacGames,
    log::Log,
    shortcut::Shortcut,
    tray::Tray,
};
use crate::{
    corner::{
        layout,
        plate::{self, PlateView},
        watch::{self, Signal, Watcher},
        window::MacCornerWindow,
    },
    window_host::WindowHost,
};

/// The files the app saves when the tray changes something.
pub(crate) struct Files {
    /// `settings.toml`.
    pub(crate) settings: ConfigFile<Settings>,
    /// `games.toml`.
    pub(crate) games: ConfigFile<GamesList>,
}

/// Where the right stick was last, and when it moved there.
#[derive(Debug, Clone, Copy)]
struct LastStick {
    position: StickPosition,
    at: Instant,
}

/// Everything made once the event loop runs.
struct Open {
    corner: MacCornerWindow,
    plate: PlateView,
    tray: Tray,
    shortcut: Option<Shortcut>,
    service: GameService<MacGames>,
    _controllers: Controllers,
    _watcher: Retained<Watcher>,
}

/// The app's event loop: input, chats, games and the system in; the tray, the corner window and
/// the log out.
pub(crate) struct HudApp {
    log: Arc<Log>,
    files: Files,
    settings: Settings,
    games: Option<GamesList>,
    proxy: EventLoopProxy<UserEvent>,
    open: Option<Open>,
    windows: WindowHost<UserEvent>,
    engine: Option<EngineThread>,
    model: InputModel,
    sessions: Vec<Session>,
    ring: Vec<SessionId>,
    hud_open: bool,
    depth: Depth,
    sticks: HashMap<DeviceId, LastStick>,
    front: GameFront,
    front_app: Option<(u32, String)>,
    look: Option<Look>,
    frames: u64,
    error: Option<anyhow::Error>,
}

impl HudApp {
    /// The app before the event loop starts.
    pub(crate) fn new(
        log: Arc<Log>,
        files: Files,
        settings: Settings,
        games: GamesList,
        proxy: EventLoopProxy<UserEvent>,
    ) -> Self {
        let model = InputModel::new(
            InputConfig::default(),
            Bindings::from_controls(&settings.controls),
        );
        let window_log = Arc::clone(&log);
        let windows = WindowHost::new(proxy.clone(), move |line| window_log.line(line));
        Self {
            log,
            files,
            settings,
            games: Some(games),
            proxy,
            open: None,
            windows,
            engine: None,
            model,
            sessions: Vec::new(),
            ring: Vec::new(),
            hud_open: false,
            depth: Depth::Centered,
            sticks: HashMap::new(),
            front: GameFront::new(),
            front_app: None,
            look: None,
            frames: 0,
            error: None,
        }
    }

    /// The error that stopped the event loop, if any.
    ///
    /// # Errors
    /// The first error an event handler hit.
    pub(crate) fn take_error(&mut self) -> Result<()> {
        self.error.take().map_or(Ok(()), Err)
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: anyhow::Error) {
        self.log.line(format_args!("stopping: {error:#}"));
        if self.error.is_none() {
            self.error = Some(error);
        }
        self.stop(event_loop);
    }

    fn stop(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(mut engine) = self.engine.take() {
            engine.stop();
        }
        event_loop.exit();
    }

    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let mtm = MainThreadMarker::new().context("winit resumed off the main thread")?;
        let look = Look::new(&self.settings, watch::system_look(false));
        let (placement, content) = layout(&self.settings, &look);
        let mut corner = MacCornerWindow::open(event_loop, placement, content)?;
        let plate = PlateView::new(
            corner.plate_view(),
            corner.window().inner_size(),
            look.theme,
            self.settings.general.design(),
        )?;
        self.log.line(plate.report());
        corner.set_click_through(true);
        corner.set_presence(Presence::SteppedAside);
        let proxy = self.proxy.clone();
        let watcher = Watcher::start(
            move |signal| {
                let _ = proxy.send_event(UserEvent::Signal(signal));
            },
            mtm,
        );
        let proxy = self.proxy.clone();
        let tray = Tray::new(
            tray::menu(self.settings.general.quiet_mode(), None),
            move |action| {
                let _ = proxy.send_event(UserEvent::Tray(action));
            },
        )?;
        let shortcut = self.start_shortcut();
        let controllers = Controllers::start(ControllerSink {
            proxy: self.proxy.clone(),
            log: Arc::clone(&self.log),
        });
        let proxy = self.proxy.clone();
        let detector = MacGames::start(move || {
            let _ = proxy.send_event(UserEvent::Games);
        });
        let games = self.games.take().unwrap_or_default();
        let service = GameService::new(detector, games, self.settings.games.inside_games())?;
        self.log.line(format_args!(
            "Show CodeHUD inside games: {}",
            self.settings.games.inside_games()
        ));
        let proxy = self.proxy.clone();
        let log = Arc::clone(&self.log);
        self.engine = Some(EngineThread::start(move |report| match report {
            Report::Event(event) => {
                let _ = proxy.send_event(UserEvent::Engine(event));
            }
            Report::Log(line) => log.line(line),
        }));
        self.front_app = watch::frontmost();
        self.open = Some(Open {
            corner,
            plate,
            tray,
            shortcut,
            service,
            _controllers: controllers,
            _watcher: watcher,
        });
        self.apply_look();
        self.pump_games();
        Ok(())
    }

    fn start_shortcut(&self) -> Option<Shortcut> {
        let proxy = self.proxy.clone();
        let mut shortcut = match Shortcut::start(move |event| {
            let _ = proxy.send_event(UserEvent::Hotkey(event));
        }) {
            Ok(shortcut) => shortcut,
            Err(error) => {
                self.log.line(format_args!("no global shortcut: {error:#}"));
                return None;
            }
        };
        let chord = self.settings.controls.summon_keyboard();
        match shortcut.set(chord) {
            Ok(()) => self.log.line(format_args!("keyboard summon {chord}")),
            Err(error) => self
                .log
                .line(format_args!("keyboard summon refused: {error:#}")),
        }
        Some(shortcut)
    }

    fn apply_look(&mut self) {
        let Some(open) = &mut self.open else {
            return;
        };
        let look = Look::new(&self.settings, watch::system_look(open.corner.has_glass()));
        let (placement, content) = layout(&self.settings, &look);
        open.corner.set_layout(placement, content);
        let plate = Plate {
            rect: Rect::new(0.0, 0.0, content.width, content.height),
            radius: look.plate.radius + look.plate.rim_width,
        };
        open.corner.set_backing(look.backing, &[plate]);
        self.look = Some(look);
    }

    fn update_presence(&mut self) {
        let presence = if self.hud_open {
            self.front
                .presence(self.front_app.as_ref().map(|(pid, _)| *pid))
        } else {
            Presence::SteppedAside
        };
        let Some(open) = &mut self.open else {
            return;
        };
        if open.corner.presence() != Some(presence) {
            open.corner.set_presence(presence);
            self.log.line(format_args!("plate {presence:?}"));
        }
    }

    fn input(&mut self, event: InputEvent, at: Instant) {
        self.note_input(&event, at);
        self.model.handle(event, at);
        self.take_intents(at);
    }

    /// Logs what helps tune the stick values (D067): button edges, and where the stick stood
    /// when the stick button came up.
    fn note_input(&mut self, event: &InputEvent, at: Instant) {
        match event {
            InputEvent::RightStick { device, position } => {
                self.sticks.insert(
                    *device,
                    LastStick {
                        position: *position,
                        at,
                    },
                );
            }
            InputEvent::PadButton {
                device,
                button,
                down,
            } => {
                let edge = if *down { "down" } else { "up" };
                match (button, *down, self.sticks.get(device)) {
                    (PadButton::RightStick, false, Some(stick)) => self.log.line(format_args!(
                        "pad {}: {button:?} up; stick at {:.2}, last moved {} ms before",
                        device.0,
                        stick.position.tilt().magnitude,
                        at.saturating_duration_since(stick.at).as_millis()
                    )),
                    _ => self
                        .log
                        .line(format_args!("pad {}: {button:?} {edge}", device.0)),
                }
            }
            InputEvent::Key(key) if key.down => {
                self.log.line(format_args!("shortcut {:?} down", key.key));
            }
            _ => {}
        }
    }

    fn take_intents(&mut self, now: Instant) {
        for intent in self.model.take_intents() {
            self.intent(intent, now);
        }
    }

    fn intent(&mut self, intent: Intent, now: Instant) {
        match intent {
            Intent::Summon => {
                self.hud_open = true;
                self.depth = Depth::Centered;
                let ring = self.chat_ring();
                self.model.open_ring(ring, now);
                let names: Vec<String> = self.ring.iter().map(|id| self.label(id)).collect();
                self.log.line(format_args!(
                    "HUD open; ring: {}",
                    if names.is_empty() {
                        "no chats".to_owned()
                    } else {
                        names.join(", ")
                    }
                ));
                self.update_presence();
            }
            Intent::Tilt { tilt, depth } => {
                if depth != self.depth {
                    self.depth = depth;
                    self.log.line(format_args!(
                        "stick {depth:?} at {:.2}, {:.0} degrees",
                        tilt.magnitude, tilt.angle
                    ));
                }
            }
            Intent::Aim(slot) => {
                let aimed = slot.map_or_else(|| "nothing".to_owned(), |slot| self.slot_label(slot));
                self.log.line(format_args!("aim {aimed}"));
            }
            Intent::Release(slot) | Intent::Flick(slot) | Intent::Click(slot) => {
                let how = match intent {
                    Intent::Release(_) => "release",
                    Intent::Flick(_) => "flick",
                    _ => "click",
                };
                self.log
                    .line(format_args!("{how} on {}", self.slot_label(slot)));
                if let (Some(id), Some(engine)) = (self.ring.get(slot.index()), &self.engine) {
                    engine.send(Request::OpenTerminal(id.clone()));
                }
                self.close_hud("picked");
            }
            Intent::Cancel => self.close_hud("cancelled"),
            Intent::Back => self.close_hud("back"),
            other => self.log.line(format_args!("{other:?}")),
        }
    }

    fn close_hud(&mut self, why: &str) {
        self.model.close();
        if !self.hud_open {
            return;
        }
        self.hud_open = false;
        self.ring.clear();
        self.log.line(format_args!("HUD closed ({why})"));
        self.update_presence();
    }

    /// The chats as the stand-in's ring: those that need you first, at most
    /// [`RING_CAPACITY`], spread evenly around the circle. Each design gives its own angles once
    /// the HUD exists (M5.1).
    fn chat_ring(&mut self) -> Ring {
        let mut chats: Vec<&Session> = self.sessions.iter().collect();
        chats.sort_by_key(|session| session.state != SessionState::NeedsAnswer);
        chats.truncate(RING_CAPACITY);
        self.ring = chats.iter().map(|session| session.id.clone()).collect();
        let count = self.ring.len();
        if count == 0 {
            return Ring::default();
        }
        let step = 360.0 / count as f32;
        let angles = Ring::spread(count, 0.0, 360.0 - step);
        Ring::new(angles.into_iter().map(RingItem::new).collect()).unwrap_or_default()
    }

    fn label(&self, id: &SessionId) -> String {
        self.sessions
            .iter()
            .find(|session| &session.id == id)
            .map_or_else(|| id.as_str().to_owned(), chat_name)
    }

    fn slot_label(&self, slot: Slot) -> String {
        self.ring.get(slot.index()).map_or_else(
            || format!("item {}", slot.index() + 1),
            |id| format!("chat {}, {}", slot.index() + 1, self.label(id)),
        )
    }

    fn engine_event(&mut self, event: Event, now: Instant) {
        match event {
            Event::SessionChanged { session } => {
                let before = self
                    .sessions
                    .iter()
                    .position(|known| known.id == session.id);
                let changed_state = before
                    .map(|index| self.sessions[index].state)
                    .is_none_or(|state| state != session.state);
                if changed_state {
                    self.log.line(format_args!(
                        "chat {}: {:?}",
                        chat_name(&session),
                        session.state
                    ));
                }
                match before {
                    Some(index) => self.sessions[index] = session,
                    None => self.sessions.push(session),
                }
            }
            Event::SessionRemoved { id } => {
                self.log
                    .line(format_args!("chat {} ended", self.label(&id)));
                self.sessions.retain(|session| session.id != id);
            }
            Event::Connection { status } => match status {
                ConnectionStatus::Connected { version } => {
                    self.log.line(format_args!("Claude Code {version} answers"));
                }
                ConnectionStatus::Lost => self.log.line("Claude Code does not answer"),
                other => self.log.line(format_args!("Claude Code {other:?}")),
            },
            other => self.log.line(format_args!("engine: {other:?}")),
        }
        if let Some(open) = &mut self.open {
            open.tray.set_status(TrayStatus::of(&self.sessions));
        }
        if self.hud_open {
            let ring = self.chat_ring();
            self.model.set_ring(ring, now);
        }
    }

    fn pump_games(&mut self) {
        let Some(open) = &mut self.open else {
            return;
        };
        let outcome = open.service.pump(SystemTime::now());
        self.games_outcome(outcome);
    }

    fn games_outcome(&mut self, outcome: GameOutcome) {
        for event in &outcome.events {
            self.front.apply(event);
            self.log.line(format_args!("games: {event:?}"));
        }
        if outcome.games_changed
            && let Some(open) = &self.open
            && let Err(error) = self.files.games.save(open.service.watcher().games())
        {
            self.log.line(format_args!("games list not saved: {error}"));
        }
        self.update_presence();
        self.refresh_menu();
    }

    fn front_game(&self) -> Option<FrontGame> {
        let (pid, _) = self.front_app.as_ref()?;
        let open = self.open.as_ref()?;
        open.service
            .watcher()
            .running()
            .into_iter()
            .find(|game| game.pid == *pid)
            .map(|game| FrontGame {
                name: game.identity.name,
                policy: game.policy,
            })
    }

    fn refresh_menu(&mut self) {
        let items = tray::menu(
            self.settings.general.quiet_mode(),
            self.front_game().as_ref(),
        );
        if let Some(open) = &mut self.open
            && let Err(error) = open.tray.set_items(items)
        {
            self.log.line(format_args!("tray menu: {error:#}"));
        }
    }

    fn tray_action(&mut self, event_loop: &ActiveEventLoop, action: TrayAction) {
        match action {
            TrayAction::OpenSettings | TrayAction::GameSettings => {
                let section = (action == TrayAction::GameSettings).then_some(Section::Games);
                if let Err(error) = self
                    .windows
                    .open_settings(event_loop, &self.settings, section)
                {
                    self.log
                        .line(format_args!("Settings not opened: {error:#}"));
                }
            }
            TrayAction::QuietMode => {
                let quiet = !self.settings.general.quiet_mode();
                self.settings.general.quiet_mode = Some(quiet);
                self.save_settings();
                self.log.line(format_args!("quiet mode {quiet}"));
                self.refresh_menu();
                self.windows.set_settings(&self.settings);
            }
            TrayAction::ShowInside => self.toggle_inside(),
            TrayAction::Quit => {
                self.log.line("quit from the tray");
                self.stop(event_loop);
            }
        }
    }

    fn toggle_inside(&mut self) {
        let (Some(game), Some((pid, _))) = (self.front_game(), self.front_app.clone()) else {
            return;
        };
        let Some(open) = &mut self.open else {
            return;
        };
        let Some(running) = open
            .service
            .watcher()
            .running()
            .into_iter()
            .find(|running| running.pid == pid)
        else {
            return;
        };
        let key = GameKey::of(&running.identity);
        let result = if game.policy == GamePolicy::Included {
            open.service.exclude(&key)
        } else {
            open.service.include(&key, &[])
        };
        match result {
            Ok(outcome) => {
                self.log
                    .line(format_args!("{}: show inside toggled", game.name));
                self.games_outcome(outcome);
            }
            Err(error) => self.log.line(format_args!("{}: {error}", game.name)),
        }
    }

    fn save_settings(&self) {
        if let Err(error) = self.files.settings.save(&self.settings) {
            self.log.line(format_args!("settings not saved: {error}"));
        }
    }

    /// Takes `settings` from the Settings window: saved, and applied to the corner window and
    /// the tray at once.
    fn settings_changed(&mut self, settings: Settings) {
        self.settings = settings;
        self.save_settings();
        self.log.line(format_args!(
            "settings changed: {:?}; {:?}",
            self.settings.general, self.settings.accessibility
        ));
        self.apply_look();
        self.refresh_menu();
        if let Some(open) = &self.open {
            open.corner.request_redraw();
        }
    }

    fn signal(&mut self, signal: Signal) {
        match signal {
            Signal::Displays => {
                if let Some(open) = &mut self.open {
                    open.corner.displays_changed();
                }
            }
            Signal::SystemLook => {
                self.apply_look();
                self.windows.system_changed();
            }
            Signal::Front => {
                let front = watch::frontmost();
                if front != self.front_app {
                    self.front_app = front;
                    self.update_presence();
                    self.refresh_menu();
                }
            }
        }
    }

    fn redraw(&mut self) -> Result<()> {
        let (Some(open), Some(look)) = (&mut self.open, &self.look) else {
            return Ok(());
        };
        if !open
            .corner
            .presence()
            .is_some_and(|presence| presence.is_shown())
        {
            return Ok(());
        }
        let design = self.settings.general.design();
        let (placement, content) = layout(&self.settings, look);
        let scene = plate::plate_scene(look, design, content);
        let backing_scale = open.corner.window().scale_factor();
        match open
            .plate
            .draw(&scene, look.theme, design, placement.scale, backing_scale)?
        {
            FrameStatus::Drawn => self.frames += 1,
            FrameStatus::Outdated => open.corner.request_redraw(),
            _ => {}
        }
        Ok(())
    }
}

/// The controller backend's way into the event loop.
struct ControllerSink {
    proxy: EventLoopProxy<UserEvent>,
    log: Arc<Log>,
}

impl controller::Sink for ControllerSink {
    fn input(&self, event: InputEvent) {
        let _ = self
            .proxy
            .send_event(UserEvent::Input(event, Instant::now()));
    }

    fn log(&self, line: String) {
        self.log.line(line);
    }
}

fn chat_name(session: &Session) -> String {
    session.name.clone().unwrap_or_else(|| {
        session.cwd.file_name().map_or_else(
            || session.cwd.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    })
}

impl ApplicationHandler<UserEvent> for HudApp {
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        if let StartCause::ResumeTimeReached { .. } = cause {
            let now = Instant::now();
            self.model.tick(now);
            self.take_intents(now);
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.open.is_none()
            && let Err(error) = self.start(event_loop)
        {
            self.fail(event_loop, error);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Input(event, at) => self.input(event, at),
            UserEvent::Hotkey(event) => {
                let input = self
                    .open
                    .as_ref()
                    .and_then(|open| open.shortcut.as_ref())
                    .and_then(|shortcut| shortcut.input(&event));
                if let Some(input) = input {
                    self.input(input, Instant::now());
                }
            }
            UserEvent::Engine(event) => self.engine_event(event, Instant::now()),
            UserEvent::Tray(action) => self.tray_action(event_loop, action),
            UserEvent::Signal(signal) => self.signal(signal),
            UserEvent::Games => self.pump_games(),
            UserEvent::Access(event) => {
                if let Some(settings) = self.windows.access_event(event) {
                    self.settings_changed(settings);
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.windows.owns(id) {
            match self.windows.window_event(id, &event) {
                Ok(Some(settings)) => self.settings_changed(settings),
                Ok(None) => {}
                Err(error) => self.log.line(format_args!("window: {error:#}")),
            }
            return;
        }
        match event {
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.redraw() {
                    self.fail(event_loop, error);
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(open) = &mut self.open {
                    open.plate.resize(size);
                    open.corner.request_redraw();
                }
            }
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Occluded(false) => {
                if let Some(open) = &self.open {
                    open.corner.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let (windows, saved) = self.windows.tick(Instant::now());
        if let Some(settings) = saved {
            self.settings_changed(settings);
        }
        let next = [self.model.next_deadline(), windows]
            .into_iter()
            .flatten()
            .min();
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(mut engine) = self.engine.take() {
            engine.stop();
        }
        self.log
            .line(format_args!("stopped after {} frames", self.frames));
    }
}
