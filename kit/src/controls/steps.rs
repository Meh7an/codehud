use std::any::Any;

use accesskit::{Action, AriaCurrent, Invalid, Node, NodeId, Role};
use codehud_core::theme::TypeStyle;
use codehud_render::{
    BoxShadow, Color, Fill, Icon, MeasureText, Outline, Point, Rect, Scene, Shape, Size,
};

use super::{centered_top, cursor_outline, icon, line, measure_line, spinner};
use crate::{
    control::{Control, Outcome, Paint, access_rect},
    look::Look,
    state::Status,
};

/// Where one step stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Upcoming,
    Current,
    Working,
    Failed,
    Done,
}

/// Setup's steps (D045): a numbered circle and a name each. The steps before the current one
/// are done; the current one shows its owner's status (working, error, or done for all).
/// Progress, not a target: it takes the keyboard's focus only (D097).
#[derive(Debug, Clone, PartialEq)]
pub struct SetupSteps {
    names: Vec<String>,
    current: usize,
    status: Status,
    rect: Rect,
    places: Vec<(Rect, Point)>,
    name_sizes: Vec<Size>,
    numbers: Vec<Size>,
}

impl SetupSteps {
    /// The steps `names`, the first one current.
    #[must_use]
    pub fn new(names: Vec<String>) -> Self {
        Self {
            names,
            current: 0,
            status: Status::Ready,
            rect: Rect::default(),
            places: Vec::new(),
            name_sizes: Vec::new(),
            numbers: Vec::new(),
        }
    }

    /// The step under way.
    #[must_use]
    pub fn current(&self) -> usize {
        self.current
    }

    /// Makes step `index` the current one; place it again after.
    pub fn set_current(&mut self, index: usize) {
        self.current = index.min(self.names.len().saturating_sub(1));
    }

    fn stage(&self, index: usize) -> Stage {
        match (index.cmp(&self.current), self.status) {
            (_, Status::Done) | (std::cmp::Ordering::Less, _) => Stage::Done,
            (std::cmp::Ordering::Greater, _) => Stage::Upcoming,
            (std::cmp::Ordering::Equal, Status::Working) => Stage::Working,
            (std::cmp::Ordering::Equal, Status::Error) => Stage::Failed,
            (std::cmp::Ordering::Equal, _) => Stage::Current,
        }
    }

    fn style(look: &Look, stage: Stage) -> TypeStyle {
        let tokens = look.tokens;
        match stage {
            Stage::Current | Stage::Working | Stage::Failed => tokens.type_.label.md,
            Stage::Upcoming | Stage::Done => tokens.type_.caption.md,
        }
    }

    fn name_widths(&self, look: &Look, text: &mut dyn MeasureText) -> Vec<Size> {
        self.names
            .iter()
            .enumerate()
            .map(|(index, name)| measure_line(text, name, Self::style(look, self.stage(index))))
            .collect()
    }
}

