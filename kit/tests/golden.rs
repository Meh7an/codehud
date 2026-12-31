//! Golden images of every window control in every state the component sheet draws for it, in
//! the sheet's column order, in the light and dark themes. Each cell is its own window, put in
//! its state by real input or its owner's status. The references are this renderer's images,
//! checked side by side with `design/components/components.html`.

#[path = "../../render/tests/support/golden.rs"]
mod support;

use std::time::{Duration, Instant};

use codehud_core::theme::{DesignId, Theme, Tokens, text, tokens};
use codehud_kit::{
    Button, ButtonKind, Control, Device, Id, Kit, Look, PointerEvent, Segmented, SidebarItem,
    Status, Switch,
};
use codehud_render::{
    Align, Color, Fill, Frame, Gpu, Icon, Motion, OffscreenTarget, Outline, Point, Rect, Renderer,
    Scene, Shape, Size, TextBlock, TextOptions,
};
use support::check;

/// Physical px per logical px: a Retina display.
const SCALE: f32 = 2.0;
/// Cells per row.
const COLUMNS: usize = 3;
/// Space around a cell's content.
const PAD: f32 = 16.0;
/// When cells are drawn: after every spring has settled.
const AFTER: Duration = Duration::from_secs(1);
/// A sample path for the error line, as the sheet shows it.
const SAMPLE_PATH: &str = "~/.claude/settings.json";

/// The cells of one image.
struct Sheet {
    gpu: Gpu,
    renderer: Renderer,
    tokens: &'static Tokens,
    start: Instant,
    cell: Size,
    count: usize,
    content: Scene,
}

impl Sheet {
    fn new(theme: Theme, cell: Size) -> Self {
        let tokens = tokens(theme, DesignId::DEFAULT);
        let gpu = Gpu::headless().expect("an adapter, hardware or software");
        let options = TextOptions::for_tokens(tokens, "en-US", false);
        let renderer = Renderer::new(&gpu, tokens, &options);
        Self {
            gpu,
            renderer,
            tokens,
            start: Instant::now(),
            cell,
            count: 0,
            content: Scene::new(),
        }
    }

    fn kit(&self) -> Kit {
        Kit::new(Look::new(self.tokens, Motion::Full))
    }

    /// The top-left corner of the next cell's content.
    fn origin(&self) -> Point {
        let column = (self.count % COLUMNS) as f32;
        let row = (self.count / COLUMNS) as f32;
        Point::new(column * self.cell.width + PAD, row * self.cell.height + PAD)
    }

    /// Places `id` at `at` at the size it asks for.
    fn place(&mut self, kit: &mut Kit, id: Id, at: Point) -> Rect {
        let size = kit.measure(id, &mut self.renderer);
        let rect = Rect::new(at.x, at.y, size.width, size.height);
        kit.place(id, rect, &mut self.renderer);
        rect
    }

    /// A caption line under a control, wrapped to the cell, as the sheet's notes.
    fn note(&mut self, value: &str, color: Color, at: Point) {
        self.content.push(TextBlock {
            text: value.to_owned(),
            style: self.tokens.type_.caption.md,
            color,
            origin: at,
            width: Some(self.cell.width - 2.0 * PAD),
            align: Align::Start,
        });
    }

    /// Draws the cell's windows and moves to the next cell.
    fn finish(&mut self, kits: &[&Kit]) {
        for kit in kits {
            kit.paint(&mut self.content, self.start + AFTER);
        }
        self.count += 1;
    }

    fn muted(&self) -> Color {
        Color::token(self.tokens.color.fg.muted)
    }

    fn danger(&self) -> Color {
        Color::token(self.tokens.color.status.danger.fg)
    }

