//! Golden images of every window control in every state the component sheet draws for it, in
//! the sheet's column order, in the light and dark themes. Each cell is its own window, put in
//! its state by real input or its owner's status. The references are this renderer's images,
//! checked side by side with `design/components/components.html`.

#[path = "../../render/tests/support/golden.rs"]
mod support;

use std::{
    cell::RefCell,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use codehud_core::{
    ControllerFamily, Density, DeviceId, InputEvent, Key, KeyInput, Modifiers, PadButton,
    rest::{BadgeCounts, LineKind, TickerLine},
    shared::{QuestionId, SessionId},
    theme::{DESIGNS, DesignId, Theme, Tokens, text, tokens},
};
use codehud_kit::{
    Badge, BindingPart, Button, ButtonKind, ChangePreview, Chip, Click, Composer, Control,
    CopyField, DesignTile, Device, DiffLine, EmptyCard, Event, GameChip, GameIcon, GameIconView,
    GameRow, GameState, HudPlate, Id, Kit, Lines, Look, Mic, PointerEvent, RemapField, Segmented,
    Select, SetupSteps, SidebarItem, Slider, Status, StatusBanner, StepCheck, Switch, TextField,
    Ticker,
};
use codehud_render::{
    Align, BoxShadow, Color, Fill, Frame, Gpu, Icon, Layer, MeasureText, Motion, OffscreenTarget,
    Outline, Point, Rect, Renderer, Scene, Shape, Size, TextBlock, TextMeasure, TextOptions,
    Transform,
};
use support::check;

thread_local! {
    static MEASURE: RefCell<TextMeasure> = RefCell::new({
        let tokens = tokens(Theme::Light, DesignId::DEFAULT);
        TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false))
    });
}

/// Keys and controller input, laid out by one text measure per test thread (no cell here
/// types text).
trait Feed {
    fn feed(&mut self, event: &InputEvent, now: Instant) -> Vec<Event>;
}

impl Feed for Kit {
    fn feed(&mut self, event: &InputEvent, now: Instant) -> Vec<Event> {
        MEASURE.with_borrow_mut(|measure| self.input(event, measure, now))
    }
}

fn down(at: Point) -> PointerEvent {
    PointerEvent::Down(Click::single(at))
}

/// Starts control `id`'s working spinner at `start`: a control that is born working (the step
/// check) counts its turn from when it was added, which differs from machine to machine.
fn start_working(kit: &mut Kit, id: Id, start: Instant) {
    kit.set_status(id, Status::Ready, start);
    kit.set_status(id, Status::Working, start);
}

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
    _turn: MutexGuard<'static, ()>,
}

/// One sheet's device at a time: on CI's software Vulkan driver the program crashed with a
/// device per test at work in parallel.
static GPU_TURN: Mutex<()> = Mutex::new(());

impl Sheet {
    fn new(theme: Theme, cell: Size) -> Self {
        let turn = GPU_TURN.lock().unwrap_or_else(PoisonError::into_inner);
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
            _turn: turn,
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
        self.finish_over(kits, Vec::new());
    }

