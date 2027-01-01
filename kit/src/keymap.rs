use codehud_core::{Key, KeyInput, Modifiers};
use codehud_render::Side;

use crate::editing::{Lines, Movement, Reach};

/// Which system's editing keys a text field follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Keymap {
    /// macOS: Command for shortcuts and the ends of lines and the text, Option for words.
    Mac,
    /// Windows and Linux: Control for shortcuts and words, Home and End for lines.
    Pc,
}

impl Keymap {
    /// The keys of the system CodeHUD was built for.
    #[must_use]
    pub const fn native() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else {
            Self::Pc
        }
    }

    /// What `input` asks of a text field holding `lines`; `None` leaves it to the cursor (Tab,
    /// Escape, a key going up, a shortcut the field has no use for).
    pub(crate) fn command(self, input: &KeyInput, lines: Lines) -> Option<Command> {
        if !input.down {
            return None;
        }
        let modifiers = input.modifiers;
        if let Some(key) = input.key {
            let found = match self {
                Self::Mac => mac(key, modifiers),
                Self::Pc => pc(key, modifiers),
            };
            if found.is_some() {
                return found;
            }
            match key {
                Key::Enter | Key::NumpadEnter if modifiers.shift && lines == Lines::Multi => {
                    return Some(Command::NewLine);
                }
                Key::Enter | Key::NumpadEnter => return Some(Command::Submit),
                Key::Tab | Key::Escape => return None,
                _ => {}
            }
        }
        self.typed(input)
    }

    /// The text `input` types, when no shortcut modifier turns it into a command: Option on
    /// macOS and AltGr (Control with Alt) elsewhere still type.
    fn typed(self, input: &KeyInput) -> Option<Command> {
        let modifiers = input.modifiers;
        let blocked = match self {
            Self::Mac => modifiers.meta || modifiers.ctrl,
            Self::Pc => modifiers.meta || (modifiers.ctrl && !modifiers.alt),
        };
        let text = input.text.as_deref()?;
        if blocked || text.is_empty() || text.chars().any(char::is_control) {
            return None;
        }
        Some(Command::Type(text.to_owned()))
    }
}

impl Default for Keymap {
    fn default() -> Self {
        Self::native()
    }
}

/// What a key asks of a text field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    Move { movement: Movement, extend: bool },
    DeleteBack(Reach),
    DeleteForward(Reach),
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    NewLine,
    Submit,
    Type(String),
}

fn moving(movement: Movement, modifiers: Modifiers) -> Option<Command> {
    Some(Command::Move {
        movement,
        extend: modifiers.shift,
    })
}

fn side(key: Key) -> Side {
    if key == Key::Left {
        Side::Left
    } else {
        Side::Right
    }
}

fn mac(key: Key, modifiers: Modifiers) -> Option<Command> {
    let command = modifiers.meta;
    let reach = if command {
        Reach::Line
    } else if modifiers.alt {
        Reach::Word
    } else {
        Reach::Grapheme
    };
    match key {
        Key::Left | Key::Right if command => moving(Movement::LineEdge(side(key)), modifiers),
        Key::Left | Key::Right if modifiers.alt => moving(Movement::Word(side(key)), modifiers),
        Key::Left | Key::Right => moving(Movement::Grapheme(side(key)), modifiers),
        Key::Up if command => moving(Movement::TextStart, modifiers),
        Key::Down if command => moving(Movement::TextEnd, modifiers),
        Key::Up => moving(Movement::Up, modifiers),
        Key::Down => moving(Movement::Down, modifiers),
        Key::Home => moving(Movement::LineStart, modifiers),
        Key::End => moving(Movement::LineEnd, modifiers),
        Key::PageUp => moving(Movement::TextStart, modifiers),
        Key::PageDown => moving(Movement::TextEnd, modifiers),
        Key::Backspace => Some(Command::DeleteBack(reach)),
        Key::Delete => Some(Command::DeleteForward(reach)),
        Key::A if command => Some(Command::SelectAll),
        Key::C if command => Some(Command::Copy),
        Key::X if command => Some(Command::Cut),
        Key::V if command => Some(Command::Paste),
        Key::Z if command && modifiers.shift => Some(Command::Redo),
        Key::Z if command => Some(Command::Undo),
        _ => None,
    }
}

