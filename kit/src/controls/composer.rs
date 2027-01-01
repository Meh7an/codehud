use std::any::Any;

use accesskit::{Live, Node, NodeId, Role};
use codehud_core::theme::{IconWeight, text};
use codehud_render::{
    Align, Color, Icon, IconRun, MeasureText, Point, Rect, Scene, Size, TextBlock,
};

use super::measure_line;
use crate::{
    control::{Control, Outcome, Paint, access_rect},
    look::Look,
    state::Status,
};

/// What the composer's microphone can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Mic {
    /// Ready to listen.
    #[default]
    Ready,
    /// Taking speech: the Say it chip reads Listening.
    Listening,
    /// No microphone found: the chip disabled, `composer.noMic` under it.
    Missing,
    /// Not allowed to use the microphone: the chip disabled, `composer.micDenied` under it
    /// (D107).
    Denied,
    /// Speech not caught: `composer.didNotCatch` under the chip, in the danger color after the
    /// warning icon.
    Missed,
}

impl Mic {
    /// What the microphone chip reads.
    #[must_use]
    pub fn chip_label(self) -> &'static str {
        match self {
            Self::Listening => text::composer_listening(),
            _ => text::composer_say_it(),
        }
    }

    /// Whether the microphone chip takes presses.
    #[must_use]
    pub fn chip_enabled(self) -> bool {
        !matches!(self, Self::Missing | Self::Denied)
    }

    fn line(self) -> Option<&'static str> {
        match self {
            Self::Missing => Some(text::composer_no_mic()),
            Self::Denied => Some(text::composer_mic_denied()),
            Self::Missed => Some(text::composer_did_not_catch()),
            Self::Ready | Self::Listening => None,
        }
    }
}

/// The Other composer's frame (the sheet's "Other composer"): "Your answer" above its owner's
/// text field, the owner's chips (Say it, then Send reply once there is text) under it, and
/// the microphone's line under them. Its owner sizes the field for [`Self::inner_width`],
/// tells it the room with [`Self::set_room`], places it, then places the field at
/// [`Self::field_rect`] and the chips in a row from [`Self::chips_origin`], as a banner leaves
/// room for its button. The card's plate is the HUD's to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct Composer {
    mic: Mic,
    icon_weight: IconWeight,
    field_height: f32,
    chips_height: f32,
    rect: Rect,
    padding: f32,
    gap: f32,
    label_height: f32,
    line_height: f32,
}

impl Composer {
    /// A composer whose icons take `icon_weight` (the active design's).
    #[must_use]
    pub fn new(icon_weight: IconWeight) -> Self {
        Self {
            mic: Mic::default(),
            icon_weight,
            field_height: 0.0,
            chips_height: 0.0,
            rect: Rect::default(),
            padding: 0.0,
            gap: 0.0,
            label_height: 0.0,
            line_height: 0.0,
        }
    }

    /// What the microphone can do now; place it again after.
    pub fn set_mic(&mut self, mic: Mic) {
        self.mic = mic;
    }

    /// What the microphone can do.
    #[must_use]
    pub fn mic(&self) -> Mic {
        self.mic
    }

    /// The room its owner's field and chips row take: the field `field_height` tall (as it
    /// grows), the chips `chips_height`. Place it again after.
    pub fn set_room(&mut self, field_height: f32, chips_height: f32) {
        self.field_height = field_height;
        self.chips_height = chips_height;
    }

    /// The width its field and lines take inside a composer `width` wide.
    #[must_use]
    pub fn inner_width(look: &Look, width: f32) -> f32 {
        (width - 2.0 * look.tokens.density.comfortable.card_padding).max(1.0)
    }

    /// The height it takes `width` wide with its room and its microphone's line.
    pub fn height_for(&self, width: f32, look: &Look, text: &mut dyn MeasureText) -> f32 {
        let tokens = look.tokens;
        let gap = tokens.space.stack.sm;
        let label = measure_line(text, text::composer_label(), tokens.type_.caption.md).height;
        let mut height = label + gap + self.field_height + gap + self.chips_height;
        if let Some(block) = self.line_block(look, Point::default(), Self::inner_width(look, width))
        {
            height += gap + text.measure_text(&block, 1.0).height;
        }
        height + 2.0 * tokens.density.comfortable.card_padding
    }

    /// Where its owner puts the text field.
    #[must_use]
    pub fn field_rect(&self) -> Rect {
        let inner = self.inner();
        Rect::new(
            inner.x,
            inner.y + self.label_height + self.gap,
            inner.width,
            self.field_height,
        )
    }

    /// Where its owner's row of chips starts, at the row's top left.
    #[must_use]
    pub fn chips_origin(&self) -> Point {
        let field = self.field_rect();
        Point::new(field.x, field.y + field.height + self.gap)
    }

    fn inner(&self) -> Rect {
        self.rect.grow(-self.padding)
    }

    /// The microphone's line `width` wide at `origin`, after the warning icon when speech was
    /// missed.
    fn line_block(&self, look: &Look, origin: Point, width: f32) -> Option<TextBlock> {
        let tokens = look.tokens;
        let line = self.mic.line()?;
        let (color, indent) = if self.mic == Mic::Missed {
            (
                tokens.color.status.danger.fg,
                tokens.icon.size.sm + tokens.space.inline.xs,
            )
        } else {
            (tokens.color.fg.muted, 0.0)
        };
        Some(TextBlock {
            text: line.to_owned(),
            style: tokens.type_.caption.md,
            color: Color::token(color),
            origin: Point::new(origin.x + indent, origin.y),
            width: Some((width - indent).max(1.0)),
            align: Align::Start,
        })
    }

