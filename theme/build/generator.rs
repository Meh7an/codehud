//! Reads the design token files and the strings file and generates `codehud-theme`'s Rust
//! constants and string functions. `build.rs` runs it on `design/`; the generator tests include
//! this file with `#[path]` and run it on fixtures.

mod design;
mod emit;
mod flatten;
mod names;
mod resolve;
mod strings;

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::Value;

pub(crate) use self::strings::generate_strings;
use self::{
    design::DesignMeta,
    flatten::{RawToken, TokenFile},
    resolve::{Resolved, Shape},
};

const STRINGS_FILE: &str = "content/strings.en.json";
const TOKENS_FILE: &str = "tokens.json";
const DARK_FILE: &str = "tokens.dark.json";
const HIGH_CONTRAST_FILE: &str = "tokens.hc.json";
const HIGH_CONTRAST_LIGHT_FILE: &str = "tokens.hc.light.json";

/// The token files as read, before any checks.
#[derive(Debug)]
pub(crate) struct Sources {
    /// `tokens/tokens.json`: every token, with the light values.
    pub(crate) tokens: Value,
    /// `tokens/tokens.dark.json`: the dark values over `tokens.json`.
    pub(crate) dark: Value,
    /// `tokens/tokens.hc.json`: high contrast over the dark values.
    pub(crate) high_contrast: Value,
    /// `tokens/tokens.hc.light.json`: high contrast over the light values.
    pub(crate) high_contrast_light: Value,
    /// Every `designs/*.json`.
    pub(crate) designs: Vec<DesignSource>,
}

/// One design file as read.
#[derive(Debug)]
pub(crate) struct DesignSource {
    /// The file name, such as `jelly-orbit.json`.
    pub(crate) file: String,
    /// The file's JSON.
    pub(crate) json: Value,
}

/// Why the token files cannot become constants. The generator reports a problem and never
/// changes a value to get past it.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    /// A file or folder could not be read.
    #[error("cannot read {}: {source}", path.display())]
    Read {
        /// The file or folder.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// A file is not JSON.
    #[error("{} is not JSON: {source}", path.display())]
    Json {
        /// The file.
        path: PathBuf,
        /// What the parser said.
        source: serde_json::Error,
    },
    /// A token is not written as the generator expects.
    #[error("{file}: `{token}` {reason}")]
    InvalidToken {
        /// The file the token is in.
        file: String,
        /// The token's path.
        token: String,
        /// What is wrong with it.
        reason: String,
    },
    /// A theme file overrides a token that `tokens.json` does not define.
    #[error("{file}: `{token}` overrides a token that tokens.json does not have")]
    UnknownOverride {
        /// The theme file.
        file: String,
        /// The token's path.
        token: String,
    },
    /// An override has another `$type` than the token it overrides.
    #[error("{file}: `{token}` is a {found} token here but a {expected} token in tokens.json")]
    KindMismatch {
        /// The overriding file.
        file: String,
        /// The token's path.
        token: String,
        /// The `$type` in `tokens.json`.
        expected: &'static str,
        /// The `$type` in the overriding file.
        found: &'static str,
    },
    /// A design overrides a token that a theme file also overrides, so neither can win.
    #[error("{file}: `{token}` is also overridden by {theme_file}")]
    ConflictingOverride {
        /// The design file.
        file: String,
        /// The token's path.
        token: String,
        /// The theme file.
        theme_file: String,
    },
    /// An alias names no token.
    #[error("{context}: `{token}` points to `{{{alias}}}`, which is not a token")]
    DanglingAlias {
        /// The theme and design being resolved.
        context: String,
        /// The token holding the alias.
        token: String,
        /// The alias, without braces.
        alias: String,
    },
    /// Aliases point at each other in a circle.
    #[error("{context}: aliases point in a circle: {}", chain.join(" -> "))]
    AliasCycle {
        /// The theme and design being resolved.
        context: String,
        /// The tokens in the circle, the first repeated at the end.
        chain: Vec<String>,
    },
    /// An alias names a token of another `$type`.
    #[error(
        "{context}: `{token}` points to `{{{alias}}}`, a {found} token, where a {expected} token \
         is needed"
    )]
    AliasKind {
        /// The theme and design being resolved.
        context: String,
        /// The token holding the alias.
        token: String,
        /// The alias, without braces.
        alias: String,
        /// The `$type` needed.
        expected: &'static str,
        /// The `$type` of the token named.
        found: &'static str,
    },
    /// A color's hex value and its components are different colors.
    #[error("{file}: `{token}` has hex {hex}, but its components {components:?} are another color")]
    ColorMismatch {
        /// The file the token is in.
        file: String,
        /// The token's path.
        token: String,
        /// The hex value.
        hex: String,
        /// The components.
        components: Vec<f64>,
    },
    /// A type role uses a face that has no x-height.
    #[error(
        "{context}: `{token}` uses the {role} face, which has no font.xheight.{role} and another \
         family than the text face"
    )]
    MissingXHeight {
        /// The theme and design being resolved.
        context: String,
        /// The typography token.
        token: String,
        /// The face's role, such as `display`.
        role: String,
    },
    /// A token resolves to different kinds of value in two themes or designs.
    #[error("`{token}` is a {first} in {first_context} but a {second} in {second_context}")]
    InconsistentShape {
        /// The token's path.
        token: String,
        /// The first kind of value.
        first: &'static str,
        /// Where the first kind was found.
        first_context: String,
        /// The other kind of value.
        second: &'static str,
        /// Where the other kind was found.
        second_context: String,
    },
    /// The token paths cannot become Rust names and structs.
    #[error("`{token}` {reason}")]
    Structure {
        /// The token or group path.
        token: String,
        /// What is wrong with it.
        reason: String,
    },
    /// A design file's description of the design is not as the generator expects.
    #[error("{file}: {reason}")]
    InvalidDesign {
        /// The design file.
        file: String,
        /// What is wrong with it.
        reason: String,
    },
    /// Not exactly one design is marked as the default.
    #[error("{count} designs are marked as the default; exactly one must be")]
    DefaultDesign {
        /// How many are marked.
        count: usize,
    },
    /// The strings file is not an object of strings.
    #[error("content/strings.en.json {reason}")]
    InvalidStrings {
        /// What is wrong with it.
        reason: String,
    },
    /// A message in the strings file cannot become a function.
    #[error("content/strings.en.json: `{key}` {reason}")]
    InvalidMessage {
        /// The message's key.
        key: String,
        /// What is wrong with it.
        reason: String,
    },
}

