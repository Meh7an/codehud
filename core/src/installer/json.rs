//! A JSON reader that keeps the bytes each value spans, so the installer can add and remove its
//! own entries in Claude Code's settings file without rewriting anything around them. It runs
//! only on text serde_json has already accepted.

use std::ops::Range;

/// One JSON value and the bytes it spans.
#[derive(Debug)]
pub(super) struct Node {
    pub(super) span: Range<usize>,
    pub(super) kind: Kind,
}

/// What a value is; numbers, booleans and null are all `Other`.
#[derive(Debug)]
pub(super) enum Kind {
    Object(Vec<Member>),
    Array(Vec<Node>),
    String(String),
    Other,
}

/// One key and its value, spanning from the key's opening quote to the value's end.
#[derive(Debug)]
pub(super) struct Member {
    pub(super) key: String,
    pub(super) span: Range<usize>,
    pub(super) value: Node,
}

impl Node {
    /// The members of an object, or `None` for any other value.
    pub(super) fn members(&self) -> Option<&[Member]> {
        match &self.kind {
            Kind::Object(members) => Some(members),
            _ => None,
        }
    }

    /// The items of an array, or `None` for any other value.
    pub(super) fn items(&self) -> Option<&[Node]> {
        match &self.kind {
            Kind::Array(items) => Some(items),
            _ => None,
        }
    }

    /// An object's member named `key`; the last one when the key repeats, as JavaScript's
    /// `JSON.parse` keeps it.
    pub(super) fn member(&self, key: &str) -> Option<&Member> {
        self.members()?
            .iter()
            .rev()
            .find(|member| member.key == key)
    }

    /// The text of a string value.
    pub(super) fn as_str(&self) -> Option<&str> {
        match &self.kind {
            Kind::String(text) => Some(text),
            _ => None,
        }
    }
}

/// Reads `text` as one JSON value with optional whitespace around it.
pub(super) fn parse(text: &str) -> Option<Node> {
    let mut parser = Parser { text, pos: 0 };
    parser.skip_whitespace();
    let node = parser.value()?;
    parser.skip_whitespace();
    (parser.pos == text.len()).then_some(node)
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, byte: u8) -> Option<()> {
        (self.peek()? == byte).then(|| self.pos += 1)
    }

    fn value(&mut self) -> Option<Node> {
        let start = self.pos;
        let kind = match self.peek()? {
            b'{' => self.object()?,
            b'[' => self.array()?,
            b'"' => Kind::String(self.string()?),
            _ => {
                self.scalar();
                Kind::Other
            }
        };
        Some(Node {
            span: start..self.pos,
            kind,
        })
    }

    fn object(&mut self) -> Option<Kind> {
        self.expect(b'{')?;
        let mut members = Vec::new();
        self.skip_whitespace();
        if self.peek()? == b'}' {
            self.pos += 1;
            return Some(Kind::Object(members));
        }
        loop {
            self.skip_whitespace();
            let start = self.pos;
            let key = self.string()?;
            self.skip_whitespace();
            self.expect(b':')?;
            self.skip_whitespace();
            let value = self.value()?;
            members.push(Member {
                key,
                span: start..value.span.end,
                value,
            });
            self.skip_whitespace();
            match self.peek()? {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    return Some(Kind::Object(members));
                }
                _ => return None,
            }
        }
    }

    fn array(&mut self) -> Option<Kind> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek()? == b']' {
            self.pos += 1;
            return Some(Kind::Array(items));
        }
        loop {
            self.skip_whitespace();
            items.push(self.value()?);
            self.skip_whitespace();
            match self.peek()? {
                b',' => self.pos += 1,
                b']' => {
                    self.pos += 1;
                    return Some(Kind::Array(items));
                }
                _ => return None,
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        let start = self.pos;
        self.expect(b'"')?;
        loop {
            match self.peek()? {
                b'"' => {
                    self.pos += 1;
                    break;
                }
                b'\\' => self.pos += 2,
                _ => self.pos += 1,
            }
        }
        serde_json::from_str(self.text.get(start..self.pos)?).ok()
    }

    fn scalar(&mut self) {
        while let Some(byte) = self.peek() {
            if matches!(byte, b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r') {
                break;
            }
            self.pos += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_keeps_spans_of_members_and_items() {
        let text = "{\n  \"a\": [1, {\"b\": \"x\\\"y\"}],\n  \"c\": null\n}\n";

        let root = parse(text).expect("parses");

        let members = root.members().expect("object");
        assert_eq!(members.len(), 2);
        assert_eq!(
            &text[members[0].span.clone()],
            "\"a\": [1, {\"b\": \"x\\\"y\"}]"
        );
        let items = members[0].value.items().expect("array");
        assert_eq!(&text[items[1].span.clone()], "{\"b\": \"x\\\"y\"}");
        assert_eq!(
            items[1]
                .member("b")
                .and_then(|member| member.value.as_str()),
            Some("x\"y")
        );
        assert_eq!(root.span, 0..text.len() - 1);
    }

    #[test]
    fn test_parse_decodes_escaped_keys_and_takes_the_last_repeat() {
        let root = parse(r#"{"hook\u0073": 1, "hooks": [2]}"#).expect("parses");

        let member = root.member("hooks").expect("found");
        assert!(member.value.items().is_some());
    }

    #[test]
    fn test_parse_refuses_trailing_text_and_broken_input() {
        assert!(parse("{} {}").is_none());
        assert!(parse("{\"a\": [1,}").is_none());
        assert!(parse("\"open").is_none());
    }
}
