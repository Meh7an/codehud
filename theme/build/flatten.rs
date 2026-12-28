//! Turns one DTCG token file into its tokens and groups by dotted path.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{Error, invalid, names};

/// A token's `$type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Color,
    Dimension,
    Duration,
    Number,
    FontFamily,
    FontWeight,
    CubicBezier,
    Shadow,
    Typography,
}

impl Kind {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "color" => Some(Self::Color),
            "dimension" => Some(Self::Dimension),
            "duration" => Some(Self::Duration),
            "number" => Some(Self::Number),
            "fontFamily" => Some(Self::FontFamily),
            "fontWeight" => Some(Self::FontWeight),
            "cubicBezier" => Some(Self::CubicBezier),
            "shadow" => Some(Self::Shadow),
            "typography" => Some(Self::Typography),
            _ => None,
        }
    }

    /// The `$type` as written in the files.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Color => "color",
            Self::Dimension => "dimension",
            Self::Duration => "duration",
            Self::Number => "number",
            Self::FontFamily => "fontFamily",
            Self::FontWeight => "fontWeight",
            Self::CubicBezier => "cubicBezier",
            Self::Shadow => "shadow",
            Self::Typography => "typography",
        }
    }
}

/// One token as written in one file.
#[derive(Debug)]
pub(crate) struct RawToken<'a> {
    /// The file it is written in.
    pub(crate) file: &'a str,
    /// Its `$type`, its own or its group's.
    pub(crate) kind: Kind,
    /// Its `$value`.
    pub(crate) value: &'a Value,
    /// Its `$extensions`.
    pub(crate) extensions: Option<&'a Map<String, Value>>,
    /// Its `$description`.
    pub(crate) description: Option<&'a str>,
}

/// Every token and group of one file, by dotted path.
#[derive(Debug)]
pub(crate) struct TokenFile<'a> {
    /// The file name.
    pub(crate) file: &'a str,
    /// The tokens.
    pub(crate) tokens: BTreeMap<String, RawToken<'a>>,
    /// The groups, with their `$description`.
    pub(crate) groups: BTreeMap<String, Option<&'a str>>,
}

/// Reads every token and group of one file.
///
/// # Errors
/// Returns [`Error::InvalidToken`] for anything that is neither a token nor a group, an unknown
/// property or `$type`, or a name that is not lowercase kebab-case.
pub(crate) fn flatten<'a>(file: &'a str, json: &'a Value) -> Result<TokenFile<'a>, Error> {
    let Value::Object(root) = json else {
        return Err(invalid(file, "(file)", "is not a JSON object"));
    };
    let mut out = TokenFile {
        file,
        tokens: BTreeMap::new(),
        groups: BTreeMap::new(),
    };
    walk_group(file, "", root, None, &mut out)?;
    Ok(out)
}

fn walk_group<'a>(
    file: &'a str,
    path: &str,
    group: &'a Map<String, Value>,
    inherited: Option<Kind>,
    out: &mut TokenFile<'a>,
) -> Result<(), Error> {
    let kind = match group.get("$type") {
        Some(text) => Some(parse_kind(file, path, text)?),
        None => inherited,
    };
    for (key, child) in group {
        if key.starts_with('$') {
            if !matches!(key.as_str(), "$description" | "$extensions" | "$type") {
                return Err(invalid(
                    file,
                    path,
                    format!("has an unknown property `{key}`"),
                ));
            }
            continue;
        }
        let child_path = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        if !names::is_kebab(key) {
            return Err(invalid(
                file,
                &child_path,
                "is not a lowercase kebab-case name",
            ));
        }
        let Value::Object(object) = child else {
            return Err(invalid(file, &child_path, "is neither a token nor a group"));
        };
        if object.contains_key("$value") {
            add_token(file, child_path, object, kind, out)?;
        } else {
            walk_group(file, &child_path, object, kind, out)?;
            out.groups.insert(child_path, description(object));
        }
    }
    Ok(())
}

fn add_token<'a>(
    file: &'a str,
    path: String,
    token: &'a Map<String, Value>,
    inherited: Option<Kind>,
    out: &mut TokenFile<'a>,
) -> Result<(), Error> {
    let allowed = ["$value", "$type", "$description", "$extensions"];
    if let Some(key) = token.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(invalid(
            file,
            &path,
            format!("is a token but also has `{key}`"),
        ));
    }
    let kind = match token.get("$type") {
        Some(text) => parse_kind(file, &path, text)?,
        None => inherited.ok_or_else(|| invalid(file, &path, "has no $type"))?,
    };
    let extensions = match token.get("$extensions") {
        None => None,
        Some(Value::Object(extensions)) => Some(extensions),
        Some(_) => {
            return Err(invalid(
                file,
                &path,
                "has $extensions that are not an object",
            ));
        }
    };
    let Some(value) = token.get("$value") else {
        return Err(invalid(file, &path, "has no $value"));
    };
    let raw = RawToken {
        file,
        kind,
        value,
        extensions,
        description: description(token),
    };
    out.tokens.insert(path, raw);
    Ok(())
}

fn parse_kind(file: &str, path: &str, text: &Value) -> Result<Kind, Error> {
    text.as_str()
        .and_then(Kind::parse)
        .ok_or_else(|| invalid(file, path, format!("has an unsupported $type {text}")))
}

fn description(object: &Map<String, Value>) -> Option<&str> {
    object.get("$description").and_then(Value::as_str)
}
