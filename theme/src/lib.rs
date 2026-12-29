//! CodeHUD's design values as Rust constants, generated at build time from `design/tokens/` and
//! `design/designs/`. [`tokens`] gives every value for one [`Theme`] and one [`DesignId`], with
//! aliases resolved within the theme and the design's overrides applied; [`DESIGNS`] describes
//! each design; [`text`] has one function per interface string in `design/content/`. Nothing here
//! is typed by hand: change a value through the design wizard, and the next build picks it up.

pub mod text;

use core::time::Duration;

/// An sRGB color, exactly as the token's hex value, with straight (not premultiplied) alpha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    /// Red, 0 to 255.
    pub r: u8,
    /// Green, 0 to 255.
    pub g: u8,
    /// Blue, 0 to 255.
    pub b: u8,
    /// Opacity, 0 to 1.
    pub a: f32,
}

/// A physical spring (D022): the token's settle time and its spring extension.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    /// The time the spring takes to settle.
    pub settle: Duration,
    /// The damping ratio; 1 means no overshoot.
    pub damping_ratio: f32,
    /// The stiffness.
    pub stiffness: f32,
    /// The mass.
    pub mass: f32,
    /// The response, in seconds.
    pub response: f32,
    /// The overshoot, as a fraction of the distance moved.
    pub overshoot: f32,
}

/// One layer of a shadow token, in logical px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowLayer {
    /// The shadow's color.
    pub color: Rgba,
    /// The horizontal offset.
    pub offset_x: f32,
    /// The vertical offset.
    pub offset_y: f32,
    /// The blur radius.
    pub blur: f32,
    /// The spread.
    pub spread: f32,
    /// Whether the shadow is drawn inside the shape.
    pub inset: bool,
}

/// An easing curve for where a spring cannot run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicBezier {
    /// The first control point's x, 0 to 1.
    pub x1: f32,
    /// The first control point's y.
    pub y1: f32,
    /// The second control point's x, 0 to 1.
    pub x2: f32,
    /// The second control point's y.
    pub y2: f32,
}

/// A type role (D016) in one design: its face, its reference size and the x-height of its face,
/// which the renderer uses to scale the reference size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypeStyle {
    /// The font family and its fallbacks, first choice first.
    pub family: &'static [&'static str],
    /// The reference size in logical px.
    pub size: f32,
    /// The weight, 1 to 1000.
    pub weight: u16,
    /// The line height as a multiple of the size.
    pub line_height: f32,
    /// The letter spacing in logical px.
    pub letter_spacing: f32,
    /// The measured x-height ratio of the first face in `family`.
    pub x_height: f32,
}

include!(concat!(env!("OUT_DIR"), "/tokens.rs"));

#[cfg(test)]
mod test_support;

