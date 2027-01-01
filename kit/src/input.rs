use std::{collections::HashMap, time::Instant};

use codehud_core::{
    ControllerFamily, DeviceId, InputConfig, InputEvent, Key, Modifiers, PadButton,
};
use codehud_render::Point;

use crate::look::Look;

/// Pointer input over a window, in logical px of its content.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum PointerEvent {
    /// The pointer moved to this point.
    Moved(Point),
    /// The pointer left the window.
    Left,
    /// The primary button went down.
    Down(Click),
    /// The primary button came up here.
    Up(Point),
    /// The wheel or a trackpad scrolled over `at` by `dx` and `dy` logical px: positive shows
    /// what lies further right and further down.
    Wheel {
        /// Where the pointer is.
        at: Point,
        /// The horizontal distance.
        dx: f32,
        /// The vertical distance.
        dy: f32,
    },
}

/// A press of the primary button: where, which click of a run it is (2 for a double click, as
/// the system counts them), and the modifiers held.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Click {
    /// Where it went down.
    pub at: Point,
    /// Its place in a run of clicks, from 1.
    pub count: u32,
    /// The modifiers held.
    pub modifiers: Modifiers,
}

impl Click {
    /// A single click at `at` with no modifier held.
    #[must_use]
    pub fn single(at: Point) -> Self {
        Self {
            at,
            count: 1,
            modifiers: Modifiers::default(),
        }
    }
}

/// The kind of device that moved the cursor last, which decides how the cursor shows: aimed
/// after a controller, focused after a key, not at all after the pointer (as `:focus-visible`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Device {
    /// A mouse or trackpad.
    #[default]
    Pointer,
    /// The keyboard.
    Keyboard,
    /// A game controller.
    Controller,
}

/// Which way a step goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Up the window.
    Up,
    /// Down the window.
    Down,
    /// Toward the start of a line.
    Left,
    /// Toward its end.
    Right,
}

/// What keys and controller input ask of the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Nav {
    /// Tab: the next control in focus order.
    Next,
    /// Shift+Tab: the previous one.
    Previous,
    /// An arrow, the D-pad or the right stick.
    Step(Direction),
    /// Page Up (`Up`) or Page Down (`Down`).
    Page(Direction),
    /// Home (`Up`) or End (`Down`).
    Edge(Direction),
    /// Return, Space or the confirm button went down.
    Press,
    /// It came up again.
    Release,
    /// Escape or the back button.
    Back,
}

