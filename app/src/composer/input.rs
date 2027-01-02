use std::time::{Duration, Instant};

use codehud_core::{InputEvent, Key, KeyInput, Modifiers, theme::Tokens};
use codehud_kit::Click;
use codehud_render::Point;
use objc2_app_kit::NSEvent;
use winit::{
    event::{ElementState, Ime, KeyEvent, MouseScrollDelta},
    keyboard::{ModifiersState, PhysicalKey},
};

/// Turns winit's keys, input method events and clicks into the kit's input, keeping the
/// modifiers held and the run of clicks.
#[derive(Debug)]
pub(crate) struct Translator {
    modifiers: Modifiers,
    double_click: Duration,
    last_click: Option<(Instant, u32)>,
}

impl Translator {
    /// A translator counting clicks by the system's double-click time.
    pub(crate) fn new() -> Self {
        Self {
            modifiers: Modifiers::default(),
            double_click: Duration::from_secs_f64(NSEvent::doubleClickInterval().max(0.0)),
            last_click: None,
        }
    }

    /// The modifiers winit reports held now.
    pub(crate) fn set_modifiers(&mut self, state: ModifiersState) {
        self.modifiers = Modifiers {
            ctrl: state.control_key(),
            alt: state.alt_key(),
            shift: state.shift_key(),
            meta: state.super_key(),
        };
    }

    /// The key winit reports, with the text it types. An input method that took the key sends
    /// its composition as [`ime`] events instead, and winit then sends no key at all.
    pub(crate) fn key(&self, event: &KeyEvent) -> InputEvent {
        InputEvent::Key(KeyInput {
            key: key_of(event.physical_key),
            down: event.state == ElementState::Pressed,
            repeat: event.repeat,
            modifiers: self.modifiers,
            text: event.text.as_ref().map(ToString::to_string),
        })
    }

    /// The primary button going down at `at`: a second click within the system's
    /// double-click time counts on from the first.
    pub(crate) fn click(&mut self, at: Point, now: Instant) -> Click {
        let count = match self.last_click {
            Some((last, count)) if now.saturating_duration_since(last) <= self.double_click => {
                count + 1
            }
            _ => 1,
        };
        self.last_click = Some((now, count));
        Click {
            at,
            count,
            modifiers: self.modifiers,
        }
    }
}

/// The kit's event for an input method's: the composition, or the text it committed.
pub(crate) fn ime(ime: &Ime) -> Option<InputEvent> {
    match ime {
        Ime::Preedit(text, cursor) => Some(InputEvent::Preedit {
            text: text.clone(),
            cursor: *cursor,
        }),
        Ime::Commit(text) => Some(InputEvent::Text(text.clone())),
        Ime::Enabled | Ime::Disabled => None,
    }
}

/// How far the wheel moved, in logical px down and right: a line of body text per line step,
/// pixels divided by the display's `scale`.
pub(crate) fn wheel(delta: MouseScrollDelta, scale: f64, tokens: &Tokens) -> (f32, f32) {
    match delta {
        MouseScrollDelta::LineDelta(x, y) => {
            let line = tokens.type_.body.md.size * tokens.type_.body.md.line_height;
            (-x * line, -y * line)
        }
        MouseScrollDelta::PixelDelta(pixels) => {
            let logical = pixels.to_logical::<f32>(scale);
            (-logical.x, -logical.y)
        }
    }
}

/// The key at `physical`: winit names its key codes after the W3C UI Events `code` values, as
/// core's keys do.
fn key_of(physical: PhysicalKey) -> Option<Key> {
    let PhysicalKey::Code(code) = physical else {
        return None;
    };
    let name = format!("{code:?}");
    Key::ALL.iter().copied().find(|key| key.code() == name)
}

#[cfg(test)]
mod tests {
    use winit::keyboard::KeyCode;

    use super::*;

    #[test]
    fn test_winit_key_codes_name_core_keys() {
        let cases = [
            (KeyCode::KeyA, Key::A),
            (KeyCode::Digit7, Key::Digit7),
            (KeyCode::ArrowLeft, Key::Left),
            (KeyCode::Backspace, Key::Backspace),
            (KeyCode::Enter, Key::Enter),
            (KeyCode::NumpadEnter, Key::NumpadEnter),
            (KeyCode::Backquote, Key::Backquote),
            (KeyCode::PageDown, Key::PageDown),
        ];

        for (code, key) in cases {
            assert_eq!(key_of(PhysicalKey::Code(code)), Some(key), "{code:?}");
        }
    }

    #[test]
    fn test_clicks_in_a_row_count_on_and_a_slow_one_starts_again() {
        let mut translator = Translator::new();
        let start = Instant::now();
        let at = Point::new(10.0, 10.0);
        let slow = translator.double_click + Duration::from_millis(1);

        let counts = [
            translator.click(at, start).count,
            translator.click(at, start + Duration::from_millis(1)).count,
            translator.click(at, start + Duration::from_millis(2)).count,
            translator
                .click(at, start + Duration::from_millis(2) + slow)
                .count,
        ];

        assert_eq!(counts, [1, 2, 3, 1]);
    }

    #[test]
    fn test_an_input_method_composes_then_commits() {
        assert_eq!(
            ime(&Ime::Preedit("に".to_owned(), Some((3, 3)))),
            Some(InputEvent::Preedit {
                text: "に".to_owned(),
                cursor: Some((3, 3))
            })
        );
        assert_eq!(
            ime(&Ime::Commit("日本".to_owned())),
            Some(InputEvent::Text("日本".to_owned()))
        );
        assert_eq!(ime(&Ime::Enabled), None);
    }
}
