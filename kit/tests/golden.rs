//! Golden images of every window control in every state the component sheet draws for it, in
//! the sheet's column order, in the light and dark themes. Each cell is its own window, put in
//! its state by real input or its owner's status. The references are this renderer's images,
//! checked side by side with `design/components/components.html`.

#[path = "../../render/tests/support/golden.rs"]
mod support;

use std::time::{Duration, Instant};

use codehud_core::{
    ControllerFamily, DeviceId, InputEvent, Key, KeyInput, Modifiers, PadButton,
    theme::{DesignId, Theme, Tokens, text, tokens},
};
use codehud_kit::{
    BindingPart, Button, ButtonKind, ChangePreview, Control, Device, DiffLine, Id, Kit, Look,
    PointerEvent, RemapField, Segmented, Select, SetupSteps, SidebarItem, Slider, Status,
    StatusBanner, Switch,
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
            kit.pointer(PointerEvent::Moved(AWAY), start);
        }
    }
}

fn step_right(device: Device) -> InputEvent {
    press(device, PadButton::DpadRight, Key::Right, true)
}

fn step_up(device: Device) -> InputEvent {
    press(device, PadButton::DpadUp, Key::Up, true)
}

fn confirm(device: Device, down: bool) -> InputEvent {
    press(device, ControllerFamily::Other.confirm(), Key::Enter, down)
}

/// `button` on a controller, or `key` on the keyboard.
fn press(device: Device, button: PadButton, key: Key, down: bool) -> InputEvent {
    if device == Device::Controller {
        InputEvent::PadButton {
            device: DeviceId(1),
            button,
            down,
        }
    } else {
        InputEvent::Key(KeyInput {
            key: Some(key),
            down,
            repeat: false,
            modifiers: Modifiers::default(),
            text: None,
        })
    }
}

/// Where the pointer goes to show nothing under it.
const AWAY: Point = Point::new(-100.0, -100.0);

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

fn corner_select(selected: usize) -> Select {
    let corners = [
        text::settings_corner_top_left(),
        text::settings_corner_top_right(),
        text::settings_corner_bottom_left(),
        text::settings_corner_bottom_right(),
    ];
    Select::new(
        text::settings_corner_label(),
        corners.map(str::to_owned).to_vec(),
        selected,
    )
}

fn selects(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(200.0, 64.0));
    let start = sheet.start;
    for input in INPUTS {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let id = kit.add(corner_select(3));
        let rect = sheet.place(&mut kit, id, origin);
        apply(&mut kit, id, 0, rect, input, start);
        sheet.finish(&[&kit]);
    }
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let done = kit.add(corner_select(3));
    kit.set_status(done, Status::Done, start);
    sheet.place(&mut kit, done, origin);
    sheet.finish(&[&kit]);
    sheet.draw(name);
}

/// The open list, as the sheet's "Select, open list" row: nothing under the pointer, the
/// pointer over Top right, Top left aimed, focused and pressed; done, Top left picked.
fn open_selects(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(200.0, 224.0));
    let start = sheet.start;
    for input in INPUTS {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let id = kit.add(corner_select(3));
        let field = sheet.place(&mut kit, id, origin);
        match input {
            Input::Aimed | Input::Focused => {
                let device = if input == Input::Aimed {
                    Device::Controller
                } else {
                    Device::Keyboard
                };
                kit.focus(id, device, start);
                kit.input(&confirm(device, true), start);
                kit.input(&confirm(device, false), start);
                for _ in 0..3 {
                    kit.input(&step_up(device), start);
                }
            }
            _ => {
                kit.pointer(PointerEvent::Down(field.center()), start);
                kit.pointer(PointerEvent::Up(field.center()), start);
                let rows = kit.control::<Select>(id).expect("a select").parts();
                if input == Input::PointerOver {
                    kit.pointer(PointerEvent::Moved(rows[2].center()), start);
                } else if input == Input::Pressed {
                    kit.pointer(PointerEvent::Down(rows[1].center()), start);
                    kit.pointer(PointerEvent::Moved(AWAY), start);
                } else {
                    kit.pointer(PointerEvent::Moved(AWAY), start);
                }
            }
        }
        sheet.finish(&[&kit]);
    }
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let done = kit.add(corner_select(0));
    kit.set_status(done, Status::Done, start);
    sheet.place(&mut kit, done, origin);
    sheet.finish(&[&kit]);
    sheet.draw(name);
}

