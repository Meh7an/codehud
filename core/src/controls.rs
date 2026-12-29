//! Bindings for the actions the user can remap: controller buttons by position, so the glyphs
//! follow the device in use (D048), and keyboard chords.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A controller button, by its position on the controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PadButton {
    /// The bottom face button: A on Xbox, cross on PlayStation, B on Nintendo.
    FaceBottom,
    /// The right face button: B on Xbox, circle on PlayStation, A on Nintendo.
    FaceRight,
    /// The left face button: X on Xbox, square on PlayStation, Y on Nintendo.
    FaceLeft,
    /// The top face button: Y on Xbox, triangle on PlayStation, X on Nintendo (D047).
    FaceTop,
    /// The left shoulder button.
    LeftShoulder,
    /// The right shoulder button.
    RightShoulder,
    /// The left trigger.
    LeftTrigger,
    /// The right trigger.
    RightTrigger,
    /// Pressing the left stick (L3).
    LeftStick,
    /// Pressing the right stick (R3).
    RightStick,
    /// View on Xbox, Create on PlayStation, minus on Nintendo (D046).
    View,
    /// Menu on Xbox, Options on PlayStation, plus on Nintendo.
    Menu,
    /// The d-pad's up direction.
    DpadUp,
    /// The d-pad's down direction.
    DpadDown,
    /// The d-pad's left direction.
    DpadLeft,
    /// The d-pad's right direction.
    DpadRight,
}

/// A controller binding: a button, pressed or held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PadBinding {
    /// The button.
    pub button: PadButton,
    /// Whether the action needs the button held rather than pressed.
    #[serde(default)]
    pub hold: bool,
}

impl PadBinding {
    /// `button`, pressed.
    pub const fn press(button: PadButton) -> Self {
        Self {
            button,
            hold: false,
        }
    }

    /// `button`, held.
    pub const fn hold(button: PadButton) -> Self {
        Self { button, hold: true }
    }
}

const MODIFIERS: [&str; 4] = ["ctrl", "alt", "shift", "meta"];

/// A keyboard chord, written like `ctrl+alt+space`: modifiers, then one key, in lowercase. The
/// modifiers are `ctrl`, `alt` (Option on macOS), `shift` and `meta` (Command on macOS, the
/// Windows key, Super on Linux); the key is a lowercase name such as `space`, `comma` or `k`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct KeyChord {
    ctrl: bool,
    alt: bool,
    shift: bool,
    meta: bool,
    key: String,
}

impl KeyChord {
    /// Reads a chord such as `ctrl+alt+space`, with the modifiers in any order.
    ///
    /// # Errors
    /// Returns what is wrong: no key, a key that is not a lowercase name, an unknown or
    /// repeated modifier.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut parts: Vec<&str> = text.split('+').collect();
        let key = parts.pop().unwrap_or_default();
        if key.is_empty()
            || MODIFIERS.contains(&key)
            || !key
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        {
            return Err(format!("`{text}` does not end in a lowercase key name"));
        }
        let mut held = [false; MODIFIERS.len()];
        for part in parts {
            let index = MODIFIERS
                .iter()
                .position(|modifier| *modifier == part)
                .ok_or_else(|| format!("`{text}` has `{part}`, which is not a modifier"))?;
            if held[index] {
                return Err(format!("`{text}` repeats `{part}`"));
            }
            held[index] = true;
        }
        let [ctrl, alt, shift, meta] = held;
        Ok(Self {
            ctrl,
            alt,
            shift,
            meta,
            key: key.to_owned(),
        })
    }

    /// A chord from its parts, for the defaults written in code; `key` must be a lowercase name.
    pub(crate) fn from_parts(key: &str, ctrl: bool, alt: bool, shift: bool, meta: bool) -> Self {
        Self {
            ctrl,
            alt,
            shift,
            meta,
            key: key.to_owned(),
        }
    }

    /// The key, such as `space`.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Whether Control is held.
    pub fn ctrl(&self) -> bool {
        self.ctrl
    }

    /// Whether Alt (Option on macOS) is held.
    pub fn alt(&self) -> bool {
        self.alt
    }

    /// Whether Shift is held.
    pub fn shift(&self) -> bool {
        self.shift
    }

    /// Whether Meta (Command, the Windows key, Super) is held.
    pub fn meta(&self) -> bool {
        self.meta
    }
}

impl fmt::Display for KeyChord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let held = [self.ctrl, self.alt, self.shift, self.meta];
        for (modifier, _) in MODIFIERS.iter().zip(held).filter(|(_, held)| *held) {
            write!(formatter, "{modifier}+")?;
        }
        formatter.write_str(&self.key)
    }
}

impl TryFrom<String> for KeyChord {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        Self::parse(&text)
    }
}

impl From<KeyChord> for String {
    fn from(chord: KeyChord) -> Self {
        chord.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_key_chord_writes_modifiers_in_one_order() {
        let chord = KeyChord::parse("meta+alt+ctrl+space").expect("parses");

        assert_eq!(chord.to_string(), "ctrl+alt+meta+space");
        assert!(chord.ctrl() && chord.alt() && chord.meta() && !chord.shift());
        assert_eq!(chord.key(), "space");
        assert_eq!(
            KeyChord::parse("comma").expect("parses").to_string(),
            "comma"
        );
    }

    #[test]
    fn test_key_chord_refuses_broken_text() {
        for text in [
            "",
            "ctrl+",
            "ctrl+alt",
            "ctrl+ctrl+a",
            "hyper+a",
            "ctrl+Space",
            "ctrl++",
        ] {
            assert!(KeyChord::parse(text).is_err(), "{text:?} parsed");
        }
    }

    #[test]
    fn test_pad_binding_round_trips_in_toml() {
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct Holder {
            binding: PadBinding,
        }
        let holder = Holder {
            binding: PadBinding::hold(PadButton::RightStick),
        };

        let text = toml::to_string(&holder).expect("serializes");
        let back: Holder = toml::from_str(&text).expect("parses");

        assert_eq!(back, holder);
        assert!(text.contains("button = \"right_stick\""), "{text}");
        let pressed: Holder =
            toml::from_str("binding = { button = \"face_top\" }").expect("parses");
        assert_eq!(pressed.binding, PadBinding::press(PadButton::FaceTop));
    }
}
