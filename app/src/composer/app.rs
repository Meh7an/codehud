use std::{fmt, time::Instant};

use accesskit_winit::{Adapter, WindowEvent as AccessEvent};
use anyhow::{Context, Result};
use codehud_core::theme::{self, DESIGNS, DesignId, Theme, Tokens, text};
use codehud_kit::{
    Chip, Clipboard, Composer, Control, CopyField, Device, Event, Id, Kit, Lines, Look, Mic,
    PointerEvent, Status, TextField,
};
use codehud_render::{
    BoxShadow, Color, Fill, FrameStatus, Icon, Motion, Outline, Point, Rect, Scene, Shape, Size,
};
use objc2::MainThreadMarker;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalPosition, LogicalSize},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy},
    window::{Window, WindowId},
};

use super::{
    Command, HELP, Mode, UserEvent,
    clipboard::Pasteboard,
    input::{self, Translator},
};
use crate::corner::{
    panel::{self, Panel},
    plate::PlateView,
};

/// The composer's width: the component sheet's `.composer`.
const COMPOSER_WIDTH: f32 = 340.0;
/// The copy field's sample value: the launch option the sheet shows.
const SAMPLE_VALUE: &str = "codehud-launch %command%";
/// The HUD is dark (the sheet's HUD section).
const THEME: Theme = Theme::Dark;
const DESIGN: DesignId = DesignId::DEFAULT;

/// The kit's controls.
#[derive(Debug, Clone, Copy)]
struct Ids {
    frame: Id,
    field: Id,
    say: Id,
    send: Id,
    copy: Id,
}

/// The window and what it shows, once the event loop has started.
struct Open {
    window: Window,
    adapter: Adapter,
    panel: Option<Panel>,
    plate: PlateView,
    kit: Kit,
    ids: Ids,
    ime: bool,
    size: Size,
}

/// The dev command's event loop: keys, input methods, the pointer and assistive technologies
/// in, the composer out.
pub(super) struct ComposerApp {
    started: Instant,
    mode: Mode,
    proxy: EventLoopProxy<UserEvent>,
    open: Option<Open>,
    mic: Mic,
    motion: Motion,
    translator: Translator,
    pointer: Point,
    error: Option<anyhow::Error>,
}

fn tokens() -> &'static Tokens {
    theme::tokens(THEME, DESIGN)
}

/// A kit holding the composer's frame, its field with `value`, its chips and the copy field,
/// drawn under `motion`, the field holding the cursor as if a key had moved it there.
fn build_kit(motion: Motion, value: &str) -> (Kit, Ids) {
    let weight = DESIGNS[DESIGN as usize].icon_weight;
    let mut kit = Kit::new(Look::new(tokens(), motion));
    kit.set_clipboard(Box::new(Pasteboard));
    let frame = kit.add(Composer::new(weight));
    let mut field = TextField::new(text::composer_label(), Lines::Multi);
    field.set_text(value);
    let field = kit.add(field);
    let say = kit.add(Chip::new(text::composer_say_it()).icon(Icon::Microphone, weight));
    let send = kit.add(Chip::new(text::composer_send()).primary());
    let copy = kit.add(CopyField::new(SAMPLE_VALUE));
    kit.focus(field, Device::Keyboard, Instant::now());
    let ids = Ids {
        frame,
        field,
        say,
        send,
        copy,
    };
    (kit, ids)
}

