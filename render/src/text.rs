use std::collections::{HashMap, HashSet};

use codehud_theme::{IconWeight, Tokens, TypeStyle};
use glyphon::{
    Attrs, Buffer, Color as GlyphColor, CustomGlyph, Family, FontSystem, Metrics, Shaping,
    TextArea, TextAtlas, TextBounds, TextRenderer, Viewport, Weight,
    cosmic_text::{Align as CosmicAlign, Fallback},
    fontdb::{Database, ID},
};
use unicode_script::Script;

use crate::{
    Error, Result,
    color::Color,
    fonts,
    gpu::Gpu,
    icons::{self, Icon, Icons},
    scene::{Point, Rect, Size, Space},
    text_layout::{Basis, TextLayout},
};

/// Gives the size a text block takes once laid out, so a control can fit its label.
pub trait MeasureText {
    /// The size `block` takes, in logical px. `content_scale` is the HUD's size and couch scale,
    /// against which the x-height floor holds; 1 in the windows.
    fn measure_text(&mut self, block: &TextBlock, content_scale: f32) -> Size;

    /// `block`'s lines and graphemes once laid out, for clicks, the caret and the selection.
    fn text_layout(&mut self, block: &TextBlock, content_scale: f32) -> TextLayout;
}

/// Lays text out with the design's faces and sizes, without a GPU: the layout a renderer made
/// with the same tokens and options draws.
pub struct TextMeasure {
    engine: TextEngine,
    sizing: Sizing,
}

impl TextMeasure {
    /// A measure for `tokens` whose text uses `options`.
    #[must_use]
    pub fn new(tokens: &Tokens, options: &TextOptions) -> Self {
        Self {
            engine: TextEngine::new(options, tokens),
            sizing: Sizing::new(tokens),
        }
    }

    /// Drops the layouts no measure used since the last call; call it once per layout pass.
    pub fn trim(&mut self) {
        self.engine.trim();
    }
}

impl std::fmt::Debug for TextMeasure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextMeasure")
            .field("sizing", &self.sizing)
            .finish_non_exhaustive()
    }
}

impl MeasureText for TextMeasure {
    fn measure_text(&mut self, block: &TextBlock, content_scale: f32) -> Size {
        self.engine.measure(block, &self.sizing, content_scale)
    }

    fn text_layout(&mut self, block: &TextBlock, content_scale: f32) -> TextLayout {
        self.engine.layout(block, &self.sizing, content_scale)
    }
}

/// How a text block's lines line up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Align {
    /// At the start of the line, by the paragraph's direction.
    #[default]
    Start,
    /// Centered.
    Center,
    /// At the end of the line.
    End,
}

/// A block of text in one type role, laid out from its top-left corner.
#[derive(Debug, Clone, PartialEq)]
pub struct TextBlock {
    /// The text.
    pub text: String,
    /// The type role: face, reference size, weight, line height and the face's x-height.
    pub style: TypeStyle,
    /// The text color.
    pub color: Color,
    /// The top-left corner, in logical px.
    pub origin: Point,
    /// The width lines wrap at, in logical px; `None` keeps one line per paragraph.
    pub width: Option<f32>,
    /// How lines line up within `width`.
    pub align: Align,
}

/// A Phosphor icon in a square, drawn with the text in one color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IconRun {
    /// The icon.
    pub icon: Icon,
    /// The design's weight (D020).
    pub weight: IconWeight,
    /// The square it fills, in logical px.
    pub rect: Rect,
    /// Its color (Phosphor draws in currentColor).
    pub color: Color,
}

/// How the renderer finds faces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextOptions {
    /// The families to register from the bundled faces: the active design's type roles.
    pub families: Vec<&'static str>,
    /// The locale that picks Chinese or Japanese forms for Han text: the first of the system's
    /// preferred languages (BCP 47, such as `en-US` or `ja-JP`).
    pub locale: String,
    /// Whether to register the system's faces (the Chinese, Japanese and Korean fallbacks);
    /// golden images leave them out so every system draws the same text.
    pub system_fonts: bool,
}