    fn draw(mut self, name: &str) {
        let rows = self.count.div_ceil(COLUMNS) as f32;
        let width = COLUMNS as f32 * self.cell.width;
        let height = rows * self.cell.height;
        let mut scene = Scene::new();
        scene.push(
            Shape::new(
                Rect::new(0.0, 0.0, width, height),
                Outline::Rounded { radius: 0.0 },
            )
            .fill(Fill::Solid(Color::token(self.tokens.color.bg.default))),
        );
        for item in self.content.items() {
            scene.push(item.clone());
        }
        let size = ((width * SCALE) as u32, (height * SCALE) as u32);
        let target = OffscreenTarget::new(&self.gpu, size.0, size.1);
        let frame = Frame {
            scale: SCALE,
            content_scale: 1.0,
            clear: Color::TRANSPARENT,
        };
        self.renderer
            .draw_offscreen(&self.gpu, &target, &scene, &frame)
            .expect("the scene draws");
        let pixels = target.read(&self.gpu).expect("the frame reads back");
        check(name, size, &pixels, &self.gpu.describe());
    }
}

/// The input states every control shares, in the sheet's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Input {
    Rest,
    PointerOver,
    Aimed,
    Focused,
    Pressed,
}

const INPUTS: [Input; 5] = [
    Input::Rest,
    Input::PointerOver,
    Input::Aimed,
    Input::Focused,
    Input::Pressed,
];

/// Puts `id`'s part `part` (whose area is `rect`) in `input`: the pointer over it, the
/// controller's or the keyboard's cursor on it, or pressed with the pointer moved off, so only
/// the press shows.
fn apply(kit: &mut Kit, id: Id, part: usize, rect: Rect, input: Input, start: Instant) {
    let center = rect.center();
    match input {
        Input::Rest => {}
        Input::PointerOver => {
            kit.pointer(PointerEvent::Moved(center), start);
        }
        Input::Aimed | Input::Focused => {
            let device = if input == Input::Aimed {
                Device::Controller
            } else {
                Device::Keyboard
            };
            kit.focus(id, device, start);
            for _ in 0..part {
                kit.input(&step_right(device), start);
            }
        }
        Input::Pressed => {
            kit.pointer(PointerEvent::Down(center), start);
            kit.pointer(PointerEvent::Moved(Point::new(-100.0, -100.0)), start);
        }
    }
}

fn step_right(device: Device) -> codehud_core::InputEvent {
    if device == Device::Controller {
        codehud_core::InputEvent::PadButton {
            device: codehud_core::DeviceId(1),
            button: codehud_core::PadButton::DpadRight,
            down: true,
        }
    } else {
        codehud_core::InputEvent::Key(codehud_core::KeyInput {
            key: Some(codehud_core::Key::Right),
            down: true,
            repeat: false,
            modifiers: codehud_core::Modifiers::default(),
            text: None,
        })
    }
}

fn buttons(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(340.0, 168.0));
    let start = sheet.start;
    for input in INPUTS {
        let origin = sheet.origin();
        let mut first = sheet.kit();
        let primary = first.add(Button::new(text::setup_apply(), ButtonKind::Primary));
        let left = sheet.place(&mut first, primary, origin);
        apply(&mut first, primary, 0, left, input, start);
        let mut second = sheet.kit();
        let secondary = second.add(Button::new(text::setup_back(), ButtonKind::Secondary));
        let right_at = Point::new(left.x + left.width + sheet.tokens.space.inline.xs, origin.y);
        let right = sheet.place(&mut second, secondary, right_at);
        apply(&mut second, secondary, 0, right, input, start);
        sheet.finish(&[&first, &second]);
    }
    let statuses = [
        (Status::Disabled, text::setup_apply().to_owned()),
        (Status::Working, text::setup_applying().to_owned()),
        (Status::Error, text::action_try_again().to_owned()),
    ];
    for (status, label) in statuses {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let id = kit.add(Button::new(label, ButtonKind::Primary));
        kit.set_status(id, status, start);
        let rect = sheet.place(&mut kit, id, origin);
        let below = Point::new(origin.x, rect.y + rect.height + sheet.tokens.space.stack.xs);
        match status {
            Status::Disabled => {
                let muted = sheet.muted();
                sheet.note(text::setup_apply_disabled(), muted, below);
            }
            Status::Error => {
                let danger = sheet.danger();
                sheet.note(&text::setup_apply_failed(SAMPLE_PATH), danger, below);
            }
            _ => {}
        }
        sheet.finish(&[&kit]);
    }
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let done = kit.add(Button::new(text::setup_applied(), ButtonKind::Secondary));
    kit.set_status(done, Status::Done, start);
    sheet.place(&mut kit, done, origin);
    sheet.finish(&[&kit]);
    sheet.draw(name);
}