impl ComposerApp {
    /// The app before the event loop starts.
    pub(super) fn new(mode: Mode, proxy: EventLoopProxy<UserEvent>) -> Self {
        Self {
            started: Instant::now(),
            mode,
            proxy,
            open: None,
            mic: Mic::Ready,
            motion: Motion::Full,
            translator: Translator::new(),
            pointer: Point::default(),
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
        let attributes = Window::default_attributes()
            .with_title("codehud composer")
            .with_inner_size(LogicalSize::new(f64::from(COMPOSER_WIDTH), 240.0))
            .with_resizable(false)
            .with_decorations(self.mode == Mode::Window)
            .with_visible(false);
        let window = event_loop
            .create_window(attributes)
            .context("creating the window")?;
        let adapter = Adapter::with_event_loop_proxy(event_loop, &window, self.proxy.clone());
        let panel = match self.mode {
            Mode::Panel => Some(Panel::adopt_for_typing(&window, mtm)?),
            Mode::Window => None,
        };
        let view = match &panel {
            Some(panel) => panel.retained_plate(),
            None => panel::content_view(&window)?,
        };
        let plate = PlateView::new(view, window.inner_size(), THEME, DESIGN)?;
        self.log(plate.report());
        let (kit, ids) = build_kit(self.motion, "");
        self.open = Some(Open {
            window,
            adapter,
            panel,
            plate,
            kit,
            ids,
            ime: false,
            size: Size::default(),
        });
        self.refresh();
        if let Some(open) = &self.open {
            match &open.panel {
                Some(panel) => {
                    panel.show();
                    let prevents = panel.prevent_activation();
                    self.log(format_args!(
                        "panel shown; key {}; prevents activation {prevents}",
                        panel.is_key()
                    ));
                }
                None => {
                    open.window.set_visible(true);
                    open.window.focus_window();
                    self.log("window shown");
                }
            }
        }
        Ok(())
    }

    /// Lays the controls out for the microphone's state and the field's text, fits the window
    /// to them, and tells the input method and assistive technologies where things are.
    fn refresh(&mut self) {
        let mic = self.mic;
        let Some(open) = &mut self.open else {
            return;
        };
        let size = arrange(open, mic);
        if size != open.size {
            open.size = size;
            let _ = open.window.request_inner_size(LogicalSize::new(
                f64::from(size.width),
                f64::from(size.height),
            ));
        }
        match open.kit.text_input() {
            Some(caret) => {
                if !open.ime {
                    open.window.set_ime_allowed(true);
                    open.ime = true;
                }
                open.window.set_ime_cursor_area(
                    LogicalPosition::new(f64::from(caret.x), f64::from(caret.y)),
                    LogicalSize::new(f64::from(caret.width), f64::from(caret.height)),
                );
            }
            None if open.ime => {
                open.window.set_ime_allowed(false);
                open.ime = false;
            }
            None => {}
        }
        let scale = open.window.scale_factor();
        let Open { adapter, kit, .. } = open;
        adapter.update_if_active(|| kit.accessibility(scale));
        open.window.request_redraw();
    }

    fn redraw(&mut self) -> Result<()> {
        let Some(open) = &mut self.open else {
            return Ok(());
        };
        let tokens = tokens();
        let mut scene = Scene::new();
        let window = Rect::new(0.0, 0.0, open.size.width, open.size.height);
        scene.push(
            Shape::new(window, Outline::Rounded { radius: 0.0 })
                .fill(Fill::Solid(Color::token(tokens.color.neutral._875))),
        );
        let frame = open
            .kit
            .control::<Composer>(open.ids.frame)
            .map(Control::rect)
            .unwrap_or_default();
        scene.push(
            Shape::new(
                frame,
                Outline::Rounded {
                    radius: tokens.radius.container,
                },
            )
            .fill(Fill::Solid(
                Color::token(tokens.hud.plate.color).times(tokens.hud.glass.opacity),
            ))
            .shadow(BoxShadow::ring(
                Color::token(tokens.hud.glass.ring),
                tokens.border.width.thin,
            )),
        );
        open.kit.paint(&mut scene, Instant::now());
        let backing = open.window.scale_factor();
        match open.plate.draw(&scene, THEME, DESIGN, 1.0, backing)? {
            FrameStatus::Outdated => open.window.request_redraw(),
            FrameStatus::Drawn => {}
            other => self.log(format_args!("frame skipped: {other:?}")),
        }
        Ok(())
    }

    /// Acts on what the kit reports.
    fn handle(&mut self, events: Vec<Event>) {
        for event in events {
            let Some(open) = &mut self.open else {
                return;
            };
            let ids = open.ids;
            match event {
                Event::Activated(id) if id == ids.field || id == ids.send => self.send(),
                Event::Activated(id) if id == ids.say => {
                    self.mic = if self.mic == Mic::Listening {
                        Mic::Ready
                    } else {
                        Mic::Listening
                    };
                    self.log(format_args!("microphone {:?}", self.mic));
                }
                Event::Activated(id) if id == ids.copy => {
                    let value = open
                        .kit
                        .control::<CopyField>(ids.copy)
                        .map(|copy| copy.value().to_owned())
                        .unwrap_or_default();
                    Pasteboard.write_text(&value);
                    open.kit.set_status(ids.copy, Status::Done, Instant::now());
                    self.log(format_args!("copied {value:?}"));
                }
                Event::Changed(id) if id == ids.field => {
                    let value = field(open).map(|field| field.text().to_owned());
                    self.log(format_args!("text {:?}", value.unwrap_or_default()));
                }
                other => self.log(format_args!("{other:?}")),
            }
        }
    }

    fn send(&mut self) {
        let Some(open) = &mut self.open else {
            return;
        };
        let Some(field) = open.kit.control_mut::<TextField>(open.ids.field) else {
            return;
        };
        let value = field.text().to_owned();
        if value.is_empty() {
            self.log("nothing to send");
            return;
        }
        field.set_text("");
        self.log(format_args!("send {value:?}"));
    }

    fn command(&mut self, event_loop: &ActiveEventLoop, command: Command) {
        match command {
            Command::Mic(mic) => {
                self.mic = mic;
                self.log(format_args!("microphone {mic:?}"));
            }
            Command::Motion(motion) => {
                self.motion = motion;
                if let Some(open) = &mut self.open {
                    let value = field(open)
                        .map(|field| field.text().to_owned())
                        .unwrap_or_default();
                    (open.kit, open.ids) = build_kit(motion, &value);
                }
                self.log(format_args!("motion {motion:?}"));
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
        self.refresh();
    }

    fn info(&self) {
        let Some(open) = &self.open else {
            return;
        };
        if let Some(field) = field(open) {
            let edit = field.edit();
            self.log(format_args!(
                "text {:?}; selection {:?}; caret {:?}; composing {:?}; converting {:?}",
                field.text(),
                edit.selection(),
                edit.caret(),
                edit.composition(),
                edit.converting()
            ));
        }
        let panel = open.panel.as_ref().map_or_else(
            || "window".to_owned(),
            |panel| format!("panel, key {}", panel.is_key()),
        );
        self.log(format_args!(
            "cursor {:?}; input method area {:?}; {panel}; microphone {:?}; motion {:?}",
            open.kit.cursor(),
            open.kit.text_input(),
            self.mic,
            self.motion
        ));
    }

    /// Feeds `event` to the kit when it is input, and reports whether the layout may have
    /// changed (a redraw alone does otherwise).
    fn input(&mut self, event: &WindowEvent) -> bool {
        let now = Instant::now();
        let Some(open) = &mut self.open else {
            return false;
        };
        let scale = open.window.scale_factor();
        let (events, relayout) = match event {
            WindowEvent::ModifiersChanged(modifiers) => {
                self.translator.set_modifiers(modifiers.state());
                return false;
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let key = self.translator.key(event);
                (open.kit.input(&key, open.plate.text(), now), true)
            }
            WindowEvent::Ime(ime) => {
                self.log(format_args!("input method {ime:?}"));
                let Some(open) = &mut self.open else {
                    return false;
                };
                match input::ime(ime) {
                    Some(event) => (open.kit.input(&event, open.plate.text(), now), true),
                    None => return false,
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let logical = position.to_logical::<f32>(scale);
                self.pointer = Point::new(logical.x, logical.y);
                (
                    open.kit.pointer(PointerEvent::Moved(self.pointer), now),
                    false,
                )
            }
            WindowEvent::CursorLeft { .. } => (open.kit.pointer(PointerEvent::Left, now), false),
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
                (open.kit.pointer(pointer, now), true)
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        let line = tokens().type_.body.md.size * tokens().type_.body.md.line_height;
                        (-x * line, -y * line)
                    }
                    MouseScrollDelta::PixelDelta(pixels) => {
                        let logical = pixels.to_logical::<f32>(scale);
                        (-logical.x, -logical.y)
                    }
                };
                let wheel = PointerEvent::Wheel {
                    at: self.pointer,
                    dx,
                    dy,
                };
                (open.kit.pointer(wheel, now), false)
            }
            _ => return false,
        };
        let changed = relayout || !events.is_empty();
        self.handle(events);
        changed
    }

    fn access(&mut self, event: AccessEvent) {
        let Some(open) = &mut self.open else {
            return;
        };
        match event {
            AccessEvent::InitialTreeRequested => {
                self.log("assistive technology asked for the tree");
                self.refresh();
            }
            AccessEvent::ActionRequested(request) => {
                let events = open.kit.action(&request, open.plate.text(), Instant::now());
                self.log(format_args!(
                    "assistive technology asked {:?} of {:?}",
                    request.action, request.target_node
                ));
                self.handle(events);
                self.refresh();
            }
            AccessEvent::AccessibilityDeactivated => {
                self.log("assistive technology left");
            }
        }
    }
}

fn field(open: &Open) -> Option<&TextField> {
    open.kit.control::<TextField>(open.ids.field)
}

/// Lays the controls out for `mic` and the field's text; gives the window's size in logical
/// px.
fn arrange(open: &mut Open, mic: Mic) -> Size {
    let now = Instant::now();
    let tokens = tokens();
    let margin = tokens.space.inset.lg;
    let gap = tokens.space.inline.xs;
    let ids = open.ids;
    let look = *open.kit.look();
    let kit = &mut open.kit;
    let text = open.plate.text();
    if let Some(say) = kit.control_mut::<Chip>(ids.say) {
        say.set_label(mic.chip_label());
        say.set_listening(mic == Mic::Listening);
    }
    let say_status = if mic.chip_enabled() {
        Status::Ready
    } else {
        Status::Disabled
    };
    kit.set_status(ids.say, say_status, now);
    let has_text = kit
        .control::<TextField>(ids.field)
        .is_some_and(|field| !field.text().is_empty());
    let send_status = if has_text {
        Status::Ready
    } else {
        Status::Disabled
    };
    kit.set_status(ids.send, send_status, now);
    let inner = Composer::inner_width(&look, COMPOSER_WIDTH);
    let field_height = kit
        .control::<TextField>(ids.field)
        .map_or(0.0, |field| field.height_for(inner, &look, text));
    let say = kit.measure(ids.say, text);
    let send = kit.measure(ids.send, text);
    let Some(composer) = kit.control_mut::<Composer>(ids.frame) else {
        return Size::default();
    };
    composer.set_mic(mic);
    composer.set_room(field_height, say.height);
    let height = composer.height_for(COMPOSER_WIDTH, &look, text);
    let frame = Rect::new(margin, margin, COMPOSER_WIDTH, height);
    kit.place(ids.frame, frame, text);
    let Some(composer) = kit.control::<Composer>(ids.frame) else {
        return Size::default();
    };
    let (field_rect, chips) = (composer.field_rect(), composer.chips_origin());
    kit.place(ids.field, field_rect, text);
    kit.place(
        ids.say,
        Rect::new(chips.x, chips.y, say.width, say.height),
        text,
    );
    kit.place(
        ids.send,
        Rect::new(chips.x + say.width + gap, chips.y, send.width, send.height),
        text,
    );
    let copy = kit.measure(ids.copy, text);
    let copy_top = frame.y + frame.height + margin;
    kit.place(
        ids.copy,
        Rect::new(margin, copy_top, copy.width, copy.height),
        text,
    );
    Size::new(
        COMPOSER_WIDTH.max(copy.width) + 2.0 * margin,
        copy_top + copy.height + margin,
    )
}

impl ApplicationHandler<UserEvent> for ComposerApp {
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
            UserEvent::Access(event) => self.access(event.window_event),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let Some(open) = &mut self.open {
            open.adapter.process_event(&open.window, &event);
        }
        match &event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.redraw() {
                    self.fail(event_loop, error);
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(open) = &mut self.open {
                    open.plate.resize(*size);
                    open.window.request_redraw();
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(open) = &self.open {
                    open.window.request_redraw();
                }
            }
            WindowEvent::Focused(focused) => {
                let key = self
                    .open
                    .as_ref()
                    .and_then(|open| open.panel.as_ref())
                    .map(Panel::is_key);
                self.log(format_args!("focused {focused}; panel key {key:?}"));
            }
            _ => {
                if self.input(&event) {
                    self.refresh();
                } else if let Some(open) = &self.open {
                    open.window.request_redraw();
                }
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(open) = &mut self.open else {
            return;
        };
        let now = Instant::now();
        let due = open
            .kit
            .next_deadline()
            .is_some_and(|deadline| deadline <= now);
        let events = open.kit.tick(now);
        if due || open.kit.animating(now) {
            open.window.request_redraw();
        }
        let flow = open
            .kit
            .next_deadline()
            .map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
        event_loop.set_control_flow(flow);
        if !events.is_empty() {
            self.handle(events);
            self.refresh();
        }
    }
}
