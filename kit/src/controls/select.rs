use std::{any::Any, time::Instant};

use accesskit::{Action, Node, NodeId, Role};
use codehud_render::{
    BoxShadow, Color, Fill, Icon, MeasureText, Outline, Point, Rect, Scene, Shape, Size,
};

use super::{centered_top, cursor_outline, icon, line, measure_line};
use crate::{
    control::{Control, Nudge, Outcome, Paint, access_rect, outline_reach, scaled},
    input::{Device, Direction},
    look::Look,
    state::Status,
};

/// A select: the value with a caret (D094); open, its choices float under it and the current
/// one has a check (D089). Up and down move through the list, Return or the confirm button
/// picks, Escape, the back button or a click outside closes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Select {
    label: String,
    options: Vec<String>,
    selected: usize,
    open: bool,
    status: Status,
    note: Option<String>,
    rect: Rect,
    list: Rect,
    rows: Vec<Rect>,
    value_height: f32,
    option_heights: Vec<f32>,
}

impl Select {
    /// A select named `label` (its accessible name) offering `options`, `selected` picked.
    #[must_use]
    pub fn new(label: impl Into<String>, options: Vec<String>, selected: usize) -> Self {
        let selected = selected.min(options.len().saturating_sub(1));
        Self {
            label: label.into(),
            options,
            selected,
            open: false,
            status: Status::Ready,
            note: None,
            rect: Rect::default(),
            list: Rect::default(),
            rows: Vec::new(),
            value_height: 0.0,
            option_heights: Vec::new(),
        }
    }

    /// The index of the picked choice.
    #[must_use]
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Picks choice `index`.
    pub fn set_selected(&mut self, index: usize) {
        if index < self.options.len() {
            self.selected = index;
        }
    }

    /// Whether its list is open.
    #[must_use]
    pub fn is_list_open(&self) -> bool {
        self.open
    }

    /// Sets the line its owner shows with it.
    pub fn set_note(&mut self, note: Option<String>) {
        self.note = note;
    }

    fn value(&self) -> &str {
        self.options.get(self.selected).map_or("", String::as_str)
    }

    /// The widest choice in the value's type, so the field keeps its width as the value
    /// changes.
    fn widest(&self, look: &Look, text: &mut dyn MeasureText) -> f32 {
        self.options
            .iter()
            .map(|option| measure_line(text, option, look.tokens.type_.caption.md).width)
            .fold(0.0, f32::max)
    }

    /// The icons after the value: the caret, and the check once done.
    fn trailing(&self, look: &Look) -> f32 {
        let tokens = look.tokens;
        let check = if self.status == Status::Done {
            tokens.space.inline.sm + tokens.icon.size.sm
        } else {
            0.0
        };
        tokens.space.inline.sm + tokens.icon.size.sm + check
    }
}

