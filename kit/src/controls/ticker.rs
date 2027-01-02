use std::{any::Any, time::Instant};

use accesskit::{Live, Node, NodeId, Role};
use codehud_core::{
    Corner,
    rest::{LineKind, TickerLine},
    theme::{Tokens, TypeStyle},
};
use codehud_render::{
    Color, Icon, IconRun, Layer, MeasureText, Motion, Point, Rect, Scene, Size, Transform,
    Transition,
};
use unicode_segmentation::UnicodeSegmentation;

use super::{HudPlate, centered_top, line, measure_line};
use crate::{
    control::{Control, Outcome, Paint, access_rect},
    look::Look,
    state::{Status, Visual},
};

/// What a line too long for the ticker ends with.
const ELLIPSIS: char = match char::from_u32(0x2026) {
    Some(ellipsis) => ellipsis,
    None => '.',
};

/// The ticker beside the badge (D119, D120, D125): one line in `type.label.md` on a pill
/// plate, after the icon of what it is about, at most `size.ticker.max-width` wide and ending
/// with an ellipsis past it. A line slides out from behind the badge by `motion.ticker.slide`
/// and fades in on the spatial spring, and folds back into it on the effects spring; reduced
/// motion makes both a fade, and motion off shows and hides it at once. Read aloud as a polite
/// live region, but no target.
#[derive(Debug, Clone, PartialEq)]
pub struct Ticker {
    plate: HudPlate,
    badge_right: bool,
    line: Option<TickerLine>,
    leaving: bool,
    offset: Transition,
    opacity: Transition,
    status: Status,
    rect: Rect,
    shown_text: String,
    text_height: f32,
}

impl Ticker {
    /// An empty ticker drawn on `plate`, beside a badge in the bottom-right corner.
    #[must_use]
    pub fn new(plate: HudPlate) -> Self {
        let now = Instant::now();
        Self {
            plate,
            badge_right: true,
            line: None,
            leaving: false,
            offset: Transition::at_rest(0.0, now),
            opacity: Transition::at_rest(0.0, now),
            status: Status::Ready,
            rect: Rect::default(),
            shown_text: String::new(),
            text_height: 0.0,
        }
    }

    /// Draws it on `plate` from now on.
    pub fn set_plate(&mut self, plate: HudPlate) {
        self.plate = plate;
    }

    /// Sets the HUD's corner, which says on which side the badge it slides out of sits.
    pub fn set_corner(&mut self, corner: Corner) {
        self.badge_right = matches!(corner, Corner::TopRight | Corner::BottomRight);
    }

    /// Slides `line` out of the badge; measure and place it after.
    pub fn show(&mut self, line: TickerLine, look: &Look, now: Instant) {
        self.line = Some(line);
        self.leaving = false;
        self.offset = Transition::new(self.hidden_offset(look), 0.0, look.spatial, now);
        self.opacity = Transition::new(0.0, 1.0, look.spatial, now);
    }

    /// Folds the line back into the badge.
    pub fn fold(&mut self, look: &Look, now: Instant) {
        if self.line.is_none() || self.leaving {
            return;
        }
        self.leaving = true;
        self.offset = self
            .offset
            .retarget(self.hidden_offset(look), look.effects, now);
        self.opacity = self.opacity.retarget(0.0, look.effects, now);
    }

    /// The line on screen, coming, shown or folding.
    #[must_use]
    pub fn line(&self) -> Option<&TickerLine> {
        self.line.as_ref()
    }

    /// Whether the line on screen is folding.
    #[must_use]
    pub fn is_leaving(&self) -> bool {
        self.leaving
    }

    /// Whether nothing is on screen at `now`: no line, or one that has finished folding.
    #[must_use]
    pub fn is_idle(&self, now: Instant) -> bool {
        self.line.is_none() || (self.leaving && self.opacity.is_done(now))
    }

    /// How far the plate is moved sideways at `now`, in logical px.
    #[must_use]
    pub fn offset(&self, now: Instant) -> f32 {
        self.offset.value(now)
    }

    /// The plate's opacity at `now`.
    #[must_use]
    pub fn opacity(&self, now: Instant) -> f32 {
        self.opacity.value(now).clamp(0.0, 1.0)
    }

    /// Where a line starts and ends its slide: behind the badge, toward it by
    /// `motion.ticker.slide`; in place when motion is reduced or off.
    fn hidden_offset(&self, look: &Look) -> f32 {
        if look.motion != Motion::Full {
            return 0.0;
        }
        let slide = look.tokens.motion.ticker.slide;
        if self.badge_right { slide } else { -slide }
    }

