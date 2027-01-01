use std::time::Instant;

use accesskit::{Action, ActionRequest, Affine, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use codehud_core::InputEvent;
use codehud_render::{Curve, Layer, MeasureText, Point, Rect, Scene, Size, Transform, Transition};

use crate::{
    control::{Control, Editing, Nudge, Outcome, Paint, access_rect, contains, outline_reach},
    editing::{Clipboard, MemoryClipboard},
    input::{Click, Device, Direction, Nav, Navigator, PointerEvent},
    keymap::Keymap,
    look::Look,
    pane::Pane,
    state::{State, Status, Visual},
};

/// A control held by a [`Kit`], in the order it was added (its place in focus order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(usize);

/// A scrolling area of a [`Kit`]'s window (D113), holding the controls added into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PaneId(usize);

/// What happened to a window's controls, for their owner to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Event {
    /// A control was used: a button pressed, a sidebar item picked.
    Activated(Id),
    /// A control's value changed: a switch turned, a segment picked, a key captured.
    Changed(Id),
    /// A control opened: a select's list, or a remap field waiting for a key or button.
    Opened(Id),
    /// An open control closed without a change.
    Closed(Id),
    /// Escape or the back button, with nothing open.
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
    shown: bool,
    pane: Option<usize>,
    description: Option<String>,
}