fn size_value(value: i32) -> String {
    text::settings_size_value(&value.to_string())
}

fn hud_size() -> Slider {
    Slider::new(text::settings_size_label(), 50, 150, 10, 100, size_value)
}

fn sliders(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(232.0, 56.0));
    let start = sheet.start;
    for input in INPUTS {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let id = kit.add(hud_size());
        let rect = sheet.place(&mut kit, id, origin);
        if input == Input::Pressed {
            kit.pointer(PointerEvent::Down(rect.center()), start);
            kit.control_mut::<Slider>(id)
                .expect("a slider")
                .set_value(100);
            kit.pointer(PointerEvent::Left, start);
        } else {
            apply(&mut kit, id, 0, rect, input, start);
        }
        sheet.finish(&[&kit]);
    }
    for status in [Status::Disabled, Status::Done] {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let id = kit.add(hud_size());
        kit.set_status(id, status, start);
        sheet.place(&mut kit, id, origin);
        sheet.finish(&[&kit]);
    }
    sheet.draw(name);
}

/// The summon's keys (D069) as a sample label the bundled fonts draw on every system; the
/// sheet's ⌃⇧ symbols need a font the design does not name yet.
fn summon_glyph() -> String {
    "Ctrl+Shift+Space".to_owned()
}

fn summon_field() -> RemapField {
    RemapField::new(
        text::settings_controls_summon(),
        vec![
            BindingPart::Glyph("R3".to_owned()),
            BindingPart::Word(text::settings_controls_hold().to_owned()),
            BindingPart::Glyph(summon_glyph()),
        ],
    )
}

fn field_rect(kit: &Kit, id: Id) -> Rect {
    kit.control::<RemapField>(id)
        .expect("a remap field")
        .parts()[0]
}

fn remaps(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(420.0, 152.0));
    let start = sheet.start;
    for input in INPUTS {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let id = kit.add(summon_field());
        sheet.place(&mut kit, id, origin);
        let field = field_rect(&kit, id);
        apply(&mut kit, id, 0, field, input, start);
        sheet.finish(&[&kit]);
    }
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let waiting = kit.add(summon_field());
    sheet.place(&mut kit, waiting, origin);
    let field = field_rect(&kit, waiting);
    kit.pointer(PointerEvent::Down(field.center()), start);
    kit.pointer(PointerEvent::Up(field.center()), start);
    kit.pointer(PointerEvent::Moved(AWAY), start);
    sheet.finish(&[&kit]);
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let mut clash = RemapField::new(
        text::settings_controls_summon(),
        vec![BindingPart::Glyph("Y".to_owned())],
    );
    clash.set_note(Some(text::settings_controls_conflict("Y")));
    let clash = kit.add(clash);
    kit.set_status(clash, Status::Error, start);
    let rect = sheet.place(&mut kit, clash, origin);
    let swap = kit.add(Button::new(
        text::settings_controls_swap(),
        ButtonKind::Secondary,
    ));
    let below = Point::new(origin.x, rect.y + rect.height + sheet.tokens.space.stack.xs);
    sheet.place(&mut kit, swap, below);
    sheet.finish(&[&kit]);
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let mut saved = summon_field();
    saved.set_note(Some(text::settings_ring_saved().to_owned()));
    let saved = kit.add(saved);
    kit.set_status(saved, Status::Done, start);
    sheet.place(&mut kit, saved, origin);
    sheet.finish(&[&kit]);
    sheet.draw(name);
}