    fn icon(&self, tokens: &Tokens) -> (Icon, Color) {
        let status = &tokens.color.status;
        match self.line.as_ref().map(|line| &line.kind) {
            Some(LineKind::Done { .. }) => (Icon::CheckCircle, Color::token(status.done.fg)),
            Some(LineKind::Offline) => (Icon::Plugs, Color::token(status.danger.fg)),
            _ => (Icon::BellRinging, Color::token(status.needs.fg)),
        }
    }

    fn lead(tokens: &Tokens) -> f32 {
        tokens.icon.size.sm + tokens.space.inline.xs
    }
}

impl Control for Ticker {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        let Some(line) = &self.line else {
            return Size::new(0.0, 0.0);
        };
        let words = measure_line(text, &line.text, tokens.type_.label.md);
        let width = 2.0 * tokens.space.inset.md + Self::lead(tokens) + words.width;
        Size::new(
            width.min(tokens.size.ticker.max_width),
            2.0 * tokens.space.inset.xs + words.height,
        )
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        let tokens = look.tokens;
        self.rect = rect;
        let style = tokens.type_.label.md;
        let value = self.line.as_ref().map_or("", |line| line.text.as_str());
        let room = rect.width - 2.0 * tokens.space.inset.md - Self::lead(tokens);
        self.shown_text = fit(text, value, style, room);
        self.text_height = measure_line(text, value, style).height;
    }

    fn rect(&self) -> Rect {
        self.rect
    }

    fn status(&self) -> Status {
        self.status
    }

    fn set_status(&mut self, status: Status) {
        self.status = status;
    }

    fn activate(&mut self, _part: usize) -> Outcome {
        Outcome::Unchanged
    }

    fn takes_aim(&self) -> bool {
        false
    }

    fn takes_focus(&self) -> bool {
        false
    }

    fn sync(&mut self, _look: &Look, _visuals: &[Visual], now: Instant) {
        if self.leaving && self.opacity.is_done(now) {
            self.line = None;
            self.leaving = false;
        }
    }

    fn deadline(&self) -> Option<Instant> {
        self.leaving.then(|| self.opacity.end())
    }

    fn animating(&self, now: Instant) -> bool {
        self.line.is_some() && !(self.offset.is_done(now) && self.opacity.is_done(now))
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        if self.line.is_none() {
            return;
        }
        let tokens = paint.look.tokens;
        let (icon, icon_color) = self.icon(tokens);
        let size = tokens.icon.size.sm;
        let rect = self.rect;
        let left = rect.x + tokens.space.inset.md;
        let mut inner = Scene::new();
        inner.push(self.plate.shape(rect, tokens, true));
        inner.push(IconRun {
            icon,
            weight: self.plate.icon_weight(),
            rect: Rect::new(left, centered_top(rect, size), size, size),
            color: icon_color,
        });
        inner.push(line(
            &self.shown_text,
            tokens.type_.label.md,
            Color::token(tokens.hud.plate.text),
            Point::new(
                left + Self::lead(tokens),
                centered_top(rect, self.text_height),
            ),
        ));
        let offset = self.offset(paint.now);
        let opacity = self.opacity(paint.now);
        if offset.abs() < 1e-3 && (opacity - 1.0).abs() < 1e-3 {
            for item in inner.items() {
                scene.push(item.clone());
            }
            return;
        }
        scene.push(Layer {
            bounds: rect.grow(HudPlate::reach(tokens)),
            scene: inner,
            transform: Transform {
                translate: Point::new(offset, 0.0),
                ..Transform::IDENTITY
            },
            opacity,
            raster_scale: 1.0,
        });
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::Status);
        if let Some(line) = &self.line {
            node.set_value(line.text.as_str());
        }
        node.set_live(Live::Polite);
        node.set_bounds(access_rect(self.rect));
        vec![(id, node)]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// `value` as it fits `room` logical px in `style`: whole, or cut between graphemes and ended
