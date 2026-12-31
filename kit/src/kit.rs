use std::time::Instant;

use accesskit::{Action, ActionRequest, Affine, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use codehud_core::InputEvent;
use codehud_render::{Curve, MeasureText, Point, Rect, Scene, Size, Transition};

use crate::{
    control::{Control, Outcome, Paint, contains},
    input::{Device, Direction, Nav, Navigator, PointerEvent},
    look::Look,
    state::{State, Status, Visual},
};

/// A control held by a [`Kit`], in the order it was added (its place in focus order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(usize);

/// What happened to a window's controls, for their owner to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Event {
    /// A control was used: a button pressed, a sidebar item picked.
    Activated(Id),
    /// A control's value changed: a switch turned, a segment picked.
    Changed(Id),
    /// Escape or the back button.
    Back,
}

/// Where the cursor is: a control and one of its parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Spot {
    index: usize,
    part: usize,
}

/// A press waiting for its release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Press {
    spot: Spot,
    by_pointer: bool,
}

struct Entry {
    control: Box<dyn Control>,
    scales: Vec<Transition>,
    working_since: Instant,
}

/// The controls of one window: their focus order (the order they were added), the one cursor,
/// the pointer, presses, scale springs and the AccessKit tree. The cursor shows as aimed after
/// a controller, as focused after a key, and not at all after the pointer.
pub struct Kit {
    look: Look,
    entries: Vec<Entry>,
    navigator: Navigator,
    device: Device,
    cursor: Option<Spot>,
    hovered: Option<Spot>,
    pressed: Option<Press>,
}

impl std::fmt::Debug for Kit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kit")
            .field("controls", &self.entries.len())
            .field("device", &self.device)
            .field("cursor", &self.cursor)
            .field("hovered", &self.hovered)
            .field("pressed", &self.pressed)
            .finish_non_exhaustive()
    }
}

impl Kit {
    /// An empty window drawn with `look`.
    #[must_use]
    pub fn new(look: Look) -> Self {
        Self {
            look,
            entries: Vec::new(),
            navigator: Navigator::new(look),
            device: Device::default(),
            cursor: None,
            hovered: None,
            pressed: None,
        }
    }

    /// The window's look.
    #[must_use]
    pub fn look(&self) -> &Look {
        &self.look
    }

    /// Adds `control` after the others in focus order.
    pub fn add(&mut self, control: impl Control) -> Id {
        let now = Instant::now();
        let parts = control.parts().len().max(1);
        self.entries.push(Entry {
            control: Box::new(control),
            scales: vec![Transition::at_rest(1.0, now); parts],
            working_since: now,
        });
        Id(self.entries.len() - 1)
    }

    /// The control `id` as its own type.
    #[must_use]
    pub fn control<T: Control>(&self, id: Id) -> Option<&T> {
        self.entries.get(id.0)?.control.as_any().downcast_ref()
    }

    /// The control `id` as its own type, to change its value or label.
    pub fn control_mut<T: Control>(&mut self, id: Id) -> Option<&mut T> {
        self.entries
            .get_mut(id.0)?
            .control
            .as_any_mut()
            .downcast_mut()
    }

    /// The size control `id` takes at rest.
    pub fn measure(&self, id: Id, text: &mut dyn MeasureText) -> Size {
        self.entries
            .get(id.0)
            .map(|entry| entry.control.measure(&self.look, text))
            .unwrap_or_default()
    }

    /// Lays control `id` out in `rect`.
    pub fn place(&mut self, id: Id, rect: Rect, text: &mut dyn MeasureText) {
        let now = Instant::now();
        let look = self.look;
        if let Some(entry) = self.entries.get_mut(id.0) {
            entry.control.place(rect, &look, text);
            let parts = entry.control.parts().len().max(1);
            entry.scales.resize(parts, Transition::at_rest(1.0, now));
        }
    }

