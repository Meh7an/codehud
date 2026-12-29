//! Tests for the token and strings generator in `build/`, which `build.rs` runs on `design/`.

#[path = "../build/generator.rs"]
mod generator;

use std::{
    fs,
    path::{Path, PathBuf},
};

use generator::{Error, Sources, generate, generate_strings, read_sources, read_strings};
use serde_json::{Value, json};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn minimal() -> Sources {
    read_sources(&fixtures().join("minimal")).unwrap_or_else(|error| panic!("{error}"))
}

fn read_json(path: &Path) -> Value {
    let text = fs::read_to_string(path).expect("fixture is readable");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn design<'s>(sources: &'s mut Sources, file: &str) -> &'s mut Value {
    let design = sources
        .designs
        .iter_mut()
        .find(|design| design.file == file);
    &mut design.expect("fixture design exists").json
}

fn failure(sources: &Sources) -> Error {
    match generate(sources) {
        Ok(_) => panic!("the generator accepted a broken fixture"),
        Err(error) => error,
    }
}

#[test]
fn test_generate_design_folder_succeeds() {
    let design_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../design");
    let sources = read_sources(&design_dir).unwrap_or_else(|error| panic!("{error}"));
    let code = generate(&sources).unwrap_or_else(|error| panic!("{error}"));
    assert!(code.contains("pub fn tokens(theme: Theme, design: DesignId) -> &'static Tokens"));
}

#[test]
fn test_generate_minimal_fixture_resolves_every_kind() {
    let code = generate(&minimal()).unwrap_or_else(|error| panic!("{error}"));
    for expected in [
        "Rgba { r: 20, g: 23, b: 29, a: 1.0 }",
        "Rgba { r: 255, g: 255, b: 255, a: 1.0 }",
        "control: 12.0",
        "::core::time::Duration::from_millis(200)",
        "damping_ratio: 0.75, stiffness: 438.65",
        "CubicBezier { x1: 0.2, y1: 0.0, x2: 0.0, y2: 1.0 }",
        "a: 0.55 }, offset_x: 0.0, offset_y: 16.0, blur: 36.0, spread: 0.0, inset: false }",
        "family: &[\"Outfit\", \"Noto Sans\"], size: 13.0, weight: 400, line_height: 1.15",
        "x_height: 0.475",
        "family: &[\"Chakra Petch\", \"Noto Sans\"], size: 13.0, weight: 400, line_height: 1.15, \
         letter_spacing: 0.0, x_height: 0.498",
        "panel: Some(28.0)",
        "panel: None",
        "pub const DEFAULT: Self = Self::One;",
        "depth_recipe: DepthRecipe::ToneAndRings",
        "shadow_tokens: &[ShadowToken::Soft]",
        "ShadowToken::Soft => self.shadow.soft",
    ] {
        assert!(
            code.contains(expected),
            "the generated code lacks `{expected}`"
        );
    }
}

#[test]
fn test_generate_broken_alias_fixture_fails() {
    let mut sources = minimal();
    sources.tokens = read_json(&fixtures().join("broken-alias.tokens.json"));
    let error = failure(&sources);
    assert!(
        matches!(&error, Error::DanglingAlias { token, alias, .. }
            if token == "color.fg.default" && alias == "color.neutral.missing"),
        "{error}"
    );
}

#[test]
fn test_generate_alias_circle_fails() {
    let mut sources = minimal();
    sources.tokens["color"]["fg"]["default"]["$value"] = json!("{color.fg.muted}");
    sources.tokens["color"]["fg"]["muted"]["$value"] = json!("{color.fg.default}");
    let error = failure(&sources);
    assert!(matches!(error, Error::AliasCycle { .. }), "{error}");
}

#[test]
fn test_generate_alias_to_another_type_fails() {
    let mut sources = minimal();
    sources.tokens["focus"]["ring"]["color"]["$value"] = json!("{radius.md}");
    let error = failure(&sources);
    assert!(matches!(error, Error::AliasKind { .. }), "{error}");
}

#[test]
fn test_generate_override_of_unknown_token_fails() {
    let mut sources = minimal();
    sources.dark["color"]["fg"]["missing"] =
        json!({ "$type": "color", "$value": "{color.neutral.0}" });
    let error = failure(&sources);
    assert!(
        matches!(&error, Error::UnknownOverride { file, token }
            if file == "tokens.dark.json" && token == "color.fg.missing"),
        "{error}"
    );
}

#[test]
fn test_generate_override_with_another_type_fails() {
    let mut sources = minimal();
    sources.high_contrast["hud"]["glass"]["opacity"] =
        json!({ "$type": "dimension", "$value": { "value": 1, "unit": "px" } });
    let error = failure(&sources);
    assert!(matches!(error, Error::KindMismatch { .. }), "{error}");
}

#[test]
fn test_generate_hex_that_disagrees_with_components_fails() {
    let mut sources = minimal();
    sources.tokens["color"]["neutral"]["0"]["$value"]["hex"] = json!("#fefefe");
    let error = failure(&sources);
    assert!(
        matches!(&error, Error::ColorMismatch { token, .. } if token == "color.neutral.0"),
        "{error}"
    );
}

#[test]
fn test_generate_unknown_type_fails() {
    let mut sources = minimal();
    sources.tokens["hud"]["glass"]["opacity"]["$type"] = json!("gradient");
    let error = failure(&sources);
    assert!(
        matches!(&error, Error::InvalidToken { token, .. } if token == "hud.glass.opacity"),
        "{error}"
    );
}