/// What repeats while it is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Pad(DeviceId, PadButton),
    Stick(DeviceId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Held {
    source: Source,
    direction: Direction,
    next: Instant,
}

/// Turns keys and controller input into cursor steps. A held D-pad or stick steps once, again
/// after `timing.repeat-delay`, then every `timing.repeat-interval` (D090); keys repeat as the
/// system repeats them.
#[derive(Debug, Clone)]
pub(crate) struct Navigator {
    look: Look,
    dead_zone: f32,
    families: HashMap<DeviceId, ControllerFamily>,
    stick: HashMap<DeviceId, Direction>,
    held: Option<Held>,
}

impl Navigator {
    pub(crate) fn new(look: Look) -> Self {
        Self {
            look,
            dead_zone: InputConfig::from_tokens(look.tokens).stick.dead_zone,
            families: HashMap::new(),
            stick: HashMap::new(),
            held: None,
        }
    }

    /// Takes the repeat timing and the stick's dead zone from `look`, keeping what is held.
    pub(crate) fn set_look(&mut self, look: Look) {
        self.look = look;
        self.dead_zone = InputConfig::from_tokens(look.tokens).stick.dead_zone;
    }

    /// The steps `event` gives, with the kind of device it came from; `None` when it asks
    /// nothing of the cursor.
    pub(crate) fn handle(&mut self, event: &InputEvent, now: Instant) -> Option<(Device, Nav)> {
        match event {
            InputEvent::Key(input) => {
                let nav = match (input.key?, input.down, input.repeat) {
                    (Key::Tab, true, _) if input.modifiers.shift => Nav::Previous,
                    (Key::Tab, true, _) => Nav::Next,
                    (Key::Up, true, _) => Nav::Step(Direction::Up),
                    (Key::Down, true, _) => Nav::Step(Direction::Down),
                    (Key::Left, true, _) => Nav::Step(Direction::Left),
                    (Key::Right, true, _) => Nav::Step(Direction::Right),
                    (Key::PageUp, true, _) => Nav::Page(Direction::Up),
                    (Key::PageDown, true, _) => Nav::Page(Direction::Down),
                    (Key::Home, true, _) => Nav::Edge(Direction::Up),
                    (Key::End, true, _) => Nav::Edge(Direction::Down),
                    (Key::Space | Key::Enter | Key::NumpadEnter, true, false) => Nav::Press,
                    (Key::Space | Key::Enter | Key::NumpadEnter, false, _) => Nav::Release,
                    (Key::Escape, true, false) => Nav::Back,
                    _ => return None,
                };
                Some((Device::Keyboard, nav))
            }
            InputEvent::PadConnected { device, family } => {
                self.families.insert(*device, *family);
                None
            }
            InputEvent::PadDisconnected { device } => {
                self.families.remove(device);
                self.stick.remove(device);
                if self
                    .held
                    .is_some_and(|held| held.source_device() == *device)
                {
                    self.held = None;
                }
                None
            }
            InputEvent::PadButton {
                device,
                button,
                down,
            } => self
                .pad_button(*device, *button, *down, now)
                .map(|nav| (Device::Controller, nav)),
            InputEvent::RightStick { device, position } => {
                let tilt = position.tilt();
                let direction = (tilt.magnitude >= self.dead_zone).then(|| facing(tilt.angle));
                let before = self.stick.get(device).copied();
                match direction {
                    Some(direction) => self.stick.insert(*device, direction),
                    None => self.stick.remove(device),
                };
                if direction == before {
                    return None;
                }
                if self
                    .held
                    .is_some_and(|held| held.source == Source::Stick(*device))
                {
                    self.held = None;
                }
                let direction = direction?;
                self.hold(Source::Stick(*device), direction, now);
                Some((Device::Controller, Nav::Step(direction)))
            }
            _ => None,
        }
    }

    /// The repeated step due by `now`, if any.
    pub(crate) fn tick(&mut self, now: Instant) -> Option<Nav> {
        let held = self.held.as_mut()?;
        if now < held.next {
            return None;
        }
        held.next = now + self.look.repeat_interval;
        Some(Nav::Step(held.direction))
    }

    /// When the next repeated step is due.
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.held.map(|held| held.next)
    }

    /// Whether `event` is Escape or the back button going down, which closes what is open
    /// before anything else sees it (D096).
    pub(crate) fn is_back(&self, event: &InputEvent) -> bool {
        match event {
            InputEvent::Key(input) => input.key == Some(Key::Escape) && input.down && !input.repeat,
            InputEvent::PadButton {
                device,
                button,
                down: true,
            } => {
                let family = self
                    .families
                    .get(device)
                    .copied()
                    .unwrap_or(ControllerFamily::Other);
                *button == family.back()
            }
            _ => false,
        }
    }

    /// Forgets a held D-pad or stick, so it steps no more.
    pub(crate) fn let_go(&mut self) {
        self.held = None;
    }

    fn pad_button(
        &mut self,
        device: DeviceId,
        button: PadButton,
        down: bool,
        now: Instant,
    ) -> Option<Nav> {
        let family = self
            .families
            .get(&device)
            .copied()
            .unwrap_or(ControllerFamily::Other);
        let direction = match button {
            PadButton::DpadUp => Some(Direction::Up),
            PadButton::DpadDown => Some(Direction::Down),
            PadButton::DpadLeft => Some(Direction::Left),
            PadButton::DpadRight => Some(Direction::Right),
            _ => None,
        };
        if let Some(direction) = direction {
            let source = Source::Pad(device, button);
            if down {
                self.hold(source, direction, now);
                return Some(Nav::Step(direction));
            }
            if self.held.is_some_and(|held| held.source == source) {
                self.held = None;
            }
            return None;
        }
        if button == family.confirm() {
            return Some(if down { Nav::Press } else { Nav::Release });
        }
        (button == family.back() && down).then_some(Nav::Back)
    }

    fn hold(&mut self, source: Source, direction: Direction, now: Instant) {
        self.held = Some(Held {
            source,
            direction,
            next: now + self.look.repeat_delay,
        });
    }
}

