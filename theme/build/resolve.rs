//! Resolves every token of one theme and design to a typed value, following aliases.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{
    Error,
    flatten::{Kind, RawToken},
    invalid,
};

const SPRING_EXTENSION: &str = "com.designwizard.spring";
const SPRING_FIELDS: [&str; 6] = [
    "dampingRatio",
    "stiffness",
    "mass",
    "response",
    "overshoot",
    "cssLinear",
];

/// An sRGB color from a token's hex value, with straight alpha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Color {
    pub(crate) r: u8,
    pub(crate) g: u8,
    pub(crate) b: u8,
    pub(crate) a: f32,
}

/// A duration token with the spring extension.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spring {
    pub(crate) settle_ms: u64,
    pub(crate) damping_ratio: f32,
    pub(crate) stiffness: f32,
    pub(crate) mass: f32,
    pub(crate) response: f32,
    pub(crate) overshoot: f32,
}

/// One layer of a shadow token.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShadowLayer {
    pub(crate) color: Color,
    pub(crate) offset_x: f32,
    pub(crate) offset_y: f32,
    pub(crate) blur: f32,
    pub(crate) spread: f32,
    pub(crate) inset: bool,
}

/// A typography token with the x-height of its face.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TypeStyle {
    pub(crate) family: Vec<String>,
    pub(crate) size: f32,
    pub(crate) weight: u16,
    pub(crate) line_height: f32,
    pub(crate) letter_spacing: f32,
    pub(crate) x_height: f32,
}

/// A token's value with every alias followed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Resolved {
    Color(Color),
    Dimension(f32),
    Duration(u64),
    Spring(Spring),
    Number(f32),
    FontFamily(Vec<String>),
    FontWeight(u16),
    CubicBezier([f32; 4]),
    Shadow(Vec<ShadowLayer>),
    Typography(TypeStyle),
}

/// The kind of a [`Resolved`] value, which decides its Rust type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    Color,
    Dimension,
    Duration,
    Spring,
    Number,
    FontFamily,
    FontWeight,
    CubicBezier,
    Shadow,
    Typography,
}

impl Shape {
    /// The kind's name in messages.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Color => "color",
            Self::Dimension => "dimension",
            Self::Duration => "duration",
            Self::Spring => "spring",
            Self::Number => "number",
            Self::FontFamily => "font family",
            Self::FontWeight => "font weight",
            Self::CubicBezier => "cubic Bezier",
            Self::Shadow => "shadow",
            Self::Typography => "typography",
        }
    }
}

impl Resolved {
    /// This value's kind.
    pub(crate) fn shape(&self) -> Shape {
        match self {
            Self::Color(_) => Shape::Color,
            Self::Dimension(_) => Shape::Dimension,
            Self::Duration(_) => Shape::Duration,
            Self::Spring(_) => Shape::Spring,
            Self::Number(_) => Shape::Number,
            Self::FontFamily(_) => Shape::FontFamily,
            Self::FontWeight(_) => Shape::FontWeight,
            Self::CubicBezier(_) => Shape::CubicBezier,
            Self::Shadow(_) => Shape::Shadow,
            Self::Typography(_) => Shape::Typography,
        }
    }
}

/// Resolves every token of one theme and design.
///
/// # Errors
/// Returns the first dangling alias, alias circle, alias to another `$type`, malformed value or
/// type role without an x-height.
pub(crate) fn resolve_all(
    context: &str,
    tokens: &BTreeMap<&str, &RawToken<'_>>,
) -> Result<BTreeMap<String, Resolved>, Error> {
    let mut resolver = Resolver {
        context,
        tokens,
        done: BTreeMap::new(),
        stack: Vec::new(),
    };
    for (path, token) in tokens {
        resolver.token(path, token)?;
    }
    Ok(resolver.done)
}

struct Resolver<'r> {
    context: &'r str,
    tokens: &'r BTreeMap<&'r str, &'r RawToken<'r>>,
    done: BTreeMap<String, Resolved>,
    stack: Vec<String>,
}