    /// Draws the cell's windows, then `over` on top of them, and moves to the next cell.
    fn finish_over(&mut self, kits: &[&Kit], over: Vec<TextBlock>) {
        for kit in kits {
            kit.paint(&mut self.content, self.start + AFTER);
        }
        for block in over {
            self.content.push(block);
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
                kit.feed(&step_right(device), start);
            }
        }
        Input::Pressed => {
            kit.pointer(down(center), start);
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
                kit.feed(&confirm(device, true), start);
                kit.feed(&confirm(device, false), start);
                for _ in 0..3 {
                    kit.feed(&step_up(device), start);
                }
            }
            _ => {
                kit.pointer(down(field.center()), start);
                kit.pointer(PointerEvent::Up(field.center()), start);
                let rows = kit.control::<Select>(id).expect("a select").parts();
                if input == Input::PointerOver {
                    kit.pointer(PointerEvent::Moved(rows[2].center()), start);
                } else if input == Input::Pressed {
                    kit.pointer(down(rows[1].center()), start);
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
            kit.pointer(down(rect.center()), start);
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
    kit.pointer(down(field.center()), start);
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

/// The default design's name: Jelly orbit.
fn jelly_orbit() -> &'static str {
    DESIGNS
        .iter()
        .find(|design| design.is_default)
        .map(|design| design.name)
        .expect("a default design")
}

/// A sample preview from the sheet's Jelly orbit tile: the hub, its bridge and three drops,
/// placed as the sheet places them from the preview's bottom-right corner.
fn jelly_preview(tokens: &Tokens) -> Scene {
    let colors = &tokens.color;
    let size = DesignTile::preview_size(tokens);
    let from_corner = |right: f32, bottom: f32, width: f32, height: f32| {
        Rect::new(
            size.width - right - width,
            size.height - bottom - height,
            width,
            height,
        )
    };
    let mut scene = Scene::new();
    let bridge = from_corner(22.0, 22.0, 30.0, tokens.dimension._6);
    let mut turned = Scene::new();
    turned.push(
        Shape::new(bridge, Outline::Rounded { radius: 999.0 })
            .fill(Fill::Solid(Color::token(colors.neutral._600))),
    );
    scene.push(Layer {
        bounds: bridge.grow(bridge.width),
        scene: turned,
        transform: Transform {
            rotation: -135.0_f32.to_radians(),
            origin: Point::new(bridge.x + bridge.width, bridge.center().y),
            ..Transform::IDENTITY
        },
        opacity: 1.0,
        raster_scale: 1.0,
    });
    let hub = tokens.icon.size.lg;
    scene.push(
        Shape::new(from_corner(8.0, 8.0, hub, hub), Outline::Circle)
            .fill(Fill::Solid(Color::token(colors.neutral._700)))
            .shadow(BoxShadow::rim(
                Color::token(colors.neutral._950),
                tokens.dimension._2,
            )),
    );
    let drop = tokens.space.inset.sm;
    let drops = [
        (44.0, 40.0, colors.status.needs.mark),
        (58.0, 12.0, colors.neutral._150),
        (14.0, 54.0, colors.status.done.mark),
    ];
    for (right, bottom, color) in drops {
        scene.push(
            Shape::new(from_corner(right, bottom, drop, drop), Outline::Circle)
                .fill(Fill::Solid(Color::token(color))),
        );
    }
    scene
}

fn jelly_tile(tokens: &Tokens) -> DesignTile {
    let mut tile = DesignTile::new(jelly_orbit());
    tile.set_preview(jelly_preview(tokens));
    tile
}

fn tiles(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(182.0, 200.0));
    let start = sheet.start;
    for input in INPUTS {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let id = kit.add(jelly_tile(sheet.tokens));
        let rect = sheet.place(&mut kit, id, origin);
        apply(&mut kit, id, 0, rect, input, start);
        sheet.finish(&[&kit]);
    }
    let outcomes = [
        (Status::Working, None),
        (
            Status::Error,
            Some(text::settings_design_preview_failed().to_owned()),
        ),
        (
            Status::Done,
            Some(text::settings_design_in_use().to_owned()),
        ),
    ];
    for (status, note) in outcomes {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let mut tile = jelly_tile(sheet.tokens);
        tile.set_note(note);
        let id = kit.add(tile);
        kit.set_status(id, status, start);
        sheet.place(&mut kit, id, origin);
        sheet.finish(&[&kit]);
    }
    sheet.draw(name);
}

/// A line of caption text at `at`, wrapped to `width`, in `color`.
fn caption(sheet: &Sheet, value: &str, color: Color, at: Point, width: f32) -> TextBlock {
    TextBlock {
        text: value.to_owned(),
        style: sheet.tokens.type_.caption.md,
        color,
        origin: at,
        width: Some(width),
        align: Align::Start,
    }
}

/// What fills a game row's open panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Panel {
    None,
    Step(Status),
    Settings,
}

