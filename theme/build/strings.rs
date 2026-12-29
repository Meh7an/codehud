//! Interface strings: parses each message in `content/strings.en.json` as the part of ICU
//! MessageFormat the design uses (`{name}` arguments and plurals, with ICU's apostrophe quoting)
//! and emits one function per key for `codehud_theme::text`.

use std::{collections::BTreeMap, mem};

use serde_json::Value;

use super::{Error, names};

/// The plural keywords ICU accepts, with their `PluralCategory` variants.
const CATEGORIES: [(&str, &str); 6] = [
    ("zero", "Zero"),
    ("one", "One"),
    ("two", "Two"),
    ("few", "Few"),
    ("many", "Many"),
    ("other", "Other"),
];

/// One part of a parsed message.
#[derive(Debug)]
enum Part {
    /// Literal text.
    Text(String),
    /// A plain argument, by name.
    Arg(String),
    /// `#`: the count of the plural around it.
    Count,
    /// A plural argument and its branches.
    Plural {
        arg: String,
        branches: Vec<(Selector, Vec<Part>)>,
    },
}

/// Which counts a plural branch takes.
#[derive(Debug, PartialEq)]
enum Selector {
    /// `=N`.
    Exact(u64),
    /// A CLDR category, as its `PluralCategory` variant.
    Category(&'static str),
}

/// The kind of value an argument takes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Count,
}

/// One argument of a message.
#[derive(Debug)]
struct Argument {
    /// Its name in the message.
    name: String,
    /// Its parameter name in the generated function.
    param: String,
    kind: Kind,
}

/// One message, parsed.
#[derive(Debug)]
struct Parsed<'a> {
    key: &'a str,
    source: &'a str,
    function: String,
    /// The arguments in the order they first appear.
    args: Vec<Argument>,
    parts: Vec<Part>,
}

/// Checks every message in the strings file and generates the Rust source of
/// `codehud_theme::text`'s messages and functions.
///
/// # Errors
/// Returns [`Error::InvalidStrings`] when the file is not an object of strings, and
/// [`Error::InvalidMessage`] for the first message that cannot be parsed or whose key or
/// arguments cannot become Rust names.
pub(crate) fn generate_strings(strings: &Value) -> Result<String, Error> {
    let Value::Object(entries) = strings else {
        return Err(Error::InvalidStrings {
            reason: "is not a JSON object".to_owned(),
        });
    };
    let ordered: BTreeMap<&str, &Value> = entries
        .iter()
        .map(|(key, value)| (key.as_str(), value))
        .collect();
    let mut messages = Vec::new();
    let mut functions: BTreeMap<String, &str> = BTreeMap::new();
    for (key, value) in ordered {
        let Value::String(source) = value else {
            return Err(invalid_message(key, "is not a string"));
        };
        let message = parse(key, source)?;
        if let Some(twin) = functions.insert(message.function.clone(), key) {
            return Err(invalid_message(
                key,
                format!("becomes `{}`, as `{twin}` does", message.function),
            ));
        }
        messages.push(message);
    }
    emit(&messages)
}

fn invalid_message(key: &str, reason: impl Into<String>) -> Error {
    Error::InvalidMessage {
        key: key.to_owned(),
        reason: reason.into(),
    }
}

fn parse<'a>(key: &'a str, source: &'a str) -> Result<Parsed<'a>, Error> {
    let function = function_name(key).ok_or_else(|| {
        invalid_message(
            key,
            "cannot become a function name: keys are camelCase words joined by dots",
        )
    })?;
    let mut parser = Parser {
        key,
        chars: source.chars().collect(),
        at: 0,
    };
    let parts = parser.message(false)?;
    let mut args = Vec::new();
    collect_args(key, &parts, &mut args)?;
    Ok(Parsed {
        key,
        source,
        function,
        args,
        parts,
    })
}

fn function_name(key: &str) -> Option<String> {
    let words = key
        .split('.')
        .map(names::snake_case)
        .collect::<Option<Vec<_>>>()?;
    Some(names::unkeyword(words.join("_")))
}

