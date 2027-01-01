//! The input model: one state machine that turns [`InputEvent`]s into HUD [`Intent`]s, fed the
//! time so it runs the same over a real controller and over synthetic tests.
//!
//! The HUD is in one of three phases:
//! - closed: only the summon binding does anything; every other input belongs to the game;
//! - held open: the opener is held (hold, aim, release; D043), and letting go picks the aimed
//!   item or cancels;
//! - open: the opener is up; the stick or the keyboard aims, and a click picks (the stick button
//!   or Return; a centered stick click goes back); the keyboard summon closes it again.
//!
//! The caller gives the items the stick can aim at: [`InputModel::open_ring`] after
//! [`Intent::Summon`], after a pick and after [`Intent::Back`], whenever the HUD shows another
//! ring; [`InputModel::set_ring`] when the shown ring's items change. It calls
//! [`InputModel::close`] when the HUD closes for any other reason, and [`InputModel::tick`] at
//! [`InputModel::next_deadline`].

use std::{collections::HashMap, mem, time::Instant};

use crate::{
    controls::{KeyChord, PadBinding, PadButton},
    input::{
        ControllerFamily, Depth, DeviceId, GlyphSet, InputConfig, InputEvent, KeyInput, Ring, Slot,
        StickPosition, TYPE_INSTEAD, Tilt,
    },
    keys::{Key, Modifiers},
    settings::Controls,
};

/// What the HUD should do, in the order it happened.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Intent {
    /// The opener went down with the HUD closed: open the HUD and give its ring with
    /// [`InputModel::open_ring`].
    Summon,
    /// The ring's delay passed with nothing picked: draw it (D053).
    RingShown,
    /// The stick moved while the HUD is open: its direction and the ring it reaches, for drawing
    /// the aim and scrolling the reading panel.
    Tilt {
        /// Where the stick leans.
        tilt: Tilt,
        /// The ring it reaches.
        depth: Depth,
    },
    /// The aimed item changed; `None` when nothing is aimed.
    Aim(Option<Slot>),
    /// The held opener came up on an item after the ring drew: open it, or send it on the
    /// backup (D043, D046).
    Release(Slot),
    /// An item was picked before its ring drew, by letting go of the opener or by a click: a
    /// flick (D053).
    Flick(Slot),
    /// A click picked an item after its ring drew: send it (D043).
    Click(Slot),
    /// The HUD closes with nothing picked: the held opener came up with nothing aimed, or the
    /// keyboard summon was pressed again.
    Cancel,
    /// Go back: the back button, Escape or a centered stick click.
    Back,
    /// A hold to confirm started on an item.
    HoldStarted(Slot),
    /// The item was held long enough. In a click, [`Intent::Click`] follows at once; with the
    /// opener held, the item is picked when the opener comes up.
    HoldConfirmed(Slot),
    /// The hold ended early, by letting go or aiming away; nothing was picked.
    HoldCancelled(Slot),
    /// The confirm button went down: A on Xbox, cross on PlayStation, A on Nintendo (D048).
    Confirm,
    /// Open the settings ring (D047).
    Settings,
    /// Type instead (D048).
    TypeInstead,
    /// Text typed with the HUD open, which opens Other with it (D043).
    Text(String),
    /// The glyphs changed to follow the device last touched (D048).
    Glyphs(GlyphSet),
    /// A remap capture got the button pressed.
    CapturedButton(PadButton),
    /// A remap capture got the chord pressed.
    CapturedChord(KeyChord),
    /// A remap capture was cancelled with Escape.
    CaptureCancelled,
}

/// The bindings the model listens for. A game's own opener replaces the controller summon
/// (D042, D046).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bindings {
    /// Open the HUD on a controller; held, it opens while held (hold, aim, release).
    pub summon_pad: PadBinding,
    /// Open the HUD on the keyboard.
    pub summon_key: KeyChord,
    /// Open the settings ring on a controller while the HUD is open.
    pub settings_pad: PadBinding,
    /// Open the settings ring on the keyboard while the HUD is open.
    pub settings_key: KeyChord,
}

impl Bindings {
    /// The bindings in the Controls settings.
    pub fn from_controls(controls: &Controls) -> Self {
        Self {
            summon_pad: controls.summon_controller(),
            summon_key: controls.summon_keyboard(),
            settings_pad: controls.settings_controller(),
            settings_key: controls.settings_keyboard(),
        }
    }
}

