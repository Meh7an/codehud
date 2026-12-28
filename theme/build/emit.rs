//! Writes the generated Rust source from the resolved tokens.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    Context, Error, Field, ThemeSpec,
    design::DesignMeta,
    names,
    resolve::{Color, Resolved, ShadowLayer, Shape},
};

/// Everything the generated source is made from.
#[derive(Debug)]
pub(crate) struct Model<'m> {
    /// The themes, in `Theme` order.
    pub(crate) themes: &'m [ThemeSpec<'m>],
    /// The designs, in `DesignId` order.
    pub(crate) designs: &'m [&'m DesignMeta],
    /// The resolved tokens, by theme and then design.
    pub(crate) contexts: &'m [Vec<Context>],
    /// Every token path, with its kind.
    pub(crate) fields: &'m BTreeMap<String, Field>,
    /// Every group path, with its `$description`.
    pub(crate) groups: &'m BTreeMap<String, Option<String>>,
}

/// Writes the generated source.
///
/// # Errors
/// Returns [`Error::Structure`] when token paths or design values cannot become distinct Rust
/// names.
pub(crate) fn emit(model: &Model<'_>) -> Result<String, Error> {
    let tree = Tree::build(model.fields)?;
    let mut out = String::new();
    themes(&mut out, model.themes);
    designs(&mut out, model.designs)?;
    structs(&mut out, &tree, model)?;
    statics(&mut out, &tree, model)?;
    flat(&mut out, model.fields);
    Ok(out)
}

struct Child {
    segment: String,
    path: String,
    is_group: bool,
}

struct Tree {
    children: BTreeMap<String, Vec<Child>>,
    names: BTreeMap<String, String>,
}

impl Tree {
    fn build(fields: &BTreeMap<String, Field>) -> Result<Self, Error> {
        let mut map: BTreeMap<String, BTreeMap<String, Child>> = BTreeMap::new();
        map.entry(String::new()).or_default();
        for path in fields.keys() {
            let segments: Vec<&str> = path.split('.').collect();
            for (depth, segment) in segments.iter().enumerate() {
                let parent = segments[..depth].join(".");
                let child_path = segments[..=depth].join(".");
                let is_group = depth + 1 < segments.len();
                let siblings = map.entry(parent).or_default();
                match siblings.get(*segment) {
                    Some(child) if child.is_group != is_group => {
                        return Err(structure(&child_path, "is both a token and a group"));
                    }
                    Some(_) => {}
                    None => {
                        let child = Child {
                            segment: (*segment).to_owned(),
                            path: child_path,
                            is_group,
                        };
                        siblings.insert((*segment).to_owned(), child);
                    }
                }
            }
        }
        let mut names = BTreeMap::new();
        let mut taken = BTreeSet::new();
        for group in map.keys().filter(|group| !group.is_empty()) {
            let Some(name) = names::struct_name(group) else {
                return Err(structure(group, "cannot become a Rust struct name"));
            };
            if !taken.insert(name.clone()) {
                return Err(structure(
                    group,
                    format!("gives the struct name {name} twice"),
                ));
            }
            names.insert(group.clone(), name);
        }
        let children = map
            .into_iter()
            .map(|(group, siblings)| {
                let mut children: Vec<Child> = siblings.into_values().collect();
                children.sort_by(|left, right| order(&left.segment).cmp(&order(&right.segment)));
                (group, children)
            })
            .collect();
        Ok(Self { children, names })
    }

    fn children(&self, group: &str) -> &[Child] {
        self.children.get(group).map_or(&[], Vec::as_slice)
    }

    fn name(&self, group: &str) -> Result<&str, Error> {
        match self.names.get(group) {
            Some(name) => Ok(name),
            None => Err(structure(group, "has no struct name")),
        }
    }
}

