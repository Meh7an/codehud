//! The interface strings from `design/content/strings.en.json`, one function per key, generated
//! at build time: `badge_needs(3)` gives "3 chats need you". A key the strings file does not have,
//! or a missing argument, is a compile error; a message the generator cannot parse fails the
//! build.

/// A CLDR plural category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PluralCategory {
    /// `zero`.
    Zero,
    /// `one`.
    One,
    /// `two`.
    Two,
    /// `few`.
    Few,
    /// `many`.
    Many,
    /// `other`, which every plural has.
    Other,
}

impl PluralCategory {
    /// The English cardinal category of a whole number: `one` for 1, `other` for any other.
    pub const fn english(count: u64) -> Self {
        if count == 1 { Self::One } else { Self::Other }
    }
}

/// Which counts a plural branch takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selector {
    /// Exactly this count (`=N`); checked before the categories.
    Exact(u64),
    /// Every count in this category.
    Category(PluralCategory),
}

/// One branch of a plural.
#[derive(Debug)]
pub struct Branch {
    /// The counts it takes.
    pub selector: Selector,
    /// Its text.
    pub pieces: &'static [Piece],
}

/// One piece of a parsed message.
#[derive(Debug)]
pub enum Piece {
    /// Literal text.
    Text(&'static str),
    /// The argument at this index of [`Message::args`].
    Arg(usize),
    /// `#`: the count of the plural around it.
    Count,
    /// A plural over the count argument at index `arg`.
    Plural {
        /// The argument's index in [`Message::args`].
        arg: usize,
        /// The branches; one is always [`PluralCategory::Other`].
        branches: &'static [Branch],
    },
}

/// A value for one argument of a message.
#[derive(Debug, Clone, Copy)]
pub enum Arg<'a> {
    /// Text put in place as it is.
    Text(&'a str),
    /// A count for a plural.
    Count(u64),
}

/// One interface string, parsed at build time.
#[derive(Debug)]
pub struct Message {
    /// The key in the strings file, such as `badge.needs`.
    pub key: &'static str,
    /// The argument names, in the order they first appear.
    pub args: &'static [&'static str],
    /// The parsed text.
    pub pieces: &'static [Piece],
}