    /// Sets what the owner says about control `id`. A control that stops taking input loses
    /// its press.
    pub fn set_status(&mut self, id: Id, status: Status, now: Instant) {
        let Some(entry) = self.entries.get_mut(id.0) else {
            return;
        };
        if status == Status::Working && entry.control.status() != Status::Working {
            entry.working_since = now;
        }
        entry.control.set_status(status);
        if !status.takes_input() && self.pressed.is_some_and(|press| press.spot.index == id.0) {
            self.pressed = None;
        }
        self.update_scales(now);
    }

    /// Puts the cursor on control `id` (a dialog's safe button, D059), shown as `device` last
    /// moved it.
    pub fn focus(&mut self, id: Id, device: Device, now: Instant) {
        if let Some(entry) = self.entries.get(id.0) {
            self.cursor = Some(Spot {
                index: id.0,
                part: entry.control.entry_part(),
            });
            self.device = device;
            self.pressed = None;
            self.update_scales(now);
        }
    }

    /// The control and part the cursor is on.
    #[must_use]
    pub fn cursor(&self) -> Option<(Id, usize)> {
        self.cursor.map(|spot| (Id(spot.index), spot.part))
    }

    /// The kind of device that moved the cursor last.
    #[must_use]
    pub fn device(&self) -> Device {
        self.device
    }

    /// The state of control `id`'s `part`.
    #[must_use]
    pub fn visual(&self, id: Id, part: usize) -> Visual {
        let spot = Spot { index: id.0, part };
        let Some(entry) = self.entries.get(id.0) else {
            return Visual::default();
        };
        let status = entry.control.status();
        let live = status.takes_input();
        let on_cursor = self.cursor == Some(spot);
        Visual {
            status,
            pointer_over: live && self.hovered == Some(spot),
            pressed: live && self.pressed.is_some_and(|press| press.spot == spot),
            aimed: on_cursor && self.device == Device::Controller,
            focused: on_cursor && self.device == Device::Keyboard,
        }
    }

    /// The strongest state of control `id` across its parts.
    #[must_use]
    pub fn state(&self, id: Id) -> State {
        let parts = self.entries.get(id.0).map_or(1, |entry| entry.scales.len());
        let states: Vec<State> = (0..parts)
            .map(|part| self.visual(id, part).state())
            .collect();
        [
            State::Disabled,
            State::Working,
            State::Pressed,
            State::Aimed,
            State::Focused,
            State::PointerOver,
            State::Error,
            State::Done,
        ]
        .into_iter()
        .find(|state| states.contains(state))
        .unwrap_or(State::Default)
    }

    /// Handles pointer input.
    pub fn pointer(&mut self, event: PointerEvent, now: Instant) -> Vec<Event> {
        let mut events = Vec::new();
        match event {
            PointerEvent::Moved(point) => self.hovered = self.hit(point),
            PointerEvent::Left => self.hovered = None,
            PointerEvent::Down(point) => {
                self.hovered = self.hit(point);
                if let Some(spot) = self.hovered.filter(|spot| self.takes_input(*spot)) {
                    self.device = Device::Pointer;
                    self.cursor = Some(spot);
                    self.pressed = Some(Press {
                        spot,
                        by_pointer: true,
                    });
                }
            }
            PointerEvent::Up(point) => {
                self.hovered = self.hit(point);
                if let Some(press) = self.pressed.filter(|press| press.by_pointer) {
                    self.pressed = None;
                    if self.hovered == Some(press.spot) {
                        self.activate(press.spot, &mut events);
                    }
                }
            }
        }
        self.update_scales(now);
        events
    }

    /// Handles a key or controller event.
    pub fn input(&mut self, event: &InputEvent, now: Instant) -> Vec<Event> {
        let mut events = Vec::new();
        if let Some((device, nav)) = self.navigator.handle(event, now) {
            self.device = device;
            self.navigate(nav, &mut events);
        }
        self.update_scales(now);
        events
    }

    /// Runs what is due by `now`: a held D-pad or stick stepping again.
    pub fn tick(&mut self, now: Instant) -> Vec<Event> {
        let mut events = Vec::new();
        if let Some(nav) = self.navigator.tick(now) {
            self.navigate(nav, &mut events);
            self.update_scales(now);
        }
        events
    }

