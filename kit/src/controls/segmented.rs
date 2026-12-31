use std::any::Any;

use accesskit::{Action, Node, NodeId, Role, Toggled};
use codehud_render::{
    BoxShadow, Color, Fill, MeasureText, Outline, Point, Rect, Scene, Shape, Size,
};

use super::{centered_top, cursor_outline, line, measure_line};
use crate::{
    control::{Control, Outcome, Paint, access_rect, outline_reach, scaled},
    look::Look,
    state::Status,
};

/// A segmented control (density, motion): one pick among a few, in a `surface.control`
/// track. The cursor moves between segments with the arrows; Return, Space or the confirm
/// button picks one. Disabled, the segments other than the picked one are drawn disabled.
#[derive(Debug, Clone, PartialEq)]
pub struct Segmented {
    label: String,
    options: Vec<String>,
    selected: usize,
    status: Status,
    note: Option<String>,
    rect: Rect,
    segments: Vec<Rect>,
    sizes: Vec<Size>,
}

impl Segmented {
    /// A segmented control named `label` (its setting's name, read by screen readers) with
    /// `options`, `selected` picked.
    #[must_use]
    pub fn new(label: impl Into<String>, options: Vec<String>, selected: usize) -> Self {
        let selected = selected.min(options.len().saturating_sub(1));
        Self {
            label: label.into(),
            options,
            selected,
            status: Status::Ready,
            note: None,
            rect: Rect::default(),
            segments: Vec::new(),
            sizes: Vec::new(),
        }
    }

    /// The picked option.
    #[must_use]
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Picks `index` without an event, as when a setting changes elsewhere.
    pub fn set_selected(&mut self, index: usize) {
        if index < self.options.len() {
            self.selected = index;
        }
    }

    /// Sets the line its owner shows with it.
    pub fn set_note(&mut self, note: Option<String>) {
        self.note = note;
    }

    fn style(&self, index: usize, look: &Look) -> codehud_core::theme::TypeStyle {
        if index == self.selected {
            look.tokens.type_.label.md
        } else {
            look.tokens.type_.caption.md
        }
    }
}

impl Control for Segmented {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        let inset = tokens.dimension._4;
        let width: f32 = self
            .options
            .iter()
            .enumerate()
            .map(|(index, option)| {
                measure_line(text, option, self.style(index, look)).width
                    + 2.0 * tokens.space.inset.sm
            })
            .sum();
        Size::new(
            width + 2.0 * inset,
            tokens.size.segment.height + 2.0 * inset,
        )
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        let tokens = look.tokens;
        let inset = tokens.dimension._4;
        self.rect = rect;
        self.sizes = self
            .options
            .iter()
            .enumerate()
            .map(|(index, option)| measure_line(text, option, self.style(index, look)))
            .collect();
        let mut left = rect.x + inset;
        self.segments = self
            .sizes
            .iter()
            .map(|size| {
                let width = size.width + 2.0 * tokens.space.inset.sm;
                let segment = Rect::new(left, rect.y + inset, width, tokens.size.segment.height);
                left += width;
                segment
            })
            .collect();
    }

    fn rect(&self) -> Rect {
        self.rect
    }

    fn parts(&self) -> Vec<Rect> {
        if self.segments.is_empty() {
            vec![self.rect]
        } else {
            self.segments.clone()
        }
    }

    fn entry_part(&self) -> usize {
        self.selected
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

    fn activate(&mut self, part: usize) -> Outcome {
        if part >= self.options.len() || part == self.selected {
            return Outcome::Unchanged;
        }
        self.selected = part;
        Outcome::Changed
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let colors = &tokens.color;
        scene.push(
            Shape::new(
                self.rect,
                Outline::Rounded {
                    radius: tokens.radius.control,
                },
            )
            .fill(Fill::Solid(Color::token(colors.surface.control))),
        );
        let radius = tokens.radius.sm;
        for (index, (segment, size)) in self.segments.iter().zip(&self.sizes).enumerate() {
            let visual = paint.visual(index);
            let picked = index == self.selected;
            let disabled = self.status == Status::Disabled && !picked;
            let mut shape = Shape::new(*segment, Outline::Rounded { radius });
            let mut ink = colors.fg.default;
            if disabled {
                ink = colors.fg.disabled;
                shape = shape.shadow(BoxShadow::ring(
                    Color::token(colors.border.subtle),
                    tokens.border.width.thin,
                ));
            } else if picked {
                shape = shape
                    .fill(Fill::Solid(Color::token(colors.surface.default)))
                    .shadow(BoxShadow::rim(
                        Color::token(colors.border.subtle),
                        tokens.border.width.thin,
                    ));
            } else if visual.pointer_over || visual.pressed {
                shape = shape.fill(Fill::Solid(Color::token(colors.surface.control_hover)));
            } else {
                shape = shape.fill(Fill::None);
            }
            let label = line(
                &self.options[index],
                self.style(index, look),
                Color::token(ink),
                Point::new(
                    segment.x + tokens.space.inset.sm,
                    centered_top(*segment, size.height),
                ),
            );
            scaled(
                scene,
                *segment,
                outline_reach(look),
                paint.scale(index),
                |scene| {
                    scene.push(shape);
                    scene.push(label);
                    cursor_outline(scene, *segment, radius, visual, look);
                },
            );
        }
    }

    fn nodes(&self, id: NodeId, children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut group = Node::new(Role::RadioGroup);
        group.set_label(self.label.as_str());
        group.set_bounds(access_rect(self.rect));
        group.set_children(children.to_vec());
        if let Some(note) = &self.note {
            group.set_description(note.as_str());
        }
        let mut nodes = vec![(id, group)];
        for (index, child) in children.iter().enumerate() {
            let mut radio = Node::new(Role::RadioButton);
            radio.set_label(self.options[index].as_str());
            radio.set_toggled(Toggled::from(index == self.selected));
            if let Some(segment) = self.segments.get(index) {
                radio.set_bounds(access_rect(*segment));
            }
            let disabled = self.status == Status::Disabled && index != self.selected;
            if disabled {
                radio.set_disabled();
            } else if self.status.takes_input() {
                radio.add_action(Action::Click);
            }
            radio.add_action(Action::Focus);
            nodes.push((*child, radio));
        }
        nodes
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