#[test]
fn test_generate_unit_other_than_px_fails() {
    let mut sources = minimal();
    sources.tokens["radius"]["md"]["$value"]["unit"] = json!("rem");
    let error = failure(&sources);
    assert!(
        matches!(&error, Error::InvalidToken { token, .. } if token == "radius.md"),
        "{error}"
    );
}

#[test]
fn test_generate_design_override_of_theme_token_fails() {
    let mut sources = minimal();
    design(&mut sources, "two.json")["color"] =
        json!({ "fg": { "default": { "$type": "color", "$value": "{color.neutral.0}" } } });
    let error = failure(&sources);
    assert!(
        matches!(error, Error::ConflictingOverride { .. }),
        "{error}"
    );
}

#[test]
fn test_generate_display_face_without_x_height_fails() {
    let mut sources = minimal();
    design(&mut sources, "one.json")["font"] =
        json!({ "family": { "display": { "$type": "fontFamily", "$value": ["Chakra Petch"] } } });
    let error = failure(&sources);
    assert!(
        matches!(&error, Error::MissingXHeight { role, .. } if role == "display"),
        "{error}"
    );
}

#[test]
fn test_generate_two_default_designs_fails() {
    let mut sources = minimal();
    design(&mut sources, "two.json")["$extensions"]["codehud.design"]["default"] = json!(true);
    let error = failure(&sources);
    assert!(
        matches!(error, Error::DefaultDesign { count: 2 }),
        "{error}"
    );
}

#[test]
fn test_generate_plate_tokens_naming_no_group_fails() {
    let mut sources = minimal();
    design(&mut sources, "one.json")["$extensions"]["codehud.design"]["plateTokens"] =
        json!("hud.missing");
    let error = failure(&sources);
    assert!(matches!(error, Error::InvalidDesign { .. }), "{error}");
}

fn strings(entries: Value) -> String {
    generate_strings(&entries).unwrap_or_else(|error| panic!("{error}"))
}

fn message_failure(entries: Value) -> Error {
    match generate_strings(&entries) {
        Ok(_) => panic!("the generator accepted a broken message"),
        Err(error) => error,
    }
}

fn assert_message_fails(text: &str) {
    let error = message_failure(json!({ "test.broken": text }));
    assert!(
        matches!(&error, Error::InvalidMessage { key, .. } if key == "test.broken"),
        "{text}: {error}"
    );
}

#[test]
fn test_generate_strings_design_file_succeeds() {
    let design_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../design");
    let file = read_strings(&design_dir).unwrap_or_else(|error| panic!("{error}"));
    let code = strings(file);
    for expected in [
        "pub fn badge_needs(count: u64) -> String",
        "pub const fn status_needs() -> &'static str",
        "pub fn anti_cheat_body(game: &str, anti_cheat: &str) -> String",
        "pub fn spoken_sent(project: &str, view_button: &str) -> String",
    ] {
        assert!(
            code.contains(expected),
            "the generated code lacks `{expected}`"
        );
    }
}

#[test]
fn test_generate_strings_follows_icu_apostrophes() {
    let code = strings(json!({ "test.quotes": "Can't, '{x}', '}' and ''" }));
    assert!(
        code.contains("pub const fn test_quotes() -> &'static str {\n    \"Can't, {x}, } and '\""),
        "{code}"
    );
}

#[test]
fn test_generate_strings_hash_is_literal_outside_plurals() {
    let code = strings(json!({ "test.hash": "# {n, plural, other {# '#'}}" }));
    assert!(code.contains("Piece::Text(\"# \")"), "{code}");
    assert!(
        code.contains("pieces: &[Piece::Count, Piece::Text(\" #\")]"),
        "{code}"
    );
}

#[test]
fn test_generate_strings_orders_arguments_as_they_appear() {
    let code = strings(json!({
        "test.nested": "{count, plural, =0 {No {itemName}} one {# {itemName}} other {# {itemName}s}}"
    }));
    assert!(
        code.contains("pub fn test_nested(count: u64, item_name: &str) -> String"),
        "{code}"
    );
    assert!(code.contains("Selector::Exact(0)"), "{code}");
    assert!(
        code.contains("Selector::Category(PluralCategory::One)"),
        "{code}"
    );
}

#[test]
fn test_generate_strings_broken_messages_fail() {
    for text in [
        "Hi {name",
        "a } b",
        "{}",
        "{n, plural, one {x}}",
        "{n, plural, one {a} one {b} other {c}}",
        "{n, plural, lots {a} other {b}}",
        "{n, plural, =x {a} other {b}}",
        "{n, plural, offset:1 one {x} other {y}}",
        "{n, plural, other {x}",
        "{n, plural, other {x}} {n}",
        "{gender, select, a {x} other {y}}",
        "{Name}",
        "'{oops",
    ] {
        assert_message_fails(text);
    }
}

#[test]
fn test_generate_strings_key_that_is_no_function_name_fails() {
    let error = message_failure(json!({ "test.snake_case": "x" }));
    assert!(
        matches!(&error, Error::InvalidMessage { key, .. } if key == "test.snake_case"),
        "{error}"
    );
}

#[test]
fn test_generate_strings_keys_with_one_function_name_fail() {
    let error = message_failure(json!({ "a.bC": "x", "aB.c": "y" }));
    assert!(
        matches!(&error, Error::InvalidMessage { key, .. } if key == "aB.c"),
        "{error}"
    );
}

#[test]
fn test_generate_strings_value_that_is_no_string_fails() {
    let error = message_failure(json!({ "test.number": 7 }));
    assert!(
        matches!(&error, Error::InvalidMessage { key, .. } if key == "test.number"),
        "{error}"
    );
    assert!(matches!(
        message_failure(json!(["not", "an", "object"])),
        Error::InvalidStrings { .. }
    ));
}