/// One game row in its own window: `input` on the row, its switch in the room it leaves, and
/// the panel's contents laid out inside it.
fn game_cell(sheet: &mut Sheet, row: GameRow, status: Status, input: Input, panel: Panel) {
    let start = sheet.start;
    let tokens = sheet.tokens;
    let look = Look::new(tokens, Motion::Full);
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let id = kit.add(row);
    kit.set_status(id, status, start);
    let with_switch = status != Status::Disabled;
    let switch = with_switch.then(|| {
        let switch = kit.add(Switch::unlabeled(
            text::settings_games_show_inside("Hades"),
            true,
        ));
        let size = kit.measure(switch, &mut sheet.renderer);
        kit.control_mut::<GameRow>(id)
            .expect("a row")
            .set_action(Some(size));
        switch
    });
    let fg = Color::token(tokens.color.fg.default);
    let muted = Color::token(tokens.color.fg.muted);
    let gap = tokens.space.stack.xs;
    let line = caption_size(sheet, "Hades").height;
    let row_height = tokens.size.control.default;
    let mut lines: Vec<(String, Color, f32, Column)> = Vec::new();
    let mut placed: Vec<(Id, f32, Column)> = Vec::new();
    let mut height = 0.0;
    match panel {
        Panel::None => {}
        Panel::Step(Status::Working) => {
            let lead = text::games_step_launch_option("Hades");
            lines.push((lead, fg, height, Column::Full));
            height += line + gap;
            let copy = kit.add(CopyField::new("codehud-launch %command%").on_panel());
            placed.push((copy, height, Column::Full));
            height += kit.measure(copy, &mut sheet.renderer).height + gap;
            lines.push((text::games_step_where("Hades"), muted, height, Column::Full));
            height += line + gap;
            let check = kit.add(StepCheck::new(text::games_check_waiting("Hades")));
            start_working(&mut kit, check, start);
            placed.push((check, height, Column::Full));
            height += kit.measure(check, &mut sheet.renderer).height;
        }
        Panel::Step(_) => {
            let check = kit.add(StepCheck::new(text::games_check_failed("Hades")));
            kit.set_status(check, Status::Error, start);
            placed.push((check, 0.0, Column::Full));
            height += 2.0 * line;
        }
        Panel::Settings => {
            let step = row_height + tokens.space.gap.xs;
            let corner = kit.add(corner_select(0));
            let label = text::settings_games_corner().to_owned();
            lines.push((label, fg, height, Column::Label));
            placed.push((corner, height, Column::Value));
            height += step;
            let opener = format!("{} R3", text::settings_controls_hold());
            let defaults = [
                (text::settings_games_size(), size_value(100)),
                (text::settings_games_opener(), opener),
            ];
            for (label, value) in defaults {
                lines.push((label.to_owned(), fg, height, Column::Label));
                let default = text::settings_games_default(&value);
                lines.push((default, muted, height, Column::Value));
                height += step;
            }
            let quiet = kit.add(Switch::unlabeled(text::settings_games_quiet(), false));
            let label = text::settings_games_quiet().to_owned();
            lines.push((label, fg, height, Column::Label));
            placed.push((quiet, height, Column::Value));
            height += step;
            let label = text::settings_games_backup_kind().to_owned();
            lines.push((label, fg, height, Column::Label));
            let backup = text::settings_games_default(text::games_backup_kind_auto());
            lines.push((backup, muted, height, Column::Value));
            height += step;
            let reset = kit.add(
                Button::new(text::settings_games_use_defaults(), ButtonKind::Secondary).on_banner(),
            );
            placed.push((reset, height, Column::Label));
            height += row_height;
        }
    }
    if panel != Panel::None {
        kit.control_mut::<GameRow>(id)
            .expect("a row")
            .set_panel(Some(height + 2.0 * tokens.space.inset.sm));
    }
    sheet.place(&mut kit, id, origin);
    if let Some(switch) = switch {
        let slot = kit
            .control::<GameRow>(id)
            .expect("a row")
            .action_rect()
            .expect("room for the switch");
        kit.place(switch, slot, &mut sheet.renderer);
    }
    let content = kit
        .control::<GameRow>(id)
        .expect("a row")
        .panel_content(&look);
    let mut over = Vec::new();
    if let Some(content) = content {
        let settings = panel == Panel::Settings;
        let label_width = lines
            .iter()
            .filter(|(_, _, _, column)| *column == Column::Label)
            .map(|(value, _, _, _)| caption_size(sheet, value).width)
            .fold(0.0, f32::max);
        let value_x = content.x + label_width + tokens.space.gap.md;
        let x_of = |column: Column| {
            if column == Column::Value {
                value_x
            } else {
                content.x
            }
        };
        let top_of = |top: f32, height: f32| {
            if settings {
                content.y + top + (row_height - height) / 2.0
            } else {
                content.y + top
            }
        };
        for (value, color, top, column) in lines {
            let x = x_of(column);
            let at = Point::new(x, top_of(top, line));
            over.push(caption(
                sheet,
                &value,
                color,
                at,
                content.x + content.width - x,
            ));
        }
        for (control, top, column) in placed {
            let size = kit.measure(control, &mut sheet.renderer);
            let width = if settings { size.width } else { content.width };
            kit.place(
                control,
                Rect::new(x_of(column), top_of(top, size.height), width, size.height),
                &mut sheet.renderer,
            );
        }
    }
    let row_rect = kit.control::<GameRow>(id).expect("a row").parts()[0];
    apply(&mut kit, id, 0, row_rect, input, start);
    sheet.finish_over(&[&kit], over);
}

