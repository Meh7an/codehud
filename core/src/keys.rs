//! The keyboard's vocabulary: physical keys named after the W3C UI Events `code` values, shortened
//! (`KeyA` is `a`, `ArrowUp` is `up`), and the modifiers held with them.

macro_rules! keys {
    ($($variant:ident = $code:literal => $name:literal,)+) => {
        /// A physical key, by its place on a US layout, as global shortcuts read it.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum Key {
            $(
                #[doc = concat!("W3C `", $code, "`, written `", $name, "`.")]
                $variant,
            )+
        }

        impl Key {
            /// Every key CodeHUD names.
            pub const ALL: &'static [Key] = &[$(Key::$variant,)+];

            /// The key's name in settings, such as `space` or `page_up`.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Key::$variant => $name,)+
                }
            }

            /// The key's W3C UI Events `code` value, such as `Space` or `PageUp`.
            pub const fn code(self) -> &'static str {
                match self {
                    $(Key::$variant => $code,)+
                }
            }
        }
    };
}

keys! {
    A = "KeyA" => "a",
    B = "KeyB" => "b",
    C = "KeyC" => "c",
    D = "KeyD" => "d",
    E = "KeyE" => "e",
    F = "KeyF" => "f",
    G = "KeyG" => "g",
    H = "KeyH" => "h",
    I = "KeyI" => "i",
    J = "KeyJ" => "j",
    K = "KeyK" => "k",
    L = "KeyL" => "l",
    M = "KeyM" => "m",
    N = "KeyN" => "n",
    O = "KeyO" => "o",
    P = "KeyP" => "p",
    Q = "KeyQ" => "q",
    R = "KeyR" => "r",
    S = "KeyS" => "s",
    T = "KeyT" => "t",
    U = "KeyU" => "u",
    V = "KeyV" => "v",
    W = "KeyW" => "w",
    X = "KeyX" => "x",
    Y = "KeyY" => "y",
    Z = "KeyZ" => "z",
    Digit0 = "Digit0" => "0",
    Digit1 = "Digit1" => "1",
    Digit2 = "Digit2" => "2",
    Digit3 = "Digit3" => "3",
    Digit4 = "Digit4" => "4",
    Digit5 = "Digit5" => "5",
    Digit6 = "Digit6" => "6",
    Digit7 = "Digit7" => "7",
    Digit8 = "Digit8" => "8",
    Digit9 = "Digit9" => "9",
    F1 = "F1" => "f1",
    F2 = "F2" => "f2",
    F3 = "F3" => "f3",
    F4 = "F4" => "f4",
    F5 = "F5" => "f5",
    F6 = "F6" => "f6",
    F7 = "F7" => "f7",
    F8 = "F8" => "f8",
    F9 = "F9" => "f9",
    F10 = "F10" => "f10",
    F11 = "F11" => "f11",
    F12 = "F12" => "f12",
    F13 = "F13" => "f13",
    F14 = "F14" => "f14",
    F15 = "F15" => "f15",
    F16 = "F16" => "f16",
    F17 = "F17" => "f17",
    F18 = "F18" => "f18",
    F19 = "F19" => "f19",
    F20 = "F20" => "f20",
    F21 = "F21" => "f21",
    F22 = "F22" => "f22",
    F23 = "F23" => "f23",
    F24 = "F24" => "f24",
    Space = "Space" => "space",
    Enter = "Enter" => "enter",
    Escape = "Escape" => "escape",
    Tab = "Tab" => "tab",
    Backspace = "Backspace" => "backspace",
    Delete = "Delete" => "delete",
    Insert = "Insert" => "insert",
    Home = "Home" => "home",
    End = "End" => "end",
    PageUp = "PageUp" => "page_up",
    PageDown = "PageDown" => "page_down",
    Up = "ArrowUp" => "up",
    Down = "ArrowDown" => "down",
    Left = "ArrowLeft" => "left",
    Right = "ArrowRight" => "right",
    Minus = "Minus" => "minus",
    Equal = "Equal" => "equal",
    BracketLeft = "BracketLeft" => "bracket_left",
    BracketRight = "BracketRight" => "bracket_right",
    Backslash = "Backslash" => "backslash",
    IntlBackslash = "IntlBackslash" => "intl_backslash",
    Semicolon = "Semicolon" => "semicolon",
    Quote = "Quote" => "quote",
    Backquote = "Backquote" => "backquote",
    Comma = "Comma" => "comma",
    Period = "Period" => "period",
    Slash = "Slash" => "slash",
    Numpad0 = "Numpad0" => "numpad_0",
    Numpad1 = "Numpad1" => "numpad_1",
    Numpad2 = "Numpad2" => "numpad_2",
    Numpad3 = "Numpad3" => "numpad_3",
    Numpad4 = "Numpad4" => "numpad_4",
    Numpad5 = "Numpad5" => "numpad_5",
    Numpad6 = "Numpad6" => "numpad_6",
    Numpad7 = "Numpad7" => "numpad_7",
    Numpad8 = "Numpad8" => "numpad_8",
    Numpad9 = "Numpad9" => "numpad_9",
    NumpadAdd = "NumpadAdd" => "numpad_add",
    NumpadSubtract = "NumpadSubtract" => "numpad_subtract",
    NumpadMultiply = "NumpadMultiply" => "numpad_multiply",
    NumpadDivide = "NumpadDivide" => "numpad_divide",
    NumpadDecimal = "NumpadDecimal" => "numpad_decimal",
    NumpadEnter = "NumpadEnter" => "numpad_enter",
}