#[cfg(test)]
mod tests {
    use std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        path::{Path, PathBuf},
    };

    use serde_json::Value;

    use super::*;
    use crate::test_support::{Scope, parse_color, read_css};

    const ROOT: &str = ":root";
    const DARK: &str = "[data-theme=\"dark\"]";
    const CONTRAST: &str = "@media (prefers-contrast: more)";
    const CONTRAST_DARK: &str = "[data-theme=\"dark\"], :root:not([data-theme=\"light\"])";
    const CONTRAST_LIGHT: &str = "[data-theme=\"light\"]";

    fn design_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../design")
    }

    fn read_json(path: &Path) -> Value {
        let text = fs::read_to_string(path).expect("design file is readable");
        serde_json::from_str(&text).expect("design file is JSON")
    }

    fn design_files() -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = fs::read_dir(design_dir().join("designs"))
            .expect("designs folder is readable")
            .map(|entry| entry.expect("design entry is readable").path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
            })
            .collect();
        files.sort();
        files
    }

    fn leaf_tokens(json: &Value, path: &str, out: &mut BTreeMap<String, (String, Value)>) {
        let Value::Object(group) = json else {
            return;
        };
        for (key, child) in group.iter().filter(|(key, _)| !key.starts_with('$')) {
            let child_path = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            match (
                child.get("$type").and_then(Value::as_str),
                child.get("$value"),
            ) {
                (Some(kind), Some(value)) => {
                    out.insert(child_path, (kind.to_owned(), value.clone()));
                }
                _ => leaf_tokens(child, &child_path, out),
            }
        }
    }

    fn tokens_of(json: &Value) -> BTreeMap<String, (String, Value)> {
        let mut out = BTreeMap::new();
        leaf_tokens(json, "", &mut out);
        out
    }

    fn close(left: f32, right: f32) -> bool {
        (left - right).abs() <= 1e-6 * right.abs().max(1.0)
    }

    fn same_color(left: Rgba, right: Rgba) -> bool {
        (left.r, left.g, left.b) == (right.r, right.g, right.b) && close(left.a, right.a)
    }

    fn css_name(path: &str) -> String {
        format!("--{}", path.replace('.', "-"))
    }

    fn css_milliseconds(css: &str) -> Option<Duration> {
        css.strip_suffix("ms")?
            .parse()
            .ok()
            .map(Duration::from_millis)
    }

    fn css_matches(value: &Flat, css: &str) -> bool {
        match value {
            Flat::Color(color) => parse_color(css).is_some_and(|css| same_color(css, *color)),
            Flat::Px(px) => {
                let parsed = css
                    .strip_suffix("px")
                    .and_then(|number| number.parse().ok());
                parsed.is_some_and(|number| close(number, *px))
            }
            Flat::Duration(duration) => css_milliseconds(css) == Some(*duration),
            Flat::Spring(spring) => css_milliseconds(css) == Some(spring.settle),
            Flat::Number(number) => css.parse().is_ok_and(|css| close(css, *number)),
            Flat::Weight(weight) => css.parse() == Ok(*weight),
            Flat::Family(family) => {
                let names = css.split(',').map(|name| name.trim().trim_matches('"'));
                names.eq(family.iter().copied())
            }
        }
    }

    fn json_matches(value: &Flat, kind: &str, json: &Value) -> bool {
        let number = |json: &Value| json.as_f64().map(|number| number as f32);
        match (value, kind) {
            (Flat::Px(px), "dimension") => {
                json["unit"] == "px" && number(&json["value"]).is_some_and(|json| close(json, *px))
            }
            (Flat::Number(value), "number") => number(json).is_some_and(|json| close(json, *value)),
            (Flat::Family(family), "fontFamily") => json.as_array().is_some_and(|names| {
                names
                    .iter()
                    .map(Value::as_str)
                    .eq(family.iter().map(|name| Some(*name)))
            }),
            _ => false,
        }
    }

    fn check_against_css(theme: Theme, scope: &Scope) {
        let flat = tokens(theme, DesignId::DEFAULT).flat();
        for (path, value) in &flat {
            let name = css_name(path);
            let css = scope.resolve(&name);
            let css = css.unwrap_or_else(|| panic!("{theme:?}: {name} is not in the CSS"));
            assert!(
                css_matches(value, &css),
                "{theme:?}: {path} is {value:?}, the CSS {css}"
            );
        }
        let colors: BTreeSet<String> = flat
            .iter()
            .filter(|(_, value)| matches!(value, Flat::Color(_)))
            .map(|(path, _)| css_name(path))
            .collect();
        for name in scope.names() {
            let is_color = scope
                .resolve(name)
                .is_some_and(|css| parse_color(&css).is_some());
            assert!(
                !is_color || colors.contains(name),
                "{theme:?}: {name} is no color token"
            );
        }
    }

    #[test]
    fn test_light_and_dark_tokens_match_tokens_css() {
        let css = read_css(&design_dir().join("tokens/tokens.css"));
        check_against_css(Theme::Light, &Scope::new([css.block(&[ROOT])]));
        check_against_css(
            Theme::Dark,
            &Scope::new([css.block(&[ROOT]), css.block(&[DARK])]),
        );
    }

    #[test]
    fn test_high_contrast_tokens_match_tokens_a11y_css() {
        let css = read_css(&design_dir().join("tokens/tokens.css"));
        let a11y = read_css(&design_dir().join("tokens/tokens.a11y.css"));
        let dark = Scope::new([
            css.block(&[ROOT]),
            css.block(&[DARK]),
            a11y.block(&[CONTRAST, CONTRAST_DARK]),
        ]);
        check_against_css(Theme::HighContrastDark, &dark);
        let light = Scope::new([css.block(&[ROOT]), a11y.block(&[CONTRAST, CONTRAST_LIGHT])]);
        check_against_css(Theme::HighContrastLight, &light);
    }

    #[test]
    fn test_design_overrides_apply_in_every_theme() {
        let base: BTreeSet<String> =
            tokens_of(&read_json(&design_dir().join("tokens/tokens.json")))
                .into_keys()
                .collect();
        let mut overrides = Vec::new();
        for file in design_files() {
            let json = read_json(&file);
            let meta = &json["$extensions"]["codehud.design"];
            let design = DESIGNS
                .iter()
                .find(|design| Some(design.key) == meta["id"].as_str())
                .unwrap_or_else(|| panic!("{} has no generated design", file.display()));
            assert_eq!(Some(design.name), meta["name"].as_str());
            assert_eq!(Some(design.is_default), meta["default"].as_bool());
            overrides.push((design.id, tokens_of(&json)));
        }
        assert_eq!(overrides.len(), DESIGNS.len());
        let design_only: BTreeSet<&String> = overrides
            .iter()
            .flat_map(|(_, tokens)| tokens.keys())
            .filter(|path| !base.contains(*path))
            .collect();
        for theme in Theme::ALL {
            for (design, tokens_in_file) in &overrides {
                let flat: BTreeMap<&str, Flat> =
                    tokens(theme, *design).flat().into_iter().collect();
                for (path, (kind, json)) in tokens_in_file {
                    let value = flat.get(path.as_str());
                    let value = value.unwrap_or_else(|| panic!("{design:?}: no {path}"));
                    assert!(
                        json_matches(value, kind, json),
                        "{theme:?} {design:?}: {path}"
                    );
                }
                for path in &design_only {
                    let generated = flat.contains_key(path.as_str());
                    assert_eq!(
                        generated,
                        tokens_in_file.contains_key(*path),
                        "{design:?}: {path}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_type_roles_take_their_face_from_the_design() {
        for design in &DESIGNS {
            for theme in Theme::ALL {
                let set = tokens(theme, design.id);
                let font = &set.font;
                for (style, family, x_height) in [
                    (set.type_.body.md, font.family.text, font.xheight.text),
                    (set.type_.title.md, font.family.text, font.xheight.text),
                    (set.type_.code.md, font.family.code, font.xheight.code),
                    (
                        set.type_.display.md,
                        font.family.display,
                        font.xheight.display.unwrap_or(font.xheight.text),
                    ),
                ] {
                    assert_eq!(style.family, family, "{design:?} {theme:?}");
                    assert!(close(style.x_height, x_height), "{design:?} {theme:?}");
                }
            }
        }
    }

    #[test]
    fn test_designs_in_design_id_order_with_one_default() {
        assert_eq!(DesignId::ALL.len(), DESIGNS.len());
        for (index, design) in DESIGNS.iter().enumerate() {
            assert_eq!(design.id as usize, index);
            assert_eq!(DesignId::ALL[index], design.id);
            for shadow in design.shadow_tokens {
                assert!(
                    !tokens(Theme::Dark, design.id)
                        .shadow_token(*shadow)
                        .is_empty()
                );
            }
        }
        assert!(DesignId::DEFAULT.design().is_default);
        assert_eq!(DESIGNS.iter().filter(|design| design.is_default).count(), 1);
    }
}