/// Where a line or a control goes in an open panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    /// The panel's whole width, a step's lines.
    Full,
    /// The settings' label column.
    Label,
    /// The settings' value column.
    Value,
}

/// The size `value` takes as one caption line.
fn caption_size(sheet: &mut Sheet, value: &str) -> Size {
    sheet.renderer.measure_text(
        &TextBlock {
            text: value.to_owned(),
            style: sheet.tokens.type_.caption.md,
            color: Color::TRANSPARENT,
            origin: Point::default(),
            width: None,
            align: Align::Start,
        },
        1.0,
    )
}

fn hades(detail: String, state: GameState) -> GameRow {
    GameRow::new("Hades", detail, GameIcon::Sample, state)
}

fn game_rows(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(432.0, 330.0));
    let in_front = || text::settings_games_in_front("Steam");
    for input in INPUTS {
        let row = hades(in_front(), GameState::Inside);
        game_cell(&mut sheet, row, Status::Ready, input, Panel::None);
    }
    let moonlight = GameRow::new(
        "Moonlight",
        text::games_reason_hardened(),
        GameIcon::Controller,
        GameState::CantDraw,
    );
    game_cell(
        &mut sheet,
        moonlight,
        Status::Disabled,
        Input::Rest,
        Panel::None,
    );
    for step in [Status::Working, Status::Error] {
        let row = hades("Steam".to_owned(), GameState::NeedsStep);
        game_cell(
            &mut sheet,
            row,
            Status::Ready,
            Input::Rest,
            Panel::Step(step),
        );
    }
    let row = hades(in_front(), GameState::Inside);
    game_cell(&mut sheet, row, Status::Ready, Input::Rest, Panel::Settings);
    sheet.draw(name);
}

/// The chips in a row that wraps, the two game icons, and the step check working, failed and
/// done.
fn game_parts(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(400.0, 96.0));
    let start = sheet.start;
    let tokens = sheet.tokens;
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let mut at = origin;
    let room = sheet.cell.width - 2.0 * PAD;
    for state in [
        GameState::Inside,
        GameState::Backup,
        GameState::AntiCheat,
        GameState::CantDraw,
        GameState::NeedsStep,
    ] {
        let id = kit.add(GameChip::new(state));
        let size = kit.measure(id, &mut sheet.renderer);
        if at.x + size.width > origin.x + room {
            at = Point::new(origin.x, at.y + size.height + tokens.space.gap.xs);
        }
        kit.place(
            id,
            Rect::new(at.x, at.y, size.width, size.height),
            &mut sheet.renderer,
        );
        at.x += size.width + tokens.space.gap.xs;
    }
    sheet.finish(&[&kit]);
    let mut kit = sheet.kit();
    let origin = sheet.origin();
    let mut x = origin.x;
    for icon in [GameIcon::Sample, GameIcon::Controller] {
        let id = kit.add(GameIconView::new(icon));
        let size = kit.measure(id, &mut sheet.renderer);
        kit.place(
            id,
            Rect::new(x, origin.y, size.width, size.height),
            &mut sheet.renderer,
        );
        x += size.width + tokens.space.inline.xs;
    }
    sheet.finish(&[&kit]);
    let checks = [
        (Status::Working, text::games_check_waiting("Hades")),
        (Status::Error, text::games_check_failed("Hades")),
        (Status::Done, text::games_check_done("Hades")),
    ];
    for (status, message) in checks {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let id = kit.add(StepCheck::new(message));
        start_working(&mut kit, id, start);
        kit.set_status(id, status, start);
        let size = kit.measure(id, &mut sheet.renderer);
        kit.place(
            id,
            Rect::new(origin.x, origin.y, room, size.height),
            &mut sheet.renderer,
        );
        sheet.finish(&[&kit]);
    }
    sheet.draw(name);
}