/// The controls of one window: their focus order (the order they were added), the one cursor,
/// the pointer, presses, scale springs, scrolling panes and the AccessKit tree. The cursor
/// shows as aimed after a controller, as focused after a key, and not at all after the
/// pointer. Hidden controls are neither drawn, reached nor read.
pub struct Kit {
    look: Look,
    entries: Vec<Entry>,
    panes: Vec<Pane>,
    navigator: Navigator,
    device: Device,
    cursor: Option<Spot>,
    hovered: Option<Spot>,
    pressed: Option<Press>,
    grabbed: Option<usize>,
    grabbed_pane: Option<usize>,
    pointer: Option<Point>,
    clipboard: Box<dyn Clipboard>,
    keymap: Keymap,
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
            panes: Vec::new(),
            navigator: Navigator::new(look),
            device: Device::default(),
            cursor: None,
            hovered: None,
            pressed: None,
            grabbed: None,
            grabbed_pane: None,
            pointer: None,
            clipboard: Box::new(MemoryClipboard::default()),
            keymap: Keymap::native(),
        }
    }

    /// Draws with `look` from now on: the system's theme or contrast changed, or the motion
    /// setting. Each control is placed again where it was; an owner whose layout depends on
    /// the look places them again after.
    pub fn set_look(&mut self, look: Look, text: &mut dyn MeasureText, now: Instant) {
        self.look = look;
        self.navigator.set_look(look);
        for pane in &mut self.panes {
            pane.set_look(&look);
        }
        for index in 0..self.entries.len() {
            let rect = self.entries[index].control.rect();
            self.place_at(index, rect, text, now);
        }
        self.update_scales(now);
    }

    /// Sets the clipboard text fields copy to and paste from: the system's; a clipboard kept
    /// in memory until then.
    pub fn set_clipboard(&mut self, clipboard: Box<dyn Clipboard>) {
        self.clipboard = clipboard;
    }

    /// Sets which system's editing keys text fields follow; the native system's at first.
    pub fn set_keymap(&mut self, keymap: Keymap) {
        self.keymap = keymap;
    }

    /// Where the system's input method shows its candidates while the cursor is on a text
    /// field that takes input: its caret, in logical px. `None` means no field wants typing,
    /// so the window can turn its input method off.
    #[must_use]
    pub fn text_input(&self) -> Option<Rect> {
        let spot = self.text_target()?;
        let caret = self.entries[spot.index].control.text_caret()?;
        Some(self.to_window(spot.index, caret))
    }

    /// The window's look.
    #[must_use]
    pub fn look(&self) -> &Look {
        &self.look
    }

    /// Adds `control` after the others in focus order.
    pub fn add(&mut self, control: impl Control) -> Id {
        self.push(Box::new(control), None)
    }

    /// Adds a scrolling area; place it with [`Self::place_pane`] and fill it with
    /// [`Self::add_in`].
    pub fn add_pane(&mut self) -> PaneId {
        self.panes.push(Pane::new(&self.look, Instant::now()));
        PaneId(self.panes.len() - 1)
    }

    /// Adds `control` into `pane`, after the others in focus order. Place it as if the pane
    /// were not scrolled.
    pub fn add_in(&mut self, pane: PaneId, control: impl Control) -> Id {
        let pane = (pane.0 < self.panes.len()).then_some(pane.0);
        self.push(Box::new(control), pane)
    }

    /// Shows `view` of `pane`, its content `content_height` tall from the view's top, keeping
    /// its scroll inside the content.
    pub fn place_pane(&mut self, pane: PaneId, view: Rect, content_height: f32) {
        if let Some(pane) = self.panes.get_mut(pane.0) {
            pane.place(view, content_height);
        }
    }

    /// How far `pane` is scrolled down, in logical px.
    #[must_use]
    pub fn pane_scroll(&self, pane: PaneId) -> f32 {
        self.panes.get(pane.0).map_or(0.0, Pane::scroll)
    }

    /// Shows or hides control `id`. A hidden control is closed and loses the cursor, the
    /// pointer and any press; it is neither drawn, reached nor read until shown again.
    pub fn set_shown(&mut self, id: Id, shown: bool, now: Instant) {
        let Some(entry) = self.entries.get_mut(id.0) else {
            return;
        };
        if entry.shown == shown {
            return;
        }
        entry.shown = shown;
        if !shown {
            entry.control.close(now);
            if self.grabbed == Some(id.0) {
                entry.control.release(now);
                self.grabbed = None;
            }
            let here = |spot: Option<Spot>| spot.is_some_and(|spot| spot.index == id.0);
            if here(self.cursor) {
                self.cursor = None;
            }
            if here(self.hovered) {
                self.hovered = None;
            }
            if here(self.pressed.map(|press| press.spot)) {
                self.pressed = None;
            }
        }
        self.update_scales(now);
    }

    /// Whether control `id` is shown.
    #[must_use]
    pub fn is_shown(&self, id: Id) -> bool {
        self.entries.get(id.0).is_some_and(|entry| entry.shown)
    }

    /// Sets what control `id` is read with as its description when it has no note of its
    /// own: the hint under a setting's name.
    pub fn set_description(&mut self, id: Id, description: Option<String>) {
        if let Some(entry) = self.entries.get_mut(id.0) {
            entry.description = description;
        }
    }

    fn push(&mut self, control: Box<dyn Control>, pane: Option<usize>) -> Id {
        let now = Instant::now();
        let parts = control.parts().len().max(1);
        self.entries.push(Entry {
            control,
            scales: vec![Transition::at_rest(1.0, now); parts],
            working_since: now,
            shown: true,
            pane,
            description: None,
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
        if id.0 < self.entries.len() {
            self.place_at(id.0, rect, text, Instant::now());
        }
    }

    fn place_at(&mut self, index: usize, rect: Rect, text: &mut dyn MeasureText, now: Instant) {
        let look = self.look;
        let entry = &mut self.entries[index];
        entry.control.place(rect, &look, text);
        let parts = entry.control.parts().len().max(1);
        entry.scales.resize(parts, Transition::at_rest(1.0, now));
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
        if let Some(entry) = self.entries.get(id.0).filter(|entry| entry.shown) {
            self.cursor = Some(Spot {
                index: id.0,
                part: entry.control.entry_part(),
            });
            self.device = device;
            self.pressed = None;
            self.reveal_cursor(now);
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
            aimed: on_cursor && self.device == Device::Controller && entry.control.takes_aim(),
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

    /// Handles pointer input. A press outside an open control only closes it.
    pub fn pointer(&mut self, event: PointerEvent, now: Instant) -> Vec<Event> {
        let mut events = Vec::new();
        match event {
            PointerEvent::Moved(point) => {
                self.pointer = Some(point);
                self.hovered = self.hit(point);
                if let Some(pane) = self.grabbed_pane {
                    self.panes[pane].drag(point, now);
                } else if let Some(index) = self.grabbed {
                    let at = self.to_content(index, point);
                    let outcome = self.entries[index].control.drag(at, now);
                    self.report(index, outcome, &mut events, now);
                }
            }
            PointerEvent::Left => {
                self.pointer = None;
                self.hovered = None;
            }
            PointerEvent::Down(click) => {
                self.pointer = Some(click.at);
                let hit = self.hit(click.at);
                self.hovered = hit;
                let bar = self
                    .pane_at(click.at)
                    .filter(|_| self.open_index().is_none());
                if let Some(open) = self.open_index()
                    && hit.is_none_or(|spot| spot.index != open)
                {
                    self.close(open, &mut events, now);
                } else if let Some(pane) = bar
                    && self.panes[pane].grab(click.at, now)
                {
                    self.grabbed_pane = Some(pane);
                } else if let Some(spot) = hit.filter(|spot| self.takes_input(*spot)) {
                    let control = &self.entries[spot.index].control;
                    let text = control.takes_text(spot.part);
                    self.device = if text {
                        Device::Keyboard
                    } else {
                        Device::Pointer
                    };
                    self.cursor = Some(spot);
                    if control.takes_aim() && !text {
                        self.pressed = Some(Press {
                            spot,
                            by_pointer: true,
                        });
                    }
                    let local = Click {
                        at: self.to_content(spot.index, click.at),
                        ..click
                    };
                    let grab = self.entries[spot.index].control.grab(spot.part, local, now);
                    if let Some(outcome) = grab {
                        self.grabbed = Some(spot.index);
                        self.report(spot.index, outcome, &mut events, now);
                    }
                }
            }
            PointerEvent::Up(point) => {
                self.pointer = Some(point);
                self.hovered = self.hit(point);
                if let Some(pane) = self.grabbed_pane.take() {
                    self.panes[pane].release();
                }
                if let Some(index) = self.grabbed.take() {
                    self.entries[index].control.release(now);
                }
                if let Some(press) = self.pressed.filter(|press| press.by_pointer) {
                    self.pressed = None;
                    if self.hovered == Some(press.spot) {
                        self.activate(press.spot, &mut events, now);
                    }
                }
            }
            PointerEvent::Wheel { at, dx, dy } => {
                let taken = self
                    .hit(at)
                    .is_some_and(|spot| self.entries[spot.index].control.wheel(dx, dy, now));
                if !taken && let Some(pane) = self.pane_at(at) {
                    self.panes[pane].scroll_by(dy, now);
                }
            }
        }
        self.update_scales(now);
        events
    }

    /// Handles a key, typed text, a composition or a controller event. While a control is
    /// open, Escape or the back button closes it, and a control that captures input (the
    /// remap field) takes it first; a text field under the cursor takes keys and text before
    /// the cursor moves. `text` lays text out as the next frame draws it.
    pub fn input(
        &mut self,
        event: &InputEvent,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        if let Some(index) = self.open_index() {
            if self.navigator.is_back(event) {
                if let Some(device) = device_of(event) {
                    self.device = device;
                }
                self.close(index, &mut events, now);
                self.update_scales(now);
                return events;
            }
            if let Some(outcome) = self.entries[index].control.capture(event, now) {
                self.navigator.let_go();
                self.report(index, outcome, &mut events, now);
                self.update_scales(now);
                return events;
            }
        }
        if let Some(Spot { index, part }) = self
            .text_target()
            .filter(|_| device_of(event) == Some(Device::Keyboard))
        {
            let mut editing = Editing {
                text,
                clipboard: self.clipboard.as_mut(),
                keymap: self.keymap,
            };
            let outcome = self.entries[index]
                .control
                .type_text(part, event, &mut editing, now);
            if let Some(outcome) = outcome {
                self.device = Device::Keyboard;
                self.report(index, outcome, &mut events, now);
                self.update_scales(now);
                return events;
            }
        }
        if let Some((device, nav)) = self.navigator.handle(event, now) {
            self.device = device;
            self.navigate(nav, &mut events, now);
        }
        self.update_scales(now);
        events
    }

    /// Runs what is due by `now`: a held D-pad or stick stepping again, a control's own
    /// timer.
    pub fn tick(&mut self, now: Instant) -> Vec<Event> {
        let mut events = Vec::new();
        if let Some(nav) = self.navigator.tick(now) {
            self.navigate(nav, &mut events, now);
        }
        self.update_scales(now);
        events
    }

    /// When [`Self::tick`] next has something to do.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        self.entries
            .iter()
            .filter(|entry| entry.shown)
            .filter_map(|entry| entry.control.deadline())
            .chain(self.panes.iter().filter_map(Pane::deadline))
            .chain(self.navigator.next_deadline())
            .min()
    }

    /// Whether a frame drawn at `now` differs from the last one: a scale on its way, a
    /// spinner turning, or a control's own animation.
    #[must_use]
    pub fn animating(&self, now: Instant) -> bool {
        let spinning = !self.look.spin.is_zero();
        let controls = self
            .entries
            .iter()
            .filter(|entry| entry.shown)
            .any(|entry| {
                (spinning && entry.control.status() == Status::Working)
                    || entry.scales.iter().any(|scale| !scale.is_done(now))
                    || entry.control.animating(now)
            });
        controls || self.panes.iter().any(|pane| pane.animating(now))
    }

    /// Draws every shown control into `scene` at `now`, those in a pane inside its view moved
    /// up by its scroll, and an open one last so it lies over the others.
    pub fn paint(&self, scene: &mut Scene, now: Instant) {
        let open = self.open_index();
        let mut panes = vec![Scene::new(); self.panes.len()];
        for (index, entry) in self.entries.iter().enumerate() {
            if !entry.shown || Some(index) == open {
                continue;
            }
            match entry.pane {
                Some(pane) => self.paint_entry(index, &mut panes[pane], now),
                None => self.paint_entry(index, scene, now),
            }
        }
        for (index, (pane, inner)) in self.panes.iter().zip(panes).enumerate() {
            if !self.pane_live(index) {
                continue;
            }
            scene.push(scrolled(pane, pane.shown(), inner));
            pane.paint_bar(scene, &self.look, now);
        }
        let Some(index) = open else {
            return;
        };
        let entry = &self.entries[index];
        match entry.pane {
            Some(pane) => {
                let mut inner = Scene::new();
                self.paint_entry(index, &mut inner, now);
                let bounds = entry
                    .control
                    .parts()
                    .into_iter()
                    .fold(entry.control.rect(), |all, part| all.union(part))
                    .grow(outline_reach(&self.look));
                scene.push(scrolled(&self.panes[pane], bounds, inner));
            }
            None => self.paint_entry(index, scene, now),
        }
    }

    fn paint_entry(&self, index: usize, scene: &mut Scene, now: Instant) {
        let entry = &self.entries[index];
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

    /// The window's AccessKit tree: a root holding every control in focus order, with the
    /// cursor as the focus. Bounds are logical px; `scale` maps them to the window's
    /// physical px.
    #[must_use]
    pub fn accessibility(&self, scale: f64) -> TreeUpdate {
        let now = Instant::now();
        let root = NodeId(0);
        let mut nodes = Vec::new();
        let mut children = Vec::new();
        let mut pane_children = vec![Vec::new(); self.panes.len()];
        for (index, entry) in self.entries.iter().enumerate() {
            if !entry.shown {
                continue;
            }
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
            let mut own = entry.control.nodes(id, &part_ids, &paint);
            if own.is_empty() {
                continue;
            }
            if let Some(description) = &entry.description
                && let Some((_, node)) = own.iter_mut().find(|(node_id, _)| *node_id == id)
                && node.description().is_none()
            {
                node.set_description(description.as_str());
            }
            match entry.pane {
                Some(pane) => {
                    if let Some((_, node)) = own.iter_mut().find(|(node_id, _)| *node_id == id) {
                        node.add_action(Action::ScrollIntoView);
                    }
                    if pane_children[pane].is_empty() {
                        children.push(pane_node(pane));
                    }
                    pane_children[pane].push(id);
                }
                None => children.push(id),
            }
            nodes.extend(own);
        }
        for (index, members) in pane_children.into_iter().enumerate() {
            if !members.is_empty() {
                nodes.push((pane_node(index), self.pane_access(index, members)));
            }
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

    /// Acts on an AccessKit request: a click uses the control, a focus moves the cursor,
    /// increment and decrement step a slider, scrolling pages a scrolling box, and a text
    /// field sets its selection or value. `text` lays text out as the next frame draws it.
    pub fn action(
        &mut self,
        request: &ActionRequest,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        if let Some(pane) = self.node_pane(request.target_node) {
            let page = self.panes[pane].page(self.margin());
            let by = match request.action {
                Action::ScrollUp => -page,
                Action::ScrollDown => page,
                _ => 0.0,
            };
            self.panes[pane].scroll_by(by, now);
            self.update_scales(now);
            return events;
        }
        let Some(spot) = self.node_spot(request.target_node) else {
            return events;
        };
        if matches!(
            request.action,
            Action::SetTextSelection | Action::SetValue | Action::ReplaceSelectedText
        ) && self.takes_input(spot)
        {
            let mut editing = Editing {
                text,
                clipboard: self.clipboard.as_mut(),
                keymap: self.keymap,
            };
            let outcome =
                self.entries[spot.index]
                    .control
                    .text_action(spot.part, request, &mut editing, now);
            if let Some(outcome) = outcome {
                self.report(spot.index, outcome, &mut events, now);
                self.update_scales(now);
                return events;
            }
        }
        let nudge = match request.action {
            Action::Increment => Some(Nudge::Step(Direction::Right)),
            Action::Decrement => Some(Nudge::Step(Direction::Left)),
            Action::ScrollUp => Some(Nudge::Page(Direction::Up)),
            Action::ScrollDown => Some(Nudge::Page(Direction::Down)),
            _ => None,
        };
        match request.action {
            Action::Click if self.takes_input(spot) => self.activate(spot, &mut events, now),
            Action::Focus => {
                self.cursor = Some(spot);
                self.pressed = None;
                self.reveal(spot, now);
            }
            Action::ScrollIntoView => self.reveal(spot, now),
            _ => {
                if let Some(nudge) = nudge.filter(|_| self.takes_input(spot)) {
                    let outcome = self.entries[spot.index].control.nudge(
                        spot.part,
                        nudge,
                        Device::Keyboard,
                        now,
                    );
                    if let Some(outcome) = outcome {
                        self.report(spot.index, outcome, &mut events, now);
                    }
                }
            }
        }
        self.update_scales(now);
        events
    }

    fn navigate(&mut self, nav: Nav, events: &mut Vec<Event>, now: Instant) {
        let before = self.cursor;
        self.steer(nav, events, now);
        if self.cursor != before {
            self.reveal_cursor(now);
        }
    }

    fn steer(&mut self, nav: Nav, events: &mut Vec<Event>, now: Instant) {
        match nav {
            Nav::Next | Nav::Previous => {
                if let Some(index) = self.open_index() {
                    self.close(index, events, now);
                }
                self.move_to_control(if nav == Nav::Next { 1 } else { -1 });
            }
            Nav::Step(direction) => self.step(direction, events, now),
            Nav::Page(direction) => {
                if !self.nudge(Nudge::Page(direction), events, now) {
                    self.scroll_cursor_pane(Nudge::Page(direction), now);
                }
            }
            Nav::Edge(direction) => {
                if !self.nudge(Nudge::Edge(direction), events, now) {
                    self.scroll_cursor_pane(Nudge::Edge(direction), now);
                }
            }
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
                        self.activate(press.spot, events, now);
                    }
                }
            }
            Nav::Back => match self.open_index() {
                Some(index) => self.close(index, events, now),
                None => events.push(Event::Back),
            },
        }
    }

    /// Offers `nudge` to the control under the cursor; whether it took it.
    fn nudge(&mut self, nudge: Nudge, events: &mut Vec<Event>, now: Instant) -> bool {
        let Some(spot) = self.cursor.filter(|spot| self.takes_input(*spot)) else {
            return false;
        };
        let device = self.device;
        let outcome = self.entries[spot.index]
            .control
            .nudge(spot.part, nudge, device, now);
        match outcome {
            Some(outcome) => {
                self.report(spot.index, outcome, events, now);
                true
            }
            None => false,
        }
    }

    fn step(&mut self, direction: Direction, events: &mut Vec<Event>, now: Instant) {
        let Some(spot) = self.cursor else {
            self.move_to_control(1);
            return;
        };
        if self.nudge(Nudge::Step(direction), events, now) {
            return;
        }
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
    /// on the first and back on the last. A controller passes over read-only parts (D097).
    fn move_to_control(&mut self, by: isize) {
        let count = self.entries.len();
        if count == 0 {
            return;
        }
        let aim_only = self.device == Device::Controller;
        let mut index = match self.cursor {
            Some(spot) => spot.index as isize,
            None if by >= 0 => -1,
            None => count as isize,
        };
        for _ in 0..count {
            index = (index + by).rem_euclid(count as isize);
            let entry = &self.entries[index as usize];
            let control = &entry.control;
            if entry.shown && control.takes_focus() && (!aim_only || control.takes_aim()) {
                self.cursor = Some(Spot {
                    index: index as usize,
                    part: control.entry_part(),
                });
                self.pressed = None;
                return;
            }
        }
    }

    fn activate(&mut self, spot: Spot, events: &mut Vec<Event>, now: Instant) {
        let outcome = self.entries[spot.index].control.activate(spot.part);
        self.report(spot.index, outcome, events, now);
    }

    /// Turns what control `index` did into its owner's event, and keeps the cursor on one of
    /// its parts as they come and go.
    fn report(&mut self, index: usize, outcome: Outcome, events: &mut Vec<Event>, now: Instant) {
        let id = Id(index);
        match outcome {
            Outcome::Acted => events.push(Event::Activated(id)),
            Outcome::Changed => events.push(Event::Changed(id)),
            Outcome::Opened => events.push(Event::Opened(id)),
            Outcome::Closed => events.push(Event::Closed(id)),
            Outcome::Unchanged | Outcome::Moved(_) => {}
        }
        let parts = self.entries[index].control.parts().len().max(1);
        self.entries[index]
            .scales
            .resize(parts, Transition::at_rest(1.0, now));
        if let Some(spot) = self.cursor.filter(|spot| spot.index == index) {
            let entry_part = self.entries[index].control.entry_part();
            let part = match outcome {
                Outcome::Opened => entry_part,
                Outcome::Moved(part) => part,
                _ => spot.part,
            };
            let part = if part < parts {
                part
            } else {
                entry_part.min(parts - 1)
            };
            self.cursor = Some(Spot { index, part });
        }
    }

    /// The control that is open, if any.
    fn open_index(&self) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.control.is_open())
    }

    fn close(&mut self, index: usize, events: &mut Vec<Event>, now: Instant) {
        if self.entries[index].control.close(now) {
            self.report(index, Outcome::Closed, events, now);
        }
    }

    /// The control under the cursor that takes keys and text first, if it takes input.
    fn text_target(&self) -> Option<Spot> {
        self.cursor.filter(|spot| {
            self.takes_input(*spot) && self.entries[spot.index].control.takes_text(spot.part)
        })
    }

    fn takes_input(&self, spot: Spot) -> bool {
        self.entries
            .get(spot.index)
            .is_some_and(|entry| entry.shown && entry.control.status().takes_input())
    }

    /// The topmost part under `point`: an open control first, then later controls over
    /// earlier ones. A control in a pane is hit only inside the pane's view, unless it is
    /// open.
    fn hit(&self, point: Point) -> Option<Spot> {
        let part_at = |index: usize| {
            let entry = &self.entries[index];
            let control = &entry.control;
            if !entry.shown || !control.takes_focus() {
                return None;
            }
            if let Some(pane) = entry.pane
                && !control.is_open()
                && !contains(self.panes[pane].view(), point)
            {
                return None;
            }
            let at = self.to_content(index, point);
            control
                .parts()
                .iter()
                .position(|rect| contains(*rect, at))
                .map(|part| Spot { index, part })
        };
        if let Some(spot) = self.open_index().and_then(part_at) {
            return Some(spot);
        }
        (0..self.entries.len()).rev().find_map(part_at)
    }

    /// Springs each part's scale toward its state's, and tells each control its parts'
    /// states.
    fn update_scales(&mut self, now: Instant) {
        let curve = if self.device == Device::Controller {
            self.look.spatial
        } else {
            Curve::Instant
        };
        let look = self.look;
        for index in 0..self.entries.len() {
            let scales_press = self.entries[index].control.scales_when_pressed();
            let visuals: Vec<Visual> = (0..self.entries[index].scales.len())
                .map(|part| self.visual(Id(index), part))
                .collect();
            for (part, visual) in visuals.iter().enumerate() {
                let target = if visual.pressed && scales_press {
                    look.press_scale
                } else if visual.aimed {
                    look.aim_scale
                } else {
                    1.0
                };
                let scale = &mut self.entries[index].scales[part];
                if (scale.target() - target).abs() > f32::EPSILON {
                    *scale = scale.retarget(target, curve, now);
                }
            }
            self.entries[index].control.sync(&look, &visuals, now);
        }
        for index in 0..self.panes.len() {
            let pointer_over = self.pane_live(index)
                && self
                    .pointer
                    .is_some_and(|point| contains(self.panes[index].view(), point));
            self.panes[index].sync(&look, pointer_over, now);
        }
    }

    /// The window margin kept around a control scrolled into view (D113).
    fn margin(&self) -> f32 {
        self.look.tokens.space.layout.window_margin
    }

    /// Whether any shown control is in pane `index`: a pane drawn, scrolled and read.
    fn pane_live(&self, index: usize) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.shown && entry.pane == Some(index))
    }

    /// The shown pane whose view holds `point`.
    fn pane_at(&self, point: Point) -> Option<usize> {
        (0..self.panes.len())
            .find(|index| self.pane_live(*index) && contains(self.panes[*index].view(), point))
    }

    /// `point` in the window as a point where control `index` was placed.
    fn to_content(&self, index: usize, point: Point) -> Point {
        match self.entries[index].pane {
            Some(pane) => self.panes[pane].content_point(point),
            None => point,
        }
    }

    /// `rect` where control `index` was placed as a rectangle in the window.
    fn to_window(&self, index: usize, rect: Rect) -> Rect {
        match self.entries[index].pane {
            Some(pane) => self.panes[pane].window_rect(rect),
            None => rect,
        }
    }

    /// Scrolls the control at `spot` into its pane's view with the window margin around it.
    fn reveal(&mut self, spot: Spot, now: Instant) {
        let Some(pane) = self.entries[spot.index].pane else {
            return;
        };
        let rect = self.entries[spot.index].control.rect();
        let margin = self.margin();
        self.panes[pane].reveal(rect, margin, now);
    }

    fn reveal_cursor(&mut self, now: Instant) {
        if let Some(spot) = self.cursor {
            self.reveal(spot, now);
        }
    }

    /// Pages or jumps the pane the cursor is in, when the control there took no such key.
    fn scroll_cursor_pane(&mut self, nudge: Nudge, now: Instant) {
        let Some(pane) = self.cursor.and_then(|spot| self.entries[spot.index].pane) else {
            return;
        };
        let margin = self.margin();
        let pane = &mut self.panes[pane];
        let page = pane.page(margin);
        match nudge {
            Nudge::Page(Direction::Up) => pane.scroll_by(-page, now),
            Nudge::Page(Direction::Down) => pane.scroll_by(page, now),
            Nudge::Edge(Direction::Up) => pane.scroll_to(0.0, now),
            Nudge::Edge(Direction::Down) => pane.scroll_to(pane.max_scroll(), now),
            _ => false,
        };
    }

    /// The pane `node` stands for, if it is a pane's node.
    fn node_pane(&self, node: NodeId) -> Option<usize> {
        let index = usize::try_from(node.0.checked_sub(PANE_NODES)?).ok()?;
        (index < self.panes.len()).then_some(index)
    }

    /// Pane `index`'s node: a scroll view holding `members`, its bounds and its members'
    /// moved up by its scroll.
    fn pane_access(&self, index: usize, members: Vec<NodeId>) -> Node {
        let pane = &self.panes[index];
        let mut node = Node::new(Role::ScrollView);
        node.set_children(members);
        node.set_bounds(access_rect(pane.shown()));
        node.set_transform(Affine::translate((0.0, -f64::from(pane.scroll()))));
        node.set_clips_children();
        if pane.max_scroll() > 0.0 {
            node.set_scroll_y(f64::from(pane.scroll()));
            node.set_scroll_y_min(0.0);
            node.set_scroll_y_max(f64::from(pane.max_scroll()));
            node.add_action(Action::ScrollUp);
            node.add_action(Action::ScrollDown);
        }
        node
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
        let entry = self.entries.get(index).filter(|entry| entry.shown)?;
        let part = match node.0 & 0xff {
            0 => entry.control.entry_part(),
            low => usize::try_from(low - 1).ok()?,
        };
        (part < entry.scales.len()).then_some(Spot { index, part })
    }
}