fn order(segment: &str) -> (bool, u64, &str) {
    match segment.parse::<u64>() {
        Ok(number) if segment.bytes().all(|byte| byte.is_ascii_digit()) => (false, number, ""),
        _ => (true, 0, segment),
    }
}

fn structure(token: &str, reason: impl Into<String>) -> Error {
    Error::Structure {
        token: token.to_owned(),
        reason: reason.into(),
    }
}

fn doc(out: &mut String, indent: &str, text: &str) {
    let line: String = text
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    out.push_str(&format!("{indent}/// {line}\n"));
}

fn token_doc(path: &str, description: Option<&str>) -> String {
    match description {
        Some(description) => format!("`{path}`: {description}"),
        None => format!("`{path}`."),
    }
}

fn accessor(path: &str) -> String {
    path.split('.')
        .map(names::field_name)
        .collect::<Vec<_>>()
        .join(".")
}

fn themes(out: &mut String, themes: &[ThemeSpec<'_>]) {
    doc(
        out,
        "",
        "A theme (D015): the light or dark values, each with a high-contrast variant.",
    );
    out.push_str("#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]\n#[non_exhaustive]\n");
    out.push_str("pub enum Theme {\n");
    for theme in themes {
        doc(out, "    ", theme.doc);
        out.push_str(&format!("    {},\n", theme.variant));
    }
    out.push_str("}\n\nimpl Theme {\n");
    doc(out, "    ", "Every theme.");
    let all: Vec<String> = themes
        .iter()
        .map(|theme| format!("Self::{}", theme.variant))
        .collect();
    out.push_str(&format!(
        "    pub const ALL: [Self; {}] = [{}];\n}}\n\n",
        themes.len(),
        all.join(", ")
    ));
}

fn designs(out: &mut String, designs: &[&DesignMeta]) -> Result<(), Error> {
    doc(
        out,
        "",
        "The designs (D012), one per file in `design/designs/`, in file name order.",
    );
    out.push_str("#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]\n#[non_exhaustive]\n");
    out.push_str("pub enum DesignId {\n");
    for design in designs {
        let mut text = design.name.clone();
        if let Some(layout) = &design.layout {
            text.push_str(&format!(": {layout}"));
        }
        if let Some(signature_move) = &design.signature_move {
            text.push_str(&format!(" Signature move: {signature_move}"));
        }
        doc(out, "    ", &text);
        out.push_str(&format!("    {},\n", design.variant));
    }
    let Some(default) = designs.iter().find(|design| design.is_default) else {
        return Err(structure("default", "no design is the default"));
    };
    let all: Vec<String> = designs
        .iter()
        .map(|design| format!("Self::{}", design.variant))
        .collect();
    out.push_str("}\n\nimpl DesignId {\n");
    doc(out, "    ", "Every design, in file name order.");
    out.push_str(&format!(
        "    pub const ALL: [Self; {}] = [{}];\n",
        designs.len(),
        all.join(", ")
    ));
    doc(out, "    ", "The design marked as the default in its file.");
    out.push_str(&format!(
        "    pub const DEFAULT: Self = Self::{};\n",
        default.variant
    ));
    doc(out, "    ", "What this design's file says about it.");
    out.push_str("    pub fn design(self) -> &'static Design {\n");
    out.push_str("        &DESIGNS[self as usize]\n    }\n}\n\n");

    let depth = word_enum(designs.iter().map(|design| design.depth_recipe.as_str()))?;
    let plates = path_enum(designs.iter().map(|design| design.plate_tokens.as_str()))?;
    let shadows = path_enum(
        designs
            .iter()
            .flat_map(|design| design.shadow_tokens.iter().map(String::as_str)),
    )?;
    let corners = word_enum(designs.iter().map(|design| design.corner_shape.as_str()))?;
    let icon_sets = word_enum(designs.iter().map(|design| design.icon_set.as_str()))?;
    let icon_weights = word_enum(designs.iter().map(|design| design.icon_weight.as_str()))?;
    enumeration(
        out,
        "DepthRecipe",
        "A design's depth recipe (D019).",
        &depth,
    );
    enumeration(
        out,
        "PlateTokens",
        "The token group a design's plates read.",
        &plates,
    );
    enumeration(
        out,
        "ShadowToken",
        "A shadow token a design draws with.",
        &shadows,
    );
    enumeration(
        out,
        "CornerShape",
        "A design's corner shape (D034).",
        &corners,
    );
    enumeration(out, "IconSet", "A design's icon set (D020).", &icon_sets);
    enumeration(
        out,
        "IconWeight",
        "A design's icon weight (D020).",
        &icon_weights,
    );

    doc(
        out,
        "",
        "What a design file says about its design, besides its token overrides.",
    );
    out.push_str("#[derive(Debug)]\npub struct Design {\n");
    for (field, ty, text) in [
        ("id", "DesignId", "This design."),
        ("key", "&'static str", "The `id` in the design's file."),
        ("name", "&'static str", "The design's name."),
        ("is_default", "bool", "Whether this is the default design."),
        ("depth_recipe", "DepthRecipe", "The depth recipe."),
        (
            "plate_tokens",
            "PlateTokens",
            "The token group the plates read.",
        ),
        (
            "shadow_tokens",
            "&'static [ShadowToken]",
            "The shadow tokens drawn, if any.",
        ),
        ("corner_shape", "CornerShape", "The corner shape."),
        ("icon_set", "IconSet", "The icon set."),
        ("icon_weight", "IconWeight", "The icon weight."),
    ] {
        doc(out, "    ", text);
        out.push_str(&format!("    pub {field}: {ty},\n"));
    }
    out.push_str("}\n\n");

    doc(out, "", "Every design, in [`DesignId`] order.");
    out.push_str(&format!(
        "pub static DESIGNS: [Design; {}] = [\n",
        designs.len()
    ));
    for design in designs {
        let shadow_tokens: Vec<String> = design
            .shadow_tokens
            .iter()
            .map(|path| variant_of(&shadows, path).map(|variant| format!("ShadowToken::{variant}")))
            .collect::<Result<_, _>>()?;
        out.push_str("    Design {\n");
        out.push_str(&format!("        id: DesignId::{},\n", design.variant));
        out.push_str(&format!("        key: {:?},\n", design.key));
        out.push_str(&format!("        name: {:?},\n", design.name));
        out.push_str(&format!("        is_default: {},\n", design.is_default));
        let depth_recipe = variant_of(&depth, &design.depth_recipe)?;
        out.push_str(&format!(
            "        depth_recipe: DepthRecipe::{depth_recipe},\n"
        ));
        let plate_tokens = variant_of(&plates, &design.plate_tokens)?;
        out.push_str(&format!(
            "        plate_tokens: PlateTokens::{plate_tokens},\n"
        ));
        out.push_str(&format!(
            "        shadow_tokens: &[{}],\n",
            shadow_tokens.join(", ")
        ));
        let corner_shape = variant_of(&corners, &design.corner_shape)?;
        out.push_str(&format!(
            "        corner_shape: CornerShape::{corner_shape},\n"
        ));
        let icon_set = variant_of(&icon_sets, &design.icon_set)?;
        out.push_str(&format!("        icon_set: IconSet::{icon_set},\n"));
        let icon_weight = variant_of(&icon_weights, &design.icon_weight)?;
        out.push_str(&format!(
            "        icon_weight: IconWeight::{icon_weight},\n"
        ));
        out.push_str("    },\n");
    }
    out.push_str("];\n\n");

    doc(out, "", "Shadow tokens by the names the design files use.");
    out.push_str("impl Tokens {\n");
    doc(
        out,
        "    ",
        "The layers of a design's shadow token in this set.",
    );
    out.push_str(
        "    pub fn shadow_token(&self, token: ShadowToken) -> &'static [ShadowLayer] {\n",
    );
    out.push_str("        match token {\n");
    for (original, variant) in &shadows {
        out.push_str(&format!(
            "            ShadowToken::{variant} => self.{},\n",
            accessor(original)
        ));
    }
    out.push_str("        }\n    }\n}\n\n");
    Ok(())
}

fn word_enum<'d>(values: impl Iterator<Item = &'d str>) -> Result<BTreeMap<String, String>, Error> {
    variants(values, names::pascal_case)
}