impl Held {
    fn source_device(&self) -> DeviceId {
        match self.source {
            Source::Pad(device, _) | Source::Stick(device) => device,
        }
    }
}

/// The step a stick leaning at `angle` (degrees clockwise from up) takes: the nearest of the
/// four directions.
fn facing(angle: f32) -> Direction {
    match angle {
        a if (45.0..135.0).contains(&a) => Direction::Right,
        a if (135.0..225.0).contains(&a) => Direction::Down,
        a if (225.0..315.0).contains(&a) => Direction::Left,
        _ => Direction::Up,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use codehud_core::{
        KeyInput, Modifiers, StickPosition,
        theme::{DesignId, Theme, tokens},
    };
    use codehud_render::Motion;

    use super::*;

    fn navigator() -> Navigator {
        Navigator::new(Look::new(
            tokens(Theme::Light, DesignId::DEFAULT),
            Motion::Full,
        ))
    }

    fn key(key: Key, down: bool, shift: bool) -> InputEvent {
        InputEvent::Key(KeyInput {
            key: Some(key),
            down,
            repeat: false,
            modifiers: Modifiers {
                shift,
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

    #[test]
    fn test_keys_step_tab_and_press() {
        let mut nav = navigator();
        let now = Instant::now();

        assert_eq!(
            nav.handle(&key(Key::Tab, true, true), now),
            Some((Device::Keyboard, Nav::Previous))
        );
        assert_eq!(
            nav.handle(&key(Key::Right, true, false), now),
            Some((Device::Keyboard, Nav::Step(Direction::Right)))
        );
        assert_eq!(
            nav.handle(&key(Key::Space, true, false), now),
            Some((Device::Keyboard, Nav::Press))
        );
        assert_eq!(
            nav.handle(&key(Key::Space, false, false), now),
            Some((Device::Keyboard, Nav::Release))
        );
        assert_eq!(nav.handle(&key(Key::A, true, false), now), None);
    }

    #[test]
    fn test_a_held_dpad_repeats_after_the_delay_at_the_interval() {
        let mut nav = navigator();
        let start = Instant::now();

        let first = nav.handle(&pad(PadButton::DpadDown, true), start);
        let early = nav.tick(start + Duration::from_millis(399));
        let second = nav.tick(start + Duration::from_millis(400));
        let third = nav.tick(start + Duration::from_millis(520));
        nav.handle(
            &pad(PadButton::DpadDown, false),
            start + Duration::from_millis(530),
        );

        assert_eq!(
            first,
            Some((Device::Controller, Nav::Step(Direction::Down)))
        );
        assert_eq!(early, None);
        assert_eq!(second, Some(Nav::Step(Direction::Down)));
        assert_eq!(third, Some(Nav::Step(Direction::Down)));
        assert_eq!(nav.next_deadline(), None);
    }

    #[test]
    fn test_the_stick_steps_once_per_lean_past_the_dead_zone() {
        let mut nav = navigator();
        let now = Instant::now();
        let stick = |x: f32, y: f32| InputEvent::RightStick {
            device: DeviceId(1),
            position: StickPosition { x, y },
        };

        let small = nav.handle(&stick(0.2, 0.0), now);
        let lean = nav.handle(&stick(0.9, 0.1), now);
        let still = nav.handle(&stick(1.0, 0.0), now);
        let back = nav.handle(&stick(0.0, 0.0), now);

        assert_eq!(small, None);
        assert_eq!(
            lean,
            Some((Device::Controller, Nav::Step(Direction::Right)))
        );
        assert_eq!(still, None);
        assert_eq!(back, None);
        assert_eq!(nav.next_deadline(), None);
    }

    #[test]
    fn test_confirm_and_back_follow_the_controller_family() {
        let mut nav = navigator();
        let now = Instant::now();
        nav.handle(
            &InputEvent::PadConnected {
                device: DeviceId(1),
                family: ControllerFamily::Nintendo,
            },
            now,
        );

        assert_eq!(
            nav.handle(&pad(PadButton::FaceRight, true), now),
            Some((Device::Controller, Nav::Press))
        );
        assert_eq!(
            nav.handle(&pad(PadButton::FaceBottom, true), now),
            Some((Device::Controller, Nav::Back))
        );
    }
}