/// A theme: which override files stack on `tokens.json`, in order.
#[derive(Debug)]
pub(crate) struct ThemeSpec<'a> {
    /// The generated `Theme` variant.
    pub(crate) variant: &'static str,
    /// The theme's name in messages.
    pub(crate) name: &'static str,
    /// The variant's doc comment.
    pub(crate) doc: &'static str,
    /// The override files over `tokens.json`, lowest first.
    pub(crate) layers: Vec<&'a TokenFile<'a>>,
}

/// One design: its description and its token overrides.
#[derive(Debug)]
struct DesignSpec<'a> {
    meta: DesignMeta,
    tokens: TokenFile<'a>,
}

/// Every token resolved for one theme and one design.
#[derive(Debug)]
pub(crate) struct Context {
    /// The theme and design, for messages.
    pub(crate) name: String,
    /// Each token's value, by path.
    pub(crate) values: BTreeMap<String, Resolved>,
}

/// What every theme and design agree a token is.
#[derive(Debug)]
pub(crate) struct Field {
    /// The kind of value.
    pub(crate) shape: Shape,
    /// Whether some designs leave the token out.
    pub(crate) optional: bool,
    /// The token's `$description`.
    pub(crate) doc: Option<String>,
}

/// Reads `tokens/` and `designs/` from a design folder.
///
/// # Errors
/// Returns [`Error::Read`] or [`Error::Json`] when a file cannot be read or parsed.
pub(crate) fn read_sources(design_dir: &Path) -> Result<Sources, Error> {
    let tokens_dir = design_dir.join("tokens");
    let designs_dir = design_dir.join("designs");
    let read_dir_error = |source| Error::Read {
        path: designs_dir.clone(),
        source,
    };
    let mut designs = Vec::new();
    for entry in fs::read_dir(&designs_dir).map_err(read_dir_error)? {
        let path = entry.map_err(read_dir_error)?.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let file = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| Error::InvalidDesign {
                file: path.display().to_string(),
                reason: "the file name is not UTF-8".to_owned(),
            })?
            .to_owned();
        designs.push(DesignSource {
            file,
            json: read_json(&path)?,
        });
    }
    Ok(Sources {
        tokens: read_json(&tokens_dir.join(TOKENS_FILE))?,
        dark: read_json(&tokens_dir.join(DARK_FILE))?,
        high_contrast: read_json(&tokens_dir.join(HIGH_CONTRAST_FILE))?,
        high_contrast_light: read_json(&tokens_dir.join(HIGH_CONTRAST_LIGHT_FILE))?,
        designs,
    })
}