/// One banner in its own window, focused if asked, with its owner's button when `action`
/// names one.
fn banner_cell(
    sheet: &mut Sheet,
    banner: StatusBanner,
    status: Status,
    focused: bool,
    action: Option<&str>,
) {
    let start = sheet.start;
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let id = kit.add(banner);
    kit.set_status(id, status, start);
    let button = action.map(|label| {
        let button = kit.add(Button::new(label, ButtonKind::Secondary).on_banner());
        let size = kit.measure(button, &mut sheet.renderer);
        kit.control_mut::<StatusBanner>(id)
            .expect("a banner")
            .set_action(Some(size));
        button
    });
    sheet.place(&mut kit, id, origin);
    if let Some(button) = button {
        let slot = kit
            .control::<StatusBanner>(id)
            .expect("a banner")
            .action_rect()
            .expect("room for the button");
        kit.place(button, slot, &mut sheet.renderer);
    }
    if focused {
        kit.focus(id, Device::Keyboard, start);
    }
    sheet.finish(&[&kit]);
}

fn banners(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(460.0, 92.0));
    for focused in [false, true] {
        let banner = StatusBanner::new(text::settings_voice_no_mic(), Icon::Microphone);
        banner_cell(&mut sheet, banner, Status::Ready, focused, None);
    }
    let reconnecting = StatusBanner::new(text::settings_connection_reconnecting(), Icon::Plugs);
    banner_cell(&mut sheet, reconnecting, Status::Working, false, None);
    let lost = StatusBanner::new(text::settings_connection_lost(), Icon::Plugs);
    banner_cell(&mut sheet, lost, Status::Error, false, None);
    let connected = StatusBanner::new(text::settings_connection_connected("2.4.1"), Icon::Plugs);
    banner_cell(&mut sheet, connected, Status::Done, false, None);
    for focused in [false, true] {
        let linux = StatusBanner::new(text::games_linux_banner(), Icon::Keyboard);
        let action = (!focused).then_some(text::input_allow_button());
        banner_cell(&mut sheet, linux, Status::Ready, focused, action);
    }
    let allowing = StatusBanner::new(text::input_allow_working(), Icon::Keyboard);
    banner_cell(&mut sheet, allowing, Status::Working, false, None);
    let refused = StatusBanner::new(text::input_allow_failed(), Icon::WarningCircle);
    banner_cell(&mut sheet, refused, Status::Error, false, None);
    let allowed = StatusBanner::new(text::input_allow_relogin(), Icon::Keyboard);
    banner_cell(&mut sheet, allowed, Status::Done, false, None);
    sheet.draw(name);
}

fn setup_steps() -> SetupSteps {
    SetupSteps::new(
        [
            text::setup_step_find(),
            text::setup_step_connect(),
            text::setup_step_try(),
            text::setup_step_games(),
        ]
        .map(str::to_owned)
        .to_vec(),
    )
}

fn steps(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(460.0, 64.0));
    let start = sheet.start;
    let cells = [
        (0, Status::Ready, false),
        (0, Status::Ready, true),
        (1, Status::Working, false),
        (1, Status::Error, false),
        (3, Status::Done, false),
    ];
    for (current, status, focused) in cells {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let mut stepper = setup_steps();
        stepper.set_current(current);
        let id = kit.add(stepper);
        kit.set_status(id, status, start);
        sheet.place(&mut kit, id, origin);
        if focused {
            kit.focus(id, Device::Keyboard, start);
        }
        sheet.finish(&[&kit]);
    }
    sheet.draw(name);
}

/// The hook entry Setup adds for one event, as the sheet shows it (D063).
fn hook_entry(event: &str) -> Vec<DiffLine> {
    let hook = "/Applications/CodeHUD.app/Contents/MacOS/codehud-hook";
    vec![
        DiffLine::added(format!("    \"{event}\": [")),
        DiffLine::added("      {"),
        DiffLine::added("        \"hooks\": ["),
        DiffLine::added("          {"),
        DiffLine::added("            \"type\": \"command\","),
        DiffLine::added(format!("            \"command\": \"{hook}\",")),
        DiffLine::added("            \"args\": [],"),
        DiffLine::added("            \"timeout\": 10"),
        DiffLine::added("          }"),
        DiffLine::added("        ]"),
        DiffLine::added("      }"),
        DiffLine::added("    ],"),
    ]
}

