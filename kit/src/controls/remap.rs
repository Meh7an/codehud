use std::{any::Any, time::Instant};

use accesskit::{Action, Invalid, Node, NodeId, Role};
use codehud_core::{
    InputEvent, KeyChord, PadButton,
    theme::{TypeStyle, text},
};
use codehud_render::{
    Align, BoxShadow, Color, Fill, Icon, MeasureText, Outline, Point, Rect, Scene, Shape, Size,
    TextBlock,
};

use super::{centered_top, cursor_outline, icon, line, measure_line};
use crate::{
    control::{Control, Outcome, Paint, access_rect, outline, outline_reach, scaled},
    look::Look,
    state::Status,
};

/// One piece of what a remap field shows: a key or button in a glyph chip, or a word
/// between them, such as "Hold".
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BindingPart {
    /// A key or button's name, such as "R3" or "⌃⇧ Space".
    Glyph(String),
    /// A word.
    Word(String),
}

/// What a remap field caught while it waited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Captured {
    /// A key with the modifiers held.
    Key(KeyChord),
    /// A controller button.
    Button(PadButton),
}

/// A button remap field: the action's name above a field of glyph chips. Used, it waits for
/// a key or button ("Press the key or button you want") and catches the next one; Escape,
/// the back button or a click outside cancels and keeps the binding (D096). Its owner names
/// a clash in its note with the error status, or "Saved" with done.
#[derive(Debug, Clone, PartialEq)]
pub struct RemapField {
    label: String,
    binding: Vec<BindingPart>,
    waiting: bool,
    captured: Option<Captured>,
    status: Status,
    note: Option<String>,
    rect: Rect,
    field: Rect,
    waiting_width: f32,
    label_height: f32,
    widths: Vec<f32>,
    content_height: f32,
    glyph_height: f32,
    note_height: f32,
}

impl RemapField {
    /// A field for the action `label`, showing `binding`.
    #[must_use]
    pub fn new(label: impl Into<String>, binding: Vec<BindingPart>) -> Self {
        Self {
            label: label.into(),
            binding,
            waiting: false,
            captured: None,
            status: Status::Ready,
            note: None,
            rect: Rect::default(),
            field: Rect::default(),
            waiting_width: 0.0,
            label_height: 0.0,
            widths: Vec::new(),
            content_height: 0.0,
            glyph_height: 0.0,
            note_height: 0.0,
        }
    }

    /// Changes what it shows; place it again after.
    pub fn set_binding(&mut self, binding: Vec<BindingPart>) {
        self.binding = binding;
    }

    /// Sets the line under it: the clash, or "Saved".
    pub fn set_note(&mut self, note: Option<String>) {
        self.note = note;
    }