/// Reads `content/strings.en.json` from a design folder.
///
/// # Errors
/// Returns [`Error::Read`] or [`Error::Json`] when the file cannot be read or parsed.
pub(crate) fn read_strings(design_dir: &Path) -> Result<Value, Error> {
    read_json(&design_dir.join(STRINGS_FILE))
}

/// Checks the token files and generates the Rust source of `codehud-theme`'s constants.
///
/// # Errors
/// Returns the first problem found in the files; see [`Error`].
pub(crate) fn generate(sources: &Sources) -> Result<String, Error> {
    let base = flatten::flatten(TOKENS_FILE, &sources.tokens)?;
    let dark = theme_overrides(&base, DARK_FILE, &sources.dark)?;
    let high_contrast = theme_overrides(&base, HIGH_CONTRAST_FILE, &sources.high_contrast)?;
    let high_contrast_light = theme_overrides(
        &base,
        HIGH_CONTRAST_LIGHT_FILE,
        &sources.high_contrast_light,
    )?;
    let designs = read_designs(
        &base,
        &[&dark, &high_contrast, &high_contrast_light],
        sources,
    )?;
    let themes = [
        ThemeSpec {
            variant: "Light",
            name: "light",
            doc: "Setup and Settings windows in light mode: `tokens.json`.",
            layers: Vec::new(),
        },
        ThemeSpec {
            variant: "Dark",
            name: "dark",
            doc: "Setup and Settings windows in dark mode, and the HUD always: `tokens.json` with \
                  `tokens.dark.json`.",
            layers: vec![&dark],
        },
        ThemeSpec {
            variant: "HighContrastDark",
            name: "high contrast dark",
            doc: "High contrast over the dark values: `tokens.json` with `tokens.dark.json` and \
                  `tokens.hc.json`.",
            layers: vec![&dark, &high_contrast],
        },
        ThemeSpec {
            variant: "HighContrastLight",
            name: "high contrast light",
            doc: "High contrast over the light values: `tokens.json` with `tokens.hc.light.json`.",
            layers: vec![&high_contrast_light],
        },
    ];
    let mut contexts = Vec::new();
    for theme in &themes {
        let mut row = Vec::new();
        for design in &designs {
            let mut effective: BTreeMap<&str, &RawToken<'_>> = base
                .tokens
                .iter()
                .map(|(path, token)| (path.as_str(), token))
                .collect();
            for layer in theme.layers.iter().copied().chain([&design.tokens]) {
                for (path, token) in &layer.tokens {
                    effective.insert(path.as_str(), token);
                }
            }
            let name = format!("the {} theme with {}", theme.name, design.meta.file);
            let values = resolve::resolve_all(&name, &effective)?;
            row.push(Context { name, values });
        }
        contexts.push(row);
    }
    let fields = collect_fields(&base, &designs, &contexts)?;
    let groups = collect_groups(&base, &designs);
    let metas: Vec<&DesignMeta> = designs.iter().map(|design| &design.meta).collect();
    emit::emit(&emit::Model {
        themes: &themes,
        designs: &metas,
        contexts: &contexts,
        fields: &fields,
        groups: &groups,
    })
}

/// An [`Error::InvalidToken`].
pub(crate) fn invalid(file: &str, token: &str, reason: impl Into<String>) -> Error {
    Error::InvalidToken {
        file: file.to_owned(),
        token: token.to_owned(),
        reason: reason.into(),
    }
}

fn read_json(path: &Path) -> Result<Value, Error> {
    let text = fs::read_to_string(path).map_err(|source| Error::Read {
        path: path.to_owned(),
        source,
    })?;
    serde_json::from_str(&text).map_err(|source| Error::Json {
        path: path.to_owned(),
        source,
    })
}

fn theme_overrides<'a>(
    base: &TokenFile<'a>,
    file: &'a str,
    json: &'a Value,
) -> Result<TokenFile<'a>, Error> {
    let layer = flatten::flatten(file, json)?;
    for (path, token) in &layer.tokens {
        let Some(defined) = base.tokens.get(path) else {
            return Err(Error::UnknownOverride {
                file: file.to_owned(),
                token: path.clone(),
            });
        };
        check_kind(file, path, defined, token)?;
    }
    Ok(layer)
}