    /// When [`Self::tick`] next has something to do.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        self.navigator.next_deadline()
    }

    /// Whether a frame drawn at `now` differs from the last one: a scale on its way, or a
    /// spinner turning.
    #[must_use]
    pub fn animating(&self, now: Instant) -> bool {
        let spinning = !self.look.spin.is_zero();
        self.entries.iter().any(|entry| {
            (spinning && entry.control.status() == Status::Working)
                || entry.scales.iter().any(|scale| !scale.is_done(now))
        })
    }

    /// Draws every control into `scene` at `now`.
    pub fn paint(&self, scene: &mut Scene, now: Instant) {
        for (index, entry) in self.entries.iter().enumerate() {
            let visuals: Vec<Visual> = (0..entry.scales.len())
                .map(|part| self.visual(Id(index), part))
                .collect();
            let scales: Vec<f32> = entry.scales.iter().map(|scale| scale.value(now)).collect();
            let paint = Paint {
                look: &self.look,
                now,
                visuals: &visuals,
                scales: &scales,
                working_since: entry.working_since,
            };
            entry.control.paint(scene, &paint);
        }
    }

    /// The window's AccessKit tree: a root holding every control in focus order, with the
    /// cursor as the focus. Bounds are logical px; `scale` maps them to the window's
    /// physical px.
    #[must_use]
    pub fn accessibility(&self, scale: f64) -> TreeUpdate {
        let now = Instant::now();
        let root = NodeId(0);
        let mut nodes = Vec::new();
        let mut children = Vec::new();
        for (index, entry) in self.entries.iter().enumerate() {
            let parts = entry.scales.len();
            let id = control_node(index);
            let part_ids: Vec<NodeId> = if parts > 1 {
                (0..parts).map(|part| part_node(index, part)).collect()
            } else {
                Vec::new()
            };
            let visuals: Vec<Visual> = (0..parts)
                .map(|part| self.visual(Id(index), part))
                .collect();
            let scales = vec![1.0; parts];
            let paint = Paint {
                look: &self.look,
                now,
                visuals: &visuals,
                scales: &scales,
                working_since: entry.working_since,
            };
            nodes.extend(entry.control.nodes(id, &part_ids, &paint));
            children.push(id);
        }
        let mut window = Node::new(Role::Window);
        window.set_children(children);
        window.set_transform(Affine::scale(scale));
        nodes.insert(0, (root, window));
        let focus = self.cursor.map_or(root, |spot| self.spot_node(spot));
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(root)),
            tree_id: TreeId::ROOT,
            focus,
        }
    }

    /// Acts on an AccessKit request: a click uses the control, a focus moves the cursor.
    pub fn action(&mut self, request: &ActionRequest, now: Instant) -> Vec<Event> {
        let mut events = Vec::new();
        let Some(spot) = self.node_spot(request.target_node) else {
            return events;
        };
        match request.action {
            Action::Click if self.takes_input(spot) => self.activate(spot, &mut events),
            Action::Focus => {
                self.cursor = Some(spot);
                self.pressed = None;
            }
            _ => {}
        }
        self.update_scales(now);
        events
    }

    fn navigate(&mut self, nav: Nav, events: &mut Vec<Event>) {
        match nav {
            Nav::Next => self.move_to_control(1),
            Nav::Previous => self.move_to_control(-1),
            Nav::Step(direction) => self.step(direction),
            Nav::Press => {
                self.pressed = self
                    .cursor
                    .filter(|spot| self.takes_input(*spot))
                    .map(|spot| Press {
                        spot,
                        by_pointer: false,
                    });
            }
            Nav::Release => {
                if let Some(press) = self.pressed.filter(|press| !press.by_pointer) {
                    self.pressed = None;
                    if self.cursor == Some(press.spot) {
                        self.activate(press.spot, events);
                    }
                }
            }
            Nav::Back => events.push(Event::Back),
        }
    }

    fn step(&mut self, direction: Direction) {
        let Some(spot) = self.cursor else {
            self.move_to_control(1);
            return;
        };
        let parts = self.entries[spot.index].scales.len();
        let within = match direction {
            Direction::Left => spot.part.checked_sub(1),
            Direction::Right => Some(spot.part + 1).filter(|part| *part < parts),
            Direction::Up | Direction::Down => None,
        };
        if let Some(part) = within {
            self.cursor = Some(Spot { part, ..spot });
            self.pressed = None;
            return;
        }
        match direction {
            Direction::Left | Direction::Up => self.move_to_control(-1),
            Direction::Right | Direction::Down => self.move_to_control(1),
        }
    }

    /// Moves the cursor `by` controls along focus order, wrapping; from nowhere, forward lands
    /// on the first and back on the last.
    fn move_to_control(&mut self, by: isize) {
        let count = self.entries.len();
        if count == 0 {
            return;
        }
        let index = match self.cursor {
            Some(spot) => (spot.index as isize + by).rem_euclid(count as isize) as usize,
            None if by >= 0 => 0,
            None => count - 1,
        };
        self.cursor = Some(Spot {
            index,
            part: self.entries[index].control.entry_part(),
        });
        self.pressed = None;
    }

    fn activate(&mut self, spot: Spot, events: &mut Vec<Event>) {
        let id = Id(spot.index);
        match self.entries[spot.index].control.activate(spot.part) {
            Outcome::Acted => events.push(Event::Activated(id)),
            Outcome::Changed => events.push(Event::Changed(id)),
            Outcome::Unchanged => {}
        }
    }

    fn takes_input(&self, spot: Spot) -> bool {
        self.entries
            .get(spot.index)
            .is_some_and(|entry| entry.control.status().takes_input())
    }

    /// The topmost part under `point`: later controls draw over earlier ones.
    fn hit(&self, point: Point) -> Option<Spot> {
        self.entries
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, entry)| {
                entry
                    .control
                    .parts()
                    .iter()
                    .position(|rect| contains(*rect, point))
                    .map(|part| Spot { index, part })
            })
    }

    fn update_scales(&mut self, now: Instant) {
        let curve = if self.device == Device::Controller {
            self.look.spatial
        } else {
            Curve::Instant
        };
        for index in 0..self.entries.len() {
            let scales_press = self.entries[index].control.scales_when_pressed();
            for part in 0..self.entries[index].scales.len() {
                let visual = self.visual(Id(index), part);
                let target = if visual.pressed && scales_press {
                    self.look.press_scale
                } else if visual.aimed {
                    self.look.aim_scale
                } else {
                    1.0
                };
                let scale = &mut self.entries[index].scales[part];
                if (scale.target() - target).abs() > f32::EPSILON {
                    *scale = scale.retarget(target, curve, now);
                }
            }
        }
    }

    fn spot_node(&self, spot: Spot) -> NodeId {
        if self.entries[spot.index].scales.len() > 1 {
            part_node(spot.index, spot.part)
        } else {
            control_node(spot.index)
        }
    }

    fn node_spot(&self, node: NodeId) -> Option<Spot> {
        let index = usize::try_from(node.0 >> 8).ok()?.checked_sub(1)?;
        let entry = self.entries.get(index)?;
        let part = match node.0 & 0xff {
            0 => entry.control.entry_part(),
            low => usize::try_from(low - 1).ok()?,
        };
        (part < entry.scales.len()).then_some(Spot { index, part })
    }
}