impl TextOptions {
    /// Every family the design's text, display and code roles name, the bundled ones loading.
    #[must_use]
    pub fn for_tokens(tokens: &Tokens, locale: &str, system_fonts: bool) -> Self {
        let roles = [
            tokens.type_.body.md.family,
            tokens.type_.display.md.family,
            tokens.type_.code.md.family,
        ];
        let mut families: Vec<&'static str> = Vec::new();
        for family in roles.into_iter().flatten() {
            if !families.contains(family) {
                families.push(family);
            }
        }
        Self {
            families,
            locale: locale.to_owned(),
            system_fonts,
        }
    }
}

/// The fallback chain (DESIGN.md, Type): the bundled Noto faces for the scripts they cover,
/// then the system's Chinese, Japanese and Korean faces; the locale orders the Han faces.
struct DesignFallback;

impl Fallback for DesignFallback {
    fn common_fallback(&self) -> &[&'static str] {
        &[]
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        &[]
    }

    fn script_fallback(&self, script: Script, locale: &str) -> &[&'static str] {
        match script {
            Script::Latin | Script::Greek | Script::Cyrillic => &["Noto Sans"],
            Script::Arabic => &["Noto Sans Arabic"],
            Script::Hebrew => &["Noto Sans Hebrew"],
            Script::Devanagari => &["Noto Sans Devanagari"],
            Script::Thai => &["Noto Sans Thai"],
            Script::Hiragana | Script::Katakana => &["Hiragino Sans"],
            Script::Hangul => &["Apple SD Gothic Neo"],
            Script::Han if locale.starts_with("ja") => &["Hiragino Sans", "Heiti SC"],
            Script::Han => &["Heiti SC", "Hiragino Sans"],
            _ => &[],
        }
    }
}

/// Faces scaled by their own x-height when they stand in (D072): only scripts with one.
struct ScaledFallback {
    ids: HashSet<ID>,
    x_height: f32,
}

/// Lays text out with the design's faces and sizes.
pub(crate) struct TextEngine {
    pub(crate) font_system: FontSystem,
    pub(crate) swash: glyphon::SwashCache,
    scaled: Vec<ScaledFallback>,
    cache: HashMap<Key, Buffer>,
    used: HashSet<Key>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    text: String,
    family: &'static str,
    size: u32,
    weight: u16,
    line_height: u32,
    x_height: u32,
    width: Option<u32>,
    align: Align,
    scale: u32,
}

impl TextEngine {
    pub(crate) fn new(options: &TextOptions, tokens: &Tokens) -> Self {
        let mut db = Database::new();
        if options.system_fonts {
            db.load_system_fonts();
        }
        fonts::load(&mut db, &options.families);
        let fallback = &tokens.font.xheight.fallback;
        let scaled = [
            ("Noto Sans", fallback.noto_sans),
            ("Noto Sans Mono", fallback.noto_sans_mono),
        ]
        .into_iter()
        .map(|(family, x_height)| ScaledFallback {
            ids: db
                .faces()
                .filter(|info| info.families.iter().any(|(name, _)| name == family))
                .map(|info| info.id)
                .collect(),
            x_height,
        })
        .collect();
        let font_system = FontSystem::new_with_locale_and_db_and_fallback(
            options.locale.clone(),
            db,
            DesignFallback,
        );
        Self {
            font_system,
            swash: glyphon::SwashCache::new(),
            scaled,
            cache: HashMap::new(),
            used: HashSet::new(),
        }
    }