fn read_designs<'a>(
    base: &TokenFile<'a>,
    theme_files: &[&TokenFile<'a>],
    sources: &'a Sources,
) -> Result<Vec<DesignSpec<'a>>, Error> {
    let mut ordered: Vec<&DesignSource> = sources.designs.iter().collect();
    ordered.sort_by(|left, right| left.file.cmp(&right.file));
    let mut designs: Vec<DesignSpec<'a>> = Vec::new();
    for source in ordered {
        let meta = design::read_meta(&source.file, &source.json, base)?;
        let tokens = flatten::flatten(&source.file, &source.json)?;
        for (path, token) in &tokens.tokens {
            match base.tokens.get(path) {
                Some(defined) => check_kind(&source.file, path, defined, token)?,
                None => check_new_path(base, &source.file, path)?,
            }
            if let Some(theme_file) = theme_files
                .iter()
                .find(|file| file.tokens.contains_key(path))
            {
                return Err(Error::ConflictingOverride {
                    file: source.file.clone(),
                    token: path.clone(),
                    theme_file: theme_file.file.to_owned(),
                });
            }
        }
        if let Some(twin) = designs
            .iter()
            .find(|design| design.meta.key == meta.key || design.meta.variant == meta.variant)
        {
            return Err(Error::InvalidDesign {
                file: source.file.clone(),
                reason: format!("has the same id or name as {}", twin.meta.file),
            });
        }
        designs.push(DesignSpec { meta, tokens });
    }
    let count = designs
        .iter()
        .filter(|design| design.meta.is_default)
        .count();
    if count != 1 {
        return Err(Error::DefaultDesign { count });
    }
    Ok(designs)
}

fn check_kind(
    file: &str,
    path: &str,
    defined: &RawToken<'_>,
    token: &RawToken<'_>,
) -> Result<(), Error> {
    if defined.kind == token.kind {
        return Ok(());
    }
    Err(Error::KindMismatch {
        file: file.to_owned(),
        token: path.to_owned(),
        expected: defined.kind.name(),
        found: token.kind.name(),
    })
}

fn check_new_path(base: &TokenFile<'_>, file: &str, path: &str) -> Result<(), Error> {
    if base.groups.contains_key(path) {
        return Err(invalid(
            file,
            path,
            "is a group in tokens.json, not a token",
        ));
    }
    for (index, _) in path.match_indices('.') {
        let prefix = &path[..index];
        if base.tokens.contains_key(prefix) {
            return Err(invalid(
                file,
                path,
                format!("sits inside the token `{prefix}`"),
            ));
        }
    }
    Ok(())
}

fn collect_fields(
    base: &TokenFile<'_>,
    designs: &[DesignSpec<'_>],
    contexts: &[Vec<Context>],
) -> Result<BTreeMap<String, Field>, Error> {
    let total: usize = contexts.iter().map(Vec::len).sum();
    let mut seen: BTreeMap<&str, (Shape, &str, usize)> = BTreeMap::new();
    for context in contexts.iter().flatten() {
        for (path, value) in &context.values {
            let shape = value.shape();
            match seen.get_mut(path.as_str()) {
                None => {
                    seen.insert(path.as_str(), (shape, context.name.as_str(), 1));
                }
                Some((first, first_context, count)) => {
                    if *first != shape {
                        return Err(Error::InconsistentShape {
                            token: path.clone(),
                            first: first.name(),
                            first_context: (*first_context).to_owned(),
                            second: shape.name(),
                            second_context: context.name.clone(),
                        });
                    }
                    *count += 1;
                }
            }
        }
    }
    for path in seen.keys() {
        for (index, _) in path.match_indices('.') {
            let prefix = &path[..index];
            if seen.contains_key(prefix) {
                return Err(Error::Structure {
                    token: (*path).to_owned(),
                    reason: format!("sits inside the token `{prefix}`"),
                });
            }
        }
    }
    Ok(seen
        .into_iter()
        .map(|(path, (shape, _, count))| {
            let doc = base
                .tokens
                .get(path)
                .into_iter()
                .chain(
                    designs
                        .iter()
                        .filter_map(|design| design.tokens.tokens.get(path)),
                )
                .find_map(|token| token.description)
                .map(str::to_owned);
            let field = Field {
                shape,
                optional: count < total,
                doc,
            };
            (path.to_owned(), field)
        })
        .collect())
}

fn collect_groups(
    base: &TokenFile<'_>,
    designs: &[DesignSpec<'_>],
) -> BTreeMap<String, Option<String>> {
    let mut groups: BTreeMap<String, Option<String>> = BTreeMap::new();
    for file in [base]
        .into_iter()
        .chain(designs.iter().map(|design| &design.tokens))
    {
        for (path, description) in &file.groups {
            let doc = groups.entry(path.clone()).or_default();
            if doc.is_none() {
                *doc = description.map(str::to_owned);
            }
        }
    }
    groups
}