struct Parser<'a> {
    key: &'a str,
    chars: Vec<char>,
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn error(&self, reason: impl Into<String>) -> Error {
        invalid_message(self.key, reason)
    }

    /// Text and arguments up to the end, or inside a plural branch up to its closing `}`, which
    /// the caller takes.
    fn message(&mut self, in_plural: bool) -> Result<Vec<Part>, Error> {
        let mut parts = Vec::new();
        let mut text = String::new();
        while let Some(character) = self.peek() {
            match character {
                '{' => {
                    flush(&mut text, &mut parts);
                    parts.push(self.argument()?);
                }
                '}' if in_plural => break,
                '}' => return Err(self.error("has a `}` that closes nothing")),
                '#' if in_plural => {
                    flush(&mut text, &mut parts);
                    parts.push(Part::Count);
                    self.at += 1;
                }
                '\'' => self.apostrophe(in_plural, &mut text)?,
                _ => {
                    text.push(character);
                    self.at += 1;
                }
            }
        }
        flush(&mut text, &mut parts);
        Ok(parts)
    }

    /// ICU's apostrophe rule: `''` is one apostrophe; an apostrophe before `{`, `}`, or `#` in a
    /// plural, quotes the text up to the next lone apostrophe; any other apostrophe is literal.
    fn apostrophe(&mut self, in_plural: bool, text: &mut String) -> Result<(), Error> {
        self.at += 1;
        match self.peek() {
            Some('\'') => {
                text.push('\'');
                self.at += 1;
                Ok(())
            }
            Some('{' | '}') => self.quoted(text),
            Some('#') if in_plural => self.quoted(text),
            _ => {
                text.push('\'');
                Ok(())
            }
        }
    }

    fn quoted(&mut self, text: &mut String) -> Result<(), Error> {
        loop {
            match self.peek() {
                None => return Err(self.error("has a quote that is not closed")),
                Some('\'') if self.chars.get(self.at + 1) == Some(&'\'') => {
                    text.push('\'');
                    self.at += 2;
                }
                Some('\'') => {
                    self.at += 1;
                    return Ok(());
                }
                Some(character) => {
                    text.push(character);
                    self.at += 1;
                }
            }
        }
    }

    fn argument(&mut self) -> Result<Part, Error> {
        self.at += 1;
        self.skip_space();
        let name = self.word();
        if name.is_empty() {
            return Err(self.error("has an argument with no name"));
        }
        self.skip_space();
        match self.peek() {
            Some('}') => {
                self.at += 1;
                Ok(Part::Arg(name))
            }
            Some(',') => {
                self.at += 1;
                self.skip_space();
                let kind = self.word();
                if kind != "plural" {
                    return Err(self.error(format!(
                        "gives `{name}` the type `{kind}`; only plain arguments and plurals are \
                         supported"
                    )));
                }
                self.skip_space();
                self.expect(',', &name)?;
                self.plural(name)
            }
            _ => Err(self.error(format!("has an argument `{name}` that is not closed"))),
        }
    }

    fn plural(&mut self, arg: String) -> Result<Part, Error> {
        let mut branches: Vec<(Selector, Vec<Part>)> = Vec::new();
        loop {
            self.skip_space();
            match self.peek() {
                Some('}') => {
                    self.at += 1;
                    break;
                }
                None => {
                    return Err(self.error(format!("has a plural `{arg}` that is not closed")));
                }
                Some(_) => {}
            }
            let selector = self.selector(&arg)?;
            if branches.iter().any(|(seen, _)| *seen == selector) {
                return Err(self.error(format!("repeats a selector in the plural `{arg}`")));
            }
            self.skip_space();
            self.expect('{', &arg)?;
            let parts = self.message(true)?;
            self.expect('}', &arg)?;
            branches.push((selector, parts));
        }
        if !branches
            .iter()
            .any(|(selector, _)| *selector == Selector::Category("Other"))
        {
            return Err(self.error(format!("has no `other` branch in the plural `{arg}`")));
        }
        Ok(Part::Plural { arg, branches })
    }

    fn selector(&mut self, arg: &str) -> Result<Selector, Error> {
        if self.peek() == Some('=') {
            self.at += 1;
            let digits = self.word();
            return digits.parse().map(Selector::Exact).map_err(|_| {
                self.error(format!(
                    "has `={digits}` in the plural `{arg}`, which is not a whole number"
                ))
            });
        }
        let word = self.word();
        if word == "offset" && self.peek() == Some(':') {
            return Err(self.error(format!(
                "gives the plural `{arg}` an offset, which is not supported"
            )));
        }
        CATEGORIES
            .iter()
            .find(|(keyword, _)| *keyword == word)
            .map(|(_, variant)| Selector::Category(variant))
            .ok_or_else(|| {
                self.error(format!(
                    "has `{word}` in the plural `{arg}`, which is not a plural category"
                ))
            })
    }

    fn word(&mut self) -> String {
        let mut word = String::new();
        while let Some(character) = self
            .peek()
            .filter(|character| character.is_ascii_alphanumeric() || *character == '_')
        {
            word.push(character);
            self.at += 1;
        }
        word
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    fn expect(&mut self, wanted: char, arg: &str) -> Result<(), Error> {
        if self.peek() == Some(wanted) {
            self.at += 1;
            Ok(())
        } else {
            Err(self.error(format!("lacks a `{wanted}` in `{arg}`")))
        }
    }
}

fn flush(text: &mut String, parts: &mut Vec<Part>) {
    if !text.is_empty() {
        parts.push(Part::Text(mem::take(text)));
    }
}