fn control_node(index: usize) -> NodeId {
    NodeId((index as u64 + 1) << 8)
}

fn part_node(index: usize, part: usize) -> NodeId {
    NodeId(control_node(index).0 + 1 + part as u64)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use accesskit::Toggled;
    use codehud_core::{
        DeviceId, Key, KeyInput, Modifiers, PadButton,
        theme::{DesignId, Theme, text, tokens},
    };
    use codehud_render::{Icon, Motion, TextMeasure, TextOptions};

    use super::*;
    use crate::{Button, ButtonKind, Segmented, SidebarItem, Switch};

    struct Window {
        kit: Kit,
        button: Id,
        switch: Id,
        segmented: Id,
        sidebar: Id,
    }

    /// A button, a switch, a segmented control and a sidebar item in a column, in that focus
    /// order.
    fn window() -> Window {
        let tokens = tokens(Theme::Light, DesignId::DEFAULT);
        let mut measure =
            TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false));
        let mut kit = Kit::new(Look::new(tokens, Motion::Full));
        let button = kit.add(Button::new(text::setup_apply(), ButtonKind::Primary));
        let switch = kit.add(Switch::new(text::settings_solid_label(), false));
        let segmented = kit.add(Segmented::new(
            text::settings_density_label(),
            vec![
                text::settings_density_comfortable().to_owned(),
                text::settings_density_compact().to_owned(),
            ],
            0,
        ));
        let sidebar = kit.add(SidebarItem::new(text::settings_nav_design(), Icon::Gear));
        let mut top = 0.0;
        for id in [button, switch, segmented, sidebar] {
            let size = kit.measure(id, &mut measure);
            kit.place(
                id,
                Rect::new(0.0, top, size.width, size.height),
                &mut measure,
            );
            top += size.height + 16.0;
        }
        Window {
            kit,
            button,
            switch,
            segmented,
            sidebar,
        }
    }

    fn key(key: Key, down: bool) -> InputEvent {
        InputEvent::Key(KeyInput {
            key: Some(key),
            down,
            repeat: false,
            modifiers: Modifiers::default(),
            text: None,
        })
    }

    fn shift_tab() -> InputEvent {
        InputEvent::Key(KeyInput {
            key: Some(Key::Tab),
            down: true,
            repeat: false,
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            text: None,
        })
    }

    fn pad(button: PadButton, down: bool) -> InputEvent {
        InputEvent::PadButton {
            device: DeviceId(1),
            button,
            down,
        }
    }

    fn center(kit: &Kit, id: Id) -> Point {
        kit.entries[id.0].control.rect().center()
    }

    #[test]
    fn test_tab_follows_the_order_controls_were_added_and_wraps() {
        let mut w = window();
        let now = Instant::now();
        let mut order = Vec::new();

        for _ in 0..5 {
            w.kit.input(&key(Key::Tab, true), now);
            order.push(w.kit.cursor().map(|(id, _)| id));
        }
        w.kit.input(&shift_tab(), now);

        assert_eq!(
            order,
            [w.button, w.switch, w.segmented, w.sidebar, w.button].map(Some)
        );
        assert_eq!(w.kit.cursor().map(|(id, _)| id), Some(w.sidebar));
    }

    #[test]
    fn test_the_cursor_shows_aimed_after_a_controller_and_focused_after_a_key() {
        let mut w = window();
        let now = Instant::now();

        w.kit.input(&pad(PadButton::DpadDown, true), now);
        let aimed = w.kit.state(w.button);
        w.kit.input(&key(Key::Tab, true), now);
        let focused = w.kit.state(w.switch);
        let before = w.kit.state(w.button);

        assert_eq!(aimed, State::Aimed);
        assert_eq!(focused, State::Focused);
        assert_eq!(before, State::Default);
    }

    #[test]
    fn test_a_click_shows_no_cursor_and_acts_only_when_released_on_its_control() {
        let mut w = window();
        let now = Instant::now();
        let on_button = center(&w.kit, w.button);
        let on_switch = center(&w.kit, w.switch);

        w.kit.pointer(PointerEvent::Moved(on_button), now);
        let hovered = w.kit.state(w.button);
        w.kit.pointer(PointerEvent::Down(on_button), now);
        let pressed = w.kit.state(w.button);
        let moved_away = w.kit.pointer(PointerEvent::Up(on_switch), now);
        w.kit.pointer(PointerEvent::Down(on_button), now);
        let clicked = w.kit.pointer(PointerEvent::Up(on_button), now);

        assert_eq!(hovered, State::PointerOver);
        assert_eq!(pressed, State::Pressed);
        assert!(moved_away.is_empty());
        assert_eq!(clicked, vec![Event::Activated(w.button)]);
        assert_eq!(w.kit.state(w.button), State::PointerOver);
        assert_eq!(w.kit.device(), Device::Pointer);
    }

    #[test]
    fn test_disabled_and_working_controls_take_no_input_but_keep_the_cursor() {
        let mut w = window();
        let now = Instant::now();
        let on_button = center(&w.kit, w.button);
        w.kit.set_status(w.button, Status::Disabled, now);

        w.kit.pointer(PointerEvent::Down(on_button), now);
        let clicked = w.kit.pointer(PointerEvent::Up(on_button), now);
        w.kit.input(&key(Key::Tab, true), now);
        let on_disabled = w.kit.cursor().map(|(id, _)| id);
        w.kit.set_status(w.button, Status::Working, now);
        w.kit.input(&key(Key::Enter, true), now);
        let pressed = w.kit.visual(w.button, 0).pressed;
        let entered = w.kit.input(&key(Key::Enter, false), now);

        assert!(clicked.is_empty());
        assert_eq!(on_disabled, Some(w.button));
        assert!(!pressed);
        assert!(entered.is_empty());
        assert_eq!(w.kit.state(w.button), State::Working);
    }

    #[test]
    fn test_losing_input_cancels_a_press() {
        let mut w = window();
        let now = Instant::now();
        w.kit.input(&key(Key::Tab, true), now);
        w.kit.input(&key(Key::Space, true), now);

        w.kit.set_status(w.button, Status::Working, now);
        w.kit.set_status(w.button, Status::Ready, now);
        let released = w.kit.input(&key(Key::Space, false), now);

        assert!(released.is_empty());
    }

    #[test]
    fn test_return_or_the_confirm_button_turns_the_switch() {
        let mut w = window();
        let now = Instant::now();
        w.kit.input(&key(Key::Tab, true), now);
        w.kit.input(&key(Key::Tab, true), now);

        w.kit.input(&key(Key::Enter, true), now);
        let pressed = w.kit.state(w.switch);
        let by_key = w.kit.input(&key(Key::Enter, false), now);
        w.kit.input(&pad(PadButton::FaceBottom, true), now);
        let by_pad = w.kit.input(&pad(PadButton::FaceBottom, false), now);

        assert_eq!(pressed, State::Pressed);
        assert_eq!(by_key, vec![Event::Changed(w.switch)]);
        assert_eq!(by_pad, vec![Event::Changed(w.switch)]);
        let switch: &Switch = w.kit.control(w.switch).expect("a switch");
        assert!(!switch.is_on());
    }

    #[test]
    fn test_arrows_move_between_segments_and_picking_one_changes_the_value() {
        let mut w = window();
        let now = Instant::now();
        w.kit.focus(w.segmented, Device::Keyboard, now);
        let entered = w.kit.cursor();

        w.kit.input(&key(Key::Right, true), now);
        let moved = w.kit.cursor();
        let focused = w.kit.visual(w.segmented, 1).state();
        w.kit.input(&key(Key::Space, true), now);
        let picked = w.kit.input(&key(Key::Space, false), now);
        w.kit.input(&key(Key::Space, true), now);
        let again = w.kit.input(&key(Key::Space, false), now);
        w.kit.input(&key(Key::Right, true), now);
        let left_it = w.kit.cursor();

        assert_eq!(entered, Some((w.segmented, 0)));
        assert_eq!(moved, Some((w.segmented, 1)));
        assert_eq!(focused, State::Focused);
        assert_eq!(picked, vec![Event::Changed(w.segmented)]);
        assert!(again.is_empty());
        assert_eq!(left_it, Some((w.sidebar, 0)));
        let segmented: &Segmented = w.kit.control(w.segmented).expect("a segmented control");
        assert_eq!(segmented.selected(), 1);
    }

    #[test]
    fn test_a_held_dpad_keeps_stepping_through_the_controls() {
        let mut w = window();
        let start = Instant::now();

        w.kit.input(&pad(PadButton::DpadDown, true), start);
        w.kit.tick(start + Duration::from_millis(400));
        w.kit.tick(start + Duration::from_millis(520));
        let held = w.kit.cursor().map(|(id, _)| id);
        w.kit.input(
            &pad(PadButton::DpadDown, false),
            start + Duration::from_millis(600),
        );

        assert_eq!(held, Some(w.segmented));
        assert_eq!(w.kit.next_deadline(), None);
    }

    #[test]
    fn test_aiming_springs_the_scale_to_the_token_and_a_key_jumps() {
        let mut w = window();
        let start = Instant::now();
        let settle = w.kit.look().tokens.motion.spring.spatial.settle;

        w.kit.input(&pad(PadButton::DpadDown, true), start);
        let midway = w.kit.entries[w.button.0].scales[0].value(start);
        let settled = w.kit.entries[w.button.0].scales[0].value(start + settle);
        w.kit.input(&key(Key::Tab, true), start + settle);
        let keyed = w.kit.entries[w.button.0].scales[0].value(start + settle);

        assert!((midway - 1.0).abs() < 1e-4);
        assert!((settled - 1.04).abs() < 1e-3);
        assert!((keyed - 1.0).abs() < 1e-4);
    }

    #[test]
    fn test_accessibility_gives_each_control_its_role_name_and_state() {
        let mut w = window();
        let now = Instant::now();
        w.kit.set_status(w.button, Status::Disabled, now);
        w.kit
            .control_mut::<Button>(w.button)
            .expect("a button")
            .set_note(Some(text::setup_apply_disabled().to_owned()));
        w.kit.set_status(w.sidebar, Status::Done, now);
        w.kit.focus(w.segmented, Device::Keyboard, now);

        let tree = w.kit.accessibility(2.0);
        let node = |id: NodeId| {
            tree.nodes
                .iter()
                .find(|(node_id, _)| *node_id == id)
                .map(|(_, node)| node.clone())
                .expect("the node")
        };
        let button = node(control_node(w.button.0));
        let switch = node(control_node(w.switch.0));
        let group = node(control_node(w.segmented.0));
        let compact = node(part_node(w.segmented.0, 1));
        let comfortable = node(part_node(w.segmented.0, 0));
        let sidebar = node(control_node(w.sidebar.0));

        assert_eq!(node(NodeId(0)).role(), Role::Window);
        assert_eq!(node(NodeId(0)).children().len(), 4);
        assert_eq!(button.role(), Role::Button);
        assert_eq!(button.label(), Some(text::setup_apply()));
        assert!(button.is_disabled());
        assert_eq!(button.description(), Some(text::setup_apply_disabled()));
        assert_eq!(switch.role(), Role::Switch);
        assert_eq!(switch.toggled(), Some(Toggled::False));
        assert_eq!(group.role(), Role::RadioGroup);
        assert_eq!(group.label(), Some(text::settings_density_label()));
        assert_eq!(compact.role(), Role::RadioButton);
        assert_eq!(compact.toggled(), Some(Toggled::False));
        assert_eq!(comfortable.toggled(), Some(Toggled::True));
        assert_eq!(sidebar.role(), Role::Tab);
        assert!(sidebar.is_selected().unwrap_or(false));
        assert_eq!(tree.focus, part_node(w.segmented.0, 0));
    }

    #[test]
    fn test_accessibility_actions_click_and_focus() {
        let mut w = window();
        let now = Instant::now();
        let request = |node: NodeId, action: Action| ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: node,
            data: None,
        };

        let clicked = w
            .kit
            .action(&request(control_node(w.switch.0), Action::Click), now);
        w.kit
            .action(&request(part_node(w.segmented.0, 1), Action::Focus), now);

        assert_eq!(clicked, vec![Event::Changed(w.switch)]);
        assert_eq!(w.kit.cursor(), Some((w.segmented, 1)));
    }
}