impl Control for Select {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        Size::new(
            2.0 * tokens.space.inset.sm + self.widest(look, text) + self.trailing(look),
            tokens.size.control.default,
        )
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        let tokens = look.tokens;
        self.rect = rect;
        self.value_height = measure_line(text, self.value(), tokens.type_.caption.md).height;
        let widest = self
            .options
            .iter()
            .map(|option| measure_line(text, option, tokens.type_.label.md).width)
            .fold(0.0, f32::max);
        let pad = tokens.dimension._4;
        let row_width =
            (2.0 * tokens.space.inset.sm + widest + tokens.space.inline.sm + tokens.icon.size.sm)
                .max(rect.width - 2.0 * pad);
        let row_height = tokens.size.control.default;
        self.list = Rect::new(
            rect.x,
            rect.y + rect.height + tokens.dimension._4,
            row_width + 2.0 * pad,
            self.options.len() as f32 * row_height + 2.0 * pad,
        );
        self.rows = (0..self.options.len())
            .map(|index| {
                Rect::new(
                    self.list.x + pad,
                    self.list.y + pad + index as f32 * row_height,
                    row_width,
                    row_height,
                )
            })
            .collect();
        self.option_heights = self
            .options
            .iter()
            .enumerate()
            .map(|(index, option)| {
                let style = if index == self.selected {
                    tokens.type_.label.md
                } else {
                    tokens.type_.caption.md
                };
                measure_line(text, option, style).height
            })
            .collect();
    }

    fn rect(&self) -> Rect {
        self.rect
    }

    fn parts(&self) -> Vec<Rect> {
        let mut parts = vec![self.rect];
        if self.open {
            parts.extend(self.rows.iter().copied());
        }
        parts
    }

    fn entry_part(&self) -> usize {
        if self.open { self.selected + 1 } else { 0 }
    }

    fn status(&self) -> Status {
        self.status
    }

    fn set_status(&mut self, status: Status) {
        self.status = status;
        if !status.takes_input() {
            self.open = false;
        }
    }

    fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    fn activate(&mut self, part: usize) -> Outcome {
        match (self.open, part) {
            (false, _) => {
                self.open = true;
                Outcome::Opened
            }
            (true, 0) => {
                self.open = false;
                Outcome::Closed
            }
            (true, row) => {
                self.open = false;
                let picked = row - 1;
                if picked == self.selected || picked >= self.options.len() {
                    Outcome::Closed
                } else {
                    self.selected = picked;
                    Outcome::Changed
                }
            }
        }
    }

    fn nudge(
        &mut self,
        part: usize,
        nudge: Nudge,
        _device: Device,
        _now: Instant,
    ) -> Option<Outcome> {
        if !self.open {
            return None;
        }
        let last = self.options.len();
        let to = match nudge {
            Nudge::Step(Direction::Up) => part.saturating_sub(1).max(1),
            Nudge::Step(Direction::Down) => (part + 1).min(last),
            Nudge::Edge(Direction::Up) => 1,
            Nudge::Edge(Direction::Down) => last,
            _ => part,
        };
        Some(Outcome::Moved(to))
    }

    fn is_open(&self) -> bool {
        self.open
    }

    fn close(&mut self, _now: Instant) -> bool {
        std::mem::replace(&mut self.open, false)
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let colors = &tokens.color;
        let visual = paint.visual(0);
        let rect = self.rect;
        let radius = tokens.radius.control;
        let fill = if visual.pressed {
            colors.surface.control_hover
        } else {
            colors.surface.default
        };
        let ring = if visual.pointer_over {
            tokens.border.width.focus
        } else {
            tokens.border.width.thin
        };
        let field = Shape::new(rect, Outline::Rounded { radius })
            .fill(Fill::Solid(Color::token(fill)))
            .shadow(BoxShadow::ring(Color::token(colors.border.default), ring));
        let icon_size = tokens.icon.size.sm;
        let icon_top = centered_top(rect, icon_size);
        let mut right = rect.x + rect.width - tokens.space.inset.sm;
        let check = (self.status == Status::Done).then(|| {
            right -= icon_size;
            let at = Point::new(right, icon_top);
            right -= tokens.space.inline.sm;
            at
        });
        let caret = Point::new(right - icon_size, icon_top);
        let value = line(
            self.value(),
            tokens.type_.caption.md,
            Color::token(colors.fg.default),
            Point::new(
                rect.x + tokens.space.inset.sm,
                centered_top(rect, self.value_height),
            ),
        );
        scaled(scene, rect, outline_reach(look), paint.scale(0), |scene| {
            scene.push(field);
            scene.push(value);
            scene.push(icon(
                Icon::CaretDown,
                caret,
                icon_size,
                Color::token(colors.fg.muted),
            ));
            if let Some(at) = check {
                scene.push(icon(
                    Icon::CheckCircle,
                    at,
                    icon_size,
                    Color::token(colors.status.done.fg),
                ));
            }
            cursor_outline(scene, rect, radius, visual, look);
        });
        if self.open {
            self.paint_list(scene, paint);
        }
    }

    fn nodes(&self, id: NodeId, children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::ComboBox);
        node.set_label(self.label.as_str());
        node.set_value(self.value());
        node.set_bounds(access_rect(self.rect));
        node.set_expanded(self.open);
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
        let mut nodes = Vec::new();
        if let Some((&list_id, rows)) = children.split_first() {
            node.set_children(vec![list_id]);
            let mut list = Node::new(Role::ListBox);
            list.set_label(self.label.as_str());
            list.set_bounds(access_rect(self.list));
            list.set_children(rows.to_vec());
            nodes.push((list_id, list));
            for (index, (&row_id, rect)) in rows.iter().zip(&self.rows).enumerate() {
                let mut row = Node::new(Role::ListBoxOption);
                row.set_label(self.options[index].as_str());
                row.set_bounds(access_rect(*rect));
                row.set_selected(index == self.selected);
                row.add_action(Action::Click);
                row.add_action(Action::Focus);
                nodes.push((row_id, row));
            }
        }
        nodes.insert(0, (id, node));
        nodes
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl Select {
    /// The open list: `color.surface.raised` in a thin `border.default` ring, the rows
    /// `size.control.default` high; a row under the pointer or pressed takes
    /// `surface.control-hover`, the current one is semibold with a check.
    fn paint_list(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let colors = &tokens.color;
        scene.push(
            Shape::new(
                self.list,
                Outline::Rounded {
                    radius: tokens.radius.control,
                },
            )
            .fill(Fill::Solid(Color::token(colors.surface.raised)))
            .shadow(BoxShadow::ring(
                Color::token(colors.border.default),
                tokens.border.width.thin,
            )),
        );
        let radius = tokens.radius.sm;
        let icon_size = tokens.icon.size.sm;
        for (index, row) in self.rows.iter().enumerate() {
            let part = index + 1;
            let visual = paint.visual(part);
            let current = index == self.selected;
            let style = if current {
                tokens.type_.label.md
            } else {
                tokens.type_.caption.md
            };
            let height = self.option_heights.get(index).copied().unwrap_or(0.0);
            let label = line(
                &self.options[index],
                style,
                Color::token(colors.fg.default),
                Point::new(row.x + tokens.space.inset.sm, centered_top(*row, height)),
            );
            scaled(
                scene,
                *row,
                outline_reach(look),
                paint.scale(part),
                |scene| {
                    if visual.pointer_over || visual.pressed {
                        scene.push(
                            Shape::new(*row, Outline::Rounded { radius })
                                .fill(Fill::Solid(Color::token(colors.surface.control_hover))),
                        );
                    }
                    scene.push(label);
                    if current {
                        scene.push(icon(
                            Icon::CheckCircle,
                            Point::new(
                                row.x + row.width - tokens.space.inset.sm - icon_size,
                                centered_top(*row, icon_size),
                            ),
                            icon_size,
                            Color::token(colors.status.done.fg),
                        ));
                    }
                    cursor_outline(scene, *row, radius, visual, look);
                },
            );
        }
    }
}
