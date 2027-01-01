use std::any::Any;

use accesskit::{Live, Node, NodeId, Role};
use codehud_render::{Align, Color, Icon, MeasureText, Point, Rect, Scene, Size, TextBlock};

use super::{icon, measure_line, spinner};
use crate::{
    control::{Control, Outcome, Paint, access_rect},
    look::Look,
    state::Status,
};

/// The step check under a game's step (D052): did the game start through CodeHUD? Working it
/// waits with the spinner in the muted color, failed it reads in the danger color, done in the
/// done color. A status line, not a target; read aloud when it changes.
#[derive(Debug, Clone, PartialEq)]
pub struct StepCheck {
    message: String,
    status: Status,
    rect: Rect,
    text_height: f32,
}

impl StepCheck {
    /// A check reading `message`.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            status: Status::Working,
            rect: Rect::default(),
            text_height: 0.0,
        }
    }

    /// Changes what it reads; place it again after.
    pub fn set_message(&mut self, message: impl Into<String>) {
        self.message = message.into();
    }

    fn block(&self, look: &Look, origin: Point, width: f32, color: Color) -> TextBlock {
        TextBlock {
            text: self.message.clone(),
            style: look.tokens.type_.caption.md,
            color,
            origin,
            width: Some(width),
            align: Align::Start,
        }
    }

    fn indent(look: &Look) -> f32 {
        look.tokens.icon.size.sm + look.tokens.space.inline.xs
    }
}

impl Control for StepCheck {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let line = measure_line(text, &self.message, look.tokens.type_.caption.md);
        Size::new(
            Self::indent(look) + line.width,
            line.height.max(look.tokens.icon.size.sm),
        )
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        self.rect = rect;
        let width = (rect.width - Self::indent(look)).max(1.0);
        self.text_height = text
            .measure_text(
                &self.block(look, Point::default(), width, Color::TRANSPARENT),
                1.0,
            )
            .height;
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
        let tokens = look.tokens;
        let colors = &tokens.color;
        let ink = Color::token(match self.status {
            Status::Error => colors.status.danger.fg,
            Status::Done => colors.status.done.fg,
            _ => colors.fg.muted,
        });
        let size = tokens.icon.size.sm;
        let glyph = Rect::new(
            self.rect.x,
            self.rect.y + (self.text_height.max(size) - size) / 2.0,
            size,
            size,
        );
        match self.status {
            Status::Working => spinner(scene, glyph, ink, paint.spin()),
            Status::Error => scene.push(icon(
                Icon::WarningCircle,
                Point::new(glyph.x, glyph.y),
                size,
                ink,
            )),
            Status::Done => scene.push(icon(
                Icon::CheckCircle,
                Point::new(glyph.x, glyph.y),
                size,
                ink,
            )),
            _ => {}
        }
        let indent = Self::indent(look);
        scene.push(self.block(
            look,
            Point::new(self.rect.x + indent, self.rect.y),
            (self.rect.width - indent).max(1.0),
            ink,
        ));
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let role = if self.status == Status::Error {
            Role::Alert
        } else {
            Role::Status
        };
        let mut node = Node::new(role);
        node.set_label(self.message.as_str());
        node.set_bounds(access_rect(self.rect));
        node.set_live(Live::Polite);
        if self.status == Status::Working {
            node.set_busy();
        }
        vec![(id, node)]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