    /// Whether it is waiting for a key or button.
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.waiting
    }

    /// The key or button it caught last.
    #[must_use]
    pub fn captured(&self) -> Option<Captured> {
        self.captured
    }

    fn glyph_style(look: &Look) -> TypeStyle {
        let tokens = look.tokens;
        TypeStyle {
            weight: tokens.font.weight.bold,
            line_height: 1.0,
            ..tokens.type_.caption.md
        }
    }

    /// The field's width while it waits, around the prompt.
    fn waiting_field_width(&self, look: &Look, text: &mut dyn MeasureText) -> f32 {
        let prompt = text::settings_controls_waiting();
        let width = measure_line(text, prompt, look.tokens.type_.caption.md).width;
        self.field_width(look, &[width])
    }

    /// The field as it stands: around the binding, or around the prompt while it waits.
    fn field(&self) -> Rect {
        if self.waiting {
            Rect {
                width: self.waiting_width,
                ..self.field
            }
        } else {
            self.field
        }
    }

    /// The width each piece of the binding takes in the field.
    fn piece_widths(&self, look: &Look, text: &mut dyn MeasureText) -> Vec<f32> {
        let tokens = look.tokens;
        self.binding
            .iter()
            .map(|part| match part {
                BindingPart::Glyph(name) => {
                    let width = measure_line(text, name, Self::glyph_style(look)).width;
                    (width + 2.0 * tokens.dimension._4).max(tokens.icon.size.lg)
                }
                BindingPart::Word(word) => measure_line(text, word, tokens.type_.caption.md).width,
            })
            .collect()
    }

    fn field_width(&self, look: &Look, widths: &[f32]) -> f32 {
        let tokens = look.tokens;
        let gaps = widths.len().saturating_sub(1) as f32 * tokens.space.inline.xs;
        2.0 * tokens.space.inset.sm + widths.iter().sum::<f32>() + gaps
    }

    fn shows_note(&self) -> bool {
        self.note.is_some() && matches!(self.status, Status::Error | Status::Done)
    }

    fn note_indent(&self, look: &Look) -> f32 {
        let tokens = look.tokens;
        if self.status == Status::Done {
            tokens.icon.size.sm + tokens.space.inline.xs
        } else {
            0.0
        }
    }

    fn value_text(&self) -> String {
        if self.waiting {
            return text::settings_controls_waiting().to_owned();
        }
        self.binding
            .iter()
            .map(|part| match part {
                BindingPart::Glyph(value) | BindingPart::Word(value) => value.as_str(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl Control for RemapField {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        let label = measure_line(text, &self.label, tokens.type_.caption.md);
        let field = self
            .field_width(look, &self.piece_widths(look, text))
            .max(self.waiting_field_width(look, text));
        let mut width = label.width.max(field);
        let mut height = label.height + tokens.space.stack.xs + tokens.size.control.default;
        if let Some(note) = self.note.as_deref().filter(|_| self.shows_note()) {
            let size = measure_line(text, note, tokens.type_.caption.md);
            width = width.max(size.width + self.note_indent(look));
            height += tokens.space.stack.xs + size.height;
        }
        Size::new(width, height)
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        let tokens = look.tokens;
        self.rect = rect;
        self.label_height = measure_line(text, &self.label, tokens.type_.caption.md).height;
        self.widths = self.piece_widths(look, text);
        self.content_height =
            measure_line(text, &self.value_text(), tokens.type_.caption.md).height;
        self.glyph_height = measure_line(text, "R3", Self::glyph_style(look)).height;
        self.field = Rect::new(
            rect.x,
            rect.y + self.label_height + tokens.space.stack.xs,
            self.field_width(look, &self.widths),
            tokens.size.control.default,
        );
        self.waiting_width = self.waiting_field_width(look, text);
        self.note_height = self.note.as_deref().map_or(0.0, |note| {
            let indent = self.note_indent(look);
            text.measure_text(
                &TextBlock {
                    text: note.to_owned(),
                    style: tokens.type_.caption.md,
                    color: Color::TRANSPARENT,
                    origin: Point::default(),
                    width: Some((rect.width - indent).max(1.0)),
                    align: Align::Start,
                },
                1.0,
            )
            .height
        });
    }

    fn rect(&self) -> Rect {
        self.rect
    }

    fn parts(&self) -> Vec<Rect> {
        vec![self.field()]
    }

    fn status(&self) -> Status {
        self.status
    }

    fn set_status(&mut self, status: Status) {
        self.status = status;
        if !status.takes_input() {
            self.waiting = false;
        }
    }

    fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    fn activate(&mut self, _part: usize) -> Outcome {
        if self.waiting {
            return Outcome::Unchanged;
        }
        self.waiting = true;
        Outcome::Opened
    }

    fn is_open(&self) -> bool {
        self.waiting
    }

    fn close(&mut self, _now: Instant) -> bool {
        std::mem::replace(&mut self.waiting, false)
    }

    fn capture(&mut self, event: &InputEvent, _now: Instant) -> Option<Outcome> {
        if !self.waiting {
            return None;
        }
        let caught = match event {
            InputEvent::Key(input) if input.down && !input.repeat => input
                .key
                .map(|key| Captured::Key(KeyChord::new(key, input.modifiers))),
            InputEvent::PadButton {
                button, down: true, ..
            } => Some(Captured::Button(*button)),
            _ => None,
        };
        let Some(caught) = caught else {
            return Some(Outcome::Unchanged);
        };
        self.captured = Some(caught);
        self.waiting = false;
        Some(Outcome::Changed)
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let colors = &tokens.color;
        let visual = paint.visual(0);
        let field = self.field();
        let radius = tokens.radius.control;
        scene.push(line(
            &self.label,
            tokens.type_.caption.md,
            Color::token(colors.fg.muted),
            Point::new(self.rect.x, self.rect.y),
        ));
        let fill = if visual.pressed && !self.waiting {
            colors.surface.control_hover
        } else {
            colors.surface.default
        };
        let (ring_color, ring_width) = match self.status {
            Status::Error => (colors.status.danger.mark, tokens.border.width.focus),
            _ if visual.pointer_over && !self.waiting => {
                (colors.border.default, tokens.border.width.focus)
            }
            _ => (colors.border.default, tokens.border.width.thin),
        };
        let shape = Shape::new(field, Outline::Rounded { radius })
            .fill(Fill::Solid(Color::token(fill)))
            .shadow(BoxShadow::ring(Color::token(ring_color), ring_width));
        let ink = Color::token(colors.fg.default);
        let glyph = Self::glyph_style(look);
        let scale = if self.waiting { 1.0 } else { paint.scale(0) };
        scaled(scene, field, outline_reach(look), scale, |scene| {
            scene.push(shape);
            let mut x = field.x + tokens.space.inset.sm;
            if self.waiting {
                scene.push(line(
                    text::settings_controls_waiting(),
                    tokens.type_.caption.md,
                    ink,
                    Point::new(x, centered_top(field, self.content_height)),
                ));
                scene.push(outline(
                    field,
                    radius,
                    tokens.focus.ring.width,
                    tokens.focus.ring.offset,
                    Color::token(tokens.focus.ring.color),
                ));
                return;
            }
            for (part, width) in self.binding.iter().zip(&self.widths) {
                match part {
                    BindingPart::Glyph(name) => {
                        let size = tokens.icon.size.lg;
                        let chip = Rect::new(x, centered_top(field, size), *width, size);
                        scene.push(
                            Shape::new(
                                chip,
                                Outline::Rounded {
                                    radius: tokens.radius.full,
                                },
                            )
                            .fill(Fill::Solid(Color::token(colors.neutral._750)))
                            .shadow(BoxShadow::ring(
                                Color::token(colors.neutral._600),
                                tokens.border.width.thin,
                            )),
                        );
                        scene.push(TextBlock {
                            text: name.clone(),
                            style: glyph,
                            color: Color::token(colors.neutral._100),
                            origin: Point::new(chip.x, centered_top(chip, self.glyph_height)),
                            width: Some(chip.width),
                            align: Align::Center,
                        });
                    }
                    BindingPart::Word(word) => {
                        scene.push(line(
                            word,
                            tokens.type_.caption.md,
                            ink,
                            Point::new(x, centered_top(field, self.content_height)),
                        ));
                    }
                }
                x += width + tokens.space.inline.xs;
            }
            cursor_outline(scene, field, radius, visual, look);
        });
        if let Some(note) = self.note.as_deref().filter(|_| self.shows_note()) {
            let top = field.y + field.height + tokens.space.stack.xs;
            let indent = self.note_indent(look);
            let color = if self.status == Status::Done {
                colors.status.done.fg
            } else {
                colors.status.danger.fg
            };
            if self.status == Status::Done {
                let size = tokens.icon.size.sm;
                scene.push(icon(
                    Icon::CheckCircle,
                    Point::new(self.rect.x, top + (self.note_height - size).max(0.0) / 2.0),
                    size,
                    Color::token(color),
                ));
            }
            scene.push(TextBlock {
                text: note.to_owned(),
                style: tokens.type_.caption.md,
                color: Color::token(color),
                origin: Point::new(self.rect.x + indent, top),
                width: Some((self.rect.width - indent).max(1.0)),
                align: Align::Start,
            });
        }
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::Button);
        node.set_label(self.label.as_str());
        node.set_value(self.value_text());
        node.set_bounds(access_rect(self.field()));
        if let Some(note) = &self.note {
            node.set_description(note.as_str());
        }
        match self.status {
            Status::Disabled => node.set_disabled(),
            Status::Error => node.set_invalid(Invalid::True),
            _ => {}
        }
        if self.waiting {
            node.set_busy();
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
