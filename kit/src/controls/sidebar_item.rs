use std::any::Any;

use accesskit::{Action, Node, NodeId, Role};
use codehud_render::{Color, Fill, Icon, MeasureText, Outline, Point, Rect, Scene, Shape, Size};

use super::{centered_top, cursor_outline, icon, line, measure_line};
use crate::{
    control::{Control, Outcome, Paint, access_rect, outline_reach, scaled},
    look::Look,
    state::Status,
};

/// A Settings sidebar item: an icon and a section's name, `size.sidebar-item.width` wide. The
/// current section is its done state (D047's sidebar, the sheet's Done column).
#[derive(Debug, Clone, PartialEq)]
pub struct SidebarItem {
    label: String,
    icon: Icon,
    status: Status,
    rect: Rect,
    label_size: Size,
}

impl SidebarItem {
    /// An item for the section `label`, drawn with `icon`.
    #[must_use]
    pub fn new(label: impl Into<String>, icon: Icon) -> Self {
        Self {
            label: label.into(),
            icon,
            status: Status::Ready,
            rect: Rect::default(),
            label_size: Size::default(),
        }
    }

    /// Whether it is the current section.
    #[must_use]
    pub fn is_current(&self) -> bool {
        self.status == Status::Done
    }

    fn style(&self, look: &Look) -> codehud_core::theme::TypeStyle {
        if self.is_current() {
            look.tokens.type_.label.md
        } else {
            look.tokens.type_.caption.md
        }
    }
}

impl Control for SidebarItem {
    fn measure(&self, look: &Look, _text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        Size::new(tokens.size.sidebar_item.width, tokens.size.control.default)
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        self.rect = rect;
        self.label_size = measure_line(text, &self.label, self.style(look));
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
        Outcome::Acted
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let colors = &tokens.color;
        let visual = paint.visual(0);
        let rect = self.rect;
        let radius = tokens.radius.control;
        let (fill, ink) = if visual.pointer_over || visual.pressed {
            (Some(colors.surface.control_hover), colors.fg.default)
        } else if self.is_current() {
            (Some(colors.accent.subtle), colors.accent.fg)
        } else {
            (None, colors.fg.muted)
        };
        let ink = Color::token(ink);
        let shape = Shape::new(rect, Outline::Rounded { radius })
            .fill(fill.map_or(Fill::None, |color| Fill::Solid(Color::token(color))));
        let size = tokens.icon.size.sm;
        let left = rect.x + tokens.space.inset.sm;
        let glyph = icon(
            self.icon,
            Point::new(left, centered_top(rect, size)),
            size,
            ink,
        );
        let label = line(
            &self.label,
            self.style(look),
            ink,
            Point::new(
                left + size + tokens.space.inline.sm,
                centered_top(rect, self.label_size.height),
            ),
        );
        scaled(scene, rect, outline_reach(look), paint.scale(0), |scene| {
            scene.push(shape);
            scene.push(glyph);
            scene.push(label);
            cursor_outline(scene, rect, radius, visual, look);
        });
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::Tab);
        node.set_label(self.label.as_str());
        node.set_selected(self.is_current());
        node.set_bounds(access_rect(self.rect));
        if self.status.takes_input() {
            node.add_action(Action::Click);
        }
        node.add_action(Action::Focus);
        vec![(id, node)]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