    /// Lays `block` out (once, while frames keep using it) and gives the key of its buffer, its
    /// sizes in logical px. `content_scale` is the HUD's size and couch scale, against which the
    /// x-height floor holds.
    pub(crate) fn key(&mut self, block: &TextBlock, sizing: &Sizing, content_scale: f32) -> Key {
        let style = block.style;
        let size = sizing.size(style.size, style.x_height, content_scale);
        let key = Key {
            text: block.text.clone(),
            family: style.family.first().copied().unwrap_or_default(),
            size: size.to_bits(),
            weight: style.weight,
            line_height: style.line_height.to_bits(),
            x_height: style.x_height.to_bits(),
            width: block.width.map(f32::to_bits),
            align: block.align,
            scale: content_scale.to_bits(),
        };
        self.used.insert(key.clone());
        if !self.cache.contains_key(&key) {
            let buffer = self.lay_out(block, size, sizing, content_scale);
            self.cache.insert(key.clone(), buffer);
        }
        key
    }

    #[cfg(test)]
    fn get(&self, key: &Key) -> &Buffer {
        &self.cache[key]
    }

    /// The size `block` takes once laid out: its widest line by the bottom of its last.
    pub(crate) fn measure(
        &mut self,
        block: &TextBlock,
        sizing: &Sizing,
        content_scale: f32,
    ) -> Size {
        let key = self.key(block, sizing, content_scale);
        let Some(buffer) = self.cache.get(&key) else {
            return Size::default();
        };
        buffer.layout_runs().fold(Size::default(), |size, run| {
            Size::new(
                size.width.max(run.line_w),
                size.height.max(run.line_top + run.line_height),
            )
        })
    }

    /// `block`'s lines and graphemes once laid out.
    pub(crate) fn layout(
        &mut self,
        block: &TextBlock,
        sizing: &Sizing,
        content_scale: f32,
    ) -> TextLayout {
        let key = self.key(block, sizing, content_scale);
        let style = block.style;
        let font_size = sizing.size(style.size, style.x_height, content_scale);
        let width = block.width.unwrap_or_default();
        let empty_x = match block.align {
            Align::Start => 0.0,
            Align::Center => width / 2.0,
            Align::End => width,
        };
        let basis = Basis {
            len: block.text.len(),
            font_size,
            line_height: font_size * style.line_height,
            empty_x,
        };
        TextLayout::new(self.cache.get(&key), basis)
    }