impl Resolver<'_> {
    fn token(&mut self, path: &str, token: &RawToken<'_>) -> Result<Resolved, Error> {
        if let Some(value) = self.done.get(path) {
            return Ok(value.clone());
        }
        if let Some(start) = self.stack.iter().position(|seen| seen == path) {
            let mut chain = self.stack[start..].to_vec();
            chain.push(path.to_owned());
            return Err(Error::AliasCycle {
                context: self.context.to_owned(),
                chain,
            });
        }
        self.stack.push(path.to_owned());
        let value = self.value(path, token);
        self.stack.pop();
        let value = value?;
        self.done.insert(path.to_owned(), value.clone());
        Ok(value)
    }

    fn value(&mut self, path: &str, token: &RawToken<'_>) -> Result<Resolved, Error> {
        let file = token.file;
        let spring = spring_extension(file, path, token.extensions)?;
        if spring.is_some() && token.kind != Kind::Duration {
            return Err(invalid(
                file,
                path,
                format!("has {SPRING_EXTENSION} but is no duration"),
            ));
        }
        if let Some(alias) = alias_of(file, path, token.value)? {
            if spring.is_some() {
                return Err(invalid(file, path, "is an alias and a spring at once"));
            }
            return self.follow(path, alias, token.kind);
        }
        let value = token.value;
        Ok(match token.kind {
            Kind::Color => Resolved::Color(color(file, path, value)?),
            Kind::Dimension => Resolved::Dimension(dimension(file, path, value)?),
            Kind::Duration => {
                let settle_ms = duration(file, path, value)?;
                match spring {
                    Some(spring) => Resolved::Spring(Spring {
                        settle_ms,
                        ..spring
                    }),
                    None => Resolved::Duration(settle_ms),
                }
            }
            Kind::Number => Resolved::Number(number(file, path, value)?),
            Kind::FontFamily => Resolved::FontFamily(font_family(file, path, value)?),
            Kind::FontWeight => Resolved::FontWeight(font_weight(file, path, value)?),
            Kind::CubicBezier => Resolved::CubicBezier(cubic_bezier(file, path, value)?),
            Kind::Shadow => Resolved::Shadow(self.shadow(file, path, value)?),
            Kind::Typography => Resolved::Typography(self.typography(file, path, value)?),
        })
    }

    fn follow(&mut self, path: &str, alias: &str, expected: Kind) -> Result<Resolved, Error> {
        let tokens = self.tokens;
        let Some(target) = tokens.get(alias).copied() else {
            return Err(Error::DanglingAlias {
                context: self.context.to_owned(),
                token: path.to_owned(),
                alias: alias.to_owned(),
            });
        };
        if target.kind != expected {
            return Err(Error::AliasKind {
                context: self.context.to_owned(),
                token: path.to_owned(),
                alias: alias.to_owned(),
                expected: expected.name(),
                found: target.kind.name(),
            });
        }
        self.token(alias, target)
    }

    fn part(
        &mut self,
        file: &str,
        path: &str,
        object: &Map<String, Value>,
        field: &str,
        kind: Kind,
    ) -> Result<Resolved, Error> {
        let Some(value) = object.get(field) else {
            return Err(invalid(file, path, format!("needs `{field}`")));
        };
        if let Some(alias) = alias_of(file, path, value)? {
            return self.follow(path, alias, kind);
        }
        Ok(match kind {
            Kind::Color => Resolved::Color(color(file, path, value)?),
            Kind::Dimension => Resolved::Dimension(dimension(file, path, value)?),
            Kind::Number => Resolved::Number(number(file, path, value)?),
            Kind::FontFamily => Resolved::FontFamily(font_family(file, path, value)?),
            Kind::FontWeight => Resolved::FontWeight(font_weight(file, path, value)?),
            Kind::Duration | Kind::CubicBezier | Kind::Shadow | Kind::Typography => {
                let reason = format!("cannot hold a {} in `{field}`", kind.name());
                return Err(invalid(file, path, reason));
            }
        })
    }

    fn part_f32(
        &mut self,
        file: &str,
        path: &str,
        object: &Map<String, Value>,
        field: &str,
        kind: Kind,
    ) -> Result<f32, Error> {
        match self.part(file, path, object, field, kind)? {
            Resolved::Dimension(number) | Resolved::Number(number) => Ok(number),
            other => Err(wrong_part(file, path, field, &other)),
        }
    }

    fn shadow(&mut self, file: &str, path: &str, value: &Value) -> Result<Vec<ShadowLayer>, Error> {
        let layers: Vec<&Value> = match value {
            Value::Array(items) if !items.is_empty() => items.iter().collect(),
            Value::Object(_) => vec![value],
            _ => {
                return Err(invalid(
                    file,
                    path,
                    "needs a shadow object or a list of them",
                ));
            }
        };
        layers
            .into_iter()
            .map(|layer| self.shadow_layer(file, path, layer))
            .collect()
    }

    fn shadow_layer(
        &mut self,
        file: &str,
        path: &str,
        layer: &Value,
    ) -> Result<ShadowLayer, Error> {
        let Value::Object(layer) = layer else {
            return Err(invalid(
                file,
                path,
                "has a shadow layer that is not an object",
            ));
        };
        let fields = ["color", "offsetX", "offsetY", "blur", "spread", "inset"];
        check_fields(file, path, layer, &fields)?;
        let inset = match layer.get("inset") {
            None => false,
            Some(Value::Bool(inset)) => *inset,
            Some(_) => {
                return Err(invalid(
                    file,
                    path,
                    "has an inset that is not true or false",
                ));
            }
        };
        let color = match self.part(file, path, layer, "color", Kind::Color)? {
            Resolved::Color(color) => color,
            other => return Err(wrong_part(file, path, "color", &other)),
        };
        Ok(ShadowLayer {
            color,
            offset_x: self.part_f32(file, path, layer, "offsetX", Kind::Dimension)?,
            offset_y: self.part_f32(file, path, layer, "offsetY", Kind::Dimension)?,
            blur: self.part_f32(file, path, layer, "blur", Kind::Dimension)?,
            spread: self.part_f32(file, path, layer, "spread", Kind::Dimension)?,
            inset,
        })
    }

    fn typography(&mut self, file: &str, path: &str, value: &Value) -> Result<TypeStyle, Error> {
        let Value::Object(style) = value else {
            return Err(invalid(file, path, "needs a typography object"));
        };
        let fields = [
            "fontFamily",
            "fontSize",
            "fontWeight",
            "lineHeight",
            "letterSpacing",
        ];
        check_fields(file, path, style, &fields)?;
        let alias = match style.get("fontFamily") {
            Some(family) => alias_of(file, path, family)?,
            None => None,
        };
        let Some(role) = alias.and_then(|alias| alias.strip_prefix("font.family.")) else {
            let reason = "needs a fontFamily that points to a font.family token, so the x-height \
                          of its face can be found";
            return Err(invalid(file, path, reason));
        };
        let family = match self.part(file, path, style, "fontFamily", Kind::FontFamily)? {
            Resolved::FontFamily(family) => family,
            other => return Err(wrong_part(file, path, "fontFamily", &other)),
        };
        let weight = match self.part(file, path, style, "fontWeight", Kind::FontWeight)? {
            Resolved::FontWeight(weight) => weight,
            other => return Err(wrong_part(file, path, "fontWeight", &other)),
        };
        Ok(TypeStyle {
            family,
            size: self.part_f32(file, path, style, "fontSize", Kind::Dimension)?,
            weight,
            line_height: self.part_f32(file, path, style, "lineHeight", Kind::Number)?,
            letter_spacing: self.part_f32(file, path, style, "letterSpacing", Kind::Dimension)?,
            x_height: self.x_height(path, role)?,
        })
    }

    fn x_height(&mut self, path: &str, role: &str) -> Result<f32, Error> {
        let own = format!("font.xheight.{role}");
        let tokens = self.tokens;
        if let Some(token) = tokens.get(own.as_str()).copied() {
            return match self.token(&own, token)? {
                Resolved::Number(x_height) => Ok(x_height),
                other => Err(wrong_part(token.file, &own, "$value", &other)),
            };
        }
        if role != "text" {
            let face = self.family(&format!("font.family.{role}"))?;
            let text = self.family("font.family.text")?;
            if matches!((face, text), (Some(face), Some(text)) if face == text) {
                return self.x_height(path, "text");
            }
        }
        Err(Error::MissingXHeight {
            context: self.context.to_owned(),
            token: path.to_owned(),
            role: role.to_owned(),
        })
    }

    fn family(&mut self, path: &str) -> Result<Option<Vec<String>>, Error> {
        let tokens = self.tokens;
        let Some(token) = tokens.get(path).copied() else {
            return Ok(None);
        };
        Ok(match self.token(path, token)? {
            Resolved::FontFamily(family) => Some(family),
            _ => None,
        })
    }
}