fn copy_fields(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(360.0, 88.0));
    let start = sheet.start;
    for input in INPUTS {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let id = kit.add(CopyField::new("codehud-launch %command%"));
        sheet.place(&mut kit, id, origin);
        let button = kit.control::<CopyField>(id).expect("a copy field").parts()[1];
        apply(&mut kit, id, 0, button, input, start);
        sheet.finish(&[&kit]);
    }
    let outcomes = [
        (
            Status::Error,
            Some(text::games_step_copy_failed().to_owned()),
        ),
        (Status::Done, None),
    ];
    for (status, note) in outcomes {
        let mut kit = sheet.kit();
        let origin = sheet.origin();
        let mut field = CopyField::new("codehud-launch %command%");
        if status == Status::Error {
            field.select_value();
        }
        field.set_note(note);
        let id = kit.add(field);
        kit.set_status(id, status, start);
        sheet.place(&mut kit, id, origin);
        sheet.finish(&[&kit]);
    }
    sheet.draw(name);
}

/// How a text field cell starts: where its text sits and what has happened to it.
enum Typing {
    Rest,
    PointerOver,
    Aimed,
    Focused,
    Selected(std::ops::Range<usize>),
    Composing {
        text: &'static str,
        converting: usize,
    },
}

/// One composer field `text` wide across the cell, on the HUD plate over the sheet's dark HUD
/// cell, put in `typing`. A cursor arrives half a blink before the frame, so the caret shows.
/// Paints the sheet's dark HUD cell behind the next cell; gives the cell's rectangle.
fn hud_cell(sheet: &mut Sheet) -> Rect {
    let origin = sheet.origin();
    let cell = Rect::new(
        origin.x - PAD,
        origin.y - PAD,
        sheet.cell.width,
        sheet.cell.height,
    );
    sheet.content.push(
        Shape::new(cell, Outline::Rounded { radius: 0.0 })
            .fill(Fill::Solid(Color::token(sheet.tokens.color.neutral._875))),
    );
    cell
}

/// Paints the sheet's `.plate` at `rect`: the plate color at the glass's opacity, its thin
/// inner ring and its rim.
fn hud_plate(sheet: &mut Sheet, rect: Rect) {
    let tokens = sheet.tokens;
    let radius = tokens.radius.container;
    let rim = tokens.hud.mark.rim;
    sheet.content.push(
        Shape::new(
            rect.grow(rim),
            Outline::Rounded {
                radius: radius + rim,
            },
        )
        .fill(Fill::None)
        .shadow(BoxShadow::ring(
            Color::token(tokens.hud.mark.rim_color),
            rim,
        )),
    );
    sheet.content.push(
        Shape::new(rect, Outline::Rounded { radius })
            .fill(Fill::Solid(
                Color::token(tokens.hud.plate.color).times(tokens.hud.glass.opacity),
            ))
            .shadow(BoxShadow::ring(
                Color::token(tokens.hud.glass.ring),
                tokens.border.width.thin,
            )),
    );
}