impl Control for SetupSteps {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        let names = self.name_widths(look, text);
        let circle = tokens.icon.size.lg;
        let width: f32 = names
            .iter()
            .map(|name| circle + tokens.space.inline.xs + name.width)
            .sum::<f32>()
            + names.len().saturating_sub(1) as f32 * tokens.space.inline.md;
        let height = names.iter().map(|name| name.height).fold(circle, f32::max);
        Size::new(
            width + 2.0 * tokens.dimension._4,
            height + 2.0 * tokens.dimension._4,
        )
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        let tokens = look.tokens;
        self.rect = rect;
        let names = self.name_widths(look, text);
        let circle = tokens.icon.size.lg;
        let mut x = rect.x + tokens.dimension._4;
        self.places = names
            .iter()
            .map(|name| {
                let ring = Rect::new(x, centered_top(rect, circle), circle, circle);
                let label = Point::new(
                    x + circle + tokens.space.inline.xs,
                    centered_top(rect, name.height),
                );
                x = label.x + name.width + tokens.space.inline.md;
                (ring, label)
            })
            .collect();
        self.name_sizes = names;
        self.numbers = (0..self.names.len())
            .map(|index| {
                let style = Self::style(look, self.stage(index));
                measure_line(text, &(index + 1).to_string(), style)
            })
            .collect();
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

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let colors = &tokens.color;
        let full = Outline::Rounded {
            radius: tokens.radius.full,
        };
        let size = tokens.icon.size.sm;
        for (index, (ring, label)) in self.places.iter().enumerate() {
            let stage = self.stage(index);
            let ink = Color::token(match stage {
                Stage::Upcoming => colors.fg.muted,
                Stage::Current | Stage::Working => colors.fg.default,
                Stage::Failed => colors.status.danger.fg,
                Stage::Done => colors.status.done.fg,
            });
            let glyph = Rect::new(
                ring.x + (ring.width - size) / 2.0,
                ring.y + (ring.height - size) / 2.0,
                size,
                size,
            );
            let number = |scene: &mut Scene, color: Color| {
                let measured = self.numbers.get(index).copied().unwrap_or_default();
                scene.push(line(
                    &(index + 1).to_string(),
                    Self::style(look, stage),
                    color,
                    Point::new(
                        ring.x + (ring.width - measured.width) / 2.0,
                        centered_top(*ring, measured.height),
                    ),
                ));
            };
            match stage {
                Stage::Upcoming => {
                    scene.push(
                        Shape::new(*ring, full)
                            .fill(Fill::None)
                            .shadow(BoxShadow::ring(
                                Color::token(colors.border.default),
                                tokens.border.width.thin,
                            )),
                    );
                    number(scene, ink);
                }
                Stage::Current => {
                    scene.push(
                        Shape::new(*ring, full).fill(Fill::Solid(Color::token(colors.fg.default))),
                    );
                    number(scene, Color::token(colors.fg.inverse));
                }
                Stage::Working => spinner(scene, glyph, ink, paint.spin()),
                Stage::Failed => {
                    scene.push(icon(
                        Icon::WarningCircle,
                        Point::new(glyph.x, glyph.y),
                        size,
                        ink,
                    ));
                }
                Stage::Done => {
                    scene.push(icon(
                        Icon::CheckCircle,
                        Point::new(glyph.x, glyph.y),
                        size,
                        ink,
                    ));
                }
            }
            scene.push(line(
                &self.names[index],
                Self::style(look, stage),
                ink,
                *label,
            ));
        }
        cursor_outline(
            scene,
            self.rect,
            tokens.radius.control,
            paint.visual(0),
            look,
        );
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut list = Node::new(Role::List);
        list.set_bounds(access_rect(self.rect));
        list.add_action(Action::Focus);
        let mut nodes = Vec::new();
        let mut children = Vec::new();
        for (index, name) in self.names.iter().enumerate() {
            let child = NodeId(id.0 + 1 + index as u64);
            let mut item = Node::new(Role::ListItem);
            item.set_label(name.as_str());
            if let (Some((ring, label)), Some(size)) =
                (self.places.get(index), self.name_sizes.get(index))
            {
                item.set_bounds(access_rect(Rect::new(
                    ring.x,
                    ring.y.min(label.y),
                    label.x + size.width - ring.x,
                    ring.height.max(size.height),
                )));
            }
            match self.stage(index) {
                Stage::Current => item.set_aria_current(AriaCurrent::Step),
                Stage::Working => {
                    item.set_aria_current(AriaCurrent::Step);
                    item.set_busy();
                }
                Stage::Failed => {
                    item.set_aria_current(AriaCurrent::Step);
                    item.set_invalid(Invalid::True);
                }
                Stage::Upcoming | Stage::Done => {}
            }
            children.push(child);
            nodes.push((child, item));
        }
        list.set_children(children);
        nodes.insert(0, (id, list));
        nodes
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
