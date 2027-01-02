use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use accesskit_winit::{Adapter, WindowEvent as AccessEvent};
use anyhow::{Context, Result};
use codehud_core::{
    Bindings, ConfigFile, Depth, DeviceId, GameKey, GameOutcome, GameService, GameSettings,
    GamesList, InputConfig, InputEvent, InputModel, Intent, PadButton, RING_CAPACITY, Ring,
    RingItem, Settings, Slot, StickPosition,
    corner::{Backing, CornerWindow, GameFront, Look, Plate, Presence, Size as CornerSize},
    rest::{BadgeCounts, quiet_now},
    theme,
    tray::{self, FrontGame, TrayAction, TrayStatus},
};
use codehud_kit::HudPlate;
use codehud_render::{FrameStatus, Scene};
use codehud_shared::{ConnectionStatus, Event, GamePolicy, Session, SessionId, SessionState};
use codehud_ui::{RestHud, Section};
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
        full_screen, layout,
        plate::PlateView,
        watch::{self, Signal, Watcher},
        window::MacCornerWindow,
    },
    window_host::WindowHost,
};

/// How long after another app comes to the front, or another Space opens, full screen is
/// checked again: a window leaving full screen still fills the display when the Space change
/// is told.
const FULL_SCREEN_SETTLE: Duration = Duration::from_secs(1);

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

/// What the log last said about the HUD at rest, so it notes each change once.
#[derive(Debug, Default, PartialEq)]
struct RestSeen {
    counts: BadgeCounts,
    lost: bool,
    line: Option<String>,
}