fn path_enum<'d>(paths: impl Iterator<Item = &'d str>) -> Result<BTreeMap<String, String>, Error> {
    variants(paths, |path| {
        path.rsplit('.').next().and_then(names::pascal_case)
    })
}

fn variants<'d>(
    values: impl Iterator<Item = &'d str>,
    name: impl Fn(&str) -> Option<String>,
) -> Result<BTreeMap<String, String>, Error> {
    let mut variants = BTreeMap::new();
    let mut taken = BTreeSet::new();
    for value in values {
        if variants.contains_key(value) {
            continue;
        }
        let Some(variant) = name(value) else {
            return Err(structure(value, "cannot become a Rust variant name"));
        };
        if !taken.insert(variant.clone()) {
            return Err(structure(
                value,
                format!("gives the variant name {variant} twice"),
            ));
        }
        variants.insert(value.to_owned(), variant);
    }
    Ok(variants)
}

fn variant_of<'v>(variants: &'v BTreeMap<String, String>, value: &str) -> Result<&'v str, Error> {
    match variants.get(value) {
        Some(variant) => Ok(variant),
        None => Err(structure(value, "has no variant")),
    }
}

fn enumeration(out: &mut String, name: &str, text: &str, variants: &BTreeMap<String, String>) {
    doc(out, "", text);
    out.push_str("#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]\n#[non_exhaustive]\n");
    out.push_str(&format!("pub enum {name} {{\n"));
    for (original, variant) in variants {
        doc(out, "    ", &format!("`{original}` in the design files."));
        out.push_str(&format!("    {variant},\n"));
    }
    out.push_str("}\n\n");
}