fn field_cell(sheet: &mut Sheet, text: &str, typing: Typing) {
    let tokens = sheet.tokens;
    let start = sheet.start;
    let arrived = start + AFTER / 2;
    let origin = sheet.origin();
    let cell = hud_cell(sheet);
    let plate = Color::token(tokens.hud.plate.color).times(tokens.hud.glass.opacity);
    sheet.content.push(
        Shape::new(
            cell.grow(-PAD / 2.0),
            Outline::Rounded {
                radius: tokens.radius.control,
            },
        )
        .fill(Fill::Solid(plate)),
    );
    let mut kit = sheet.kit();
    let mut field = TextField::new(text::composer_label(), Lines::Multi);
    field.set_text(text);
    let id = kit.add(field);
    let width = sheet.cell.width - 2.0 * PAD;
    let look = *kit.look();
    let height = kit.control::<TextField>(id).expect("a field").height_for(
        width,
        &look,
        &mut sheet.renderer,
    );
    let rect = Rect::new(origin.x, origin.y, width, height);
    kit.place(id, rect, &mut sheet.renderer);
    match typing {
        Typing::Rest => {}
        Typing::PointerOver => {
            kit.pointer(PointerEvent::Moved(rect.center()), start);
        }
        Typing::Aimed => kit.focus(id, Device::Controller, arrived),
        Typing::Focused => kit.focus(id, Device::Keyboard, arrived),
        Typing::Selected(range) => {
            kit.control_mut::<TextField>(id)
                .expect("a field")
                .select(range);
            kit.focus(id, Device::Keyboard, arrived);
        }
        Typing::Composing { text, converting } => {
            kit.focus(id, Device::Keyboard, arrived);
            let preedit = InputEvent::Preedit {
                text: text.to_owned(),
                cursor: Some((0, converting)),
            };
            kit.input(&preedit, &mut sheet.renderer, arrived);
        }
    }
    sheet.finish(&[&kit]);
}

/// The composer's field as the sheet's HUD rows draw it (D102-D106, D109): empty at rest,
/// pointed at, aimed and focused with the caret; then typed text, a selection, a
/// right-to-left line, a composition with its part being converted, and five lines with the
/// scroll bar.
fn text_fields(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(360.0, 176.0));
    let example = text::composer_example();
    for typing in [
        Typing::Rest,
        Typing::PointerOver,
        Typing::Aimed,
        Typing::Focused,
    ] {
        field_cell(&mut sheet, "", typing);
    }
    field_cell(&mut sheet, example, Typing::Rest);
    let kept = example.find("keep").expect("the example's middle");
    let store = example.find(" for").expect("the example's end");
    field_cell(&mut sheet, example, Typing::Selected(kept..store));
    let zwnj = char::from_u32(0x200C).expect("the zero-width non-joiner");
    let persian = format!("باید بدانیم این روی Redis اجرا می{zwnj}شود.");
    field_cell(&mut sheet, &persian, Typing::Rest);
    field_cell(
        &mut sheet,
        "",
        Typing::Composing {
            text: "keep the store",
            converting: "keep the".len(),
        },
    );
    let long = format!("{example}. ").repeat(5);
    field_cell(&mut sheet, long.trim_end(), Typing::PointerOver);
    sheet.draw(name);
}

/// What a composer cell shows, in the sheet's "Other composer" row.
enum Composing {
    Rest,
    PointerOver,
    Aimed,
    Focused,
    Mic(Mic),
    Done,
}