fn collect_args(key: &str, parts: &[Part], args: &mut Vec<Argument>) -> Result<(), Error> {
    for part in parts {
        match part {
            Part::Text(_) | Part::Count => {}
            Part::Arg(name) => add_arg(key, name, Kind::Text, args)?,
            Part::Plural { arg, branches } => {
                add_arg(key, arg, Kind::Count, args)?;
                for (_, branch) in branches {
                    collect_args(key, branch, args)?;
                }
            }
        }
    }
    Ok(())
}

fn add_arg(key: &str, name: &str, kind: Kind, args: &mut Vec<Argument>) -> Result<(), Error> {
    if let Some(seen) = args.iter().find(|arg| arg.name == name) {
        if seen.kind == kind {
            return Ok(());
        }
        return Err(invalid_message(
            key,
            format!("uses `{name}` both as a plain argument and as a plural"),
        ));
    }
    let param = names::snake_case(name)
        .map(names::unkeyword)
        .ok_or_else(|| {
            invalid_message(
                key,
                format!("has an argument `{name}` that cannot become a Rust name"),
            )
        })?;
    if args.iter().any(|arg| arg.param == param) {
        return Err(invalid_message(
            key,
            format!("has two arguments that both become `{param}`"),
        ));
    }
    args.push(Argument {
        name: name.to_owned(),
        param,
        kind,
    });
    Ok(())
}

fn emit(messages: &[Parsed<'_>]) -> Result<String, Error> {
    let mut out = String::new();
    out.push_str("/// Every interface string in `design/content/strings.en.json`, in key order.\n");
    out.push_str(&format!(
        "pub static MESSAGES: [Message; {}] = [\n",
        messages.len()
    ));
    for message in messages {
        let names: Vec<String> = message
            .args
            .iter()
            .map(|arg| format!("{:?}", arg.name))
            .collect();
        out.push_str(&format!(
            "    Message {{\n        key: {:?},\n        args: &[{}],\n        pieces: {},\n    }},\n",
            message.key,
            names.join(", "),
            pieces(message, &message.parts)?
        ));
    }
    out.push_str("];\n");
    for (index, message) in messages.iter().enumerate() {
        let doc = format!("`{}`: {}", message.key, code_span(message.source));
        out.push_str(&format!("\n#[doc = {doc:?}]\n"));
        if message.args.is_empty() {
            out.push_str(&format!(
                "pub const fn {}() -> &'static str {{\n    {:?}\n}}\n",
                message.function,
                plain_text(&message.parts)
            ));
            continue;
        }
        let params: Vec<String> = message
            .args
            .iter()
            .map(|arg| match arg.kind {
                Kind::Text => format!("{}: &str", arg.param),
                Kind::Count => format!("{}: u64", arg.param),
            })
            .collect();
        let values: Vec<String> = message
            .args
            .iter()
            .map(|arg| match arg.kind {
                Kind::Text => format!("Arg::Text({})", arg.param),
                Kind::Count => format!("Arg::Count({})", arg.param),
            })
            .collect();
        out.push_str(&format!(
            "pub fn {}({}) -> String {{\n    MESSAGES[{index}].render(&[{}])\n}}\n",
            message.function,
            params.join(", "),
            values.join(", ")
        ));
    }
    Ok(out)
}

fn pieces(message: &Parsed<'_>, parts: &[Part]) -> Result<String, Error> {
    let items = parts
        .iter()
        .map(|part| match part {
            Part::Text(text) => Ok(format!("Piece::Text({text:?})")),
            Part::Arg(name) => Ok(format!("Piece::Arg({})", arg_index(message, name)?)),
            Part::Count => Ok("Piece::Count".to_owned()),
            Part::Plural { arg, branches } => {
                let branches = branches
                    .iter()
                    .map(|(selector, parts)| {
                        let selector = match selector {
                            Selector::Exact(count) => format!("Selector::Exact({count})"),
                            Selector::Category(variant) => {
                                format!("Selector::Category(PluralCategory::{variant})")
                            }
                        };
                        Ok(format!(
                            "Branch {{ selector: {selector}, pieces: {} }}",
                            pieces(message, parts)?
                        ))
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                Ok(format!(
                    "Piece::Plural {{ arg: {}, branches: &[{}] }}",
                    arg_index(message, arg)?,
                    branches.join(", ")
                ))
            }
        })
        .collect::<Result<Vec<_>, Error>>()?;
    Ok(format!("&[{}]", items.join(", ")))
}

fn arg_index(message: &Parsed<'_>, name: &str) -> Result<usize, Error> {
    message
        .args
        .iter()
        .position(|arg| arg.name == name)
        .ok_or_else(|| invalid_message(message.key, format!("has an uncollected `{name}`")))
}

fn plain_text(parts: &[Part]) -> String {
    parts
        .iter()
        .filter_map(|part| match part {
            Part::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// `text` as a Markdown code span, fenced by one more backtick than its longest run of them.
fn code_span(text: &str) -> String {
    let longest = text
        .split(|character| character != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    if longest == 0 {
        format!("{fence}{text}{fence}")
    } else {
        format!("{fence} {text} {fence}")
    }
}