fn rust_type(field: &Field) -> String {
    let base = match field.shape {
        Shape::Color => "crate::Rgba",
        Shape::Dimension | Shape::Number => "f32",
        Shape::Duration => "::core::time::Duration",
        Shape::Spring => "crate::Spring",
        Shape::FontFamily => "&'static [&'static str]",
        Shape::FontWeight => "u16",
        Shape::CubicBezier => "crate::CubicBezier",
        Shape::Shadow => "&'static [crate::ShadowLayer]",
        Shape::Typography => "crate::TypeStyle",
    };
    if field.optional {
        format!("::core::option::Option<{base}>")
    } else {
        base.to_owned()
    }
}

fn structs(out: &mut String, tree: &Tree, model: &Model<'_>) -> Result<(), Error> {
    let root_doc = "Every design value for one theme and one design: the token tree of \
                    `design/tokens/tokens.json`, aliases resolved within the theme and the \
                    design's overrides applied. Dimensions are logical px. Get one with \
                    [`tokens`].";
    group_struct(out, tree, model, "", "Tokens", root_doc, "")?;
    doc(
        out,
        "",
        "The token groups inside [`Tokens`], one struct per group.",
    );
    out.push_str("pub mod groups {\n");
    for group in tree.children.keys().filter(|group| !group.is_empty()) {
        let description = model.groups.get(group).and_then(Option::as_deref);
        let text = token_doc(group, description);
        group_struct(out, tree, model, group, tree.name(group)?, &text, "    ")?;
    }
    out.push_str("}\n\n");
    Ok(())
}