fn pc(key: Key, modifiers: Modifiers) -> Option<Command> {
    let control = modifiers.ctrl;
    let reach = if control {
        Reach::Word
    } else {
        Reach::Grapheme
    };
    match key {
        Key::Left | Key::Right if control => moving(Movement::WordStart(side(key)), modifiers),
        Key::Left | Key::Right => moving(Movement::Grapheme(side(key)), modifiers),
        Key::Up => moving(Movement::Up, modifiers),
        Key::Down => moving(Movement::Down, modifiers),
        Key::Home if control => moving(Movement::TextStart, modifiers),
        Key::End if control => moving(Movement::TextEnd, modifiers),
        Key::Home => moving(Movement::LineStart, modifiers),
        Key::End => moving(Movement::LineEnd, modifiers),
        Key::PageUp => moving(Movement::TextStart, modifiers),
        Key::PageDown => moving(Movement::TextEnd, modifiers),
        Key::Backspace => Some(Command::DeleteBack(reach)),
        Key::Delete if modifiers.shift && !control => Some(Command::Cut),
        Key::Delete => Some(Command::DeleteForward(reach)),
        Key::Insert if control => Some(Command::Copy),
        Key::Insert if modifiers.shift => Some(Command::Paste),
        Key::A if control => Some(Command::SelectAll),
        Key::C if control => Some(Command::Copy),
        Key::X if control => Some(Command::Cut),
        Key::V if control => Some(Command::Paste),
        Key::Z if control && modifiers.shift => Some(Command::Redo),
        Key::Z | Key::Y if control => Some(if key == Key::Y {
            Command::Redo
        } else {
            Command::Undo
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key, modifiers: Modifiers) -> KeyInput {
        KeyInput {
            key: Some(key),
            down: true,
            repeat: false,
            modifiers,
            text: None,
        }
    }

    fn typing(text: &str, modifiers: Modifiers) -> KeyInput {
        KeyInput {
            key: None,
            down: true,
            repeat: false,
            modifiers,
            text: Some(text.to_owned()),
        }
    }

    const NONE: Modifiers = Modifiers {
        ctrl: false,
        alt: false,
        shift: false,
        meta: false,
    };
    const SHIFT: Modifiers = Modifiers {
        shift: true,
        ..NONE
    };
    const META: Modifiers = Modifiers { meta: true, ..NONE };
    const ALT: Modifiers = Modifiers { alt: true, ..NONE };
    const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };

    #[test]
    fn test_mac_keys_move_by_letter_word_and_line() {
        let cases = [
            (key(Key::Left, NONE), Movement::Grapheme(Side::Left)),
            (key(Key::Right, ALT), Movement::Word(Side::Right)),
            (key(Key::Left, META), Movement::LineEdge(Side::Left)),
            (key(Key::Up, META), Movement::TextStart),
            (key(Key::Down, NONE), Movement::Down),
        ];

        for (input, movement) in cases {
            assert_eq!(
                Keymap::Mac.command(&input, Lines::Multi),
                Some(Command::Move {
                    movement,
                    extend: false
                }),
                "{input:?}"
            );
        }
    }

    #[test]
    fn test_pc_keys_move_by_word_start_and_line() {
        let extend = Modifiers {
            ctrl: true,
            ..SHIFT
        };

        let word = Keymap::Pc.command(&key(Key::Right, extend), Lines::Multi);
        let home = Keymap::Pc.command(&key(Key::Home, NONE), Lines::Multi);
        let end = Keymap::Pc.command(&key(Key::End, CTRL), Lines::Multi);

        assert_eq!(
            word,
            Some(Command::Move {
                movement: Movement::WordStart(Side::Right),
                extend: true
            })
        );
        assert_eq!(
            home,
            Some(Command::Move {
                movement: Movement::LineStart,
                extend: false
            })
        );
        assert_eq!(
            end,
            Some(Command::Move {
                movement: Movement::TextEnd,
                extend: false
            })
        );
    }

    #[test]
    fn test_shortcuts_follow_each_system() {
        assert_eq!(
            Keymap::Mac.command(
                &key(
                    Key::Z,
                    Modifiers {
                        shift: true,
                        ..META
                    }
                ),
                Lines::Multi
            ),
            Some(Command::Redo)
        );
        assert_eq!(
            Keymap::Pc.command(&key(Key::Y, CTRL), Lines::Multi),
            Some(Command::Redo)
        );
        assert_eq!(
            Keymap::Mac.command(&key(Key::Backspace, ALT), Lines::Multi),
            Some(Command::DeleteBack(Reach::Word))
        );
        assert_eq!(
            Keymap::Pc.command(&key(Key::Delete, SHIFT), Lines::Multi),
            Some(Command::Cut)
        );
        assert_eq!(Keymap::Mac.command(&key(Key::V, CTRL), Lines::Multi), None);
    }

    #[test]
    fn test_return_sends_and_shift_return_breaks_a_long_line() {
        assert_eq!(
            Keymap::Mac.command(&key(Key::Enter, NONE), Lines::Multi),
            Some(Command::Submit)
        );
        assert_eq!(
            Keymap::Mac.command(&key(Key::Enter, SHIFT), Lines::Multi),
            Some(Command::NewLine)
        );
        assert_eq!(
            Keymap::Pc.command(&key(Key::Enter, SHIFT), Lines::Single),
            Some(Command::Submit)
        );
    }

    #[test]
    fn test_typed_text_passes_option_and_altgr_but_not_shortcuts() {
        let altgr = Modifiers {
            ctrl: true,
            alt: true,
            ..NONE
        };

        assert_eq!(
            Keymap::Mac.command(&typing("é", ALT), Lines::Multi),
            Some(Command::Type("é".to_owned()))
        );
        assert_eq!(
            Keymap::Pc.command(&typing("@", altgr), Lines::Multi),
            Some(Command::Type("@".to_owned()))
        );
        assert_eq!(Keymap::Pc.command(&typing("s", CTRL), Lines::Multi), None);
        assert_eq!(
            Keymap::Mac.command(&key(Key::Tab, NONE), Lines::Multi),
            None
        );
    }
}