fn connect_change() -> ChangePreview {
    let mut lines = vec![DiffLine::same("  \"hooks\": {")];
    lines.extend(hook_entry("SessionStart"));
    lines.extend(hook_entry("SessionEnd"));
    let mut preview = ChangePreview::new(SAMPLE_PATH, lines);
    preview.set_backup_note(Some(text::connection_backup_note().to_owned()));
    preview
}

/// The update the sheet shows for a moved CodeHUD: one hook path removed, one added.
fn update_change() -> ChangePreview {
    let moved = "/Users/sam/Downloads/CodeHUD.app/Contents/MacOS/codehud-hook";
    let hook = "/Applications/CodeHUD.app/Contents/MacOS/codehud-hook";
    let lines = vec![
        DiffLine::same("    \"Stop\": ["),
        DiffLine::same("      {"),
        DiffLine::same("        \"hooks\": ["),
        DiffLine::same("          {"),
        DiffLine::same("            \"type\": \"command\","),
        DiffLine::removed(format!("            \"command\": \"{moved}\",")),
        DiffLine::added(format!("            \"command\": \"{hook}\",")),
        DiffLine::same("            \"args\": [],"),
        DiffLine::same("            \"timeout\": 10"),
    ];
    let mut preview = ChangePreview::new(SAMPLE_PATH, lines);
    preview.set_backup_note(Some(text::connection_backup_note().to_owned()));
    preview
}

/// The change preview box: at rest, the pointer over it and focused (both show the scroll
/// bar), failed, done, and the update with a removed line.
fn previews(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(512.0, 404.0));
    let start = sheet.start;
    for input in [Input::Rest, Input::PointerOver, Input::Focused] {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let id = kit.add(connect_change());
        let rect = sheet.place(&mut kit, id, origin);
        apply(&mut kit, id, 0, rect, input, start);
        sheet.finish(&[&kit]);
    }
    let outcomes = [
        (Status::Error, text::setup_apply_failed(SAMPLE_PATH)),
        (Status::Done, text::setup_applied().to_owned()),
    ];
    for (status, note) in outcomes {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let mut preview = connect_change();
        preview.set_note(Some(note));
        let id = kit.add(preview);
        kit.set_status(id, status, start);
        sheet.place(&mut kit, id, origin);
        sheet.finish(&[&kit]);
    }
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let id = kit.add(update_change());
    sheet.place(&mut kit, id, origin);
    sheet.finish(&[&kit]);
    sheet.draw(name);
}

#[test]
fn test_golden_selects() {
    selects(Theme::Light, "select-light");
    selects(Theme::Dark, "select-dark");
}

#[test]
fn test_golden_open_selects() {
    open_selects(Theme::Light, "select-open-light");
    open_selects(Theme::Dark, "select-open-dark");
}

#[test]
fn test_golden_sliders() {
    sliders(Theme::Light, "slider-light");
    sliders(Theme::Dark, "slider-dark");
}

#[test]
fn test_golden_remap_fields() {
    remaps(Theme::Light, "remap-light");
    remaps(Theme::Dark, "remap-dark");
}

#[test]
fn test_golden_banners() {
    banners(Theme::Light, "banner-light");
    banners(Theme::Dark, "banner-dark");
}

#[test]
fn test_golden_setup_steps() {
    steps(Theme::Light, "steps-light");
    steps(Theme::Dark, "steps-dark");
}

#[test]
fn test_golden_change_previews() {
    previews(Theme::Light, "preview-light");
    previews(Theme::Dark, "preview-dark");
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