fn group_struct(
    out: &mut String,
    tree: &Tree,
    model: &Model<'_>,
    group: &str,
    name: &str,
    text: &str,
    indent: &str,
) -> Result<(), Error> {
    doc(out, indent, text);
    out.push_str(&format!(
        "{indent}#[derive(Debug)]\n{indent}pub struct {name} {{\n"
    ));
    let mut taken = BTreeSet::new();
    for child in tree.children(group) {
        let field = names::field_name(&child.segment);
        if !taken.insert(field.clone()) {
            return Err(structure(
                &child.path,
                format!("gives the field name {field} twice"),
            ));
        }
        let (ty, description) = if child.is_group {
            let description = model.groups.get(&child.path).and_then(Option::as_deref);
            (
                format!("crate::groups::{}", tree.name(&child.path)?),
                description,
            )
        } else {
            let Some(info) = model.fields.get(&child.path) else {
                return Err(structure(&child.path, "has no field"));
            };
            (rust_type(info), info.doc.as_deref())
        };
        doc(
            out,
            &format!("{indent}    "),
            &token_doc(&child.path, description),
        );
        out.push_str(&format!("{indent}    pub {field}: {ty},\n"));
    }
    out.push_str(&format!("{indent}}}\n\n"));
    Ok(())
}

fn statics(out: &mut String, tree: &Tree, model: &Model<'_>) -> Result<(), Error> {
    out.push_str(&format!(
        "static TOKENS: [[Tokens; {}]; {}] = [\n",
        model.designs.len(),
        model.themes.len()
    ));
    for row in model.contexts {
        out.push_str("    [\n");
        for context in row {
            out.push_str("        ");
            value_struct(out, tree, model, context, "", "Tokens", 2)?;
            out.push_str(",\n");
        }
        out.push_str("    ],\n");
    }
    out.push_str("];\n\n");
    let text = "The design values for a theme and a design: every token, aliases resolved within \
                the theme, the design's overrides applied.";
    doc(out, "", text);
    out.push_str("pub fn tokens(theme: Theme, design: DesignId) -> &'static Tokens {\n");
    out.push_str("    &TOKENS[theme as usize][design as usize]\n}\n\n");
    Ok(())
}

fn value_struct(
    out: &mut String,
    tree: &Tree,
    model: &Model<'_>,
    context: &Context,
    group: &str,
    name: &str,
    depth: usize,
) -> Result<(), Error> {
    let indent = "    ".repeat(depth + 1);
    out.push_str(&format!("{name} {{\n"));
    for child in tree.children(group) {
        out.push_str(&format!("{indent}{}: ", names::field_name(&child.segment)));
        if child.is_group {
            let name = format!("groups::{}", tree.name(&child.path)?);
            value_struct(out, tree, model, context, &child.path, &name, depth + 1)?;
        } else {
            let optional = model
                .fields
                .get(&child.path)
                .is_some_and(|field| field.optional);
            let value = match (context.values.get(&child.path), optional) {
                (Some(value), false) => literal(value),
                (Some(value), true) => format!("Some({})", literal(value)),
                (None, true) => "None".to_owned(),
                (None, false) => return Err(structure(&child.path, "has no value")),
            };
            out.push_str(&value);
        }
        out.push_str(",\n");
    }
    out.push_str(&format!("{}}}", "    ".repeat(depth)));
    Ok(())
}

fn float(value: f32) -> String {
    format!("{value:?}")
}

fn duration(milliseconds: u64) -> String {
    format!("::core::time::Duration::from_millis({milliseconds})")
}

fn color(color: &Color) -> String {
    format!(
        "Rgba {{ r: {}, g: {}, b: {}, a: {} }}",
        color.r,
        color.g,
        color.b,
        float(color.a)
    )
}

fn family(names: &[String]) -> String {
    let quoted: Vec<String> = names.iter().map(|name| format!("{name:?}")).collect();
    format!("&[{}]", quoted.join(", "))
}