fn danger_buttons(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(200.0, 64.0));
    let start = sheet.start;
    for input in INPUTS {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let id = kit.add(Button::new(text::anti_cheat_include(), ButtonKind::Danger));
        let rect = sheet.place(&mut kit, id, origin);
        apply(&mut kit, id, 0, rect, input, start);
        sheet.finish(&[&kit]);
    }
    sheet.draw(name);
}

fn switches(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(280.0, 88.0));
    let start = sheet.start;
    for input in INPUTS {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let id = kit.add(Switch::new(
            text::settings_solid_label(),
            input != Input::Rest,
        ));
        let rect = sheet.place(&mut kit, id, origin);
        apply(&mut kit, id, 0, rect, input, start);
        sheet.finish(&[&kit]);
    }
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let disabled = kit.add(Switch::new(text::settings_solid_label(), false));
    kit.set_status(disabled, Status::Disabled, start);
    let rect = sheet.place(&mut kit, disabled, origin);
    let below = Point::new(origin.x, rect.y + rect.height + sheet.tokens.space.stack.xs);
    let muted = sheet.muted();
    sheet.note(text::settings_solid_system_on(), muted, below);
    sheet.finish(&[&kit]);
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let done = kit.add(Switch::new(text::settings_solid_label(), true));
    kit.set_status(done, Status::Done, start);
    sheet.place(&mut kit, done, origin);
    sheet.finish(&[&kit]);
    sheet.draw(name);
}

fn density() -> Segmented {
    Segmented::new(
        text::settings_density_label(),
        vec![
            text::settings_density_comfortable().to_owned(),
            text::settings_density_compact().to_owned(),
        ],
        0,
    )
}

fn segmented(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(280.0, 72.0));
    let start = sheet.start;
    for input in INPUTS {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let id = kit.add(density());
        sheet.place(&mut kit, id, origin);
        let compact = segment(&kit, id, 1);
        apply(&mut kit, id, 1, compact, input, start);
        sheet.finish(&[&kit]);
    }
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let disabled = kit.add(density());
    kit.set_status(disabled, Status::Disabled, start);
    sheet.place(&mut kit, disabled, origin);
    sheet.finish(&[&kit]);
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let mut picked = density();
    picked.set_selected(1);
    let done = kit.add(picked);
    kit.set_status(done, Status::Done, start);
    sheet.place(&mut kit, done, origin);
    sheet.finish(&[&kit]);
    sheet.draw(name);
}

fn segment(kit: &Kit, id: Id, part: usize) -> Rect {
    kit.control::<Segmented>(id)
        .expect("a segmented control")
        .parts()[part]
}

fn sidebar(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(220.0, 64.0));
    let start = sheet.start;
    for input in INPUTS {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let id = kit.add(SidebarItem::new(text::settings_nav_design(), Icon::Gear));
        let rect = sheet.place(&mut kit, id, origin);
        apply(&mut kit, id, 0, rect, input, start);
        sheet.finish(&[&kit]);
    }
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let current = kit.add(SidebarItem::new(text::settings_nav_design(), Icon::Gear));
    kit.set_status(current, Status::Done, start);
    sheet.place(&mut kit, current, origin);
    sheet.finish(&[&kit]);
    sheet.draw(name);
}

#[test]
fn test_golden_buttons() {
    buttons(Theme::Light, "button-light");
    buttons(Theme::Dark, "button-dark");
}

#[test]
fn test_golden_danger_buttons() {
    danger_buttons(Theme::Light, "button-danger-light");
    danger_buttons(Theme::Dark, "button-danger-dark");
}

#[test]
fn test_golden_switches() {
    switches(Theme::Light, "switch-light");
    switches(Theme::Dark, "switch-dark");
}

#[test]
fn test_golden_segmented() {
    segmented(Theme::Light, "segmented-light");
    segmented(Theme::Dark, "segmented-dark");
}

#[test]
fn test_golden_sidebar_items() {
    sidebar(Theme::Light, "sidebar-light");
    sidebar(Theme::Dark, "sidebar-dark");
}