impl Message {
    /// The message with `args` in place, given in the order of [`Message::args`]. An argument
    /// left out, or a plural given text, shows as its name in braces.
    pub fn render(&self, args: &[Arg<'_>]) -> String {
        let mut out = String::new();
        self.render_into(&mut out, self.pieces, args, None);
        out
    }

    fn render_into(
        &self,
        out: &mut String,
        pieces: &[Piece],
        args: &[Arg<'_>],
        count: Option<u64>,
    ) {
        for piece in pieces {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Arg(index) => match args.get(*index) {
                    Some(Arg::Text(text)) => out.push_str(text),
                    Some(Arg::Count(value)) => out.push_str(&value.to_string()),
                    None => self.placeholder(out, *index),
                },
                Piece::Count => match count {
                    Some(value) => out.push_str(&value.to_string()),
                    None => out.push('#'),
                },
                Piece::Plural { arg, branches } => match args.get(*arg) {
                    Some(Arg::Count(value)) => {
                        if let Some(branch) = select(branches, *value) {
                            self.render_into(out, branch.pieces, args, Some(*value));
                        }
                    }
                    _ => self.placeholder(out, *arg),
                },
            }
        }
    }

    fn placeholder(&self, out: &mut String, index: usize) {
        out.push('{');
        out.push_str(self.args.get(index).copied().unwrap_or_default());
        out.push('}');
    }
}

fn select(branches: &[Branch], count: u64) -> Option<&Branch> {
    let category = PluralCategory::english(count);
    branches
        .iter()
        .find(|branch| branch.selector == Selector::Exact(count))
        .or_else(|| {
            branches
                .iter()
                .find(|branch| branch.selector == Selector::Category(category))
        })
        .or_else(|| {
            branches
                .iter()
                .find(|branch| branch.selector == Selector::Category(PluralCategory::Other))
        })
}

include!(concat!(env!("OUT_DIR"), "/strings.rs"));

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs, path::PathBuf};

    use serde_json::{Map, Value};

    use super::*;

    fn strings_file() -> Map<String, Value> {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../design/content/strings.en.json");
        let text = fs::read_to_string(path).expect("strings file is readable");
        match serde_json::from_str(&text).expect("strings file is JSON") {
            Value::Object(entries) => entries,
            _ => panic!("strings file is not an object"),
        }
    }

    fn has_plural(pieces: &[Piece]) -> bool {
        pieces
            .iter()
            .any(|piece| matches!(piece, Piece::Plural { .. }))
    }

    #[test]
    fn test_messages_cover_every_key_in_strings_file() {
        let file = strings_file();
        let keys: BTreeSet<&str> = MESSAGES.iter().map(|message| message.key).collect();
        let expected: BTreeSet<&str> = file.keys().map(String::as_str).collect();

        assert_eq!(keys, expected);
        assert_eq!(MESSAGES.len(), file.len());
    }

    #[test]
    fn test_messages_without_plurals_render_as_written() {
        let file = strings_file();
        for message in MESSAGES
            .iter()
            .filter(|message| !has_plural(message.pieces))
        {
            let names: Vec<String> = message
                .args
                .iter()
                .map(|name| format!("{{{name}}}"))
                .collect();
            let args: Vec<Arg<'_>> = names.iter().map(|name| Arg::Text(name)).collect();

            assert_eq!(
                Some(&Value::String(message.render(&args))),
                file.get(message.key),
                "{}",
                message.key
            );
        }
    }

    #[test]
    fn test_badge_plurals_render_english_forms() {
        assert_eq!(badge_needs(0), "0 chats need you");
        assert_eq!(badge_needs(1), "1 chat needs you");
        assert_eq!(badge_needs(2), "2 chats need you");
        assert_eq!(badge_running(1), "1 chat running");
        assert_eq!(badge_running(12), "12 chats running");
        assert_eq!(badge_done(1), "1 chat done");
        assert_eq!(badge_done(1000), "1000 chats done");
    }

    #[test]
    fn test_functions_put_arguments_in_place() {
        assert_eq!(status_needs(), "Needs an answer");
        assert_eq!(
            ticker_needs("api-server", "Which store?"),
            "api-server needs you: Which store?"
        );
        assert_eq!(
            anti_cheat_body("Rocket League", "Easy Anti-Cheat"),
            "Rocket League uses Easy Anti-Cheat. Anti-cheat can treat CodeHUD as a cheat and ban \
             your account. CodeHUD can't undo a ban."
        );
    }

    #[test]
    fn test_exact_selector_wins_over_category() {
        static MESSAGE: Message = Message {
            key: "test.exact",
            args: &["count"],
            pieces: &[Piece::Plural {
                arg: 0,
                branches: &[
                    Branch {
                        selector: Selector::Category(PluralCategory::One),
                        pieces: &[Piece::Text("one")],
                    },
                    Branch {
                        selector: Selector::Exact(1),
                        pieces: &[Piece::Text("exactly one")],
                    },
                    Branch {
                        selector: Selector::Category(PluralCategory::Other),
                        pieces: &[Piece::Count, Piece::Text(" more")],
                    },
                ],
            }],
        };

        assert_eq!(MESSAGE.render(&[Arg::Count(1)]), "exactly one");
        assert_eq!(MESSAGE.render(&[Arg::Count(3)]), "3 more");
    }

    #[test]
    fn test_missing_argument_shows_its_name() {
        let message = MESSAGES
            .iter()
            .find(|message| message.key == "toast.sent")
            .expect("toast.sent exists");

        assert_eq!(message.render(&[]), "Sent to {project}.");
        assert_eq!(
            MESSAGES
                .iter()
                .find(|message| message.key == "badge.done")
                .expect("badge.done exists")
                .render(&[Arg::Text("three")]),
            "{count}"
        );
    }
}
