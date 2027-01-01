use std::any::Any;

use accesskit::{Node, NodeId, Role};
use codehud_core::theme::TypeStyle;
use codehud_render::{Align, Color, Icon, MeasureText, Point, Rect, Scene, Size, TextBlock};

use super::{icon, measure_line};
use crate::{
    control::{Control, Outcome, Paint, access_rect},
    look::Look,
    state::Status,
};

/// What a piece of window text is, which gives its type role and color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextKind {
    /// A Settings section's or a Setup step's title (`type.headline.md`), read as a heading.
    Title,
    /// A setting's name beside its control (`type.body.md`).
    Name,
    /// The line under a setting's name saying what it does (`type.caption.md`, `fg.muted`).
    Hint,
    /// Window body text (`type.body.md`).
    Body,
}

/// Window text: a title, a setting's name, its hint or body text, wrapped to the width it is
/// placed in. Body text can lead with an icon whose color says how things went. Drawn and
/// read aloud, but no target.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    text: String,
    kind: TextKind,
    icon: Option<Icon>,
    status: Status,
    rect: Rect,
    line_height: f32,
}

impl Text {
    /// `text` of `kind`.
    #[must_use]
    pub fn new(kind: TextKind, text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind,
            icon: None,
            status: Status::Ready,
            rect: Rect::default(),
            line_height: 0.0,
        }
    }

    /// Leads the text with `glyph`, in the done color when its status is done, the danger
    /// color after an error, else muted.
    #[must_use]
    pub fn with_icon(mut self, glyph: Icon) -> Self {
        self.icon = Some(glyph);
        self
    }

    /// What it reads.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Changes what it reads; place it again after.
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
    }

    /// The height it takes wrapped to `width`.
    pub fn height_for(&self, width: f32, look: &Look, text: &mut dyn MeasureText) -> f32 {
        let wrap = (width - self.indent(look)).max(1.0);
        let block = self.block(look, Point::default(), wrap);
        let height = text.measure_text(&block, 1.0).height;
        match self.icon {
            Some(_) => height.max(look.tokens.icon.size.sm),
            None => height,
        }
    }

    fn style(&self, look: &Look) -> TypeStyle {
        let kinds = &look.tokens.type_;
        match self.kind {
            TextKind::Title => kinds.headline.md,
            TextKind::Name | TextKind::Body => kinds.body.md,
            TextKind::Hint => kinds.caption.md,
        }
    }

    fn color(&self, look: &Look) -> Color {
        let colors = &look.tokens.color;
        Color::token(match self.kind {
            TextKind::Hint => colors.fg.muted,
            _ => colors.fg.default,
        })
    }

    fn icon_color(&self, look: &Look) -> Color {
        let colors = &look.tokens.color;
        Color::token(match self.status {
            Status::Done => colors.status.done.fg,
            Status::Error => colors.status.danger.fg,
            _ => colors.fg.muted,
        })
    }

    fn indent(&self, look: &Look) -> f32 {
        let tokens = look.tokens;
        self.icon
            .map_or(0.0, |_| tokens.icon.size.sm + tokens.space.inline.xs)
    }

    fn block(&self, look: &Look, origin: Point, wrap: f32) -> TextBlock {
        TextBlock {
            text: self.text.clone(),
            style: self.style(look),
            color: self.color(look),
            origin,
            width: Some(wrap),
            align: Align::Start,
        }
    }
}

impl Control for Text {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let line = measure_line(text, &self.text, self.style(look));
        let height = match self.icon {
            Some(_) => line.height.max(look.tokens.icon.size.sm),
            None => line.height,
        };
        Size::new(self.indent(look) + line.width, height)
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        self.rect = rect;
        self.line_height = measure_line(text, &self.text, self.style(look)).height;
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

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let indent = self.indent(look);
        if let Some(glyph) = self.icon {
            let size = look.tokens.icon.size.sm;
            let top = self.rect.y + (self.line_height - size).max(0.0) / 2.0;
            scene.push(icon(
                glyph,
                Point::new(self.rect.x, top),
                size,
                self.icon_color(look),
            ));
        }
        scene.push(self.block(
            look,
            Point::new(self.rect.x + indent, self.rect.y),
            (self.rect.width - indent).max(1.0),
        ));
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = match self.kind {
            TextKind::Title => {
                let mut node = Node::new(Role::Heading);
                node.set_label(self.text.as_str());
                node.set_level(2);
                node
            }
            _ => {
                let mut node = Node::new(Role::Label);
                node.set_value(self.text.as_str());
                node
            }
        };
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