fn wrong_part(file: &str, path: &str, field: &str, value: &Resolved) -> Error {
    invalid(
        file,
        path,
        format!("has a {} in `{field}`", value.shape().name()),
    )
}

fn check_fields(
    file: &str,
    path: &str,
    object: &Map<String, Value>,
    allowed: &[&str],
) -> Result<(), Error> {
    match object.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(key) => Err(invalid(file, path, format!("has an unknown field `{key}`"))),
        None => Ok(()),
    }
}

fn alias_of<'v>(file: &str, path: &str, value: &'v Value) -> Result<Option<&'v str>, Error> {
    let Value::String(text) = value else {
        return Ok(None);
    };
    let braces = ['{', '}'];
    if !text.contains(braces) {
        return Ok(None);
    }
    match text
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
    {
        Some(alias) if !alias.is_empty() && !alias.contains(braces) => Ok(Some(alias)),
        _ => Err(invalid(
            file,
            path,
            format!("has `{text}`, which is not an alias"),
        )),
    }
}

fn spring_extension(
    file: &str,
    path: &str,
    extensions: Option<&Map<String, Value>>,
) -> Result<Option<Spring>, Error> {
    let Some(spring) = extensions.and_then(|extensions| extensions.get(SPRING_EXTENSION)) else {
        return Ok(None);
    };
    let Value::Object(spring) = spring else {
        return Err(invalid(
            file,
            path,
            format!("has a {SPRING_EXTENSION} that is no object"),
        ));
    };
    check_fields(file, path, spring, &SPRING_FIELDS)?;
    let field = |key: &str| match spring.get(key) {
        Some(value) => number(file, path, value),
        None => Err(invalid(
            file,
            path,
            format!("needs {SPRING_EXTENSION}.{key}"),
        )),
    };
    Ok(Some(Spring {
        settle_ms: 0,
        damping_ratio: field("dampingRatio")?,
        stiffness: field("stiffness")?,
        mass: field("mass")?,
        response: field("response")?,
        overshoot: field("overshoot")?,
    }))
}

