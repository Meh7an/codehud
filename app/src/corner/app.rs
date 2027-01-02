use std::{fmt, path::PathBuf, time::Instant};

use anyhow::{Context, Result};
use codehud_core::{
    Corner, Density, HudSize, Settings,
    corner::{CornerWindow, GameFront, Look, Placement, Plate, Rect, Size, ring_square},
    theme::{self, DesignId},
};
use codehud_render::FrameStatus;
use codehud_shared::{Event, ExcludedBy, GameIdentity, GamePolicy};
use objc2::{MainThreadMarker, rc::Retained};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy},
    window::WindowId,
};

use super::{
    Command, GameRole, HELP, UserEvent,
    plate::{self, PlateView},
    watch::{self, Signal, Watcher},
    window::MacCornerWindow,
};

const CORNERS: [Corner; 4] = [
    Corner::BottomRight,
    Corner::BottomLeft,
    Corner::TopLeft,
    Corner::TopRight,
];

/// The window and what it shows, once the event loop has started.
struct Open {
    corner: MacCornerWindow,
    plate: PlateView,
    _watcher: Retained<Watcher>,
}

/// The dev command's event loop: settings and the system in, the corner window out.
pub(super) struct CornerApp {
    started: Instant,
    settings: Settings,
    front: GameFront,
    front_app: Option<(u32, String)>,
    proxy: EventLoopProxy<UserEvent>,
    open: Option<Open>,
    look: Option<Look>,
    placement: Option<Placement>,
    click_through: bool,
    frames: u64,
    error: Option<anyhow::Error>,
}

impl CornerApp {
    /// The app before the event loop starts.
    pub(super) fn new(settings: Settings, proxy: EventLoopProxy<UserEvent>) -> Self {
        Self {
            started: Instant::now(),
            settings,
            front: GameFront::new(),
            front_app: None,
            proxy,
            open: None,
            look: None,
            placement: None,
            click_through: false,
            frames: 0,
            error: None,
        }
    }

    /// The error that stopped the event loop, if any.
    ///
    /// # Errors
    /// The first error an event handler hit.
    pub(super) fn take_error(&mut self) -> Result<()> {
        self.error.take().map_or(Ok(()), Err)
    }

