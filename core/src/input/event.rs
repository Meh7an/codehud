//! Input from every source as one platform-free stream: the desktop backends (M3.2, M6.1, M7.1)
//! and the in-game capture (M6.9, M7.2, M7.4) each turn what they read into [`InputEvent`]s.

use codehud_shared::surface::InputReport;

use crate::{
    controls::PadButton,
    input::{ControllerFamily, StickPosition},
    keys::{Key, Modifiers},
};

/// A controller, numbered by the backend that reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeviceId(pub u32);

/// A key going down or up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyInput {
    /// The key, or `None` for one CodeHUD has no name for.
    pub key: Option<Key>,
    /// Whether it went down.
    pub down: bool,
    /// Whether the system is repeating a held key.
    pub repeat: bool,
    /// The modifiers held.
    pub modifiers: Modifiers,
    /// The text it types after the keyboard layout, if any.
    pub text: Option<String>,
}

/// One input event from any source.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum InputEvent {
    /// A controller connected; the backend tells its family (from its vendor id, or on macOS
    /// from GameController's product category).
    PadConnected {
        /// The controller.
        device: DeviceId,
        /// Its family.
        family: ControllerFamily,
    },
    /// A controller went away.
    PadDisconnected {
        /// The controller.
        device: DeviceId,
    },
    /// A controller button went down or up.
    PadButton {
        /// The controller.
        device: DeviceId,
        /// The button.
        button: PadButton,
        /// Whether it went down.
        down: bool,
    },
    /// A controller's right stick moved.
    RightStick {
        /// The controller.
        device: DeviceId,
        /// Where it is now.
        position: StickPosition,
    },
    /// A key went down or up.
    Key(KeyInput),
    /// Text from an input method, such as a finished composition.
    Text(String),
    /// What an input method is composing, shown at the caret until it arrives as
    /// [`InputEvent::Text`]; empty text ends the composition.
    Preedit {
        /// The text being composed.
        text: String,
        /// The byte range the input method selects in `text`: its caret when empty, the part
        /// being converted otherwise; `None` hides the caret.
        cursor: Option<(usize, usize)>,
    },
}

const XINPUT_BUTTONS: [(u32, PadButton); 14] = [
    (0x0001, PadButton::DpadUp),
    (0x0002, PadButton::DpadDown),
    (0x0004, PadButton::DpadLeft),
    (0x0008, PadButton::DpadRight),
    (0x0010, PadButton::Menu),
    (0x0020, PadButton::View),
    (0x0040, PadButton::LeftStick),
    (0x0080, PadButton::RightStick),
    (0x0100, PadButton::LeftShoulder),
    (0x0200, PadButton::RightShoulder),
    (0x1000, PadButton::FaceBottom),
    (0x2000, PadButton::FaceRight),
    (0x4000, PadButton::FaceLeft),
    (0x8000, PadButton::FaceTop),
];

const XINPUT_TRIGGER_THRESHOLD: u16 = 30;
const LEFT_TRIGGER_BIT: u32 = 1 << 16;
const RIGHT_TRIGGER_BIT: u32 = 1 << 17;
const STICK_RANGE: f32 = 32767.0;

/// Turns the in-game capture's reports into events for one controller. Pad reports hold the
/// whole state in XInput's layout, so the reader keeps the last one and sends what changed; the
/// first report only sets where things stand. Typed text passes through. Key reports carry the
/// system's own key codes and give no events until each system's table exists (M6.9, M7.2,
/// M7.4); pointer reports give none, since the ring is aimed with the stick and the keyboard.
#[derive(Debug, Clone)]
pub struct ReportReader {
    device: DeviceId,
    last: Option<(u32, StickPosition)>,
}

impl ReportReader {
    /// A reader whose pad events come from `device`.
    pub const fn new(device: DeviceId) -> Self {
        Self { device, last: None }
    }

    /// The events `report` brings.
    pub fn read(&mut self, report: &InputReport) -> Vec<InputEvent> {
        match report {
            InputReport::Pad {
                buttons,
                right_x,
                right_y,
                left_trigger,
                right_trigger,
                ..
            } => {
                let pressed = pressed_bits(*buttons, *left_trigger, *right_trigger);
                let position = StickPosition::new(stick_axis(*right_x), stick_axis(*right_y));
                self.changes(pressed, position)
            }
            InputReport::Text(chunk) => vec![InputEvent::Text(chunk.as_str().to_owned())],
            _ => Vec::new(),
        }
    }