impl Default for Bindings {
    fn default() -> Self {
        Self::from_controls(&Controls::default())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Closed,
    HeldOpen { opener: DeviceId, button: PadButton },
    Open { click: Option<Clicker> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Clicker {
    Stick(DeviceId),
    Return,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hold {
    slot: Slot,
    since: Instant,
    confirmed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct StickState {
    tilt: Tilt,
    depth: Depth,
}

/// Turns input events into HUD intents; see the module documentation for the phases and what
/// the caller provides.
#[derive(Debug)]
pub struct InputModel {
    config: InputConfig,
    bindings: Bindings,
    ring: Ring,
    phase: Phase,
    ring_due: Option<Instant>,
    aim: Option<Slot>,
    stick_slot: Option<Slot>,
    left: Option<(Slot, Instant)>,
    hold: Option<Hold>,
    latched: bool,
    sticks: HashMap<DeviceId, StickState>,
    families: HashMap<DeviceId, ControllerFamily>,
    active: Option<DeviceId>,
    glyphs: GlyphSet,
    capturing: bool,
    intents: Vec<Intent>,
}

impl InputModel {
    /// A closed HUD with no ring, keyboard glyphs and no controller seen.
    pub fn new(config: InputConfig, bindings: Bindings) -> Self {
        Self {
            config,
            bindings,
            ring: Ring::default(),
            phase: Phase::Closed,
            ring_due: None,
            aim: None,
            stick_slot: None,
            left: None,
            hold: None,
            latched: false,
            sticks: HashMap::new(),
            families: HashMap::new(),
            active: None,
            glyphs: GlyphSet::default(),
            capturing: false,
            intents: Vec::new(),
        }
    }

    /// Listens for `bindings` from now on.
    pub fn set_bindings(&mut self, bindings: Bindings) {
        self.bindings = bindings;
    }

    /// The glyphs of the device last touched.
    pub fn glyphs(&self) -> GlyphSet {
        self.glyphs
    }

    /// Whether the HUD is open, held or not.
    pub fn is_open(&self) -> bool {
        self.phase != Phase::Closed
    }

    /// The aimed item.
    pub fn aim(&self) -> Option<Slot> {
        self.aim
    }

    /// The intents since the last call, oldest first.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        mem::take(&mut self.intents)
    }

    /// When [`InputModel::tick`] next has something to do: the ring drawing, a hold filling, or
    /// the release grace running out.
    pub fn next_deadline(&self) -> Option<Instant> {
        let grace_end = self.left.map(|(_, at)| at + self.config.release_grace);
        [self.ring_due, grace_end, self.hold_due()]
            .into_iter()
            .flatten()
            .min()
    }

    /// Does what was due by `now`, in time order.
    pub fn tick(&mut self, now: Instant) {
        while let Some(due) = self.next_deadline().filter(|due| *due <= now) {
            self.fire(due);
        }
    }

    /// Takes one event that happened at `now`.
    pub fn handle(&mut self, event: InputEvent, now: Instant) {
        self.tick(now);
        match event {
            InputEvent::PadConnected { device, family } => {
                self.families.insert(device, family);
            }
            InputEvent::PadDisconnected { device } => self.disconnect(device),
            InputEvent::PadButton {
                device,
                button,
                down: true,
            } => self.button_down(device, button, now),
            InputEvent::PadButton {
                device,
                button,
                down: false,
            } => self.button_up(device, button, now),
            InputEvent::RightStick { device, position } => self.stick(device, position, now),
            InputEvent::Key(input) => self.key(input, now),
            InputEvent::Text(text) => {
                if self.is_open() && !self.capturing && !text.is_empty() {
                    self.emit(Intent::Text(text));
                }
            }
            InputEvent::Preedit { .. } => {}
        }
    }

    /// Shows `ring` as a new ring, such as a chat's answers after a pick: its delay starts
    /// again, and the stick aims in it at once.
    pub fn open_ring(&mut self, ring: Ring, now: Instant) {
        self.tick(now);
        self.ring = ring;
        if self.is_open() {
            self.ring_due = Some(now + self.config.ring_delay);
        }
        self.reaim(now, false);
    }

    /// Changes the shown ring's items, keeping its delay and a keyboard aim that still fits.
    pub fn set_ring(&mut self, ring: Ring, now: Instant) {
        self.tick(now);
        self.ring = ring;
        self.reaim(now, true);
    }

    /// Closes the HUD without an intent, as when it closes for a reason of its own.
    pub fn close(&mut self) {
        self.phase = Phase::Closed;
        self.ring_due = None;
        self.reset_aim();
    }

    /// Takes the next button or chord pressed as a binding for the remap field, instead of
    /// acting on it.
    pub fn begin_capture(&mut self) {
        self.capturing = true;
    }

    /// Stops a remap capture.
    pub fn cancel_capture(&mut self) {
        self.capturing = false;
    }

    fn emit(&mut self, intent: Intent) {
        self.intents.push(intent);
    }

    fn hold_due(&self) -> Option<Instant> {
        self.hold
            .filter(|hold| !hold.confirmed && self.aim == Some(hold.slot))
            .map(|hold| hold.since + self.config.hold_to_confirm)
    }

    fn fire(&mut self, due: Instant) {
        let grace = self.config.release_grace;
        if self.ring_due == Some(due) {
            self.ring_due = None;
            self.emit(Intent::RingShown);
        } else if let Some((slot, _)) = self.left.filter(|(_, at)| *at + grace == due) {
            self.left = None;
            if self.hold.is_some_and(|hold| hold.slot == slot) {
                self.hold = None;
                self.emit(Intent::HoldCancelled(slot));
            }
        } else if let Some(hold) = self.hold.filter(|_| self.hold_due() == Some(due)) {
            self.hold = Some(Hold {
                confirmed: true,
                ..hold
            });
            self.emit(Intent::HoldConfirmed(hold.slot));
            if matches!(self.phase, Phase::Open { click: Some(_) }) {
                self.pick(hold.slot, false);
            }
        }
    }

    fn button_down(&mut self, device: DeviceId, button: PadButton, now: Instant) {
        if self.capturing {
            self.capturing = false;
            self.emit(Intent::CapturedButton(button));
            return;
        }
        self.touch(device);
        match self.phase {
            Phase::Closed => {
                if button == self.bindings.summon_pad.button {
                    self.summon(Some(device), now);
                }
            }
            Phase::HeldOpen { .. } => {
                if button == self.bindings.settings_pad.button {
                    self.emit(Intent::Settings);
                }
            }
            Phase::Open { click: Some(_) } => {}
            Phase::Open { click: None } => {
                let family = self.family(device);
                if button == self.bindings.settings_pad.button {
                    self.emit(Intent::Settings);
                } else if button == PadButton::RightStick {
                    self.press_click(Clicker::Stick(device), now);
                } else if button == family.back() {
                    self.emit(Intent::Back);
                } else if button == family.confirm() {
                    self.emit(Intent::Confirm);
                } else if button == TYPE_INSTEAD {
                    self.emit(Intent::TypeInstead);
                }
            }
        }
    }

    fn button_up(&mut self, device: DeviceId, button: PadButton, now: Instant) {
        match self.phase {
            Phase::HeldOpen {
                opener,
                button: held,
            } if opener == device && held == button => {
                self.release_opener(now);
            }
            Phase::Open {
                click: Some(Clicker::Stick(clicker)),
            } if clicker == device && button == PadButton::RightStick => {
                self.release_click(Clicker::Stick(device), now);
            }
            _ => {}
        }
    }

    fn stick(&mut self, device: DeviceId, position: StickPosition, now: Instant) {
        let tilt = position.tilt();
        let before = self
            .sticks
            .get(&device)
            .map_or(Depth::Centered, |s| s.depth);
        let depth = self.config.stick.depth(tilt.magnitude, before);
        self.sticks.insert(device, StickState { tilt, depth });
        if self.capturing {
            return;
        }
        if depth != Depth::Centered {
            self.touch(device);
        } else if self.active != Some(device) {
            return;
        }
        if !self.is_open() {
            return;
        }
        if self.latched {
            self.latched = depth != Depth::Centered;
            return;
        }
        self.emit(Intent::Tilt { tilt, depth });
        let slot = self.ring.hit(tilt.angle, depth);
        if slot != self.stick_slot {
            self.stick_slot = slot;
            self.set_aim(slot, now, slot.is_none());
        }
    }

    fn key(&mut self, input: KeyInput, now: Instant) {
        if self.capturing {
            self.capture_key(&input);
            return;
        }
        if input.down && !input.repeat {
            self.set_glyphs(GlyphSet::Keyboard);
        }
        let pressed = input.down && !input.repeat;
        match (self.phase, input.key) {
            (Phase::Closed, Some(key)) if pressed => {
                if self.bindings.summon_key.matches(key, input.modifiers) {
                    self.summon(None, now);
                }
            }
            (Phase::HeldOpen { .. }, Some(key)) if pressed => {
                if self.bindings.settings_key.matches(key, input.modifiers) {
                    self.emit(Intent::Settings);
                }
            }
            (Phase::Open { click }, _) if input.down => self.key_down_open(input, click, now),
            (
                Phase::Open {
                    click: Some(Clicker::Return),
                },
                Some(key),
            ) if is_enter(key) => self.release_click(Clicker::Return, now),
            _ => {}
        }
    }

    fn key_down_open(&mut self, input: KeyInput, click: Option<Clicker>, now: Instant) {
        let Some(key) = input.key else {
            if !input.repeat {
                self.typed(input);
            }
            return;
        };
        let step = arrow_step(key);
        if input.repeat {
            if let Some(forward) = step {
                self.step_aim(forward, now);
            }
            return;
        }
        if self.bindings.summon_key.matches(key, input.modifiers) {
            if click.is_none() {
                self.cancel_hold();
                self.emit(Intent::Cancel);
                self.close();
            }
        } else if self.bindings.settings_key.matches(key, input.modifiers) {
            self.emit(Intent::Settings);
        } else if key == Key::Escape {
            self.emit(Intent::Back);
        } else if is_enter(key) {
            if click.is_none() {
                self.press_click(Clicker::Return, now);
            }
        } else if let Some(forward) = step {
            self.step_aim(forward, now);
        } else if let Some(digit) = key.digit().filter(|digit| *digit > 0) {
            let slot = Slot::new(usize::from(digit - 1));
            if slot.index() < self.ring.len() {
                self.set_aim(Some(slot), now, false);
            }
        } else {
            self.typed(input);
        }
    }

    fn capture_key(&mut self, input: &KeyInput) {
        let Some(key) = input.key.filter(|_| input.down && !input.repeat) else {
            return;
        };
        self.capturing = false;
        if key == Key::Escape && input.modifiers == Modifiers::NONE {
            self.emit(Intent::CaptureCancelled);
        } else {
            self.emit(Intent::CapturedChord(KeyChord::new(key, input.modifiers)));
        }
    }

    fn typed(&mut self, input: KeyInput) {
        if input.modifiers.is_shortcut() {
            return;
        }
        if let Some(text) = input
            .text
            .filter(|text| !text.is_empty() && !text.chars().all(char::is_control))
        {
            self.emit(Intent::Text(text));
        }
    }

    fn disconnect(&mut self, device: DeviceId) {
        self.families.remove(&device);
        self.sticks.remove(&device);
        if self.active == Some(device) {
            self.active = None;
        }
        match self.phase {
            Phase::HeldOpen { opener, .. } if opener == device => {
                self.cancel_hold();
                self.emit(Intent::Cancel);
                self.close();
            }
            Phase::Open {
                click: Some(Clicker::Stick(clicker)),
            } if clicker == device => {
                self.cancel_hold();
                self.phase = Phase::Open { click: None };
            }
            _ => {}
        }
    }

    fn summon(&mut self, device: Option<DeviceId>, now: Instant) {
        self.phase = match device {
            Some(opener) if self.bindings.summon_pad.hold => Phase::HeldOpen {
                opener,
                button: self.bindings.summon_pad.button,
            },
            _ => Phase::Open { click: None },
        };
        self.ring_due = Some(now + self.config.ring_delay);
        self.reset_aim();
        self.latched = self.active_stick().depth != Depth::Centered;
        self.emit(Intent::Summon);
    }

    fn press_click(&mut self, clicker: Clicker, now: Instant) {
        self.phase = Phase::Open {
            click: Some(clicker),
        };
        self.start_hold(now);
    }

    fn release_opener(&mut self, now: Instant) {
        match self.target(now) {
            Some(slot) if !self.needs_hold(slot) || self.hold_confirmed(slot) => {
                self.pick(slot, true);
            }
            Some(slot) => {
                self.hold = None;
                self.emit(Intent::HoldCancelled(slot));
                self.emit(Intent::Cancel);
                self.close();
            }
            None => {
                self.emit(Intent::Cancel);
                self.close();
            }
        }
    }

    fn release_click(&mut self, clicker: Clicker, now: Instant) {
        self.phase = Phase::Open { click: None };
        match self.target(now) {
            Some(slot) if self.needs_hold(slot) => {
                self.hold = None;
                self.emit(Intent::HoldCancelled(slot));
            }
            Some(slot) => self.pick(slot, false),
            None => {
                if matches!(clicker, Clicker::Stick(_)) {
                    self.emit(Intent::Back);
                }
            }
        }
    }

    fn pick(&mut self, slot: Slot, released: bool) {
        let intent = if self.ring_due.is_some() {
            Intent::Flick(slot)
        } else if released {
            Intent::Release(slot)
        } else {
            Intent::Click(slot)
        };
        self.emit(intent);
        self.phase = Phase::Open { click: None };
        self.ring = Ring::default();
        self.ring_due = None;
        self.reset_aim();
    }

    fn target(&self, now: Instant) -> Option<Slot> {
        self.aim.or_else(|| {
            self.left
                .filter(|(_, at)| now < *at + self.config.release_grace)
                .map(|(slot, _)| slot)
        })
    }

    fn set_aim(&mut self, aim: Option<Slot>, now: Instant, centered_by_stick: bool) {
        if aim == self.aim {
            return;
        }
        let before = self.aim;
        self.aim = aim;
        self.emit(Intent::Aim(aim));
        if let (Some(slot), None, true) = (before, aim, centered_by_stick) {
            self.left = Some((slot, now));
            return;
        }
        self.left = None;
        if self.hold.is_some_and(|hold| Some(hold.slot) != aim) {
            self.cancel_hold();
        }
        self.start_hold(now);
    }

    fn start_hold(&mut self, now: Instant) {
        let holding = matches!(
            self.phase,
            Phase::HeldOpen { .. } | Phase::Open { click: Some(_) }
        );
        let Some(slot) = self.aim.filter(|slot| holding && self.needs_hold(*slot)) else {
            return;
        };
        if self.hold.is_none() {
            self.hold = Some(Hold {
                slot,
                since: now,
                confirmed: false,
            });
            self.emit(Intent::HoldStarted(slot));
        }
    }

    fn cancel_hold(&mut self) {
        if let Some(hold) = self.hold.take() {
            self.emit(Intent::HoldCancelled(hold.slot));
        }
    }

    fn step_aim(&mut self, forward: bool, now: Instant) {
        let len = self.ring.len();
        if len == 0 {
            return;
        }
        let index = match (self.aim, forward) {
            (None, true) => 0,
            (None, false) => len - 1,
            (Some(slot), true) => (slot.index() + 1) % len,
            (Some(slot), false) => (slot.index() + len - 1) % len,
        };
        self.set_aim(Some(Slot::new(index)), now, false);
    }

    fn reaim(&mut self, now: Instant, keep_keyboard_aim: bool) {
        let stick = self.active_stick();
        let stick_slot = if self.latched {
            None
        } else {
            self.ring.hit(stick.tilt.angle, stick.depth)
        };
        self.stick_slot = stick_slot;
        let keyboard = self.aim.filter(|slot| {
            keep_keyboard_aim && stick_slot.is_none() && slot.index() < self.ring.len()
        });
        self.set_aim(stick_slot.or(keyboard), now, false);
    }

    fn reset_aim(&mut self) {
        self.aim = None;
        self.stick_slot = None;
        self.left = None;
        self.hold = None;
        self.latched = false;
    }

    fn needs_hold(&self, slot: Slot) -> bool {
        self.ring.item(slot).is_some_and(|item| item.hold)
    }

    fn hold_confirmed(&self, slot: Slot) -> bool {
        self.hold
            .is_some_and(|hold| hold.slot == slot && hold.confirmed)
    }

    fn active_stick(&self) -> StickState {
        self.active
            .and_then(|device| self.sticks.get(&device).copied())
            .unwrap_or_default()
    }

    fn family(&self, device: DeviceId) -> ControllerFamily {
        self.families
            .get(&device)
            .copied()
            .unwrap_or(ControllerFamily::Other)
    }

    fn touch(&mut self, device: DeviceId) {
        self.active = Some(device);
        self.set_glyphs(self.family(device).glyphs());
    }

    fn set_glyphs(&mut self, glyphs: GlyphSet) {
        if glyphs != self.glyphs {
            self.glyphs = glyphs;
            self.emit(Intent::Glyphs(glyphs));
        }
    }
}

fn is_enter(key: Key) -> bool {
    matches!(key, Key::Enter | Key::NumpadEnter)
}

fn arrow_step(key: Key) -> Option<bool> {
    match key {
        Key::Down | Key::Right => Some(true),
        Key::Up | Key::Left => Some(false),
        _ => None,
    }
}

impl Default for InputModel {
    fn default() -> Self {
        Self::new(InputConfig::default(), Bindings::default())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::input::RingItem;

    const PAD: DeviceId = DeviceId(1);
    const OTHER_PAD: DeviceId = DeviceId(2);

    struct Driver {
        model: InputModel,
        start: Instant,
    }

    impl Driver {
        fn new() -> Self {
            Self::with(Bindings::default())
        }

        fn with(bindings: Bindings) -> Self {
            Self {
                model: InputModel::new(InputConfig::default(), bindings),
                start: Instant::now(),
            }
        }

        fn config(&self) -> InputConfig {
            self.model.config
        }

        fn at(&self, ms: u64) -> Instant {
            self.start + Duration::from_millis(ms)
        }

        fn send(&mut self, event: InputEvent, ms: u64) {
            let now = self.at(ms);
            self.model.handle(event, now);
        }

        fn press(&mut self, button: PadButton, ms: u64) {
            self.pad(PAD, button, true, ms);
        }

        fn lift(&mut self, button: PadButton, ms: u64) {
            self.pad(PAD, button, false, ms);
        }

        fn pad(&mut self, device: DeviceId, button: PadButton, down: bool, ms: u64) {
            self.send(
                InputEvent::PadButton {
                    device,
                    button,
                    down,
                },
                ms,
            );
        }

        fn tilt(&mut self, angle: f32, magnitude: f32, ms: u64) {
            self.tilt_on(PAD, angle, magnitude, ms);
        }

        fn tilt_on(&mut self, device: DeviceId, angle: f32, magnitude: f32, ms: u64) {
            let radians = angle.to_radians();
            let position = StickPosition::new(magnitude * radians.sin(), magnitude * radians.cos());
            self.send(InputEvent::RightStick { device, position }, ms);
        }

        fn aim_fan(&mut self, angle: f32, ms: u64) {
            let stick = self.config().stick;
            self.tilt(angle, (stick.dead_zone + stick.outer_ring_exit) / 2.0, ms);
        }

        fn center(&mut self, ms: u64) {
            self.tilt(0.0, 0.0, ms);
        }

        fn key(&mut self, key: Key, modifiers: Modifiers, text: Option<&str>, ms: u64) {
            for down in [true, false] {
                self.key_edge(key, down, modifiers, text, ms);
            }
        }

        fn key_edge(
            &mut self,
            key: Key,
            down: bool,
            modifiers: Modifiers,
            text: Option<&str>,
            ms: u64,
        ) {
            let input = KeyInput {
                key: Some(key),
                down,
                repeat: false,
                modifiers,
                text: text.filter(|_| down).map(str::to_owned),
            };
            self.send(InputEvent::Key(input), ms);
        }

        fn open_ring(&mut self, ring: Ring, ms: u64) {
            let now = self.at(ms);
            self.model.open_ring(ring, now);
        }

        fn tick(&mut self, ms: u64) {
            let now = self.at(ms);
            self.model.tick(now);
        }

        fn intents(&mut self) -> Vec<Intent> {
            self.model
                .take_intents()
                .into_iter()
                .filter(|intent| !matches!(intent, Intent::Tilt { .. } | Intent::Glyphs(_)))
                .collect()
        }
    }

    fn slot(index: usize) -> Slot {
        Slot::new(index)
    }

    fn circle(count: usize) -> Ring {
        let angles = Ring::spread(count, 0.0, 360.0 - 360.0 / count as f32);
        Ring::new(angles.into_iter().map(RingItem::new).collect()).expect("fits")
    }

    fn answers_with_hold() -> Ring {
        Ring::new(vec![
            RingItem::new(0.0),
            RingItem::held(90.0),
            RingItem::new(180.0),
        ])
        .expect("fits")
    }

    fn summon_mods() -> Modifiers {
        let chord = Bindings::default().summon_key;
        assert_eq!(chord.key(), Key::Space);
        chord.modifiers()
    }

    fn summoned() -> Driver {
        let mut driver = Driver::new();
        driver.press(PadButton::RightStick, 0);
        driver.open_ring(circle(8), 0);
        assert_eq!(driver.intents(), vec![Intent::Summon]);
        driver
    }

    fn in_chat(ring: Ring) -> Driver {
        let mut driver = summoned();
        driver.aim_fan(90.0, 50);
        driver.lift(PadButton::RightStick, 100);
        driver.center(110);
        driver.open_ring(ring, 120);
        driver.tick(400);
        assert_eq!(
            driver.intents(),
            vec![
                Intent::Aim(Some(slot(2))),
                Intent::Flick(slot(2)),
                Intent::RingShown
            ]
        );
        driver
    }

    #[test]
    fn test_slow_aim_draws_the_ring_and_releases_on_the_chat() {
        let mut driver = summoned();

        driver.aim_fan(90.0, 100);
        driver.tick(300);
        driver.lift(PadButton::RightStick, 400);

        assert_eq!(
            driver.intents(),
            vec![
                Intent::Aim(Some(slot(2))),
                Intent::RingShown,
                Intent::Release(slot(2))
            ]
        );
        assert!(driver.model.is_open());
    }

    #[test]
    fn test_fast_flick_acts_without_drawing_the_ring() {
        let mut driver = summoned();

        driver.aim_fan(180.0, 50);
        driver.lift(PadButton::RightStick, 120);
        driver.tick(1000);

        assert_eq!(
            driver.intents(),
            vec![Intent::Aim(Some(slot(4))), Intent::Flick(slot(4))]
        );
        assert_eq!(driver.model.next_deadline(), None);
    }

    #[test]
    fn test_centered_release_cancels() {
        let mut driver = summoned();

        driver.lift(PadButton::RightStick, 300);

        assert_eq!(driver.intents(), vec![Intent::RingShown, Intent::Cancel]);
        assert!(!driver.model.is_open());
    }

    #[test]
    fn test_plain_click_cancels_without_drawing_the_ring() {
        let mut driver = summoned();
        let click = driver.config().ring_delay - Duration::from_millis(85);

        driver.lift(PadButton::RightStick, click.as_millis() as u64);

        assert_eq!(driver.intents(), vec![Intent::Cancel]);
    }

    #[test]
    fn test_ring_draws_at_the_ring_delay() {
        let mut driver = summoned();
        let delay = driver.config().ring_delay;

        assert_eq!(driver.model.next_deadline(), Some(driver.at(0) + delay));
        driver.tick(delay.as_millis() as u64 - 1);
        assert!(driver.intents().is_empty());
        driver.tick(delay.as_millis() as u64);
        assert_eq!(driver.intents(), vec![Intent::RingShown]);
    }

    #[test]
    fn test_tilt_held_at_the_press_aims_nothing_until_recentered() {
        let mut driver = Driver::new();
        driver.aim_fan(90.0, 0);
        driver.press(PadButton::RightStick, 10);
        driver.open_ring(circle(8), 10);
        driver.aim_fan(95.0, 60);
        driver.lift(PadButton::RightStick, 200);
        assert_eq!(driver.intents(), vec![Intent::Summon, Intent::Cancel]);

        driver.aim_fan(90.0, 1000);
        driver.press(PadButton::RightStick, 1010);
        driver.open_ring(circle(8), 1010);
        driver.center(1100);
        driver.aim_fan(180.0, 1150);
        driver.lift(PadButton::RightStick, 1400);

        assert_eq!(
            driver.intents(),
            vec![
                Intent::Summon,
                Intent::Aim(Some(slot(4))),
                Intent::RingShown,
                Intent::Release(slot(4))
            ]
        );
    }

    #[test]
    fn test_release_grace_keeps_a_flick_whose_stick_sprang_back() {
        let mut driver = summoned();
        let grace = driver.config().release_grace.as_millis() as u64;

        driver.aim_fan(90.0, 40);
        driver.center(80);
        driver.lift(PadButton::RightStick, 80 + grace - 1);

        assert_eq!(
            driver.intents(),
            vec![
                Intent::Aim(Some(slot(2))),
                Intent::Aim(None),
                Intent::Flick(slot(2))
            ]
        );
    }

    #[test]
    fn test_release_after_the_grace_cancels() {
        let mut driver = summoned();
        let grace = driver.config().release_grace.as_millis() as u64;

        driver.aim_fan(90.0, 40);
        driver.center(80);
        driver.lift(PadButton::RightStick, 80 + grace);

        assert_eq!(
            driver.intents(),
            vec![
                Intent::Aim(Some(slot(2))),
                Intent::Aim(None),
                Intent::Cancel
            ]
        );
    }

    #[test]
    fn test_full_tilt_aims_the_outer_ring_with_a_fall_back_band() {
        let mut driver = summoned();
        let mut items: Vec<RingItem> = Ring::spread(8, 0.0, 315.0)
            .into_iter()
            .map(RingItem::new)
            .collect();
        items.extend(Ring::spread(3, 0.0, 90.0).into_iter().map(RingItem::new));
        driver.open_ring(Ring::new(items).expect("fits"), 0);
        let stick = driver.config().stick;

        driver.tilt(90.0, stick.outer_ring + 0.02, 50);
        driver.tilt(90.0, (stick.outer_ring_exit + stick.outer_ring) / 2.0, 60);
        driver.tilt(90.0, stick.outer_ring_exit - 0.05, 70);
        driver.tilt(90.0, (stick.outer_ring_exit + stick.outer_ring) / 2.0, 80);

        assert_eq!(
            driver.intents(),
            vec![Intent::Aim(Some(slot(10))), Intent::Aim(Some(slot(2)))]
        );
    }

    #[test]
    fn test_click_in_an_open_chat_sends_on_release() {
        let mut driver = in_chat(circle(3));

        driver.aim_fan(120.0, 500);
        driver.press(PadButton::RightStick, 600);
        assert_eq!(driver.intents(), vec![Intent::Aim(Some(slot(1)))]);
        driver.lift(PadButton::RightStick, 700);

        assert_eq!(driver.intents(), vec![Intent::Click(slot(1))]);
    }

    #[test]
    fn test_centered_click_goes_back() {
        let mut driver = in_chat(circle(3));

        driver.press(PadButton::RightStick, 500);
        driver.lift(PadButton::RightStick, 650);

        assert_eq!(driver.intents(), vec![Intent::Back]);
        assert!(driver.model.is_open());
    }

    #[test]
    fn test_flick_click_before_the_answers_draw() {
        let mut driver = summoned();
        driver.aim_fan(90.0, 50);
        driver.lift(PadButton::RightStick, 100);
        driver.center(100);
        driver.open_ring(circle(3), 100);
        driver.aim_fan(240.0, 150);
        driver.press(PadButton::RightStick, 180);
        driver.lift(PadButton::RightStick, 250);

        assert_eq!(
            driver.intents(),
            vec![
                Intent::Aim(Some(slot(2))),
                Intent::Flick(slot(2)),
                Intent::Aim(Some(slot(2))),
                Intent::Flick(slot(2))
            ]
        );
    }

    #[test]
    fn test_hold_to_confirm_click_sends_after_the_hold() {
        let mut driver = in_chat(answers_with_hold());
        let hold = driver.config().hold_to_confirm.as_millis() as u64;
        driver.aim_fan(90.0, 500);
        driver.press(PadButton::RightStick, 600);
        driver.tick(600 + hold - 1);
        assert_eq!(
            driver.intents(),
            vec![Intent::Aim(Some(slot(1))), Intent::HoldStarted(slot(1))]
        );

        driver.tick(600 + hold);
        driver.lift(PadButton::RightStick, 600 + hold + 100);

        assert_eq!(
            driver.intents(),
            vec![Intent::HoldConfirmed(slot(1)), Intent::Click(slot(1))]
        );
    }

    #[test]
    fn test_hold_let_go_early_sends_nothing() {
        let mut driver = in_chat(answers_with_hold());

        driver.aim_fan(90.0, 500);
        driver.press(PadButton::RightStick, 600);
        driver.lift(PadButton::RightStick, 900);

        assert_eq!(
            driver.intents(),
            vec![
                Intent::Aim(Some(slot(1))),
                Intent::HoldStarted(slot(1)),
                Intent::HoldCancelled(slot(1))
            ]
        );
    }

    #[test]
    fn test_hold_aimed_away_cancels_and_the_click_picks_the_new_item() {
        let mut driver = in_chat(answers_with_hold());

        driver.aim_fan(90.0, 500);
        driver.press(PadButton::RightStick, 600);
        driver.aim_fan(180.0, 700);
        driver.lift(PadButton::RightStick, 800);

        assert_eq!(
            driver.intents(),
            vec![
                Intent::Aim(Some(slot(1))),
                Intent::HoldStarted(slot(1)),
                Intent::Aim(Some(slot(2))),
                Intent::HoldCancelled(slot(1)),
                Intent::Click(slot(2))
            ]
        );
    }

    fn backup() -> Driver {
        let mut driver = Driver::with(Bindings {
            summon_pad: PadBinding::hold(PadButton::View),
            ..Bindings::default()
        });
        driver.press(PadButton::View, 0);
        driver.open_ring(answers_with_hold(), 0);
        driver
    }

    #[test]
    fn test_held_opener_needs_the_hold_aimed_before_release() {
        let mut driver = backup();

        driver.aim_fan(90.0, 100);
        driver.lift(PadButton::View, 500);

        assert_eq!(
            driver.intents(),
            vec![
                Intent::Summon,
                Intent::Aim(Some(slot(1))),
                Intent::HoldStarted(slot(1)),
                Intent::RingShown,
                Intent::HoldCancelled(slot(1)),
                Intent::Cancel
            ]
        );
    }

    #[test]
    fn test_held_opener_sends_a_hold_aimed_long_enough() {
        let mut driver = backup();
        let hold = driver.config().hold_to_confirm.as_millis() as u64;

        driver.aim_fan(90.0, 100);
        driver.tick(100 + hold);
        driver.lift(PadButton::View, 100 + hold + 50);

        assert_eq!(
            driver.intents(),
            vec![
                Intent::Summon,
                Intent::Aim(Some(slot(1))),
                Intent::HoldStarted(slot(1)),
                Intent::RingShown,
                Intent::HoldConfirmed(slot(1)),
                Intent::Release(slot(1))
            ]
        );
    }

    #[test]
    fn test_remapped_summon_ignores_the_old_button_and_chord() {
        let mut controls = Controls::default();
        controls.set_controller(
            crate::controls::Action::Summon,
            PadBinding::hold(PadButton::View),
        );
        controls.set_keyboard(
            crate::controls::Action::Summon,
            KeyChord::parse("ctrl+alt+space").expect("parses"),
        );
        let mut driver = Driver::with(Bindings::from_controls(&controls));

        driver.press(PadButton::RightStick, 0);
        driver.key(Key::Space, summon_mods(), None, 10);
        assert!(driver.intents().is_empty());
        let ctrl_alt = Modifiers {
            ctrl: true,
            alt: true,
            ..Modifiers::NONE
        };
        driver.key(Key::Space, ctrl_alt, None, 20);
        assert_eq!(driver.intents(), vec![Intent::Summon]);
        driver.model.close();
        driver.press(PadButton::View, 30);

        assert_eq!(driver.intents(), vec![Intent::Summon]);
    }

    #[test]
    fn test_remapped_settings_button_opens_settings() {
        let mut driver = Driver::with(Bindings {
            settings_pad: PadBinding::press(PadButton::DpadUp),
            ..Bindings::default()
        });
        driver.key(Key::Space, summon_mods(), None, 0);
        driver.intents();

        driver.press(PadButton::FaceTop, 10);
        driver.press(PadButton::DpadUp, 20);

        assert_eq!(driver.intents(), vec![Intent::Settings]);
    }

    #[test]
    fn test_face_buttons_follow_each_controller_family() {
        let mut driver = Driver::new();
        driver.send(
            InputEvent::PadConnected {
                device: PAD,
                family: ControllerFamily::Nintendo,
            },
            0,
        );
        driver.key(Key::Space, summon_mods(), None, 0);
        driver.intents();

        for button in [
            PadButton::FaceBottom,
            PadButton::FaceRight,
            PadButton::FaceLeft,
            PadButton::FaceTop,
        ] {
            driver.press(button, 10);
        }
        driver.pad(OTHER_PAD, PadButton::FaceRight, true, 20);

        assert_eq!(
            driver.intents(),
            vec![
                Intent::Back,
                Intent::Confirm,
                Intent::TypeInstead,
                Intent::Settings,
                Intent::Back
            ]
        );
    }

    #[test]
    fn test_glyphs_follow_the_last_device_touched() {
        let mut driver = Driver::new();
        let stick = driver.config().stick;
        driver.send(
            InputEvent::PadConnected {
                device: PAD,
                family: ControllerFamily::PlayStation,
            },
            0,
        );

        driver.press(PadButton::FaceBottom, 10);
        driver.key(Key::A, Modifiers::NONE, Some("a"), 20);
        driver.tilt_on(OTHER_PAD, 0.0, 1.0, 30);
        driver.tilt(0.0, stick.dead_zone / 2.0, 40);

        assert_eq!(
            driver.model.take_intents(),
            vec![
                Intent::Glyphs(GlyphSet::PlayStation),
                Intent::Glyphs(GlyphSet::Keyboard),
                Intent::Glyphs(GlyphSet::Xbox)
            ]
        );
        assert_eq!(driver.model.glyphs(), GlyphSet::Xbox);
    }

    #[test]
    fn test_keyboard_map_aims_picks_and_goes_back() {
        let mut driver = Driver::new();
        driver.key(Key::Space, summon_mods(), None, 0);
        driver.open_ring(circle(3), 0);
        driver.tick(300);

        driver.key(Key::Down, Modifiers::NONE, None, 310);
        driver.key(Key::Right, Modifiers::NONE, None, 320);
        driver.key(Key::Up, Modifiers::NONE, None, 330);
        driver.key(Key::Left, Modifiers::NONE, None, 340);
        driver.key(Key::Digit3, Modifiers::NONE, Some("3"), 350);
        driver.key(Key::Digit9, Modifiers::NONE, Some("9"), 360);
        driver.key(Key::Escape, Modifiers::NONE, None, 370);
        driver.key(Key::Enter, Modifiers::NONE, None, 380);

        assert_eq!(
            driver.intents(),
            vec![
                Intent::Summon,
                Intent::RingShown,
                Intent::Aim(Some(slot(0))),
                Intent::Aim(Some(slot(1))),
                Intent::Aim(Some(slot(0))),
                Intent::Aim(Some(slot(2))),
                Intent::Back,
                Intent::Click(slot(2))
            ]
        );
    }

    #[test]
    fn test_keyboard_summon_again_closes_the_hud() {
        let mut driver = Driver::new();
        driver.key(Key::Space, summon_mods(), None, 0);
        driver.open_ring(circle(3), 0);
        driver.key(Key::Digit2, Modifiers::NONE, Some("2"), 10);

        driver.key(Key::Space, summon_mods(), None, 20);

        assert_eq!(
            driver.intents(),
            vec![Intent::Summon, Intent::Aim(Some(slot(1))), Intent::Cancel]
        );
        assert!(!driver.model.is_open());
        driver.key(Key::Space, summon_mods(), None, 30);
        assert_eq!(driver.intents(), vec![Intent::Summon]);
    }

    #[test]
    fn test_keyboard_typing_opens_other_and_shortcuts_do_not() {
        let mut driver = Driver::new();
        driver.key(Key::Space, summon_mods(), None, 0);
        driver.open_ring(circle(3), 0);
        driver.intents();
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        };

        driver.key(Key::H, Modifiers::NONE, Some("h"), 10);
        driver.key(Key::H, ctrl, Some("h"), 20);
        driver.key(Key::Tab, Modifiers::NONE, Some("\t"), 30);
        driver.send(InputEvent::Text("ok".to_owned()), 40);

        assert_eq!(
            driver.intents(),
            vec![Intent::Text("h".to_owned()), Intent::Text("ok".to_owned())]
        );
    }

    #[test]
    fn test_settings_chord_opens_settings_only_while_open() {
        let mut driver = Driver::new();
        let settings = Bindings::default().settings_key;

        driver.key(settings.key(), settings.modifiers(), None, 0);
        assert!(driver.intents().is_empty());
        driver.key(Key::Space, summon_mods(), None, 10);
        driver.key(settings.key(), settings.modifiers(), None, 20);

        assert_eq!(driver.intents(), vec![Intent::Summon, Intent::Settings]);
    }

    #[test]
    fn test_closed_hud_passes_other_buttons_to_the_game() {
        let mut driver = Driver::new();

        for button in [
            PadButton::FaceTop,
            PadButton::FaceRight,
            PadButton::FaceLeft,
            PadButton::FaceBottom,
        ] {
            driver.press(button, 10);
        }
        driver.aim_fan(90.0, 20);
        driver.key(Key::Escape, Modifiers::NONE, None, 30);

        assert!(driver.intents().is_empty());
        assert!(!driver.model.is_open());
    }

    #[test]
    fn test_capture_takes_the_next_button_or_chord() {
        let mut driver = Driver::new();
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        };

        driver.model.begin_capture();
        driver.press(PadButton::RightStick, 0);
        driver.lift(PadButton::RightStick, 50);
        driver.model.begin_capture();
        driver.key(Key::K, ctrl, Some("k"), 60);
        driver.model.begin_capture();
        driver.key(Key::Escape, Modifiers::NONE, None, 70);

        assert_eq!(
            driver.intents(),
            vec![
                Intent::CapturedButton(PadButton::RightStick),
                Intent::CapturedChord(KeyChord::parse("ctrl+k").expect("parses")),
                Intent::CaptureCancelled
            ]
        );
        assert!(!driver.model.is_open());
    }

    #[test]
    fn test_controller_lost_mid_hold_cancels() {
        let mut driver = summoned();

        driver.aim_fan(90.0, 50);
        driver.send(InputEvent::PadDisconnected { device: PAD }, 100);

        assert_eq!(
            driver.intents(),
            vec![Intent::Aim(Some(slot(2))), Intent::Cancel]
        );
        assert!(!driver.model.is_open());
    }

    #[test]
    fn test_noise_from_another_controller_keeps_the_aim() {
        let mut driver = summoned();
        let stick = driver.config().stick;

        driver.aim_fan(90.0, 50);
        driver.tilt_on(OTHER_PAD, 180.0, stick.dead_zone / 2.0, 60);
        driver.lift(PadButton::RightStick, 300);

        assert_eq!(
            driver.intents(),
            vec![
                Intent::Aim(Some(slot(2))),
                Intent::RingShown,
                Intent::Release(slot(2))
            ]
        );
    }

    #[test]
    fn test_set_ring_keeps_the_delay_and_a_fitting_keyboard_aim() {
        let mut driver = Driver::new();
        driver.key(Key::Space, summon_mods(), None, 0);
        driver.open_ring(circle(3), 0);
        driver.key(Key::Digit2, Modifiers::NONE, Some("2"), 10);
        let now = driver.at(100);

        driver.model.set_ring(circle(4), now);
        driver.tick(250);

        assert_eq!(
            driver.intents(),
            vec![
                Intent::Summon,
                Intent::Aim(Some(slot(1))),
                Intent::RingShown
            ]
        );
        assert_eq!(driver.model.aim(), Some(slot(1)));
    }
}
