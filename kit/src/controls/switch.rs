use std::any::Any;

use accesskit::{Action, Node, NodeId, Role, Toggled};
use codehud_render::{
    BoxShadow, Color, Fill, Icon, MeasureText, Outline, Point, Rect, Scene, Shape, Size,
};

use super::{centered_top, cursor_outline, icon, line, measure_line};
use crate::{
    control::{Control, Outcome, Paint, access_rect, outline_reach, scaled},
    look::Look,
    state::Status,
};

/// A switch with its label, which names the on state (D017). Its track and knob come from
/// `size.switch`; done it shows a check after the label.
#[derive(Debug, Clone, PartialEq)]
pub struct Switch {
    label: String,
    shows_label: bool,
    on: bool,
    status: Status,
    note: Option<String>,
    rect: Rect,
    label_size: Size,
}

impl Switch {
    /// A switch labelled `label`, on or off.
    #[must_use]
    pub fn new(label: impl Into<String>, on: bool) -> Self {
        Self {
            label: label.into(),
            shows_label: true,
            on,
            status: Status::Ready,
            note: None,
            rect: Rect::default(),
            label_size: Size::default(),
        }
    }

    /// A switch whose label is read but not shown, where what is around it names it: a game
    /// row's switch, named "Show CodeHUD inside {game}".
    #[must_use]
    pub fn unlabeled(name: impl Into<String>, on: bool) -> Self {
        Self {
            shows_label: false,
            ..Self::new(name, on)
        }
    }

    /// Whether it is on.
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Turns it on or off without an event, as when a setting changes elsewhere.
    pub fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    /// Sets the line its owner shows with it, such as why a system setting holds it.
    pub fn set_note(&mut self, note: Option<String>) {
        self.note = note;
    }

    fn track(&self, look: &Look) -> Rect {
        let tokens = look.tokens;
        let height = tokens.icon.size.lg;
        Rect::new(
            self.rect.x,
            centered_top(self.rect, height),
            tokens.size.switch.width,
            height,
        )
    }
}

impl Control for Switch {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        if !self.shows_label {
            return Size::new(tokens.size.switch.width, tokens.icon.size.lg);
        }
        let label = measure_line(text, &self.label, tokens.type_.caption.md);
        let check = if self.status == Status::Done {
            tokens.space.inline.sm + tokens.icon.size.sm
        } else {
            0.0
        };
        Size::new(
            tokens.size.switch.width + tokens.space.inline.sm + label.width + check,
            label.height.max(tokens.icon.size.lg),
        )
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        self.rect = rect;
        self.label_size = measure_line(text, &self.label, look.tokens.type_.caption.md);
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
        self.on = !self.on;
        Outcome::Changed
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let colors = &tokens.color;
        let visual = paint.visual(0);
        let track = self.track(look);
        let radius = tokens.radius.full;
        let disabled = self.status == Status::Disabled;
        let fill = match (disabled, self.on) {
            (true, _) => Fill::None,
            (false, true) => Fill::Solid(Color::token(colors.fg.default)),
            (false, false) => Fill::Solid(Color::token(colors.surface.control)),
        };
        let ring = if disabled {
            BoxShadow::ring(Color::token(colors.border.subtle), tokens.border.width.thin)
        } else if visual.pointer_over {
            BoxShadow::ring(
                Color::token(colors.border.default),
                tokens.border.width.focus,
            )
        } else {
            BoxShadow::ring(
                Color::token(colors.border.default),
                tokens.border.width.thin,
            )
        };
        let inset = tokens.dimension._4;
        let knob_size = tokens.icon.size.sm;
        let knob_left = if self.on {
            tokens.size.switch.knob_travel
        } else {
            inset
        };
        let knob_width = if visual.pressed {
            tokens.size.switch.knob_pressed
        } else {
            knob_size
        };
        let knob = Rect::new(track.x + knob_left, track.y + inset, knob_width, knob_size);
        let knob_color = if self.on && !disabled {
            colors.fg.inverse
        } else {
            colors.fg.muted
        };
        scaled(scene, track, outline_reach(look), paint.scale(0), |scene| {
            scene.push(
                Shape::new(track, Outline::Rounded { radius })
                    .fill(fill)
                    .shadow(ring),
            );
            scene.push(
                Shape::new(knob, Outline::Rounded { radius })
                    .fill(Fill::Solid(Color::token(knob_color))),
            );
            cursor_outline(scene, track, radius, visual, look);
        });
        if !self.shows_label {
            return;
        }
        let label_left = track.x + track.width + tokens.space.inline.sm;
        scene.push(line(
            &self.label,
            tokens.type_.caption.md,
            Color::token(colors.fg.default),
            Point::new(label_left, centered_top(self.rect, self.label_size.height)),
        ));
        if self.status == Status::Done {
            let size = tokens.icon.size.sm;
            scene.push(icon(
                Icon::CheckCircle,
                Point::new(
                    label_left + self.label_size.width + tokens.space.inline.sm,
                    centered_top(self.rect, size),
                ),
                size,
                Color::token(colors.status.done.fg),
            ));
        }
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::Switch);
        node.set_label(self.label.as_str());
        node.set_toggled(Toggled::from(self.on));
        node.set_bounds(access_rect(self.rect));
        if let Some(note) = &self.note {
            node.set_description(note.as_str());
        }
        if self.status == Status::Disabled {
            node.set_disabled();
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