/// The kind of device `event` came from.
fn device_of(event: &InputEvent) -> Option<Device> {
    match event {
        InputEvent::Key(_) | InputEvent::Text(_) | InputEvent::Preedit { .. } => {
            Some(Device::Keyboard)
        }
        InputEvent::PadButton { .. } | InputEvent::RightStick { .. } => Some(Device::Controller),
        _ => None,
    }
}

/// `inner`, drawn where `pane`'s controls were placed, clipped to `bounds` there and moved up by
/// the pane's scroll.
fn scrolled(pane: &Pane, bounds: Rect, inner: Scene) -> Layer {
    Layer {
        bounds,
        scene: inner,
        transform: Transform {
            translate: Point::new(0.0, -pane.scroll()),
            ..Transform::IDENTITY
        },
        opacity: 1.0,
        raster_scale: 1.0,
    }
}

fn control_node(index: usize) -> NodeId {
    NodeId((index as u64 + 1) << 8)
}

/// Pane nodes sit above every control's and part's node.
const PANE_NODES: u64 = 1 << 48;

fn pane_node(pane: usize) -> NodeId {
    NodeId(PANE_NODES + pane as u64)
}

fn part_node(index: usize, part: usize) -> NodeId {
    NodeId(control_node(index).0 + 1 + part as u64)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use accesskit::{AriaCurrent, Toggled};
    use codehud_core::{
        ControllerFamily, DeviceId, Key, KeyChord, KeyInput, Modifiers, PadButton,
        theme::{DesignId, Theme, text, tokens},
    };
    use std::cell::RefCell;

    use codehud_render::{Icon, Motion, TextMeasure, TextOptions};

    use super::*;
    use crate::{
        BindingPart, Button, ButtonKind, Captured, ChangePreview, Click, CopyField, DesignTile,
        DiffLine, GameChip, GameIcon, GameRow, GameState, RemapField, Segmented, Select,
        SetupSteps, SidebarItem, Slider, StatusBanner, StepCheck, Switch, Text, TextKind,
    };

    thread_local! {
        static MEASURE: RefCell<TextMeasure> = RefCell::new({
            let tokens = tokens(Theme::Light, DesignId::DEFAULT);
            TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false))
        });
    }

    /// Input and AccessKit requests laid out by one text measure per test thread.
    trait Feed {
        fn feed(&mut self, event: &InputEvent, now: Instant) -> Vec<Event>;
        fn ask(&mut self, request: &ActionRequest, now: Instant) -> Vec<Event>;
    }

    impl Feed for Kit {
        fn feed(&mut self, event: &InputEvent, now: Instant) -> Vec<Event> {
            MEASURE.with_borrow_mut(|measure| self.input(event, measure, now))
        }

        fn ask(&mut self, request: &ActionRequest, now: Instant) -> Vec<Event> {
            MEASURE.with_borrow_mut(|measure| self.action(request, measure, now))
        }
    }

    fn down(at: Point) -> PointerEvent {
        PointerEvent::Down(Click::single(at))
    }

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
            w.kit.feed(&key(Key::Tab, true), now);
            order.push(w.kit.cursor().map(|(id, _)| id));
        }
        w.kit.feed(&shift_tab(), now);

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

        w.kit.feed(&pad(PadButton::DpadDown, true), now);
        let aimed = w.kit.state(w.button);
        w.kit.feed(&key(Key::Tab, true), now);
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
        w.kit.pointer(down(on_button), now);
        let pressed = w.kit.state(w.button);
        let moved_away = w.kit.pointer(PointerEvent::Up(on_switch), now);
        w.kit.pointer(down(on_button), now);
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

        w.kit.pointer(down(on_button), now);
        let clicked = w.kit.pointer(PointerEvent::Up(on_button), now);
        w.kit.feed(&key(Key::Tab, true), now);
        let on_disabled = w.kit.cursor().map(|(id, _)| id);
        w.kit.set_status(w.button, Status::Working, now);
        w.kit.feed(&key(Key::Enter, true), now);
        let pressed = w.kit.visual(w.button, 0).pressed;
        let entered = w.kit.feed(&key(Key::Enter, false), now);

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
        w.kit.feed(&key(Key::Tab, true), now);
        w.kit.feed(&key(Key::Space, true), now);

        w.kit.set_status(w.button, Status::Working, now);
        w.kit.set_status(w.button, Status::Ready, now);
        let released = w.kit.feed(&key(Key::Space, false), now);

        assert!(released.is_empty());
    }

    #[test]
    fn test_return_or_the_confirm_button_turns_the_switch() {
        let mut w = window();
        let now = Instant::now();
        w.kit.feed(&key(Key::Tab, true), now);
        w.kit.feed(&key(Key::Tab, true), now);

        w.kit.feed(&key(Key::Enter, true), now);
        let pressed = w.kit.state(w.switch);
        let by_key = w.kit.feed(&key(Key::Enter, false), now);
        w.kit.feed(&pad(PadButton::FaceBottom, true), now);
        let by_pad = w.kit.feed(&pad(PadButton::FaceBottom, false), now);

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

        w.kit.feed(&key(Key::Right, true), now);
        let moved = w.kit.cursor();
        let focused = w.kit.visual(w.segmented, 1).state();
        w.kit.feed(&key(Key::Space, true), now);
        let picked = w.kit.feed(&key(Key::Space, false), now);
        w.kit.feed(&key(Key::Space, true), now);
        let again = w.kit.feed(&key(Key::Space, false), now);
        w.kit.feed(&key(Key::Right, true), now);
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

        w.kit.feed(&pad(PadButton::DpadDown, true), start);
        w.kit.tick(start + Duration::from_millis(400));
        w.kit.tick(start + Duration::from_millis(520));
        let held = w.kit.cursor().map(|(id, _)| id);
        w.kit.feed(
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

        w.kit.feed(&pad(PadButton::DpadDown, true), start);
        let midway = w.kit.entries[w.button.0].scales[0].value(start);
        let settled = w.kit.entries[w.button.0].scales[0].value(start + settle);
        w.kit.feed(&key(Key::Tab, true), start + settle);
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
            .ask(&request(control_node(w.switch.0), Action::Click), now);
        w.kit
            .ask(&request(part_node(w.segmented.0, 1), Action::Focus), now);

        assert_eq!(clicked, vec![Event::Changed(w.switch)]);
        assert_eq!(w.kit.cursor(), Some((w.segmented, 1)));
    }

    struct Settings {
        kit: Kit,
        button: Id,
        banner: Id,
        preview: Id,
        slider: Id,
        select: Id,
        remap: Id,
        steps: Id,
    }

    fn percent(value: i32) -> String {
        text::settings_size_value(&value.to_string())
    }

    /// The summon's glyph, Control and Shift then Space (D069).
    fn summon_glyph() -> String {
        let control = char::from_u32(0x2303).expect("a character");
        let shift = char::from_u32(0x21E7).expect("a character");
        format!("{control}{shift} Space")
    }

    fn summon_binding() -> Vec<BindingPart> {
        vec![
            BindingPart::Glyph("R3".to_owned()),
            BindingPart::Word(text::settings_controls_hold().to_owned()),
            BindingPart::Glyph(summon_glyph()),
        ]
    }

    fn corners() -> Vec<String> {
        [
            text::settings_corner_top_left(),
            text::settings_corner_top_right(),
            text::settings_corner_bottom_left(),
            text::settings_corner_bottom_right(),
        ]
        .map(str::to_owned)
        .to_vec()
    }

    /// A button, a status banner, a change preview box of 30 lines, a size slider, a corner
    /// select, a remap field and Setup's steps in a column, in that focus order.
    fn settings() -> Settings {
        let tokens = tokens(Theme::Light, DesignId::DEFAULT);
        let mut measure =
            TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false));
        let mut kit = Kit::new(Look::new(tokens, Motion::Full));
        let button = kit.add(Button::new(text::setup_apply(), ButtonKind::Primary));
        let banner = kit.add(StatusBanner::new(
            text::settings_voice_no_mic(),
            Icon::Microphone,
        ));
        let lines = (0..30)
            .map(|line| DiffLine::added(format!("    \"line\": {line},")))
            .collect();
        let preview = kit.add(ChangePreview::new("~/.claude/settings.json", lines));
        let slider = kit.add(Slider::new(
            text::settings_size_label(),
            50,
            150,
            10,
            100,
            percent,
        ));
        let select = kit.add(Select::new(text::settings_corner_label(), corners(), 3));
        let remap = kit.add(RemapField::new(
            text::settings_controls_summon(),
            summon_binding(),
        ));
        let steps = kit.add(SetupSteps::new(
            [
                text::setup_step_find(),
                text::setup_step_connect(),
                text::setup_step_try(),
                text::setup_step_games(),
            ]
            .map(str::to_owned)
            .to_vec(),
        ));
        let mut top = 0.0;
        for id in [button, banner, preview, slider, select, remap, steps] {
            let size = kit.measure(id, &mut measure);
            kit.place(
                id,
                Rect::new(0.0, top, size.width, size.height),
                &mut measure,
            );
            top += size.height + 16.0;
        }
        Settings {
            kit,
            button,
            banner,
            preview,
            slider,
            select,
            remap,
            steps,
        }
    }

    fn press(kit: &mut Kit, key_name: Key, now: Instant) -> Vec<Event> {
        kit.feed(&key(key_name, true), now);
        kit.feed(&key(key_name, false), now)
    }

    #[test]
    fn test_a_controller_passes_over_read_only_parts_that_tab_reaches() {
        let mut w = settings();
        let now = Instant::now();
        let mut tabbed = Vec::new();

        for _ in 0..4 {
            w.kit.feed(&key(Key::Tab, true), now);
            tabbed.push(w.kit.cursor().map(|(id, _)| id));
        }
        w.kit.focus(w.button, Device::Controller, now);
        w.kit.feed(&pad(PadButton::DpadDown, true), now);

        assert_eq!(tabbed, [w.button, w.banner, w.preview, w.slider].map(Some));
        assert_eq!(w.kit.cursor().map(|(id, _)| id), Some(w.slider));
        assert_eq!(w.kit.state(w.banner), State::Default);
    }

    #[test]
    fn test_a_select_opens_on_its_value_moves_and_picks() {
        let mut w = settings();
        let now = Instant::now();
        w.kit.focus(w.select, Device::Keyboard, now);

        let opened = press(&mut w.kit, Key::Enter, now);
        let on_current = w.kit.cursor();
        w.kit.feed(&key(Key::Up, true), now);
        w.kit.feed(&key(Key::Up, true), now);
        let picked = press(&mut w.kit, Key::Enter, now);

        assert_eq!(opened, vec![Event::Opened(w.select)]);
        assert_eq!(on_current, Some((w.select, 4)));
        assert_eq!(picked, vec![Event::Changed(w.select)]);
        let select: &Select = w.kit.control(w.select).expect("a select");
        assert_eq!(select.selected(), 1);
        assert!(!select.is_list_open());
        assert_eq!(w.kit.cursor(), Some((w.select, 0)));
    }

    #[test]
    fn test_escape_closes_an_open_list_before_it_means_back() {
        let mut w = settings();
        let now = Instant::now();
        w.kit.focus(w.select, Device::Keyboard, now);
        press(&mut w.kit, Key::Space, now);

        let closed = w.kit.feed(&key(Key::Escape, true), now);
        let back = w.kit.feed(&key(Key::Escape, true), now);

        assert_eq!(closed, vec![Event::Closed(w.select)]);
        assert_eq!(back, vec![Event::Back]);
    }

    #[test]
    fn test_a_click_outside_an_open_list_only_closes_it() {
        let mut w = settings();
        let now = Instant::now();
        let field = center(&w.kit, w.select);
        let button = center(&w.kit, w.button);

        w.kit.pointer(down(field), now);
        let opened = w.kit.pointer(PointerEvent::Up(field), now);
        let outside = w.kit.pointer(down(button), now);
        let released = w.kit.pointer(PointerEvent::Up(button), now);

        assert_eq!(opened, vec![Event::Opened(w.select)]);
        assert_eq!(outside, vec![Event::Closed(w.select)]);
        assert!(released.is_empty());
    }

    #[test]
    fn test_the_slider_takes_left_right_home_end_and_the_pointer() {
        let mut w = settings();
        let now = Instant::now();
        w.kit.focus(w.slider, Device::Keyboard, now);

        let right = w.kit.feed(&key(Key::Right, true), now);
        let stepped = w.kit.control::<Slider>(w.slider).expect("a slider").value();
        w.kit.feed(&key(Key::End, true), now);
        let ended = w.kit.control::<Slider>(w.slider).expect("a slider").value();
        w.kit.feed(&key(Key::Down, true), now);
        let left_it = w.kit.cursor().map(|(id, _)| id);
        let rect = w.kit.entries[w.slider.0].control.rect();
        let start = Point::new(rect.x, rect.center().y);
        let grabbed = w.kit.pointer(down(start), now);
        let released = w.kit.pointer(PointerEvent::Up(start), now);

        assert_eq!(right, vec![Event::Changed(w.slider)]);
        assert_eq!(stepped, 110);
        assert_eq!(ended, 150);
        assert_eq!(left_it, Some(w.select));
        assert_eq!(grabbed, vec![Event::Changed(w.slider)]);
        assert!(released.is_empty());
        assert_eq!(
            w.kit.control::<Slider>(w.slider).expect("a slider").value(),
            50
        );
    }

    #[test]
    fn test_the_remap_field_catches_the_next_key_and_the_back_button_cancels() {
        let mut w = settings();
        let now = Instant::now();
        w.kit.focus(w.remap, Device::Keyboard, now);
        let chord = InputEvent::Key(KeyInput {
            key: Some(Key::Space),
            down: true,
            repeat: false,
            modifiers: Modifiers {
                ctrl: true,
                shift: true,
                ..Modifiers::default()
            },
            text: None,
        });

        let opened = press(&mut w.kit, Key::Enter, now);
        let caught = w.kit.feed(&chord, now);
        press(&mut w.kit, Key::Enter, now);
        let cancelled = w.kit.feed(&pad(ControllerFamily::Other.back(), true), now);

        assert_eq!(opened, vec![Event::Opened(w.remap)]);
        assert_eq!(caught, vec![Event::Changed(w.remap)]);
        assert_eq!(cancelled, vec![Event::Closed(w.remap)]);
        let field: &RemapField = w.kit.control(w.remap).expect("a remap field");
        assert!(!field.is_waiting());
        assert_eq!(
            field.captured(),
            Some(Captured::Key(KeyChord::new(
                Key::Space,
                Modifiers {
                    ctrl: true,
                    shift: true,
                    ..Modifiers::default()
                }
            )))
        );
    }

    #[test]
    fn test_the_preview_scrolls_with_keys_and_the_wheel_and_keeps_its_bar_a_while() {
        let mut w = settings();
        let now = Instant::now();
        let scroll = |kit: &Kit| {
            kit.control::<ChangePreview>(w.preview)
                .expect("a preview")
                .scroll()
        };
        for _ in 0..3 {
            w.kit.feed(&key(Key::Tab, true), now);
        }

        w.kit.feed(&key(Key::Down, true), now);
        let line = scroll(&w.kit).y;
        w.kit.feed(&key(Key::End, true), now);
        let end = scroll(&w.kit).y;
        w.kit.feed(&key(Key::Home, true), now);
        w.kit.feed(&key(Key::Up, true), now);
        let stayed = w.kit.cursor().map(|(id, _)| id);
        let later = now + Duration::from_secs(1);
        let at = center(&w.kit, w.preview);
        w.kit.pointer(
            PointerEvent::Wheel {
                at,
                dx: 0.0,
                dy: 40.0,
            },
            later,
        );

        assert!(line > 0.0);
        assert!(end > line);
        assert_eq!(stayed, Some(w.preview));
        assert_eq!(scroll(&w.kit).y, 40.0);
        assert_eq!(
            w.kit.next_deadline(),
            Some(later + w.kit.look().tokens.timing.scrollbar_linger)
        );
    }

    #[test]
    fn test_accessibility_names_the_new_controls() {
        let mut w = settings();
        let now = Instant::now();
        w.kit
            .control_mut::<SetupSteps>(w.steps)
            .expect("steps")
            .set_current(1);
        w.kit.set_status(w.steps, Status::Working, now);

        let tree = w.kit.accessibility(1.0);
        let node = |id: NodeId| {
            tree.nodes
                .iter()
                .find(|(node_id, _)| *node_id == id)
                .map(|(_, node)| node.clone())
                .expect("the node")
        };
        let slider = node(control_node(w.slider.0));
        let select = node(control_node(w.select.0));
        let banner = node(control_node(w.banner.0));
        let preview = node(control_node(w.preview.0));
        let remap = node(control_node(w.remap.0));
        let steps = node(control_node(w.steps.0));
        let connect = node(steps.children()[1]);

        assert_eq!(slider.role(), Role::Slider);
        assert_eq!(slider.numeric_value(), Some(100.0));
        assert_eq!(slider.value(), Some(percent(100).as_str()));
        assert_eq!(select.role(), Role::ComboBox);
        assert_eq!(select.value(), Some(text::settings_corner_bottom_right()));
        assert_eq!(banner.role(), Role::Status);
        assert_eq!(banner.label(), Some(text::settings_voice_no_mic()));
        assert_eq!(preview.role(), Role::MultilineTextInput);
        assert!(preview.is_read_only());
        assert_eq!(remap.label(), Some(text::settings_controls_summon()));
        let expected = format!("R3 {} {}", text::settings_controls_hold(), summon_glyph());
        assert_eq!(remap.value(), Some(expected.as_str()));
        assert_eq!(steps.role(), Role::List);
        assert_eq!(steps.children().len(), 4);
        assert_eq!(connect.label(), Some(text::setup_step_connect()));
        assert_eq!(connect.aria_current(), Some(AriaCurrent::Step));
        assert!(connect.is_busy());
    }

    struct Games {
        kit: Kit,
        measure: TextMeasure,
        tile: Id,
        chip: Id,
        row: Id,
        switch: Id,
        copy: Id,
        check: Id,
    }

    /// A design tile, a chip, a game row with its switch, a copy field and a step check, in that
    /// focus order, the switch placed in the room the row leaves.
    fn games() -> Games {
        let tokens = tokens(Theme::Light, DesignId::DEFAULT);
        let mut measure =
            TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false));
        let mut kit = Kit::new(Look::new(tokens, Motion::Full));
        let tile = kit.add(DesignTile::new("Hive"));
        let chip = kit.add(GameChip::new(GameState::Backup));
        let row = kit.add(GameRow::new(
            "Hades",
            text::settings_games_in_front("Steam"),
            GameIcon::Sample,
            GameState::Inside,
        ));
        let switch = kit.add(Switch::unlabeled(
            text::settings_games_show_inside("Hades"),
            true,
        ));
        let copy = kit.add(CopyField::new("codehud-launch %command%"));
        let check = kit.add(StepCheck::new(text::games_check_waiting("Hades")));
        let switch_size = kit.measure(switch, &mut measure);
        kit.control_mut::<GameRow>(row)
            .expect("a row")
            .set_action(Some(switch_size));
        let mut top = 0.0;
        for id in [tile, chip, row, copy, check] {
            let size = kit.measure(id, &mut measure);
            kit.place(
                id,
                Rect::new(0.0, top, size.width, size.height),
                &mut measure,
            );
            top += size.height + 16.0;
        }
        let slot = kit
            .control::<GameRow>(row)
            .expect("a row")
            .action_rect()
            .expect("room for the switch");
        kit.place(switch, slot, &mut measure);
        Games {
            kit,
            measure,
            tile,
            chip,
            row,
            switch,
            copy,
            check,
        }
    }

    #[test]
    fn test_static_parts_take_neither_the_cursor_nor_the_pointer() {
        let mut w = games();
        let now = Instant::now();
        let mut tabbed = Vec::new();

        for _ in 0..5 {
            w.kit.feed(&key(Key::Tab, true), now);
            tabbed.push(w.kit.cursor().map(|(id, _)| id));
        }
        let on_chip = center(&w.kit, w.chip);
        w.kit.pointer(PointerEvent::Moved(on_chip), now);
        let hovered = w.kit.visual(w.chip, 0).pointer_over;
        let clicked = w.kit.pointer(down(on_chip), now);

        assert_eq!(tabbed, [w.tile, w.row, w.switch, w.copy, w.tile].map(Some));
        assert!(!hovered);
        assert!(clicked.is_empty());
        assert_eq!(w.kit.state(w.check), State::Working);
    }

    #[test]
    fn test_a_game_row_asks_to_open_and_holds_its_switch_and_panel() {
        let mut w = games();
        let now = Instant::now();
        let look = *w.kit.look();
        let closed = w.kit.measure(w.row, &mut w.measure);
        let row = w.kit.entries[w.row.0].control.rect();
        let switch = w.kit.entries[w.switch.0].control.rect();

        w.kit.focus(w.row, Device::Keyboard, now);
        let asked = press(&mut w.kit, Key::Enter, now);
        w.kit
            .control_mut::<GameRow>(w.row)
            .expect("a row")
            .set_panel(Some(80.0));
        let open = w.kit.measure(w.row, &mut w.measure);
        w.kit.place(
            w.row,
            Rect::new(row.x, row.y, open.width, open.height),
            &mut w.measure,
        );
        let content = w
            .kit
            .control::<GameRow>(w.row)
            .expect("a row")
            .panel_content(&look)
            .expect("an open panel");

        assert_eq!(asked, vec![Event::Activated(w.row)]);
        assert!(
            (switch.x + switch.width - (row.x + row.width - look.tokens.space.inset.sm)).abs()
                < 0.01
        );
        assert!((open.height - closed.height - look.tokens.space.stack.xs - 80.0).abs() < 0.01);
        assert!(content.y > row.y + closed.height);
        assert!((content.height - (80.0 - 2.0 * look.tokens.space.inset.sm)).abs() < 0.01);
    }

    #[test]
    fn test_the_copy_field_acts_on_its_button_and_reads_copied_when_done() {
        let mut w = games();
        let now = Instant::now();
        let button = w.kit.entries[w.copy.0].control.parts()[1];

        w.kit.pointer(down(button.center()), now);
        let clicked = w.kit.pointer(PointerEvent::Up(button.center()), now);
        w.kit.set_status(w.copy, Status::Done, now);
        let tree = w.kit.accessibility(1.0);
        let node = |id: NodeId| {
            tree.nodes
                .iter()
                .find(|(node, _)| *node == id)
                .map(|(_, node)| node.clone())
                .expect("the copy field's node")
        };
        let copy = node(part_node(w.copy.0, 1));
        let value = node(part_node(w.copy.0, 0));

        assert_eq!(clicked, vec![Event::Activated(w.copy)]);
        assert_eq!(copy.role(), Role::Button);
        assert_eq!(copy.label(), Some(text::games_step_copied()));
        assert_eq!(value.role(), Role::TextInput);
        assert!(value.is_read_only());
        assert_eq!(value.value(), Some("codehud-launch %command%"));
    }

    #[test]
    fn test_the_copy_field_value_is_selected_by_pointer_and_copied_by_key() {
        let mut w = games();
        let now = Instant::now();
        let field = w.kit.entries[w.copy.0].control.parts()[0];
        let click = Click {
            at: field.center(),
            count: 2,
            modifiers: Modifiers::default(),
        };
        let copy = KeyInput {
            key: Some(Key::C),
            down: true,
            repeat: false,
            modifiers: Modifiers {
                meta: Keymap::native() == Keymap::Mac,
                ctrl: Keymap::native() != Keymap::Mac,
                ..Modifiers::default()
            },
            text: None,
        };

        w.kit.pointer(PointerEvent::Down(click), now);
        w.kit.pointer(PointerEvent::Up(field.center()), now);
        let selected = w
            .kit
            .control::<CopyField>(w.copy)
            .expect("a copy field")
            .selected()
            .to_owned();
        w.kit.feed(&InputEvent::Key(copy), now);
        let typed = w.kit.feed(&key(Key::Backspace, true), now);
        let pasted = w.kit.clipboard.read_text();

        assert_eq!(w.kit.cursor(), Some((w.copy, 0)));
        assert!(!selected.is_empty());
        assert_eq!(pasted.as_deref(), Some(selected.as_str()));
        assert_eq!(typed, Vec::new());
        assert_eq!(
            w.kit.control::<CopyField>(w.copy).map(CopyField::value),
            Some("codehud-launch %command%")
        );
    }

    #[test]
    fn test_accessibility_names_the_game_parts() {
        let mut w = games();
        let now = Instant::now();
        w.kit.set_status(w.tile, Status::Done, now);
        w.kit
            .control_mut::<GameRow>(w.row)
            .expect("a row")
            .set_panel(Some(80.0));

        let tree = w.kit.accessibility(1.0);
        let node = |id: Id| {
            tree.nodes
                .iter()
                .find(|(node_id, _)| *node_id == control_node(id.0))
                .map(|(_, node)| node.clone())
                .expect("the node")
        };
        let tile = node(w.tile);
        let chip = node(w.chip);
        let row = node(w.row);
        let switch = node(w.switch);
        let check = node(w.check);

        assert!(tile.is_selected().unwrap_or(false));
        assert_eq!(chip.role(), Role::Label);
        assert_eq!(chip.value(), Some(text::games_state_backup()));
        assert_eq!(row.label(), Some("Hades"));
        assert_eq!(row.value(), Some(text::games_state_inside()));
        assert_eq!(row.is_expanded(), Some(true));
        assert_eq!(
            switch.label(),
            Some(text::settings_games_show_inside("Hades").as_str())
        );
        assert_eq!(check.role(), Role::Status);
        assert!(check.is_busy());
    }

    fn node_of(tree: &TreeUpdate, node: NodeId) -> Option<Node> {
        tree.nodes
            .iter()
            .find(|(node_id, _)| *node_id == node)
            .map(|(_, node)| node.clone())
    }

    #[test]
    fn test_a_hidden_control_is_passed_over_and_loses_the_cursor() {
        let mut w = window();
        let now = Instant::now();
        w.kit.feed(&key(Key::Tab, true), now);
        w.kit.feed(&key(Key::Tab, true), now);
        assert_eq!(w.kit.cursor(), Some((w.switch, 0)));

        w.kit.set_shown(w.switch, false, now);

        assert_eq!(w.kit.cursor(), None);
        assert!(!w.kit.is_shown(w.switch));
        let mut order = Vec::new();
        for _ in 0..3 {
            w.kit.feed(&key(Key::Tab, true), now);
            order.push(w.kit.cursor().map(|(id, _)| id));
        }
        assert_eq!(order, [Some(w.button), Some(w.segmented), Some(w.sidebar)]);
        let at = center(&w.kit, w.switch);
        w.kit.pointer(down(at), now);
        assert!(w.kit.pointer(PointerEvent::Up(at), now).is_empty());
        let tree = w.kit.accessibility(1.0);
        assert!(node_of(&tree, control_node(w.switch.0)).is_none());
        let click = ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: control_node(w.switch.0),
            data: None,
        };
        assert!(w.kit.ask(&click, now).is_empty());

        w.kit.set_shown(w.switch, true, now);

        let tree = w.kit.accessibility(1.0);
        assert!(node_of(&tree, control_node(w.switch.0)).is_some());
    }

    struct Scroller {
        kit: Kit,
        pane: PaneId,
        item: Id,
        rows: Vec<Id>,
    }

    /// A sidebar item beside a pane 300 px tall holding ten switches 100 px apart.
    fn scroller() -> Scroller {
        let tokens = tokens(Theme::Light, DesignId::DEFAULT);
        let mut measure =
            TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false));
        let mut kit = Kit::new(Look::new(tokens, Motion::Full));
        let item = kit.add(SidebarItem::new(text::settings_nav_general(), Icon::Gear));
        let size = kit.measure(item, &mut measure);
        kit.place(
            item,
            Rect::new(0.0, 0.0, size.width, size.height),
            &mut measure,
        );
        let pane = kit.add_pane();
        kit.place_pane(pane, Rect::new(200.0, 0.0, 400.0, 300.0), 1000.0);
        let rows: Vec<Id> = (0..10)
            .map(|row| {
                let id = kit.add_in(pane, Switch::unlabeled(format!("{}", row), false));
                let size = kit.measure(id, &mut measure);
                kit.place(
                    id,
                    Rect::new(240.0, 20.0 + row as f32 * 100.0, size.width, size.height),
                    &mut measure,
                );
                id
            })
            .collect();
        Scroller {
            kit,
            pane,
            item,
            rows,
        }
    }

    /// Where control `id` shows in the window with its pane scrolled down by `scroll`.
    fn scrolled_center(kit: &Kit, id: Id, scroll: f32) -> Point {
        let at = center(kit, id);
        Point::new(at.x, at.y - scroll)
    }

    #[test]
    fn test_moving_to_a_control_out_of_view_scrolls_it_in_with_the_window_margin() {
        let mut s = scroller();
        let now = Instant::now();
        let margin = s.kit.look().tokens.space.layout.window_margin;

        for _ in 0..4 {
            s.kit.feed(&key(Key::Tab, true), now);
        }
        assert_eq!(s.kit.cursor(), Some((s.rows[2], 0)));
        assert_eq!(s.kit.pane_scroll(s.pane), 0.0);
        s.kit.feed(&key(Key::Tab, true), now);

        let rect = s.kit.entries[s.rows[3].0].control.rect();
        let expected = (rect.y + rect.height + margin - 300.0).round();
        assert_eq!(s.kit.cursor(), Some((s.rows[3], 0)));
        assert_eq!(s.kit.pane_scroll(s.pane), expected);

        s.kit.feed(&shift_tab(), now);
        s.kit.feed(&shift_tab(), now);
        s.kit.feed(&shift_tab(), now);
        assert_eq!(s.kit.cursor(), Some((s.rows[0], 0)));
        assert_eq!(s.kit.pane_scroll(s.pane), 0.0);
        s.kit.feed(&shift_tab(), now);
        assert_eq!(s.kit.cursor(), Some((s.item, 0)));
        assert_eq!(s.kit.pane_scroll(s.pane), 0.0);
    }

    #[test]
    fn test_the_wheel_scrolls_a_pane_and_clicks_land_where_its_controls_show() {
        let mut s = scroller();
        let now = Instant::now();

        s.kit.pointer(
            PointerEvent::Wheel {
                at: Point::new(300.0, 150.0),
                dx: 0.0,
                dy: 200.0,
            },
            now,
        );
        assert_eq!(s.kit.pane_scroll(s.pane), 200.0);

        let shown = scrolled_center(&s.kit, s.rows[3], 200.0);
        s.kit.pointer(down(shown), now);
        let events = s.kit.pointer(PointerEvent::Up(shown), now);
        assert_eq!(events, [Event::Changed(s.rows[3])]);
        assert!(s.kit.control::<Switch>(s.rows[3]).expect("switch").is_on());

        let below = scrolled_center(&s.kit, s.rows[5], 200.0);
        assert!(below.y > 300.0);
        s.kit.pointer(down(below), now);
        assert!(s.kit.pointer(PointerEvent::Up(below), now).is_empty());

        s.kit.pointer(
            PointerEvent::Wheel {
                at: Point::new(100.0, 150.0),
                dx: 0.0,
                dy: 200.0,
            },
            now,
        );
        assert_eq!(s.kit.pane_scroll(s.pane), 200.0);
    }

    #[test]
    fn test_page_keys_and_a_drag_on_the_bar_scroll_the_pane() {
        let mut s = scroller();
        let now = Instant::now();
        let margin = s.kit.look().tokens.space.layout.window_margin;
        s.kit.focus(s.rows[0], Device::Keyboard, now);

        s.kit.feed(&key(Key::PageDown, true), now);
        assert_eq!(s.kit.pane_scroll(s.pane), (300.0 - margin).round());
        s.kit.feed(&key(Key::End, true), now);
        assert_eq!(s.kit.pane_scroll(s.pane), 700.0);
        s.kit.feed(&key(Key::Home, true), now);
        assert_eq!(s.kit.pane_scroll(s.pane), 0.0);

        s.kit.pointer(down(Point::new(597.0, 299.0)), now);
        assert_eq!(s.kit.pane_scroll(s.pane), 700.0);
        s.kit
            .pointer(PointerEvent::Moved(Point::new(597.0, -40.0)), now);
        assert_eq!(s.kit.pane_scroll(s.pane), 0.0);
        s.kit
            .pointer(PointerEvent::Up(Point::new(597.0, -40.0)), now);
        s.kit
            .pointer(PointerEvent::Moved(Point::new(597.0, 299.0)), now);
        assert_eq!(s.kit.pane_scroll(s.pane), 0.0);
    }

    #[test]
    fn test_a_pane_reads_as_a_scroll_view_moved_up_by_its_scroll() {
        let mut s = scroller();
        let now = Instant::now();
        s.kit.pointer(
            PointerEvent::Wheel {
                at: Point::new(300.0, 150.0),
                dx: 0.0,
                dy: 200.0,
            },
            now,
        );

        let tree = s.kit.accessibility(1.0);
        let window = node_of(&tree, NodeId(0)).expect("window");
        let pane = node_of(&tree, pane_node(0)).expect("pane");
        let row = node_of(&tree, control_node(s.rows[0].0)).expect("row");

        assert_eq!(window.children(), [control_node(s.item.0), pane_node(0)]);
        assert_eq!(pane.role(), Role::ScrollView);
        assert_eq!(pane.children().len(), 10);
        assert_eq!(pane.scroll_y(), Some(200.0));
        assert_eq!(pane.scroll_y_max(), Some(700.0));
        let coeffs = pane.transform().expect("transform").as_coeffs();
        assert_eq!((coeffs[4], coeffs[5]), (0.0, -200.0));
        assert!(row.supports_action(Action::ScrollIntoView));

        let scroll_down = ActionRequest {
            action: Action::ScrollDown,
            target_tree: TreeId::ROOT,
            target_node: pane_node(0),
            data: None,
        };
        s.kit.ask(&scroll_down, now);
        let margin = s.kit.look().tokens.space.layout.window_margin;
        assert_eq!(s.kit.pane_scroll(s.pane), (200.0 + 300.0 - margin).round());
        let into_view = ActionRequest {
            action: Action::ScrollIntoView,
            target_tree: TreeId::ROOT,
            target_node: control_node(s.rows[0].0),
            data: None,
        };
        s.kit.ask(&into_view, now);
        assert_eq!(s.kit.pane_scroll(s.pane), 0.0);
    }

    #[test]
    fn test_a_new_look_keeps_each_control_in_place() {
        let mut w = window();
        let now = Instant::now();
        let before: Vec<Rect> = w.kit.entries.iter().map(|e| e.control.rect()).collect();
        let dark = tokens(Theme::Dark, DesignId::DEFAULT);

        MEASURE.with_borrow_mut(|measure| {
            w.kit
                .set_look(Look::new(dark, Motion::Reduced), measure, now);
        });

        let after: Vec<Rect> = w.kit.entries.iter().map(|e| e.control.rect()).collect();
        assert_eq!(before, after);
        assert!(std::ptr::eq(w.kit.look().tokens, dark));
        assert_eq!(w.kit.look().motion, Motion::Reduced);
    }

    #[test]
    fn test_text_reads_as_a_heading_or_a_label_and_a_hint_describes_its_control() {
        let tokens = tokens(Theme::Light, DesignId::DEFAULT);
        let mut kit = Kit::new(Look::new(tokens, Motion::Full));
        let title = kit.add(Text::new(TextKind::Title, text::settings_nav_general()));
        let name = kit.add(Text::new(TextKind::Name, text::settings_couch_label()));
        let switch = kit.add(Switch::unlabeled(text::settings_couch_label(), false));
        kit.set_description(switch, Some(text::settings_couch_hint().to_owned()));
        let now = Instant::now();

        kit.feed(&key(Key::Tab, true), now);

        assert_eq!(kit.cursor(), Some((switch, 0)));
        let tree = kit.accessibility(1.0);
        let title = node_of(&tree, control_node(title.0)).expect("title");
        let name = node_of(&tree, control_node(name.0)).expect("name");
        let switch = node_of(&tree, control_node(switch.0)).expect("switch");
        assert_eq!(title.role(), Role::Heading);
        assert_eq!(title.level(), Some(2));
        assert_eq!(title.label(), Some(text::settings_nav_general()));
        assert_eq!(name.role(), Role::Label);
        assert_eq!(name.value(), Some(text::settings_couch_label()));
        assert_eq!(switch.description(), Some(text::settings_couch_hint()));
    }
}
