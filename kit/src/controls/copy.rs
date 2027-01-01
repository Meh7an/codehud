use std::any::Any;

use accesskit::{Action, Invalid, Node, NodeId, Role};
use codehud_core::theme::text;
use codehud_render::{
    Align, BoxShadow, Color, Fill, Icon, MeasureText, Outline, Point, Rect, Scene, Shape, Size,
    TextBlock,
};

use super::{centered_top, cursor_outline, icon, line, measure_line};
use crate::{
    control::{Control, Outcome, Paint, access_rect, outline_reach, scaled},
    look::Look,
    state::Status,
};

/// The copy field (D052): a value in the code font, such as the launch option, beside a Copy
/// button. Its owner copies the value when it is used, then marks it done ("Copied") or
/// failed, with the failure line as its note.
#[derive(Debug, Clone, PartialEq)]
pub struct CopyField {
    value: String,
    on_panel: bool,
    status: Status,
    note: Option<String>,
    rect: Rect,
    field: Rect,
    button: Rect,
    value_height: f32,
    label_height: f32,
}

impl CopyField {
    /// A field holding `value`.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            on_panel: false,
            status: Status::Ready,
            note: None,
            rect: Rect::default(),
            field: Rect::default(),
            button: Rect::default(),
            value_height: 0.0,
            label_height: 0.0,
        }
    }

    /// Draws the value's box, and the Copy button at rest, in `color.surface.default` (the
    /// button in a thin `border.subtle` ring), to stand on a game row's step panel.
    #[must_use]
    pub fn on_panel(mut self) -> Self {
        self.on_panel = true;
        self
    }

    /// The value.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Sets the line shown under it when copying failed.
    pub fn set_note(&mut self, note: Option<String>) {
        self.note = note;
    }

    fn label(&self) -> &'static str {
        if self.status == Status::Done {
            text::games_step_copied()
        } else {
            text::games_step_copy()
        }
    }

    fn icon(&self) -> Icon {
        if self.status == Status::Done {
            Icon::CheckCircle
        } else {
            Icon::Copy
        }
    }

    fn button_width(&self, look: &Look, text: &mut dyn MeasureText) -> f32 {
        let tokens = look.tokens;
        let label = measure_line(text, self.label(), tokens.type_.label.md).width;
        2.0 * tokens.space.inset.md + tokens.icon.size.sm + tokens.space.inline.xs + label
    }

    fn field_width(&self, look: &Look, text: &mut dyn MeasureText) -> f32 {
        let tokens = look.tokens;
        measure_line(text, &self.value, tokens.type_.code.md).width + 2.0 * tokens.space.inset.sm
    }

    fn shows_note(&self) -> bool {
        self.status == Status::Error && self.note.is_some()
    }

    fn note_block(&self, look: &Look, origin: Point, width: f32) -> Option<TextBlock> {
        let note = self.note.as_deref().filter(|_| self.shows_note())?;
        Some(TextBlock {
            text: note.to_owned(),
            style: look.tokens.type_.caption.md,
            color: Color::token(look.tokens.color.status.danger.fg),
            origin,
            width: Some(width),
            align: Align::Start,
        })
    }
}

impl Control for CopyField {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        let width =
            self.field_width(look, text) + tokens.space.inline.xs + self.button_width(look, text);
        let mut height = tokens.size.control.default;
        if let Some(block) = self.note_block(look, Point::default(), width) {
            height += tokens.space.stack.xs + text.measure_text(&block, 1.0).height;
        }
        Size::new(width, height)
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        let tokens = look.tokens;
        self.rect = rect;
        let height = tokens.size.control.default;
        self.field = Rect::new(rect.x, rect.y, self.field_width(look, text), height);
        self.button = Rect::new(
            self.field.x + self.field.width + tokens.space.inline.xs,
            rect.y,
            self.button_width(look, text),
            height,
        );
        self.value_height = measure_line(text, &self.value, tokens.type_.code.md).height;
        self.label_height = measure_line(text, self.label(), tokens.type_.label.md).height;
    }

    fn rect(&self) -> Rect {
        self.rect
    }

    fn parts(&self) -> Vec<Rect> {
        vec![self.button]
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
        let colors = &tokens.color;
        let radius = tokens.radius.control;
        let outline = Outline::Rounded { radius };
        let visual = paint.visual(0);
        let well = if self.on_panel {
            colors.surface.default
        } else {
            colors.surface.sunken
        };
        scene.push(
            Shape::new(self.field, outline)
                .fill(Fill::Solid(Color::token(well)))
                .shadow(BoxShadow::ring(
                    Color::token(colors.border.subtle),
                    tokens.border.width.thin,
                )),
        );
        scene.push(line(
            &self.value,
            tokens.type_.code.md,
            Color::token(colors.fg.default),
            Point::new(
                self.field.x + tokens.space.inset.sm,
                centered_top(self.field, self.value_height),
            ),
        ));
        let button = self.button;
        let resting = !visual.pointer_over;
        let fill = if !resting {
            colors.surface.control_hover
        } else if self.on_panel {
            colors.surface.default
        } else {
            colors.surface.control
        };
        let mut shape = Shape::new(button, outline).fill(Fill::Solid(Color::token(fill)));
        if self.status == Status::Error {
            shape = shape.shadow(BoxShadow::ring(
                Color::token(colors.status.danger.mark),
                tokens.border.width.focus,
            ));
        } else if self.on_panel && resting {
            shape = shape.shadow(BoxShadow::ring(
                Color::token(colors.border.subtle),
                tokens.border.width.thin,
            ));
        }
        let ink = Color::token(if self.status == Status::Done {
            colors.status.done.fg
        } else {
            colors.fg.default
        });
        let size = tokens.icon.size.sm;
        let left = button.x + tokens.space.inset.md;
        let glyph = icon(
            self.icon(),
            Point::new(left, centered_top(button, size)),
            size,
            ink,
        );
        let label = line(
            self.label(),
            tokens.type_.label.md,
            ink,
            Point::new(
                left + size + tokens.space.inline.xs,
                centered_top(button, self.label_height),
            ),
        );
        scaled(
            scene,
            button,
            outline_reach(look),
            paint.scale(0),
            |scene| {
                scene.push(shape);
                scene.push(glyph);
                scene.push(label);
                cursor_outline(scene, button, radius, visual, look);
            },
        );
        let below = Point::new(
            self.rect.x,
            self.field.y + self.field.height + tokens.space.stack.xs,
        );
        if let Some(block) = self.note_block(look, below, self.rect.width) {
            scene.push(block);
        }
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::Button);
        node.set_label(self.label());
        node.set_value(self.value.as_str());
        node.set_bounds(access_rect(self.button));
        if let Some(note) = self.note.as_deref().filter(|_| self.shows_note()) {
            node.set_description(note);
        }
        match self.status {
            Status::Disabled => node.set_disabled(),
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
