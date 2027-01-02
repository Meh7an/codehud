//! The Setup and Settings windows on macOS: ordinary windows with the system's title bar
//! (D111), drawn with the `codehud-ui` content through the renderer, in the system's light or
//! dark and contrast as they change (D116), with keys, the pointer, input methods and
//! assistive technologies in. `codehud settings` and `codehud setup` open one on its own.

mod dev;

use std::time::Instant;

use accesskit_winit::{Adapter, WindowEvent as AccessEvent};
use anyhow::{Context as _, Result};
use codehud_core::{
    InputEvent, Key, Motion as MotionSetting, Settings,
    theme::{self, DesignId, text},
};
use codehud_kit::{
    PointerEvent,
    accesskit::{ActionRequest, TreeUpdate},
};
use codehud_render::{FrameStatus, MeasureText, Point, Rect, Scene, Size};
use codehud_ui::{Section, SettingsWindow, SetupWindow, SystemLook};
use winit::{
    dpi::{LogicalPosition, LogicalSize},
    event::{ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoopProxy},
    window::{Theme as WindowTheme, Window, WindowAttributes, WindowId},
};

pub use self::dev::{Which, run};
use crate::{
    composer::input::{self, Translator},
    corner::{panel, plate::PlateView, watch},
};

/// The windows draw Jelly orbit's tokens whatever the design (D115).
const DESIGN: DesignId = DesignId::DEFAULT;