fn color(file: &str, path: &str, value: &Value) -> Result<Color, Error> {
    let Value::Object(color) = value else {
        return Err(invalid(file, path, "needs a color object"));
    };
    check_fields(
        file,
        path,
        color,
        &["colorSpace", "components", "alpha", "hex"],
    )?;
    if color.get("colorSpace").and_then(Value::as_str) != Some("srgb") {
        return Err(invalid(file, path, "needs colorSpace srgb"));
    }
    let Some(hex) = color.get("hex").and_then(Value::as_str) else {
        return Err(invalid(file, path, "needs a hex value"));
    };
    let Some([r, g, b]) = parse_hex(hex) else {
        return Err(invalid(
            file,
            path,
            format!("has hex {hex}, which is not #rrggbb"),
        ));
    };
    let components: Option<Vec<f64>> = color
        .get("components")
        .and_then(Value::as_array)
        .and_then(|items| items.iter().map(Value::as_f64).collect());
    let Some(components) = components.filter(|components| components.len() == 3) else {
        return Err(invalid(file, path, "needs three numeric components"));
    };
    let agrees = components
        .iter()
        .zip([r, g, b])
        .all(|(component, byte)| (component * 255.0 - f64::from(byte)).abs() <= 0.5);
    if !agrees {
        return Err(Error::ColorMismatch {
            file: file.to_owned(),
            token: path.to_owned(),
            hex: hex.to_owned(),
            components,
        });
    }
    let a = match color.get("alpha") {
        None => 1.0,
        Some(alpha) => number(file, path, alpha)
            .ok()
            .filter(|alpha| (0.0..=1.0).contains(alpha))
            .ok_or_else(|| invalid(file, path, "needs an alpha from 0 to 1"))?,
    };
    Ok(Color { r, g, b, a })
}