    /// Prepares one batch of text blocks (each with the key [`Self::key`] gave) and icons for
    /// `renderer`, placed by `space`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        &mut self,
        renderer: &mut TextRenderer,
        gpu: &Gpu,
        atlas: &mut TextAtlas,
        viewport: &Viewport,
        texts: &[(Key, Point, Color)],
        icons: &[IconRun],
        space: Space,
        icon_glyphs: &mut Icons,
        empty: &Buffer,
    ) -> Result<()> {
        let (width, height) = viewport_size(viewport);
        let bounds = TextBounds {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        };
        let mut areas: Vec<TextArea<'_>> = Vec::with_capacity(texts.len() + 1);
        for (key, origin, color) in texts {
            let Some(buffer) = self.cache.get(key) else {
                continue;
            };
            let (left, top) = space.point(*origin);
            areas.push(TextArea {
                buffer,
                left,
                top,
                scale: space.scale,
                bounds,
                default_color: glyph_color(*color),
                custom_glyphs: &[],
            });
        }
        let (origin_x, origin_y) = space.point(Point::default());
        let glyphs: Vec<CustomGlyph> = icons
            .iter()
            .map(|run| CustomGlyph {
                id: icons::glyph_id(run.icon, run.weight),
                left: run.rect.x,
                top: run.rect.y,
                width: run.rect.width,
                height: run.rect.height,
                color: Some(glyph_color(run.color)),
                snap_to_physical_pixel: true,
                metadata: 0,
            })
            .collect();
        if !glyphs.is_empty() {
            areas.push(TextArea {
                buffer: empty,
                left: origin_x,
                top: origin_y,
                scale: space.scale,
                bounds,
                default_color: glyph_color(Color::TRANSPARENT),
                custom_glyphs: &glyphs,
            });
        }
        renderer
            .prepare_with_custom(
                &gpu.device,
                &gpu.queue,
                &mut self.font_system,
                atlas,
                viewport,
                areas,
                &mut self.swash,
                |request| icon_glyphs.rasterize(request),
            )
            .map_err(|error| Error::Text(error.to_string()))
    }

    /// Drops buffers no frame since the last call used.
    pub(crate) fn trim(&mut self) {
        let used = std::mem::take(&mut self.used);
        self.cache.retain(|key, _| used.contains(key));
    }

    fn lay_out(
        &mut self,
        block: &TextBlock,
        size: f32,
        sizing: &Sizing,
        content_scale: f32,
    ) -> Buffer {
        let style = block.style;
        let line_height = size * style.line_height;
        let metrics = Metrics::new(size, line_height);
        let family = style.family.first().copied().unwrap_or("sans-serif");
        let attrs = Attrs::new()
            .family(Family::Name(family))
            .weight(Weight(style.weight));
        let align = match block.align {
            Align::Start => None,
            Align::Center => Some(CosmicAlign::Center),
            Align::End => Some(CosmicAlign::End),
        };
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_size(block.width, None);
        buffer.set_text(&block.text, &attrs, Shaping::Advanced, align);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let ranges = self.scaled_ranges(&buffer);
        if ranges.is_empty() {
            return buffer;
        }
        let mut spans: Vec<(&str, Attrs)> = Vec::new();
        let mut at = 0;
        for (start, end, x_height) in ranges {
            if start > at {
                spans.push((&block.text[at..start], attrs.clone()));
            }
            let scaled = sizing.size(style.size, x_height, content_scale);
            spans.push((
                &block.text[start..end],
                attrs.clone().metrics(Metrics::new(scaled, line_height)),
            ));
            at = end;
        }
        if at < block.text.len() {
            spans.push((&block.text[at..], attrs.clone()));
        }
        buffer.set_rich_text(spans, &attrs, Shaping::Advanced, align);
        buffer.shape_until_scroll(&mut self.font_system, false);
        buffer
    }

    /// Byte ranges of the text drawn in a face scaled by its own x-height, merged when they
    /// touch, with that face's x-height.
    fn scaled_ranges(&self, buffer: &Buffer) -> Vec<(usize, usize, f32)> {
        let mut ranges: Vec<(usize, usize, f32)> = Vec::new();
        for run in buffer.layout_runs() {
            let line_start = line_offset(buffer, run.line_i);
            for glyph in run.glyphs {
                let Some(face) = self
                    .scaled
                    .iter()
                    .find(|face| face.ids.contains(&glyph.font_id))
                else {
                    continue;
                };
                let (start, end) = (line_start + glyph.start, line_start + glyph.end);
                match ranges.last_mut() {
                    Some(last) if last.1 >= start && last.2 == face.x_height => {
                        last.1 = last.1.max(end)
                    }
                    _ => ranges.push((start, end, face.x_height)),
                }
            }
        }
        ranges.sort_by_key(|range| range.0);
        ranges
    }
}

fn glyph_color(color: Color) -> GlyphColor {
    let [r, g, b, a] = color.straight8();
    GlyphColor::rgba(r, g, b, a)
}

fn viewport_size(viewport: &Viewport) -> (u32, u32) {
    let resolution = viewport.resolution();
    (resolution.width, resolution.height)
}

/// The byte offset of line `index` in the text the buffer was given (one newline each).
pub(crate) fn line_offset(buffer: &Buffer, index: usize) -> usize {
    buffer
        .lines
        .iter()
        .take(index)
        .map(|line| line.text().len() + line.ending().as_str().len())
        .sum()
}

/// D016's scaling: a face drawn at reference size times `reference` over its x-height, never
/// with an x-height under `floor`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sizing {
    reference: f32,
    floor: f32,
}

impl Sizing {
    pub(crate) fn new(tokens: &Tokens) -> Self {
        Self {
            reference: tokens.font.xheight.reference,
            floor: tokens.font.xheight.floor,
        }
    }