    fn log(&self, message: impl fmt::Display) {
        println!("[{:>8.3}s] {message}", self.started.elapsed().as_secs_f64());
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: anyhow::Error) {
        if self.error.is_none() {
            self.error = Some(error);
        }
        event_loop.exit();
    }

    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        event_loop.set_control_flow(ControlFlow::Wait);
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
        self.log(plate.report());
        self.click_through = corner.set_click_through(false);
        let proxy = self.proxy.clone();
        let watcher = Watcher::start(
            move |signal| {
                let _ = proxy.send_event(UserEvent::Signal(signal));
            },
            mtm,
        );
        self.front_app = watch::frontmost();
        self.open = Some(Open {
            corner,
            plate,
            _watcher: watcher,
        });
        self.apply();
        self.update_presence();
        if let Some(open) = &self.open {
            self.log(open.corner.describe());
        }
        Ok(())
    }

    fn apply(&mut self) {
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
        let summary = format!(
            "{}; {:?} corner, size {}%, couch {}, {:?}; backing {:?}, theme {:?}",
            self.settings.general.design().design().name,
            placement.corner,
            self.settings.general.size().percent(),
            self.settings.general.couch_size(),
            self.settings.general.density(),
            look.backing,
            look.theme,
        );
        self.look = Some(look);
        self.placement = Some(placement);
        self.log(summary);
    }

    fn update_presence(&mut self) {
        let presence = self
            .front
            .presence(self.front_app.as_ref().map(|(pid, _)| *pid));
        let Some(open) = &mut self.open else {
            return;
        };
        if open.corner.presence() != Some(presence) {
            open.corner.set_presence(presence);
            self.log(format_args!("presence {presence:?}"));
        }
    }

    fn command(&mut self, event_loop: &ActiveEventLoop, command: Command) {
        let general = &mut self.settings.general;
        let accessibility = &mut self.settings.accessibility;
        match command {
            Command::Corner(corner) => {
                let next = corner.unwrap_or_else(|| {
                    let index = CORNERS
                        .iter()
                        .position(|corner| *corner == general.corner())
                        .unwrap_or(0);
                    CORNERS[(index + 1) % CORNERS.len()]
                });
                general.corner = Some(next);
            }
            Command::Size(percent) => match HudSize::new(percent) {
                Some(size) => general.size = Some(size),
                None => {
                    self.log(format_args!(
                        "{percent}% is not a multiple of {}",
                        HudSize::STEP
                    ));
                    return;
                }
            },
            Command::Couch => general.couch_size = Some(!general.couch_size()),
            Command::Compact => {
                let compact = general.density() == Density::Compact;
                general.density = Some(if compact {
                    Density::Comfortable
                } else {
                    Density::Compact
                });
            }
            Command::Design => {
                let index = DesignId::ALL
                    .iter()
                    .position(|design| *design == general.design())
                    .unwrap_or(0);
                general.design = Some(DesignId::ALL[(index + 1) % DesignId::ALL.len()]);
            }
            Command::Solid => accessibility.solid_panels = Some(!accessibility.solid_panels()),
            Command::Contrast => {
                accessibility.high_contrast = Some(!accessibility.high_contrast());
            }
            Command::Click => {
                if let Some(open) = &mut self.open {
                    self.click_through = open.corner.set_click_through(!self.click_through);
                }
                self.log(format_args!("click-through {}", self.click_through));
                return;
            }
            Command::Game { role, app } => {
                self.fake_game(role, &app);
                return;
            }
            Command::Info => {
                self.info();
                return;
            }
            Command::Help => {
                println!("{HELP}");
                return;
            }
            Command::Quit => {
                event_loop.exit();
                return;
            }
        }
        self.apply();
    }

    /// Counts the running app `name` as a game, as a game detector would report it.
    fn fake_game(&mut self, role: GameRole, name: &str) {
        let Some((pid, app)) = watch::running_app(name) else {
            self.log(format_args!("no running app is named {name}"));
            return;
        };
        let game = || GameIdentity {
            executable: PathBuf::from(&app),
            name: app.clone(),
            store: None,
        };
        let event = match role {
            GameRole::Inside => Event::GameStarted {
                pid,
                game: game(),
                policy: GamePolicy::Included,
                inside: true,
            },
            GameRole::Backup => Event::GameStarted {
                pid,
                game: game(),
                policy: GamePolicy::Excluded {
                    by: ExcludedBy::User,
                },
                inside: false,
            },
            GameRole::End => Event::GameEnded { pid },
        };
        self.front.apply(&event);
        self.log(format_args!("{app} (pid {pid}): {role:?}"));
        self.update_presence();
    }

    fn signal(&mut self, signal: Signal) {
        match signal {
            Signal::Displays => {
                if let Some(open) = &mut self.open {
                    open.corner.displays_changed();
                    let displays = open.corner.describe_displays();
                    self.log(format_args!("displays changed: {displays}"));
                }
            }
            Signal::SystemLook => {
                self.log("system transparency or contrast changed");
                self.apply();
            }
            Signal::Front | Signal::Space => {
                let front = watch::frontmost();
                if front != self.front_app {
                    if let Some((pid, name)) = &front {
                        self.log(format_args!("front app {name} (pid {pid})"));
                    }
                    self.front_app = front;
                    self.update_presence();
                }
            }
        }
    }

    fn info(&self) {
        let Some(open) = &self.open else {
            return;
        };
        self.log(open.corner.describe());
        self.log(format_args!(
            "displays: {}",
            open.corner.describe_displays()
        ));
        let front = self.front_app.as_ref().map_or_else(
            || "none".to_owned(),
            |(pid, name)| format!("{name} (pid {pid})"),
        );
        self.log(format_args!(
            "front app {front}; system {:?}; frames drawn {}",
            watch::system_look(open.corner.has_glass()),
            self.frames
        ));
    }

    fn redraw(&mut self) -> Result<()> {
        let (Some(open), Some(look), Some(placement)) =
            (&mut self.open, &self.look, &self.placement)
        else {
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
        let (_, content) = layout(&self.settings, look);
        let mut scene = plate::plate_scene(look, design, content);
        plate::add_sample(&mut scene, look, design, content);
        let backing_scale = open.corner.window().scale_factor();
        let frame = open
            .plate
            .draw(&scene, look.theme, design, placement.scale, backing_scale)?;
        match frame {
            FrameStatus::Drawn => self.frames += 1,
            FrameStatus::Outdated => open.corner.request_redraw(),
            _ => {}
        }
        if frame != FrameStatus::Drawn {
            self.log(format_args!("frame skipped: {frame:?}"));
        }
        Ok(())
    }
}

/// The placement the settings ask for and the stand-in plate's size: the open ring's square
/// with the rim around it.
pub(crate) fn layout(settings: &Settings, look: &Look) -> (Placement, Size) {
    let tokens = theme::tokens(look.theme, settings.general.design());
    let side = ring_square(settings.general.density(), tokens) + 2.0 * look.plate.rim_width;
    let content = Size {
        width: side,
        height: side,
    };
    (Placement::new(&settings.general, tokens), content)
}

impl ApplicationHandler<UserEvent> for CornerApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.open.is_none()
            && let Err(error) = self.start(event_loop)
        {
            self.fail(event_loop, error);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Command(command) => self.command(event_loop, command),
            UserEvent::Signal(signal) => self.signal(signal),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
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
}