fn parse_hex(hex: &str) -> Option<[u8; 3]> {
    let digits = hex.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |start: usize| u8::from_str_radix(digits.get(start..start + 2)?, 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

fn number(file: &str, path: &str, value: &Value) -> Result<f32, Error> {
    value
        .as_f64()
        .map(|number| number as f32)
        .filter(|number| number.is_finite())
        .ok_or_else(|| invalid(file, path, format!("has {value} where a number is needed")))
}

fn dimension(file: &str, path: &str, value: &Value) -> Result<f32, Error> {
    let Value::Object(dimension) = value else {
        return Err(invalid(file, path, "needs a dimension object"));
    };
    check_fields(file, path, dimension, &["value", "unit"])?;
    match dimension.get("unit").and_then(Value::as_str) {
        Some("px") => {}
        _ => return Err(invalid(file, path, "needs the unit px")),
    }
    match dimension.get("value") {
        Some(amount) => number(file, path, amount),
        None => Err(invalid(file, path, "needs a value")),
    }
}

fn duration(file: &str, path: &str, value: &Value) -> Result<u64, Error> {
    let Value::Object(duration) = value else {
        return Err(invalid(file, path, "needs a duration object"));
    };
    check_fields(file, path, duration, &["value", "unit"])?;
    let Some(amount) = duration.get("value").and_then(Value::as_f64) else {
        return Err(invalid(file, path, "needs a numeric value"));
    };
    let milliseconds = match duration.get("unit").and_then(Value::as_str) {
        Some("ms") => amount,
        Some("s") => amount * 1000.0,
        _ => return Err(invalid(file, path, "needs the unit ms or s")),
    };
    let whole = milliseconds.round();
    if !whole.is_finite() || whole < 0.0 || (milliseconds - whole).abs() > 1e-9 {
        return Err(invalid(file, path, "is not a whole number of milliseconds"));
    }
    Ok(whole as u64)
}

fn font_family(file: &str, path: &str, value: &Value) -> Result<Vec<String>, Error> {
    let family: Option<Vec<String>> = match value {
        Value::String(name) => Some(vec![name.clone()]),
        Value::Array(names) if !names.is_empty() => names
            .iter()
            .map(|name| name.as_str().map(str::to_owned))
            .collect(),
        _ => None,
    };
    family.ok_or_else(|| invalid(file, path, "needs a font name or a list of them"))
}

fn font_weight(file: &str, path: &str, value: &Value) -> Result<u16, Error> {
    value
        .as_u64()
        .filter(|weight| (1..=1000).contains(weight))
        .and_then(|weight| u16::try_from(weight).ok())
        .ok_or_else(|| invalid(file, path, "needs a numeric weight from 1 to 1000"))
}

fn cubic_bezier(file: &str, path: &str, value: &Value) -> Result<[f32; 4], Error> {
    let points: Option<Vec<f32>> = value.as_array().and_then(|items| {
        items
            .iter()
            .map(|item| number(file, path, item).ok())
            .collect()
    });
    match points.as_deref() {
        Some(&[x1, y1, x2, y2]) if (0.0..=1.0).contains(&x1) && (0.0..=1.0).contains(&x2) => {
            Ok([x1, y1, x2, y2])
        }
        _ => Err(invalid(
            file,
            path,
            "needs four numbers with x1 and x2 from 0 to 1",
        )),
    }
}