    fn changes(&mut self, pressed: u32, position: StickPosition) -> Vec<InputEvent> {
        let Some((before, was)) = self.last.replace((pressed, position)) else {
            return Vec::new();
        };
        let mut events: Vec<InputEvent> = XINPUT_BUTTONS
            .iter()
            .copied()
            .chain([
                (LEFT_TRIGGER_BIT, PadButton::LeftTrigger),
                (RIGHT_TRIGGER_BIT, PadButton::RightTrigger),
            ])
            .filter(|(bit, _)| (before ^ pressed) & bit != 0)
            .map(|(bit, button)| InputEvent::PadButton {
                device: self.device,
                button,
                down: pressed & bit != 0,
            })
            .collect();
        if position != was {
            events.push(InputEvent::RightStick {
                device: self.device,
                position,
            });
        }
        events
    }
}

fn pressed_bits(buttons: u32, left_trigger: u16, right_trigger: u16) -> u32 {
    let mut pressed = buttons & 0xffff;
    if left_trigger > XINPUT_TRIGGER_THRESHOLD {
        pressed |= LEFT_TRIGGER_BIT;
    }
    if right_trigger > XINPUT_TRIGGER_THRESHOLD {
        pressed |= RIGHT_TRIGGER_BIT;
    }
    pressed
}

fn stick_axis(value: i16) -> f32 {
    (f32::from(value) / STICK_RANGE).max(-1.0)
}

#[cfg(test)]
mod tests {
    use codehud_shared::surface::{Modifiers, TextChunk};

    use super::*;

    const DEVICE: DeviceId = DeviceId(7);

    fn pad(buttons: u32, right_x: i16, right_y: i16, right_trigger: u16) -> InputReport {
        InputReport::Pad {
            buttons,
            left_x: 0,
            left_y: 0,
            right_x,
            right_y,
            left_trigger: 0,
            right_trigger,
        }
    }

    #[test]
    fn test_report_reader_first_report_sets_the_baseline() {
        let mut reader = ReportReader::new(DEVICE);

        assert!(reader.read(&pad(0x0080, 100, 0, 0)).is_empty());
    }

    #[test]
    fn test_report_reader_sends_what_changed() {
        let mut reader = ReportReader::new(DEVICE);
        reader.read(&pad(0, 0, 0, 0));

        let events = reader.read(&pad(0x0080 | 0x8000, 0, 32767, 200));

        assert_eq!(
            events,
            vec![
                InputEvent::PadButton {
                    device: DEVICE,
                    button: PadButton::RightStick,
                    down: true,
                },
                InputEvent::PadButton {
                    device: DEVICE,
                    button: PadButton::FaceTop,
                    down: true,
                },
                InputEvent::PadButton {
                    device: DEVICE,
                    button: PadButton::RightTrigger,
                    down: true,
                },
                InputEvent::RightStick {
                    device: DEVICE,
                    position: StickPosition::new(0.0, 1.0),
                },
            ]
        );
        let released = reader.read(&pad(0x8000, 0, 32767, 20));
        assert_eq!(released.len(), 2, "{released:?}");
        assert!(released.contains(&InputEvent::PadButton {
            device: DEVICE,
            button: PadButton::RightStick,
            down: false,
        }));
    }

    #[test]
    fn test_report_reader_clamps_the_lowest_axis_value() {
        assert_eq!(stick_axis(i16::MIN), -1.0);
        assert_eq!(stick_axis(0), 0.0);
    }

    #[test]
    fn test_report_reader_passes_text_and_drops_keys() {
        let mut reader = ReportReader::new(DEVICE);
        let text = TextChunk::new("سلام").expect("fits");
        let key = InputReport::Key {
            code: 0x20,
            scan: 0x39,
            down: true,
            modifiers: Modifiers::SHIFT,
        };

        assert_eq!(
            reader.read(&InputReport::Text(text)),
            vec![InputEvent::Text("سلام".to_owned())]
        );
        assert!(reader.read(&key).is_empty());
    }
}
