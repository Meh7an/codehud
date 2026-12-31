use std::any::Any;

use accesskit::{Action, Invalid, Node, NodeId, Role};
use codehud_render::{
    BoxShadow, Color, Fill, Icon, MeasureText, Outline, Point, Rect, Scene, Shape, Size,
};

use super::{centered_top, cursor_outline, icon, line, measure_line, spinner};
use crate::{
    control::{Control, Outcome, Paint, access_rect, outline_reach, scaled},
    look::Look,
    state::Status,
};

/// Which button (the component sheet's Button and Button, danger rows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum ButtonKind {
    /// The step's main action, one per view.
    #[default]
    Primary,
    /// Any other action.
    Secondary,
    /// A risky action beside its safe answer, such as Include anyway (D059).
    Danger,
}

/// A button: verb plus noun, `size.control.default` high. Working it shows the spinner,
/// done it reads in the done color with a check, as the sheet draws them.
#[derive(Debug, Clone, PartialEq)]
pub struct Button {
    label: String,
    kind: ButtonKind,
    on_banner: bool,
    status: Status,
    note: Option<String>,
    rect: Rect,
    label_size: Size,
}

impl Button {
    /// A `kind` button reading `label`.
    #[must_use]
    pub fn new(label: impl Into<String>, kind: ButtonKind) -> Self {
        Self {
            label: label.into(),
            kind,
            on_banner: false,
            status: Status::Ready,
            note: None,
            rect: Rect::default(),
            label_size: Size::default(),
        }
    }

    /// Draws it as a status banner's action: a secondary button at rest takes
    /// `color.surface.default` in a thin `border.subtle` ring, to stand on the banner.
    #[must_use]
    pub fn on_banner(mut self) -> Self {
        self.on_banner = true;
        self
    }

    /// What it reads.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Changes what it reads, such as "Making the change" while it works; place it again
    /// after.
    pub fn set_label(&mut self, label: impl Into<String>) {
        self.label = label.into();
    }

    /// Sets the line its owner shows with it: why it is disabled, or what failed.
    pub fn set_note(&mut self, note: Option<String>) {
        self.note = note;
    }

    /// Whether it draws an icon before its label in its status.
    fn has_icon(&self) -> bool {
        matches!(self.status, Status::Working | Status::Done)
    }

    fn content_width(&self, look: &Look) -> f32 {
        let tokens = look.tokens;
        let icon = if self.has_icon() {
            tokens.icon.size.sm + tokens.space.inline.xs
        } else {
            0.0
        };
        icon + self.label_size.width
    }
}

impl Control for Button {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        let label = measure_line(text, &self.label, tokens.type_.label.md);
        let icon = if self.has_icon() {
            tokens.icon.size.sm + tokens.space.inline.xs
        } else {
            0.0
        };
        Size::new(
            label.width + icon + 2.0 * tokens.space.inset.md,
            tokens.size.control.default,
        )
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        self.rect = rect;
        self.label_size = measure_line(text, &self.label, look.tokens.type_.label.md);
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

    fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    fn activate(&mut self, _part: usize) -> Outcome {
        Outcome::Acted
    }

    fn scales_when_pressed(&self) -> bool {
        true
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let visual = paint.visual(0);
        let colors = &tokens.color;
        let radius = tokens.radius.control;
        let rect = self.rect;
        let (fill, ink) = match (self.status, self.kind) {
            (Status::Disabled, _) => (None, colors.fg.disabled),
            (Status::Done, _) => (Some(colors.surface.control), colors.status.done.fg),
            (_, ButtonKind::Primary) if visual.pointer_over => {
                (Some(colors.surface.primary_hover), colors.fg.inverse)
            }
            (_, ButtonKind::Primary) => (Some(colors.fg.default), colors.fg.inverse),
            (_, ButtonKind::Secondary) if visual.pointer_over => {
                (Some(colors.surface.control_hover), colors.fg.default)
            }
            (_, ButtonKind::Secondary) if self.on_banner => {
                (Some(colors.surface.default), colors.fg.default)
            }
            (_, ButtonKind::Secondary) => (Some(colors.surface.control), colors.fg.default),
            (_, ButtonKind::Danger) => (Some(colors.status.danger.mark), colors.status.danger.on),
        };
        let mut shape = Shape::new(rect, Outline::Rounded { radius })
            .fill(fill.map_or(Fill::None, |color| Fill::Solid(Color::token(color))));
        match self.status {
            Status::Disabled => {
                shape = shape.shadow(BoxShadow::ring(
                    Color::token(colors.border.subtle),
                    tokens.border.width.thin,
                ));
            }
            Status::Error => {
                shape = shape.shadow(BoxShadow::ring(
                    Color::token(colors.status.danger.mark),
                    tokens.border.width.focus,
                ));
            }
            _ if self.kind == ButtonKind::Danger && visual.pointer_over => {
                shape = shape.shadow(BoxShadow::ring(
                    Color::token(colors.status.danger.on),
                    tokens.border.width.focus,
                ));
            }
            Status::Ready
                if self.on_banner && self.kind == ButtonKind::Secondary && !visual.pointer_over =>
            {
                shape = shape.shadow(BoxShadow::ring(
                    Color::token(colors.border.subtle),
                    tokens.border.width.thin,
                ));
            }
            _ => {}
        }
        let ink = Color::token(ink);
        let icon_size = tokens.icon.size.sm;
        let left = rect.x + (rect.width - self.content_width(look)) / 2.0;
        let label_left = if self.has_icon() {
            left + icon_size + tokens.space.inline.xs
        } else {
            left
        };
        let icon_rect = Rect::new(left, centered_top(rect, icon_size), icon_size, icon_size);
        let label = line(
            &self.label,
            tokens.type_.label.md,
            ink,
            Point::new(label_left, centered_top(rect, self.label_size.height)),
        );
        scaled(scene, rect, outline_reach(look), paint.scale(0), |scene| {
            scene.push(shape);
            match self.status {
                Status::Working => spinner(scene, icon_rect, ink, paint.spin()),
                Status::Done => scene.push(icon(
                    Icon::CheckCircle,
                    Point::new(icon_rect.x, icon_rect.y),
                    icon_size,
                    ink,
                )),
                _ => {}
            }
            scene.push(label);
            cursor_outline(scene, rect, radius, visual, look);
        });
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::Button);
        node.set_label(self.label.as_str());
        node.set_bounds(access_rect(self.rect));
        if let Some(note) = &self.note {
            node.set_description(note.as_str());
        }
        match self.status {
            Status::Disabled => node.set_disabled(),
            Status::Working => node.set_busy(),
            Status::Error => node.set_invalid(Invalid::True),
            _ => {}
        }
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
