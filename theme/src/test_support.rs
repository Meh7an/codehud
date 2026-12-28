use std::{collections::BTreeMap, fs, mem, path::Path};

use crate::Rgba;

type Declarations = Vec<(String, String)>;

/// A stylesheet's custom properties, grouped by the selectors around them.
pub(crate) struct Css {
    blocks: Vec<(Vec<String>, Declarations)>,
}

impl Css {
    /// Every custom property declared directly inside exactly `selectors`, outermost first.
    pub(crate) fn block(&self, selectors: &[&str]) -> Declarations {
        let found: Declarations = self
            .blocks
            .iter()
            .filter(|(around, _)| {
                around
                    .iter()
                    .map(String::as_str)
                    .eq(selectors.iter().copied())
            })
            .flat_map(|(_, declarations)| declarations.iter().cloned())
            .collect();
        assert!(!found.is_empty(), "no CSS block inside {selectors:?}");
        found
    }
}

/// The custom properties on one element, later declarations winning.
pub(crate) struct Scope {
    values: BTreeMap<String, String>,
}

impl Scope {
    /// The properties of `blocks`, applied in order.
    pub(crate) fn new(blocks: impl IntoIterator<Item = Declarations>) -> Self {
        Self {
            values: blocks.into_iter().flatten().collect(),
        }
    }

    /// Every property name.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.values.keys().map(String::as_str)
    }

    /// A property's value with whole-value `var()` references followed.
    pub(crate) fn resolve(&self, name: &str) -> Option<String> {
        let mut value = self.values.get(name)?;
        for _ in 0..self.values.len() {
            match value
                .strip_prefix("var(")
                .and_then(|inner| inner.strip_suffix(')'))
            {
                Some(next) => value = self.values.get(next.trim())?,
                None => return Some(value.clone()),
            }
        }
        None
    }
}

/// Reads a stylesheet's custom properties.
pub(crate) fn read_css(path: &Path) -> Css {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let mut blocks = Vec::new();
    let mut selectors: Vec<String> = Vec::new();
    let mut declarations = Vec::new();
    let mut buffer = String::new();
    for character in strip_comments(&text).chars() {
        match character {
            '{' => {
                flush(&mut blocks, &selectors, &mut declarations);
                selectors.push(buffer.split_whitespace().collect::<Vec<_>>().join(" "));
                buffer.clear();
            }
            ';' => {
                declare(&buffer, &mut declarations);
                buffer.clear();
            }
            '}' => {
                declare(&buffer, &mut declarations);
                buffer.clear();
                flush(&mut blocks, &selectors, &mut declarations);
                selectors.pop();
            }
            other => buffer.push(other),
        }
    }
    Css { blocks }
}

/// An `#rrggbb` or `rgb(r g b / a)` color.
pub(crate) fn parse_color(text: &str) -> Option<Rgba> {
    if let Some(hex) = text.strip_prefix('#') {
        if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let channel = |start: usize| u8::from_str_radix(hex.get(start..start + 2)?, 16).ok();
        return Some(Rgba {
            r: channel(0)?,
            g: channel(2)?,
            b: channel(4)?,
            a: 1.0,
        });
    }
    let inner = text.strip_prefix("rgb(")?.strip_suffix(')')?;
    let (channels, alpha) = inner.split_once('/')?;
    let channels: Vec<u8> = channels
        .split_whitespace()
        .map(|channel| channel.parse().ok())
        .collect::<Option<_>>()?;
    let [r, g, b] = channels[..] else {
        return None;
    };
    Some(Rgba {
        r,
        g,
        b,
        a: alpha.trim().parse().ok()?,
    })
}

fn strip_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = match rest[start..].find("*/") {
            Some(end) => &rest[start + end + 2..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

fn declare(buffer: &str, declarations: &mut Declarations) {
    if let Some((name, value)) = buffer.trim().split_once(':')
        && name.starts_with("--")
    {
        declarations.push((name.trim().to_owned(), value.trim().to_owned()));
    }
}

fn flush(
    blocks: &mut Vec<(Vec<String>, Declarations)>,
    selectors: &[String],
    declarations: &mut Declarations,
) {
    if !declarations.is_empty() {
        blocks.push((selectors.to_vec(), mem::take(declarations)));
    }
}