/// Everything made once the event loop runs.
struct Open {
    corner: MacCornerWindow,
    plate: PlateView,
    rest: RestHud,
    access: Adapter,
    plates: Vec<Plate>,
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
    full_screen: bool,
    full_screen_recheck: Option<Instant>,
    quiet: bool,
    seen: RestSeen,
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
            full_screen: false,
            full_screen_recheck: None,
            quiet: false,
            seen: RestSeen::default(),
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
        let access =
            Adapter::with_event_loop_proxy(event_loop, corner.window(), self.proxy.clone());
        let mut plate = PlateView::new(
            corner.plate_view(),
            corner.window().inner_size(),
            look.theme,
            self.settings.general.design(),
        )?;
        self.log.line(plate.report());
        let rest = RestHud::new(
            hud_look(&self.settings, &look),
            hud_plate(&self.settings, &look),
            &self.settings,
            plate.text(),
        );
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
            rest,
            access,
            plates: Vec::new(),
            tray,
            shortcut,
            service,
            _controllers: controllers,
            _watcher: watcher,
        });
        self.apply_look();
        self.pump_games();
        self.check_full_screen(Instant::now());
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

    /// Reads the system's transparency, contrast and motion and the settings' look again, and
    /// gives the HUD at rest its theme, design, motion and plates.
    fn apply_look(&mut self) {
        let now = Instant::now();
        let Some(open) = &mut self.open else {
            return;
        };
        let look = Look::new(&self.settings, watch::system_look(open.corner.has_glass()));
        open.rest.set_look(
            hud_look(&self.settings, &look),
            hud_plate(&self.settings, &look),
            open.plate.text(),
            now,
        );
        open.plates.clear();
        self.look = Some(look);
        self.rest_changed(now);
    }

    /// Follows a change of the HUD at rest: logs it, sizes the corner window to it, backs its
    /// plates with glass, updates its AccessKit tree and draws it.
    fn rest_changed(&mut self, now: Instant) {
        self.note_rest();
        let (Some(open), Some(look)) = (&mut self.open, &self.look) else {
            return;
        };
        let (placement, _) = layout(&self.settings, look);
        let size = open.rest.size();
        open.corner.set_layout(
            placement,
            CornerSize {
                width: f64::from(size.width),
                height: f64::from(size.height),
            },
        );
        let plates = open.rest.plates(now);
        if plates != open.plates {
            open.corner.set_backing(look.backing, &plates);
            open.plates = plates;
        }
        let scale = open.corner.window().scale_factor();
        open.access
            .update_if_active(|| open.rest.accessibility(scale));
        open.corner.request_redraw();
        self.update_presence();
    }

    /// Logs what changed in the HUD at rest since the last note: the badge and the ticker.
    fn note_rest(&mut self) {
        let Some(open) = &self.open else {
            return;
        };
        let seen = RestSeen {
            counts: open.rest.counts(),
            lost: open.rest.lost(),
            line: open.rest.ticker_line().map(|line| line.text.clone()),
        };
        if (seen.counts, seen.lost) != (self.seen.counts, self.seen.lost) {
            let counts = seen.counts;
            self.log.line(format_args!(
                "badge: {} need you, {} running, {} done{}",
                counts.needs,
                counts.running,
                counts.done,
                if seen.lost { ", offline mark" } else { "" }
            ));
        }
        if seen.line != self.seen.line {
            match &seen.line {
                Some(line) => self.log.line(format_args!("ticker: {line}")),
                None => self.log.line("ticker folded"),
            }
        }
        self.seen = seen;
    }

    /// Checks whether the app in front fills a display, then quiet mode.
    fn check_full_screen(&mut self, now: Instant) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let full = self
            .front_app
            .as_ref()
            .is_some_and(|(pid, _)| full_screen::is_full_screen(*pid, mtm));
        if full != self.full_screen {
            self.full_screen = full;
            let name = self
                .front_app
                .as_ref()
                .map_or("none", |(_, name)| name.as_str());
            self.log
                .line(format_args!("front app full screen: {full} ({name})"));
        }
        self.update_quiet(now);
    }

    /// Quiet mode as the settings, the game in front and full screen have it (D126).
    fn update_quiet(&mut self, now: Instant) {
        let game = self.front_game_settings();
        let quiet = quiet_now(&self.settings, game.as_ref(), self.full_screen);
        if quiet == self.quiet {
            return;
        }
        self.quiet = quiet;
        self.log.line(format_args!(
            "quiet now {}",
            if quiet { "on" } else { "off" }
        ));
        if let Some(open) = &mut self.open {
            open.rest.set_quiet(quiet, open.plate.text(), now);
        }
        self.rest_changed(now);
    }

    /// The settings of the game in front, if it is one the games list knows.
    fn front_game_settings(&self) -> Option<GameSettings> {
        let (pid, _) = self.front_app.as_ref()?;
        let watcher = self.open.as_ref()?.service.watcher();
        let running = watcher
            .running()
            .into_iter()
            .find(|game| game.pid == *pid)?;
        watcher
            .games()
            .get(&GameKey::of(&running.identity))
            .map(|entry| entry.settings.clone())
    }

    /// Serves an assistive technology's request to the corner window: the HUD at rest is read,
    /// never acted on.
    fn corner_access(&mut self, event: AccessEvent) {
        if let (AccessEvent::InitialTreeRequested, Some(open)) = (event, &mut self.open) {
            let scale = open.corner.window().scale_factor();
            open.access
                .update_if_active(|| open.rest.accessibility(scale));
        }
    }

    fn update_presence(&mut self) {
        let showing = self.open.as_ref().is_some_and(|open| open.rest.showing());
        let presence = if showing {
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
                if let Some(open) = &mut self.open {
                    open.rest.set_summoned(true, open.plate.text(), now);
                }
                self.rest_changed(now);
                let names: Vec<String> = self.ring.iter().map(|id| self.label(id)).collect();
                self.log.line(format_args!(
                    "HUD open; ring: {}",
                    if names.is_empty() {
                        "no chats".to_owned()
                    } else {
                        names.join(", ")
                    }
                ));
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
        let now = Instant::now();
        if let Some(open) = &mut self.open {
            open.rest.set_summoned(false, open.plate.text(), now);
        }
        self.rest_changed(now);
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
        if let Some(open) = &mut self.open {
            open.rest.event(&event, open.plate.text(), now);
        }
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
        self.rest_changed(now);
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
        self.update_quiet(Instant::now());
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
                self.update_quiet(Instant::now());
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
        let now = Instant::now();
        if let Some(open) = &mut self.open {
            open.rest
                .set_settings(&self.settings, open.plate.text(), now);
        }
        self.apply_look();
        self.refresh_menu();
        self.update_quiet(now);
    }

    fn signal(&mut self, signal: Signal) {
        match signal {
            Signal::Displays => {
                if let Some(open) = &mut self.open {
                    open.corner.displays_changed();
                }
                self.check_full_screen(Instant::now());
            }
            Signal::SystemLook => {
                self.apply_look();
                self.windows.system_changed();
            }
            Signal::Front | Signal::Space => {
                let front = watch::frontmost();
                if front != self.front_app {
                    self.front_app = front;
                    self.update_presence();
                    self.refresh_menu();
                }
                let now = Instant::now();
                self.check_full_screen(now);
                self.full_screen_recheck = Some(now + FULL_SCREEN_SETTLE);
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
        let now = Instant::now();
        let design = self.settings.general.design();
        let (placement, _) = layout(&self.settings, look);
        let mut scene = Scene::new();
        open.rest.paint(&mut scene, now);
        let backing_scale = open.corner.window().scale_factor();
        match open
            .plate
            .draw(&scene, look.theme, design, placement.scale, backing_scale)?
        {
            FrameStatus::Drawn => self.frames += 1,
            FrameStatus::Outdated => open.corner.request_redraw(),
            _ => {}
        }
        let plates = open.rest.plates(now);
        if plates != open.plates {
            open.corner.set_backing(look.backing, &plates);
            open.plates = plates;
        }
        if open.rest.animating(now) {
            open.corner.request_redraw();
        }
        Ok(())
    }
}

/// The HUD's look: the corner's theme with the active design's tokens, and the Motion setting
/// with the system's Reduce motion counted as at least Reduced (D117).
fn hud_look(settings: &Settings, look: &Look) -> codehud_kit::Look {
    let motion = watch::window_look(false).motion(settings.accessibility.motion());
    codehud_kit::Look::new(theme::tokens(look.theme, settings.general.design()), motion)
}

/// The HUD's plates: the active design's recipe, glass where the system's glass backs them.
fn hud_plate(settings: &Settings, look: &Look) -> HudPlate {
    HudPlate::new(settings.general.design(), look.backing == Backing::Glass)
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
            if let Some(open) = &mut self.open
                && open.rest.next_deadline().is_some_and(|due| due <= now)
            {
                open.rest.tick(open.plate.text(), now);
                self.rest_changed(now);
            }
            if self.full_screen_recheck.is_some_and(|due| due <= now) {
                self.full_screen_recheck = None;
                self.check_full_screen(now);
            }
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
                let corner = self.open.as_ref().map(|open| open.corner.window().id());
                if corner == Some(event.window_id) {
                    self.corner_access(event.window_event);
                } else if let Some(settings) = self.windows.access_event(event) {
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
        if let Some(open) = &mut self.open {
            open.access.process_event(open.corner.window(), &event);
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
        let rest = self
            .open
            .as_ref()
            .and_then(|open| open.rest.next_deadline());
        let next = [
            self.model.next_deadline(),
            windows,
            rest,
            self.full_screen_recheck,
        ]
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