/// One composer 250 px wide (the sheet's), its field, its Say it chip and, with text, Send
/// reply, on the HUD plate, put in `composing`.
fn composer_cell(sheet: &mut Sheet, composing: Composing) {
    let start = sheet.start;
    let arrived = start + AFTER / 2;
    let origin = sheet.origin();
    hud_cell(sheet);
    let weight = DESIGNS[DesignId::DEFAULT as usize].icon_weight;
    let mic = match composing {
        Composing::Mic(mic) => mic,
        _ => Mic::Ready,
    };
    let mut kit = sheet.kit();
    let mut frame = Composer::new(weight);
    frame.set_mic(mic);
    let frame = kit.add(frame);
    let mut field = TextField::new(text::composer_label(), Lines::Multi);
    if matches!(composing, Composing::Done) {
        field.set_text(text::composer_example());
    }
    let field = kit.add(field);
    let mut say = Chip::new(mic.chip_label()).icon(Icon::Microphone, weight);
    say.set_listening(mic == Mic::Listening);
    let say = kit.add(say);
    if !mic.chip_enabled() {
        kit.set_status(say, Status::Disabled, start);
    }
    let send = matches!(composing, Composing::Done)
        .then(|| kit.add(Chip::new(text::composer_send()).primary()));
    let look = *kit.look();
    let width = 250.0;
    let inner = Composer::inner_width(&look, width);
    let field_height = kit
        .control::<TextField>(field)
        .expect("a field")
        .height_for(inner, &look, &mut sheet.renderer);
    let say_size = kit.measure(say, &mut sheet.renderer);
    let composer = kit.control_mut::<Composer>(frame).expect("a composer");
    composer.set_room(field_height, say_size.height);
    let height = composer.height_for(width, &look, &mut sheet.renderer);
    let rect = Rect::new(origin.x, origin.y, width, height);
    hud_plate(sheet, rect);
    kit.place(frame, rect, &mut sheet.renderer);
    let composer = kit.control::<Composer>(frame).expect("a composer");
    let (field_rect, chips) = (composer.field_rect(), composer.chips_origin());
    kit.place(field, field_rect, &mut sheet.renderer);
    let say_rect = Rect::new(chips.x, chips.y, say_size.width, say_size.height);
    kit.place(say, say_rect, &mut sheet.renderer);
    if let Some(send) = send {
        let size = kit.measure(send, &mut sheet.renderer);
        let x = say_rect.x + say_rect.width + look.tokens.space.inline.xs;
        kit.place(
            send,
            Rect::new(x, chips.y, size.width, size.height),
            &mut sheet.renderer,
        );
    }
    match composing {
        Composing::PointerOver => {
            kit.pointer(PointerEvent::Moved(field_rect.center()), start);
        }
        Composing::Aimed => kit.focus(field, Device::Controller, arrived),
        Composing::Focused => kit.focus(field, Device::Keyboard, arrived),
        _ => {}
    }
    sheet.finish(&[&kit]);
}

/// The Other composer in the sheet's columns (pressing acts on the chip, so no pressed cell):
/// default, pointer over, aimed and focused on its field, no microphone, listening, speech
/// missed and a typed reply; then the microphone not allowed (D107).
fn composers(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(282.0, 240.0));
    for composing in [
        Composing::Rest,
        Composing::PointerOver,
        Composing::Aimed,
        Composing::Focused,
        Composing::Mic(Mic::Missing),
        Composing::Mic(Mic::Listening),
        Composing::Mic(Mic::Missed),
        Composing::Done,
        Composing::Mic(Mic::Denied),
    ] {
        composer_cell(&mut sheet, composing);
    }
    sheet.draw(name);
}

/// The HUD chip in the HUD's states (the sheet's `.is-*` rules): Say it at rest, pointed at,
/// aimed, focused and pressed, disabled and listening; Send reply at rest and aimed.
fn chips(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(160.0, 72.0));
    let start = sheet.start;
    let weight = DESIGNS[DesignId::DEFAULT as usize].icon_weight;
    let say = || Chip::new(text::composer_say_it()).icon(Icon::Microphone, weight);
    let mut cells: Vec<(Chip, Input, Status)> = INPUTS
        .into_iter()
        .map(|input| (say(), input, Status::Ready))
        .collect();
    cells.push((say(), Input::Rest, Status::Disabled));
    let mut listening = Chip::new(text::composer_listening()).icon(Icon::Microphone, weight);
    listening.set_listening(true);
    cells.push((listening, Input::Rest, Status::Ready));
    let send = || Chip::new(text::composer_send()).primary();
    cells.push((send(), Input::Rest, Status::Ready));
    cells.push((send(), Input::Aimed, Status::Ready));
    for (chip, input, status) in cells {
        let origin = sheet.origin();
        hud_cell(&mut sheet);
        let mut kit = sheet.kit();
        let id = kit.add(chip);
        kit.set_status(id, status, start);
        let rect = sheet.place(&mut kit, id, origin);
        apply(&mut kit, id, 0, rect, input, start);
        sheet.finish(&[&kit]);
    }
    sheet.draw(name);
}

