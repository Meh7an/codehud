use std::any::Any;

use accesskit::{Node, NodeId};
use codehud_render::{Color, Fill, MeasureText, Outline, Rect, Scene, Shape, Size};

use crate::{
    control::{Control, Outcome, Paint},
    look::Look,
    state::Status,
};

/// The thin line under a Settings row (`border.width.thin` in `color.border.subtle`), along the
/// bottom of the rectangle it is placed in. Drawn, but neither a target nor read aloud.
#[derive(Debug, Clone, PartialEq)]
pub struct Divider {
    status: Status,
    rect: Rect,
}

impl Divider {
    /// A divider, placed later.
    #[must_use]
    pub fn new() -> Self {
        Self {
            status: Status::Ready,
            rect: Rect::default(),
        }
    }
}

impl Default for Divider {
    fn default() -> Self {
        Self::new()
    }
}

impl Control for Divider {
    fn measure(&self, look: &Look, _text: &mut dyn MeasureText) -> Size {
        Size::new(0.0, look.tokens.border.width.thin)
    }

    fn place(&mut self, rect: Rect, _look: &Look, _text: &mut dyn MeasureText) {
        self.rect = rect;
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
        let tokens = paint.look.tokens;
        let thin = tokens.border.width.thin;
        let rect = self.rect;
        let line = Rect::new(rect.x, rect.y + rect.height - thin, rect.width, thin);
        scene.push(
            Shape::new(line, Outline::Rounded { radius: 0.0 })
                .fill(Fill::Solid(Color::token(tokens.color.border.subtle))),
        );
    }

    fn nodes(&self, _id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        Vec::new()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