    fn line_top(&self) -> f32 {
        self.chips_origin().y + self.chips_height + self.gap
    }
}

impl Control for Composer {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        let label = measure_line(text, text::composer_label(), tokens.type_.caption.md).width;
        let width = label + 2.0 * tokens.density.comfortable.card_padding;
        Size::new(width, self.height_for(width, look, text))
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        let tokens = look.tokens;
        self.rect = rect;
        self.padding = tokens.density.comfortable.card_padding;
        self.gap = tokens.space.stack.sm;
        self.label_height =
            measure_line(text, text::composer_label(), tokens.type_.caption.md).height;
        let width = self.inner().width;
        self.line_height = self
            .line_block(look, Point::default(), width)
            .map_or(0.0, |block| text.measure_text(&block, 1.0).height);
    }

    fn rect(&self) -> Rect {
        self.rect
    }

    fn status(&self) -> Status {
        Status::Ready
    }

    fn set_status(&mut self, _status: Status) {}

    fn activate(&mut self, _part: usize) -> Outcome {
        Outcome::Unchanged
    }

    fn takes_focus(&self) -> bool {
        false
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let inner = self.inner();
        scene.push(TextBlock {
            text: text::composer_label().to_owned(),
            style: tokens.type_.caption.md,
            color: Color::token(tokens.color.fg.muted),
            origin: Point::new(inner.x, inner.y),
            width: None,
            align: Align::Start,
        });
        let origin = Point::new(inner.x, self.line_top());
        let Some(block) = self.line_block(look, origin, inner.width) else {
            return;
        };
        if self.mic == Mic::Missed {
            let size = tokens.icon.size.sm;
            scene.push(IconRun {
                icon: Icon::WarningCircle,
                weight: self.icon_weight,
                rect: Rect::new(
                    origin.x,
                    origin.y + (self.line_height - size) / 2.0,
                    size,
                    size,
                ),
                color: Color::token(tokens.color.status.danger.fg),
            });
        }
        scene.push(block);
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let role = match self.mic {
            Mic::Missed => Role::Alert,
            _ => Role::Status,
        };
        let mut node = Node::new(role);
        if let Some(line) = self.mic.line() {
            node.set_label(line);
        }
        node.set_bounds(access_rect(self.rect));
        node.set_live(Live::Polite);
        vec![(id, node)]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use codehud_core::theme::{DESIGNS, DesignId, Theme, tokens};
    use codehud_render::{Motion, TextMeasure, TextOptions};

    use super::*;

    const WIDTH: f32 = 250.0;
    const FIELD: f32 = 32.0;
    const CHIPS: f32 = 28.0;

    fn placed(mic: Mic) -> (Composer, Look, f32) {
        let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
        let look = Look::new(tokens, Motion::Full);
        let mut measure =
            TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false));
        let mut composer = Composer::new(DESIGNS[DesignId::DEFAULT as usize].icon_weight);
        composer.set_mic(mic);
        composer.set_room(FIELD, CHIPS);
        let height = composer.height_for(WIDTH, &look, &mut measure);
        composer.place(Rect::new(0.0, 0.0, WIDTH, height), &look, &mut measure);
        (composer, look, height)
    }

    #[test]
    fn test_the_field_and_the_chips_stack_under_the_label() {
        let (composer, look, height) = placed(Mic::Ready);
        let tokens = look.tokens;
        let padding = tokens.density.comfortable.card_padding;
        let gap = tokens.space.stack.sm;

        let field = composer.field_rect();
        let chips = composer.chips_origin();

        assert_eq!(field.x, padding);
        assert_eq!(field.width, WIDTH - 2.0 * padding);
        assert!(field.y > padding + gap);
        assert_eq!(chips, Point::new(padding, field.y + FIELD + gap));
        assert!((height - (chips.y + CHIPS + padding)).abs() < 0.01);
    }

    #[test]
    fn test_a_microphone_line_adds_its_height_and_is_announced() {
        let (_, _, ready) = placed(Mic::Ready);
        let (missed, _, taller) = placed(Mic::Missed);
        let (denied, _, _) = placed(Mic::Denied);
        let paint_look = Look::new(tokens(Theme::Dark, DesignId::DEFAULT), Motion::Full);
        let paint = Paint {
            look: &paint_look,
            now: std::time::Instant::now(),
            visuals: &[],
            scales: &[],
            working_since: std::time::Instant::now(),
        };

        let alert = missed.nodes(NodeId(256), &[], &paint);
        let status = denied.nodes(NodeId(256), &[], &paint);

        assert!(taller > ready);
        assert_eq!(alert[0].1.role(), Role::Alert);
        assert_eq!(alert[0].1.label(), Some(text::composer_did_not_catch()));
        assert_eq!(status[0].1.role(), Role::Status);
        assert_eq!(status[0].1.label(), Some(text::composer_mic_denied()));
        assert!(!Mic::Denied.chip_enabled() && !Mic::Missing.chip_enabled());
        assert_eq!(Mic::Listening.chip_label(), text::composer_listening());
    }
}