#[test]
fn test_golden_text_fields() {
    text_fields(Theme::Dark, "text-field-dark");
}

#[test]
fn test_golden_composers() {
    composers(Theme::Dark, "composer-dark");
}

/// The HUD at rest's parts (D119-D125) over the sheet's dark HUD cell: the badge with no chats,
/// with chats and with the offline mark; the ticker's needs-you, terminal, done and offline
/// lines and one too long for its cell; the empty card at Comfortable and at Compact.
fn rest_parts(theme: Theme, name: &str) {
    let mut sheet = Sheet::new(theme, Size::new(520.0, 136.0));
    let start = sheet.start;
    let plate = HudPlate::new(DesignId::DEFAULT, true);
    let look = Look::new(sheet.tokens, Motion::Full);
    let badges = [
        (BadgeCounts::default(), false),
        (
            BadgeCounts {
                needs: 1,
                running: 2,
                done: 1,
            },
            false,
        ),
        (
            BadgeCounts {
                needs: 1,
                running: 2,
                done: 0,
            },
            true,
        ),
    ];
    for (counts, lost) in badges {
        let origin = sheet.origin();
        hud_cell(&mut sheet);
        let mut kit = sheet.kit();
        let mut badge = Badge::new(plate);
        badge.set_counts(counts);
        badge.set_lost(lost);
        let id = kit.add(badge);
        sheet.place(&mut kit, id, origin);
        sheet.finish(&[&kit]);
    }
    let asked = || LineKind::Needs {
        session: SessionId::new("api-server"),
        question: QuestionId::new(1),
    };
    let long = "pnpm add jose @types/node typescript vite vitest eslint prettier zod";
    let lines = [
        (
            asked(),
            text::ticker_needs("api-server", "Which store should the rate limiter use?"),
        ),
        (asked(), text::ticker_terminal("web-app")),
        (
            LineKind::Done {
                session: SessionId::new("docs"),
            },
            text::ticker_done("docs"),
        ),
        (LineKind::Offline, text::ticker_offline().to_owned()),
        (
            asked(),
            text::ticker_needs("api-server", &text::permission_question(long)),
        ),
    ];
    for (kind, words) in lines {
        let origin = sheet.origin();
        hud_cell(&mut sheet);
        let mut kit = sheet.kit();
        let mut ticker = Ticker::new(plate);
        ticker.show(TickerLine { kind, text: words }, &look, start);
        let id = kit.add(ticker);
        let size = kit.measure(id, &mut sheet.renderer);
        let width = size.width.min(sheet.cell.width - 2.0 * PAD);
        let rect = Rect::new(origin.x, origin.y, width, size.height);
        kit.place(id, rect, &mut sheet.renderer);
        sheet.finish(&[&kit]);
    }
    for density in [Density::Comfortable, Density::Compact] {
        let origin = sheet.origin();
        hud_cell(&mut sheet);
        let mut kit = sheet.kit();
        let id = kit.add(EmptyCard::new(plate, density));
        sheet.place(&mut kit, id, origin);
        sheet.finish(&[&kit]);
    }
    sheet.draw(name);
}

#[test]
fn test_golden_chips() {
    chips(Theme::Dark, "chip-dark");
}

#[test]
fn test_golden_rest_parts() {
    rest_parts(Theme::Dark, "rest-parts-dark");
}

#[test]
fn test_golden_tiles() {
    tiles(Theme::Light, "tile-light");
    tiles(Theme::Dark, "tile-dark");
}

#[test]
fn test_golden_game_rows() {
    game_rows(Theme::Light, "game-row-light");
    game_rows(Theme::Dark, "game-row-dark");
}

#[test]
fn test_golden_game_parts() {
    game_parts(Theme::Light, "game-parts-light");
    game_parts(Theme::Dark, "game-parts-dark");
}

#[test]
fn test_golden_copy_fields() {
    copy_fields(Theme::Light, "copy-light");
    copy_fields(Theme::Dark, "copy-dark");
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
