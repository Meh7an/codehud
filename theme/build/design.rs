//! Reads what a design file says about its design, besides its token overrides.

use serde_json::{Map, Value};

use super::{
    Error,
    flatten::{Kind, TokenFile},
    names,
};

const META: &str = "codehud.design";
const KNOWN: [&str; 14] = [
    "id",
    "name",
    "default",
    "layout",
    "depthRecipe",
    "depthNote",
    "plateTokens",
    "shadowTokens",
    "cornerShape",
    "iconSet",
    "iconWeight",
    "signatureMove",
    "canvasArtboard",
    "decisions",
];

/// A design file's `$extensions.codehud.design`, checked.
#[derive(Debug)]
pub(crate) struct DesignMeta {
    /// The file name.
    pub(crate) file: String,
    /// The generated `DesignId` variant, from the file name.
    pub(crate) variant: String,
    /// The design's `id`.
    pub(crate) key: String,
    /// The design's `name`.
    pub(crate) name: String,
    /// Whether the design is the default.
    pub(crate) is_default: bool,
    /// The `depthRecipe`.
    pub(crate) depth_recipe: String,
    /// The token group named by `plateTokens`.
    pub(crate) plate_tokens: String,
    /// The shadow tokens named by `shadowTokens`.
    pub(crate) shadow_tokens: Vec<String>,
    /// The `cornerShape`.
    pub(crate) corner_shape: String,
    /// The `iconSet`.
    pub(crate) icon_set: String,
    /// The `iconWeight`.
    pub(crate) icon_weight: String,
    /// The `layout` description.
    pub(crate) layout: Option<String>,
    /// The `signatureMove` description.
    pub(crate) signature_move: Option<String>,
}

/// Reads and checks a design file's description of its design.
///
/// # Errors
/// Returns [`Error::InvalidDesign`] for a missing or unknown property, a value that cannot become
/// a Rust name, or a `plateTokens` or `shadowTokens` that names no such tokens in `tokens.json`.
pub(crate) fn read_meta(
    file: &str,
    json: &Value,
    base: &TokenFile<'_>,
) -> Result<DesignMeta, Error> {
    let variant = file
        .strip_suffix(".json")
        .filter(|stem| names::is_kebab(stem))
        .and_then(names::pascal_case)
        .ok_or_else(|| design_error(file, "needs a lowercase kebab-case file name"))?;
    let Some(meta) = json
        .get("$extensions")
        .and_then(|extensions| extensions.get(META))
        .and_then(Value::as_object)
    else {
        return Err(design_error(
            file,
            format!("has no $extensions.{META} object"),
        ));
    };
    if let Some(key) = meta.keys().find(|key| !KNOWN.contains(&key.as_str())) {
        return Err(design_error(
            file,
            format!("has an unknown design property `{key}`"),
        ));
    }
    let plate_tokens = text(file, meta, "plateTokens")?;
    if !base.groups.contains_key(&plate_tokens) {
        let reason = format!("has plateTokens {plate_tokens}, which is no group in tokens.json");
        return Err(design_error(file, reason));
    }
    let shadow_tokens = match meta.get("shadowTokens") {
        Some(Value::Null) => Vec::new(),
        Some(Value::Array(paths)) => shadow_paths(paths, base).ok_or_else(|| {
            design_error(file, "has a shadowTokens entry that is no shadow token")
        })?,
        _ => return Err(design_error(file, "needs shadowTokens: null or a list")),
    };
    Ok(DesignMeta {
        file: file.to_owned(),
        variant,
        key: text(file, meta, "id")?,
        name: text(file, meta, "name")?,
        is_default: meta
            .get("default")
            .and_then(Value::as_bool)
            .ok_or_else(|| design_error(file, "needs `default`: true or false"))?,
        depth_recipe: word(file, meta, "depthRecipe")?,
        plate_tokens,
        shadow_tokens,
        corner_shape: word(file, meta, "cornerShape")?,
        icon_set: word(file, meta, "iconSet")?,
        icon_weight: word(file, meta, "iconWeight")?,
        layout: meta
            .get("layout")
            .and_then(Value::as_str)
            .map(str::to_owned),
        signature_move: meta
            .get("signatureMove")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

fn design_error(file: &str, reason: impl Into<String>) -> Error {
    Error::InvalidDesign {
        file: file.to_owned(),
        reason: reason.into(),
    }
}

fn text(file: &str, meta: &Map<String, Value>, key: &str) -> Result<String, Error> {
    match meta.get(key).and_then(Value::as_str) {
        Some(value) => Ok(value.to_owned()),
        None => Err(design_error(file, format!("needs a text `{key}`"))),
    }
}

fn word(file: &str, meta: &Map<String, Value>, key: &str) -> Result<String, Error> {
    let value = text(file, meta, key)?;
    match names::pascal_case(&value) {
        Some(_) => Ok(value),
        None => Err(design_error(
            file,
            format!("has {key} {value}, which cannot be a Rust name"),
        )),
    }
}

fn shadow_paths(paths: &[Value], base: &TokenFile<'_>) -> Option<Vec<String>> {
    paths
        .iter()
        .map(|path| {
            let path = path.as_str()?;
            let token = base.tokens.get(path)?;
            (token.kind == Kind::Shadow).then(|| path.to_owned())
        })
        .collect()
}