const DIGITS: [Key; 10] = [
    Key::Digit0,
    Key::Digit1,
    Key::Digit2,
    Key::Digit3,
    Key::Digit4,
    Key::Digit5,
    Key::Digit6,
    Key::Digit7,
    Key::Digit8,
    Key::Digit9,
];

const NUMPAD_DIGITS: [Key; 10] = [
    Key::Numpad0,
    Key::Numpad1,
    Key::Numpad2,
    Key::Numpad3,
    Key::Numpad4,
    Key::Numpad5,
    Key::Numpad6,
    Key::Numpad7,
    Key::Numpad8,
    Key::Numpad9,
];

impl Key {
    /// The key named `name`, as [`Key::name`] writes it.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|key| key.name() == name)
    }

    /// The digit a number key types, on the main row or the number pad.
    pub fn digit(self) -> Option<u8> {
        let position = DIGITS
            .iter()
            .position(|key| *key == self)
            .or_else(|| NUMPAD_DIGITS.iter().position(|key| *key == self))?;
        u8::try_from(position).ok()
    }
}

/// The modifiers held with a key: Alt is Option on macOS; Meta is Command on macOS, the Windows
/// key on Windows and Super on Linux.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers {
    /// Control.
    pub ctrl: bool,
    /// Alt, or Option on macOS.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// Meta: Command, the Windows key or Super.
    pub meta: bool,
}

impl Modifiers {
    /// No modifier held.
    pub const NONE: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
        meta: false,
    };

    /// Whether Control or Meta is held, which makes a key a shortcut rather than typing.
    pub const fn is_shortcut(self) -> bool {
        self.ctrl || self.meta
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_key_names_are_unique_lowercase_words() {
        for (index, key) in Key::ALL.iter().enumerate() {
            let name = key.name();
            assert!(
                name.bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'),
                "{name}"
            );
            assert_eq!(Key::from_name(name), Some(*key));
            assert!(
                Key::ALL[index + 1..]
                    .iter()
                    .all(|other| other.name() != name),
                "{name} twice"
            );
        }
    }

    #[test]
    fn test_key_from_name_refuses_unknown_and_full_w3c_names() {
        for name in ["", "key_a", "arrow_up", "Space", "hyper", "ctrl"] {
            assert_eq!(Key::from_name(name), None, "{name}");
        }
        assert_eq!(Key::from_name("page_up"), Some(Key::PageUp));
    }

    #[test]
    fn test_key_code_is_the_w3c_value() {
        assert_eq!(Key::A.code(), "KeyA");
        assert_eq!(Key::Space.code(), "Space");
        assert_eq!(Key::PageUp.code(), "PageUp");
        assert_eq!(Key::Numpad9.code(), "Numpad9");
        for (index, key) in Key::ALL.iter().enumerate() {
            assert!(
                Key::ALL[index + 1..]
                    .iter()
                    .all(|other| other.code() != key.code()),
                "{} twice",
                key.code()
            );
        }
    }

    #[test]
    fn test_key_digit_reads_both_rows() {
        assert_eq!(Key::Digit3.digit(), Some(3));
        assert_eq!(Key::Numpad9.digit(), Some(9));
        assert_eq!(Key::Digit0.digit(), Some(0));
        assert_eq!(Key::A.digit(), None);
    }
}