fn shadow_layer(layer: &ShadowLayer) -> String {
    format!(
        "ShadowLayer {{ color: {}, offset_x: {}, offset_y: {}, blur: {}, spread: {}, inset: {} }}",
        color(&layer.color),
        float(layer.offset_x),
        float(layer.offset_y),
        float(layer.blur),
        float(layer.spread),
        layer.inset
    )
}

fn literal(value: &Resolved) -> String {
    match value {
        Resolved::Color(value) => color(value),
        Resolved::Dimension(value) | Resolved::Number(value) => float(*value),
        Resolved::Duration(milliseconds) => duration(*milliseconds),
        Resolved::Spring(spring) => format!(
            "Spring {{ settle: {}, damping_ratio: {}, stiffness: {}, mass: {}, response: {}, \
             overshoot: {} }}",
            duration(spring.settle_ms),
            float(spring.damping_ratio),
            float(spring.stiffness),
            float(spring.mass),
            float(spring.response),
            float(spring.overshoot)
        ),
        Resolved::FontFamily(names) => family(names),
        Resolved::FontWeight(weight) => weight.to_string(),
        Resolved::CubicBezier([x1, y1, x2, y2]) => format!(
            "CubicBezier {{ x1: {}, y1: {}, x2: {}, y2: {} }}",
            float(*x1),
            float(*y1),
            float(*x2),
            float(*y2)
        ),
        Resolved::Shadow(layers) => {
            let layers: Vec<String> = layers.iter().map(shadow_layer).collect();
            format!("&[{}]", layers.join(", "))
        }
        Resolved::Typography(style) => format!(
            "TypeStyle {{ family: {}, size: {}, weight: {}, line_height: {}, letter_spacing: {}, \
             x_height: {} }}",
            family(&style.family),
            float(style.size),
            style.weight,
            float(style.line_height),
            float(style.letter_spacing),
            float(style.x_height)
        ),
    }
}

fn flat(out: &mut String, fields: &BTreeMap<String, Field>) {
    out.push_str("#[cfg(test)]\n#[derive(Debug, Clone, Copy, PartialEq)]\n");
    out.push_str("pub(crate) enum Flat {\n");
    for variant in [
        "Color(Rgba)",
        "Px(f32)",
        "Duration(::core::time::Duration)",
        "Spring(Spring)",
        "Number(f32)",
        "Weight(u16)",
        "Family(&'static [&'static str])",
    ] {
        out.push_str(&format!("    {variant},\n"));
    }
    out.push_str("}\n\n#[cfg(test)]\nimpl Tokens {\n");
    doc(
        out,
        "    ",
        "Every token with a single value in this set, by path.",
    );
    out.push_str("    pub(crate) fn flat(&self) -> Vec<(&'static str, Flat)> {\n");
    let mut required = Vec::new();
    let mut optional = Vec::new();
    for (path, field) in fields {
        let variant = match field.shape {
            Shape::Color => "Color",
            Shape::Dimension => "Px",
            Shape::Duration => "Duration",
            Shape::Spring => "Spring",
            Shape::Number => "Number",
            Shape::FontWeight => "Weight",
            Shape::FontFamily => "Family",
            Shape::CubicBezier | Shape::Shadow | Shape::Typography => continue,
        };
        let access = accessor(path);
        if field.optional {
            optional.push(format!(
                "            self.{access}.map(|value| ({path:?}, Flat::{variant}(value))),\n"
            ));
        } else {
            required.push(format!(
                "            ({path:?}, Flat::{variant}(self.{access})),\n"
            ));
        }
    }
    out.push_str(&format!(
        "        let required: [(&'static str, Flat); {}] = [\n{}        ];\n",
        required.len(),
        required.concat()
    ));
    out.push_str(&format!(
        "        let optional: [Option<(&'static str, Flat)>; {}] = [\n{}        ];\n",
        optional.len(),
        optional.concat()
    ));
    out.push_str("        required.into_iter().chain(optional.into_iter().flatten()).collect()\n");
    out.push_str("    }\n}\n");
}