/// What a window's content does for its host.
trait Content {
    fn resize(&mut self, size: Size, text: &mut dyn MeasureText);
    fn set_system(
        &mut self,
        system: SystemLook,
        motion: MotionSetting,
        text: &mut dyn MeasureText,
        now: Instant,
    );
    fn input(
        &mut self,
        event: &InputEvent,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Option<Settings>;
    fn pointer(
        &mut self,
        event: PointerEvent,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Option<Settings>;
    fn action(
        &mut self,
        request: &ActionRequest,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Option<Settings>;
    fn tick(&mut self, text: &mut dyn MeasureText, now: Instant) -> Option<Settings>;
    fn paint(&self, scene: &mut Scene, now: Instant);
    fn accessibility(&self, scale: f64) -> TreeUpdate;
    fn next_deadline(&self) -> Option<Instant>;
    fn animating(&self, now: Instant) -> bool;
    fn text_input(&self) -> Option<Rect>;
}

impl Content for SettingsWindow {
    fn resize(&mut self, size: Size, text: &mut dyn MeasureText) {
        SettingsWindow::resize(self, size, text);
    }

    fn set_system(
        &mut self,
        system: SystemLook,
        _motion: MotionSetting,
        text: &mut dyn MeasureText,
        now: Instant,
    ) {
        SettingsWindow::set_system(self, system, text, now);
    }

    fn input(
        &mut self,
        event: &InputEvent,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Option<Settings> {
        SettingsWindow::input(self, event, text, now)
    }

    fn pointer(
        &mut self,
        event: PointerEvent,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Option<Settings> {
        SettingsWindow::pointer(self, event, text, now)
    }

    fn action(
        &mut self,
        request: &ActionRequest,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Option<Settings> {
        SettingsWindow::action(self, request, text, now)
    }

    fn tick(&mut self, text: &mut dyn MeasureText, now: Instant) -> Option<Settings> {
        SettingsWindow::tick(self, text, now)
    }

    fn paint(&self, scene: &mut Scene, now: Instant) {
        SettingsWindow::paint(self, scene, now);
    }

    fn accessibility(&self, scale: f64) -> TreeUpdate {
        SettingsWindow::accessibility(self, scale)
    }

    fn next_deadline(&self) -> Option<Instant> {
        SettingsWindow::next_deadline(self)
    }

    fn animating(&self, now: Instant) -> bool {
        SettingsWindow::animating(self, now)
    }

    fn text_input(&self) -> Option<Rect> {
        SettingsWindow::text_input(self)
    }
}

/// Setup's steps come with M5.6; until then its frame changes no setting.
impl Content for SetupWindow {
    fn resize(&mut self, size: Size, text: &mut dyn MeasureText) {
        SetupWindow::resize(self, size, text);
    }

    fn set_system(
        &mut self,
        system: SystemLook,
        motion: MotionSetting,
        text: &mut dyn MeasureText,
        now: Instant,
    ) {
        self.set_look(system.look(motion), text, now);
    }

    fn input(
        &mut self,
        event: &InputEvent,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Option<Settings> {
        SetupWindow::input(self, event, text, now);
        None
    }

    fn pointer(
        &mut self,
        event: PointerEvent,
        _text: &mut dyn MeasureText,
        now: Instant,
    ) -> Option<Settings> {
        SetupWindow::pointer(self, event, now);
        None
    }

    fn action(
        &mut self,
        request: &ActionRequest,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Option<Settings> {
        SetupWindow::action(self, request, text, now);
        None
    }

    fn tick(&mut self, _text: &mut dyn MeasureText, now: Instant) -> Option<Settings> {
        SetupWindow::tick(self, now);
        None
    }

    fn paint(&self, scene: &mut Scene, now: Instant) {
        SetupWindow::paint(self, scene, now);
    }

    fn accessibility(&self, scale: f64) -> TreeUpdate {
        SetupWindow::accessibility(self, scale)
    }

    fn next_deadline(&self) -> Option<Instant> {
        SetupWindow::next_deadline(self)
    }

    fn animating(&self, now: Instant) -> bool {
        SetupWindow::animating(self, now)
    }

    fn text_input(&self) -> Option<Rect> {
        SetupWindow::text_input(self)
    }
}

/// What a hosted window asks of its host after an event.
#[derive(Debug)]
enum Outcome {
    Nothing,
    /// A setting changed: save these.
    Save(Settings),
    /// Its close button or Command+W: close it.
    Close,
    /// The system's appearance changed to dark or light.
    Theme(bool),
}

/// One open window: the winit window, its AccessKit adapter, the renderer drawing into its
/// content view, and its content.
struct Hosted<C> {
    window: Window,
    adapter: Adapter,
    plate: PlateView,
    content: C,
    system: SystemLook,
    translator: Translator,
    pointer: Point,
    ime: bool,
}

impl<C: Content> Hosted<C> {
    /// Opens a window made from `attributes` showing `content`, drawn as `system` says, and
    /// brings it forward.
    fn open<T: From<accesskit_winit::Event> + Send + 'static>(
        event_loop: &ActiveEventLoop,
        proxy: &EventLoopProxy<T>,
        attributes: WindowAttributes,
        system: SystemLook,
        mut content: C,
    ) -> Result<Self> {
        let window = event_loop
            .create_window(attributes.with_visible(false))
            .context("creating the window")?;
        let adapter = Adapter::with_event_loop_proxy(event_loop, &window, proxy.clone());
        let view = panel::content_view(&window)?;
        let mut plate = PlateView::new(view, window.inner_size(), system.theme(), DESIGN)?;
        let size = logical_size(&window);
        content.resize(size, plate.text());
        let mut hosted = Self {
            window,
            adapter,
            plate,
            content,
            system,
            translator: Translator::new(),
            pointer: Point::default(),
            ime: false,
        };
        hosted.refresh();
        hosted.window.set_visible(true);
        hosted.window.focus_window();
        Ok(hosted)
    }

    fn id(&self) -> WindowId {
        self.window.id()
    }

    fn report(&self) -> &str {
        self.plate.report()
    }

    fn set_system(&mut self, system: SystemLook, motion: MotionSetting, now: Instant) {
        self.system = system;
        self.content
            .set_system(system, motion, self.plate.text(), now);
        self.refresh();
    }

    fn window_event(&mut self, event: &WindowEvent) -> Result<Outcome> {
        self.adapter.process_event(&self.window, event);
        let now = Instant::now();
        let scale = self.window.scale_factor();
        let tokens = theme::tokens(self.system.theme(), DESIGN);
        let saved = match event {
            WindowEvent::CloseRequested => return Ok(Outcome::Close),
            WindowEvent::ThemeChanged(theme) => {
                return Ok(Outcome::Theme(*theme == WindowTheme::Dark));
            }
            WindowEvent::RedrawRequested => {
                self.draw(now)?;
                return Ok(Outcome::Nothing);
            }
            WindowEvent::Resized(size) => {
                self.plate.resize(*size);
                let logical = logical_size(&self.window);
                self.content.resize(logical, self.plate.text());
                None
            }
            WindowEvent::ScaleFactorChanged { .. } => None,
            WindowEvent::ModifiersChanged(modifiers) => {
                self.translator.set_modifiers(modifiers.state());
                return Ok(Outcome::Nothing);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let key = self.translator.key(event);
                if closes(&key) {
                    return Ok(Outcome::Close);
                }
                self.content.input(&key, self.plate.text(), now)
            }
            WindowEvent::Ime(ime) => match input::ime(ime) {
                Some(event) => self.content.input(&event, self.plate.text(), now),
                None => return Ok(Outcome::Nothing),
            },
            WindowEvent::CursorMoved { position, .. } => {
                let logical = position.to_logical::<f32>(scale);
                self.pointer = Point::new(logical.x, logical.y);
                let moved = PointerEvent::Moved(self.pointer);
                self.content.pointer(moved, self.plate.text(), now)
            }
            WindowEvent::CursorLeft { .. } => {
                self.content
                    .pointer(PointerEvent::Left, self.plate.text(), now)
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                let pointer = match state {
                    ElementState::Pressed => {
                        PointerEvent::Down(self.translator.click(self.pointer, now))
                    }
                    ElementState::Released => PointerEvent::Up(self.pointer),
                };
                self.content.pointer(pointer, self.plate.text(), now)
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = input::wheel(*delta, scale, tokens);
                let wheel = PointerEvent::Wheel {
                    at: self.pointer,
                    dx,
                    dy,
                };
                self.content.pointer(wheel, self.plate.text(), now)
            }
            _ => return Ok(Outcome::Nothing),
        };
        self.refresh();
        Ok(saved.map_or(Outcome::Nothing, Outcome::Save))
    }

    fn access_event(&mut self, event: AccessEvent) -> Outcome {
        let saved = match event {
            AccessEvent::InitialTreeRequested => None,
            AccessEvent::ActionRequested(request) => {
                self.content
                    .action(&request, self.plate.text(), Instant::now())
            }
            AccessEvent::AccessibilityDeactivated => return Outcome::Nothing,
        };
        self.refresh();
        saved.map_or(Outcome::Nothing, Outcome::Save)
    }

    /// Runs what is due by `now` and asks for a frame while something moves; the settings to
    /// save, if a held key changed one.
    fn tick(&mut self, now: Instant) -> Option<Settings> {
        let due = self
            .content
            .next_deadline()
            .is_some_and(|deadline| deadline <= now);
        let saved = self.content.tick(self.plate.text(), now);
        if saved.is_some() {
            self.refresh();
        } else if due || self.content.animating(now) {
            self.window.request_redraw();
        }
        saved
    }

    /// Tells the input method and assistive technologies where things are, and asks for a
    /// frame.
    fn refresh(&mut self) {
        match self.content.text_input() {
            Some(caret) => {
                if !self.ime {
                    self.window.set_ime_allowed(true);
                    self.ime = true;
                }
                self.window.set_ime_cursor_area(
                    LogicalPosition::new(f64::from(caret.x), f64::from(caret.y)),
                    LogicalSize::new(f64::from(caret.width), f64::from(caret.height)),
                );
            }
            None if self.ime => {
                self.window.set_ime_allowed(false);
                self.ime = false;
            }
            None => {}
        }
        let scale = self.window.scale_factor();
        let Self {
            adapter, content, ..
        } = self;
        adapter.update_if_active(|| content.accessibility(scale));
        self.window.request_redraw();
    }

    fn draw(&mut self, now: Instant) -> Result<()> {
        let mut scene = Scene::new();
        self.content.paint(&mut scene, now);
        let backing = self.window.scale_factor();
        let status = self
            .plate
            .draw(&scene, self.system.theme(), DESIGN, 1.0, backing)?;
        if status == FrameStatus::Outdated {
            self.window.request_redraw();
        }
        Ok(())
    }
}

/// Command+W, which closes a window; the app has no menu bar to give it (D111).
fn closes(key: &InputEvent) -> bool {
    matches!(
        key,
        InputEvent::Key(input)
            if input.down && input.key == Some(Key::W) && input.modifiers.meta
    )
}

fn logical_size(window: &Window) -> Size {
    let size = window.inner_size().to_logical::<f32>(window.scale_factor());
    Size::new(size.width, size.height)
}

fn logical(size: Size) -> LogicalSize<f64> {
    LogicalSize::new(f64::from(size.width), f64::from(size.height))
}

/// The Settings and Setup windows of one event loop, each open at most once.
pub(crate) struct WindowHost<T: 'static> {
    proxy: EventLoopProxy<T>,
    log: Box<dyn Fn(String)>,
    system: SystemLook,
    motion: MotionSetting,
    section: Section,
    settings: Option<Hosted<SettingsWindow>>,
    setup: Option<Hosted<SetupWindow>>,
}

impl<T: From<accesskit_winit::Event> + Send + 'static> WindowHost<T> {
    /// No window yet; AccessKit's events come back through `proxy`, and `log` takes a line per
    /// window opened, closed or redrawn in a new look.
    pub(crate) fn new(proxy: EventLoopProxy<T>, log: impl Fn(String) + 'static) -> Self {
        Self {
            proxy,
            log: Box::new(log),
            system: SystemLook::default(),
            motion: MotionSetting::Full,
            section: Section::General,
            settings: None,
            setup: None,
        }
    }

    /// Whether no window is open.
    pub(crate) fn is_empty(&self) -> bool {
        self.settings.is_none() && self.setup.is_none()
    }

    /// Whether `id` is one of these windows.
    pub(crate) fn owns(&self, id: WindowId) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|hosted| hosted.id() == id)
            || self.setup.as_ref().is_some_and(|hosted| hosted.id() == id)
    }

    /// Opens Settings showing `settings` at `section` (the last section shown when `None`), or
    /// brings the open one forward at it.
    ///
    /// # Errors
    /// Fails when the window or its renderer cannot be made.
    pub(crate) fn open_settings(
        &mut self,
        event_loop: &ActiveEventLoop,
        settings: &Settings,
        section: Option<Section>,
    ) -> Result<()> {
        let now = Instant::now();
        if let Some(section) = section {
            self.section = section;
        }
        if let Some(hosted) = &mut self.settings {
            hosted.content.show(self.section, now);
            hosted.refresh();
            hosted.window.focus_window();
            return Ok(());
        }
        self.read_system(event_loop, settings);
        let mut content = SettingsWindow::new(settings, self.system);
        content.show(self.section, now);
        let attributes = Window::default_attributes()
            .with_title(text::settings_title())
            .with_inner_size(logical(content.open_size()))
            .with_min_inner_size(logical(content.min_size()))
            .with_resizable(true);
        let hosted = Hosted::open(event_loop, &self.proxy, attributes, self.system, content)?;
        (self.log)(format!(
            "Settings open at {:?}, {:?}; {}",
            self.section,
            self.system,
            hosted.report()
        ));
        self.settings = Some(hosted);
        Ok(())
    }

    /// Opens Setup's frame on its first step, or brings the open one forward.
    ///
    /// # Errors
    /// Fails when the window or its renderer cannot be made.
    pub(crate) fn open_setup(
        &mut self,
        event_loop: &ActiveEventLoop,
        settings: &Settings,
    ) -> Result<()> {
        if let Some(hosted) = &self.setup {
            hosted.window.focus_window();
            return Ok(());
        }
        self.read_system(event_loop, settings);
        let content = SetupWindow::new(self.system.look(self.motion));
        let attributes = Window::default_attributes()
            .with_title(text::setup_title())
            .with_inner_size(logical(content.size()))
            .with_resizable(false);
        let hosted = Hosted::open(event_loop, &self.proxy, attributes, self.system, content)?;
        (self.log)(format!(
            "Setup open, {:?}; {}",
            self.system,
            hosted.report()
        ));
        self.setup = Some(hosted);
        Ok(())
    }

    /// Handles `event` for window `id`; the settings to save when the window changed one.
    ///
    /// # Errors
    /// Fails when a frame cannot be drawn.
    pub(crate) fn window_event(
        &mut self,
        id: WindowId,
        event: &WindowEvent,
    ) -> Result<Option<Settings>> {
        let outcome = if let Some(hosted) = self.settings.as_mut().filter(|h| h.id() == id) {
            hosted.window_event(event)?
        } else if let Some(hosted) = self.setup.as_mut().filter(|h| h.id() == id) {
            hosted.window_event(event)?
        } else {
            return Ok(None);
        };
        Ok(self.follow(id, outcome))
    }

    /// Hands an AccessKit event to its window; the settings to save when it changed one.
    pub(crate) fn access_event(&mut self, event: accesskit_winit::Event) -> Option<Settings> {
        let id = event.window_id;
        let outcome = if let Some(hosted) = self.settings.as_mut().filter(|h| h.id() == id) {
            hosted.access_event(event.window_event)
        } else {
            self.setup
                .as_mut()
                .filter(|h| h.id() == id)?
                .access_event(event.window_event)
        };
        self.follow(id, outcome)
    }

    /// Reads the system's contrast and reduce motion again: its accessibility display options
    /// changed.
    pub(crate) fn system_changed(&mut self) {
        let system = watch::window_look(self.system.dark);
        self.apply_system(system);
    }

    /// Shows `settings`, changed elsewhere (the tray, the HUD).
    pub(crate) fn set_settings(&mut self, settings: &Settings) {
        let now = Instant::now();
        self.motion = settings.accessibility.motion();
        if let Some(hosted) = &mut self.settings {
            hosted
                .content
                .set_settings(settings, hosted.plate.text(), now);
            hosted.refresh();
        }
        if let Some(hosted) = &mut self.setup {
            hosted.set_system(self.system, self.motion, now);
        }
    }

    /// Runs what is due by `now`; when the windows next need a tick, and the settings to save
    /// if a held key changed one.
    pub(crate) fn tick(&mut self, now: Instant) -> (Option<Instant>, Option<Settings>) {
        let saved = self.settings.as_mut().and_then(|hosted| hosted.tick(now));
        if let Some(hosted) = &mut self.setup {
            hosted.tick(now);
        }
        if let Some(settings) = &saved {
            self.motion = settings.accessibility.motion();
        }
        let next = [
            self.settings
                .as_ref()
                .and_then(|hosted| hosted.content.next_deadline()),
            self.setup
                .as_ref()
                .and_then(|hosted| hosted.content.next_deadline()),
        ]
        .into_iter()
        .flatten()
        .min();
        (next, saved)
    }

    fn read_system(&mut self, event_loop: &ActiveEventLoop, settings: &Settings) {
        if self.is_empty() {
            let dark = event_loop.system_theme() == Some(WindowTheme::Dark);
            self.system = watch::window_look(dark);
            self.motion = settings.accessibility.motion();
        }
    }

    fn follow(&mut self, id: WindowId, outcome: Outcome) -> Option<Settings> {
        match outcome {
            Outcome::Nothing => None,
            Outcome::Save(settings) => {
                if settings.accessibility.motion() != self.motion {
                    self.motion = settings.accessibility.motion();
                    if let Some(hosted) = &mut self.setup {
                        hosted.set_system(self.system, self.motion, Instant::now());
                    }
                }
                Some(settings)
            }
            Outcome::Close => {
                self.close(id);
                None
            }
            Outcome::Theme(dark) => {
                if dark != self.system.dark {
                    let system = watch::window_look(dark);
                    self.apply_system(system);
                }
                None
            }
        }
    }

    fn apply_system(&mut self, system: SystemLook) {
        if system == self.system {
            return;
        }
        self.system = system;
        let now = Instant::now();
        if let Some(hosted) = &mut self.settings {
            hosted.set_system(system, self.motion, now);
        }
        if let Some(hosted) = &mut self.setup {
            hosted.set_system(system, self.motion, now);
        }
        if !self.is_empty() {
            (self.log)(format!("windows redrawn for {system:?}"));
        }
    }

    fn close(&mut self, id: WindowId) {
        if self
            .settings
            .as_ref()
            .is_some_and(|hosted| hosted.id() == id)
        {
            if let Some(hosted) = self.settings.take() {
                self.section = hosted.content.section();
            }
            (self.log)("Settings closed".to_owned());
        } else if self.setup.as_ref().is_some_and(|hosted| hosted.id() == id) {
            self.setup = None;
            (self.log)("Setup closed".to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use codehud_core::{KeyInput, Modifiers};

    use super::*;

    fn key(key: Key, meta: bool, down: bool) -> InputEvent {
        InputEvent::Key(KeyInput {
            key: Some(key),
            down,
            repeat: false,
            modifiers: Modifiers {
                meta,
                ..Modifiers::default()
            },
            text: None,
        })
    }

    #[test]
    fn test_command_w_closes_and_nothing_else_does() {
        assert!(closes(&key(Key::W, true, true)));
        assert!(!closes(&key(Key::W, true, false)));
        assert!(!closes(&key(Key::W, false, true)));
        assert!(!closes(&key(Key::Q, true, true)));
        assert!(!closes(&InputEvent::Text("w".to_owned())));
    }
}