/// with an ellipsis.
fn fit(text: &mut dyn MeasureText, value: &str, style: TypeStyle, room: f32) -> String {
    if measure_line(text, value, style).width <= room {
        return value.to_owned();
    }
    let ends: Vec<usize> = value
        .grapheme_indices(true)
        .map(|(start, grapheme)| start + grapheme.len())
        .collect();
    let cut = |count: usize| {
        let end = count.checked_sub(1).map_or(0, |last| ends[last]);
        let mut kept = value[..end].trim_end().to_owned();
        kept.push(ELLIPSIS);
        kept
    };
    let (mut low, mut high) = (0, ends.len());
    while low < high {
        let middle = (low + high).div_ceil(2);
        if measure_line(text, &cut(middle), style).width <= room {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    cut(low)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use codehud_core::theme::{DesignId, Theme, tokens};
    use codehud_render::{TextMeasure, TextOptions};

    use super::*;

    fn setup(motion: Motion) -> (Look, TextMeasure) {
        let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
        (
            Look::new(tokens, motion),
            TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false)),
        )
    }

    fn line_of(text: &str) -> TickerLine {
        TickerLine {
            kind: LineKind::Offline,
            text: text.to_owned(),
        }
    }

    fn placed(ticker: &mut Ticker, look: &Look, measure: &mut TextMeasure) -> Size {
        let size = ticker.measure(look, measure);
        ticker.place(Rect::new(0.0, 0.0, size.width, size.height), look, measure);
        size
    }

    #[test]
    fn test_a_long_line_stops_at_the_max_width_and_ends_with_an_ellipsis() {
        let (look, mut measure) = setup(Motion::Full);
        let mut ticker = Ticker::new(HudPlate::new(DesignId::DEFAULT, true));
        let long = "api-server needs you: ".to_owned() + &"Allow Bash to run ls? ".repeat(20);
        ticker.show(line_of(&long), &look, Instant::now());

        let size = placed(&mut ticker, &look, &mut measure);

        assert_eq!(size.width, look.tokens.size.ticker.max_width);
        assert!(ticker.shown_text.ends_with(ELLIPSIS));
        assert!(long.starts_with(ticker.shown_text.trim_end_matches(ELLIPSIS)));
        let room = size.width - 2.0 * look.tokens.space.inset.md - Ticker::lead(look.tokens);
        let shown = measure_line(&mut measure, &ticker.shown_text, look.tokens.type_.label.md);
        assert!(shown.width <= room);
    }

    #[test]
    fn test_a_short_line_shows_whole() {
        let (look, mut measure) = setup(Motion::Full);
        let mut ticker = Ticker::new(HudPlate::new(DesignId::DEFAULT, true));
        ticker.show(line_of("docs is done."), &look, Instant::now());

        placed(&mut ticker, &look, &mut measure);

        assert_eq!(ticker.shown_text, "docs is done.");
    }

    #[test]
    fn test_a_line_slides_in_from_the_badge_and_folds_back_into_it() {
        let (look, _) = setup(Motion::Full);
        let start = Instant::now();
        let mut ticker = Ticker::new(HudPlate::new(DesignId::DEFAULT, true));
        let slide = look.tokens.motion.ticker.slide;

        ticker.show(line_of("a"), &look, start);
        let entering = (ticker.offset(start), ticker.opacity(start));
        let rested = start + look.spatial.duration();
        let at_rest = (ticker.offset(rested), ticker.opacity(rested));
        ticker.fold(&look, rested);
        let gone = rested + look.effects.duration();
        let deadline = ticker.deadline();
        ticker.sync(&look, &[], gone);

        assert_eq!(entering, (slide, 0.0));
        assert!(at_rest.0.abs() < 0.01 && (at_rest.1 - 1.0).abs() < 0.01);
        assert_eq!(deadline, Some(gone));
        assert_eq!(ticker.line(), None);
        assert!(ticker.is_idle(gone));
    }

    #[test]
    fn test_in_a_left_corner_the_line_slides_from_the_left() {
        let (look, _) = setup(Motion::Full);
        let start = Instant::now();
        let mut ticker = Ticker::new(HudPlate::new(DesignId::DEFAULT, true));
        ticker.set_corner(Corner::TopLeft);

        ticker.show(line_of("a"), &look, start);

        assert_eq!(ticker.offset(start), -look.tokens.motion.ticker.slide);
    }

    #[test]
    fn test_reduced_motion_fades_in_place_and_motion_off_shows_at_once() {
        let start = Instant::now();
        let (reduced, _) = setup(Motion::Reduced);
        let (off, _) = setup(Motion::Off);
        let mut fading = Ticker::new(HudPlate::new(DesignId::DEFAULT, true));
        let mut instant = Ticker::new(HudPlate::new(DesignId::DEFAULT, true));

        fading.show(line_of("a"), &reduced, start);
        instant.show(line_of("a"), &off, start);

        assert_eq!(fading.offset(start), 0.0);
        assert_eq!(fading.opacity(start), 0.0);
        let faded = start + reduced.tokens.motion.duration.reduced;
        assert!((fading.opacity(faded) - 1.0).abs() < 0.01);
        assert_eq!((instant.offset(start), instant.opacity(start)), (0.0, 1.0));
        assert!(!instant.animating(start + Duration::from_millis(1)));
    }
}