    /// The font size, in logical px, that draws a face with `x_height` for a `size` reference.
    pub(crate) fn size(&self, size: f32, x_height: f32, content_scale: f32) -> f32 {
        let scaled = size * self.reference / x_height;
        let floor = self.floor / x_height / content_scale.max(f32::EPSILON);
        scaled.max(floor)
    }
}

#[cfg(test)]
mod tests {
    use codehud_theme::{DesignId, Theme, tokens};

    use super::*;

    fn engine() -> (TextEngine, &'static Tokens) {
        let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
        let options = TextOptions::for_tokens(tokens, "en-US", false);
        (TextEngine::new(&options, tokens), tokens)
    }

    fn block(tokens: &Tokens, text: &str) -> TextBlock {
        TextBlock {
            text: text.to_owned(),
            style: tokens.type_.body.md,
            color: Color::token(tokens.hud.plate.text),
            origin: Point::default(),
            width: None,
            align: Align::Start,
        }
    }

    fn sizes(buffer: &Buffer) -> Vec<f32> {
        let mut sizes: Vec<f32> = buffer
            .layout_runs()
            .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.font_size))
            .collect();
        sizes.dedup();
        sizes
    }

    #[test]
    fn test_body_text_is_drawn_at_its_x_height_size() {
        let (mut engine, tokens) = engine();
        let sizing = Sizing::new(tokens);

        let key = engine.key(&block(tokens, "Allow"), &sizing, 1.0);
        let buffer = engine.get(&key);

        let expected = 15.0 * 0.5 / 0.475;
        assert_eq!(sizes(buffer).len(), 1);
        assert!((sizes(buffer)[0] - expected).abs() < 1e-4);
    }

    #[test]
    fn test_measure_gives_the_widest_line_by_its_lines() {
        let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
        let options = TextOptions::for_tokens(tokens, "en-US", false);
        let mut measure = TextMeasure::new(tokens, &options);
        let line = 15.0 * 0.5 / 0.475 * tokens.type_.body.md.line_height;

        let short = measure.measure_text(&block(tokens, "Back"), 1.0);
        let long = measure.measure_text(&block(tokens, "Make this change"), 1.0);
        let wrapped = measure.measure_text(
            &TextBlock {
                width: Some(long.width * 0.75),
                ..block(tokens, "Make this change")
            },
            1.0,
        );

        assert!(short.width > 0.0 && short.width < long.width);
        assert!((long.height - line).abs() < 1e-3);
        assert!((wrapped.height - 2.0 * line).abs() < 1e-3);
        assert!(wrapped.width <= long.width * 0.75);
    }

    #[test]
    fn test_persian_takes_the_size_of_the_latin_around_it() {
        let (mut engine, tokens) = engine();
        let sizing = Sizing::new(tokens);

        let key = engine.key(&block(tokens, "Run داشتن now"), &sizing, 1.0);
        let buffer = engine.get(&key);

        assert_eq!(
            sizes(buffer).len(),
            1,
            "one size for Outfit and Noto Sans Arabic"
        );
    }

    #[test]
    fn test_noto_sans_stands_in_at_its_own_x_height() {
        let (mut engine, tokens) = engine();
        let sizing = Sizing::new(tokens);

        let key = engine.key(&block(tokens, "Ab Ǆ"), &sizing, 1.0);
        let buffer = engine.get(&key);

        let noto = 15.0 * 0.5 / 0.536;
        assert!(
            sizes(buffer).iter().any(|size| (size - noto).abs() < 1e-4),
            "sizes {:?}",
            sizes(buffer)
        );
    }

    #[test]
    fn test_the_floor_keeps_small_text_readable() {
        let (_, tokens) = engine();
        let sizing = Sizing::new(tokens);

        let size = sizing.size(13.0, 0.475, 0.5);

        assert!((size * 0.475 * 0.5 - 6.5).abs() < 1e-4);
    }
}
