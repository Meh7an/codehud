use std::{any::Any, time::Instant};

use accesskit::{Action, Node, NodeId, Role};
use codehud_render::{
    BoxShadow, Color, Fill, MeasureText, Outline, Point, Rect, Scene, Shape, Size,
};

use super::{centered_top, cursor_outline, line, measure_line};
use crate::{
    control::{Control, Nudge, Outcome, Paint, access_rect, outline_reach, scaled},
    input::{Click, Device, Direction},
    look::Look,
    state::Status,
};

/// How a slider writes its value, such as `text::settings_size_value`.
pub type Format = fn(i32) -> String;

/// A slider (the sheet's size slider): a track filled up to a round thumb, the value written
/// after it. Left and right step it, Home and End go to its ends; up and down leave it.
#[derive(Debug, Clone)]
pub struct Slider {
    label: String,
    min: i32,
    max: i32,
    step: i32,
    value: i32,
    format: Format,
    status: Status,
    note: Option<String>,
    rect: Rect,
    track: Rect,
    value_height: f32,
}

impl Slider {
    /// A slider named `label` from `min` to `max` in steps of `step`, at `value`, its value
    /// written by `format`.
    #[must_use]
    pub fn new(
        label: impl Into<String>,
        min: i32,
        max: i32,
        step: i32,
        value: i32,
        format: Format,
    ) -> Self {
        let mut slider = Self {
            label: label.into(),
            min,
            max: max.max(min),
            step: step.max(1),
            value: min,
            format,
            status: Status::Ready,
            note: None,
            rect: Rect::default(),
            track: Rect::default(),
            value_height: 0.0,
        };
        slider.value = slider.snap(value);
        slider
    }

    /// Its value.
    #[must_use]
    pub fn value(&self) -> i32 {
        self.value
    }

    /// Moves it to `value`, the nearest step within its range.
    pub fn set_value(&mut self, value: i32) {
        self.value = self.snap(value);
    }

    /// Sets the line its owner shows with it.
    pub fn set_note(&mut self, note: Option<String>) {
        self.note = note;
    }

    fn snap(&self, value: i32) -> i32 {
        let steps =
            ((value.clamp(self.min, self.max) - self.min) as f32 / self.step as f32).round();
        (self.min + steps as i32 * self.step).min(self.max)
    }

    /// How far along the track the value lies, from 0 to 1.
    fn fraction(&self) -> f32 {
        if self.max == self.min {
            return 0.0;
        }
        (self.value - self.min) as f32 / (self.max - self.min) as f32
    }

    /// Moves to the step under `x`; whether the value changed.
    fn seek(&mut self, x: f32) -> Outcome {
        let along = ((x - self.track.x) / self.track.width.max(1.0)).clamp(0.0, 1.0);
        let value = self.snap(self.min + (along * (self.max - self.min) as f32).round() as i32);
        self.change(value)
    }

    fn change(&mut self, value: i32) -> Outcome {
        if value == self.value {
            Outcome::Unchanged
        } else {
            self.value = value;
            Outcome::Changed
        }
    }

    /// The widest the written value gets, so the track keeps its length.
    fn value_width(&self, look: &Look, text: &mut dyn MeasureText) -> f32 {
        [self.min, self.max, self.value]
            .iter()
            .map(|value| {
                measure_line(text, &(self.format)(*value), look.tokens.type_.caption.md).width
            })
            .fold(0.0, f32::max)
    }
}

impl Control for Slider {
    fn measure(&self, look: &Look, _text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        Size::new(tokens.size.slider.width, tokens.size.target.min)
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        let tokens = look.tokens;
        self.rect = rect;
        let value_width = self.value_width(look, text);
        let height = tokens.dimension._4;
        self.track = Rect::new(
            rect.x,
            centered_top(rect, height),
            (rect.width - tokens.space.inline.sm - value_width).max(0.0),
            height,
        );
        self.value_height =
            measure_line(text, &(self.format)(self.value), tokens.type_.caption.md).height;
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
        Outcome::Unchanged
    }

    fn nudge(
        &mut self,
        _part: usize,
        nudge: Nudge,
        _device: Device,
        _now: Instant,
    ) -> Option<Outcome> {
        let value = match nudge {
            Nudge::Step(Direction::Left) => self.value - self.step,
            Nudge::Step(Direction::Right) => self.value + self.step,
            Nudge::Edge(Direction::Up) => self.min,
            Nudge::Edge(Direction::Down) => self.max,
            _ => return None,
        };
        let value = self.snap(value);
        Some(self.change(value))
    }

    fn grab(&mut self, _part: usize, click: Click, _now: Instant) -> Option<Outcome> {
        Some(self.seek(click.at.x))
    }

    fn drag(&mut self, point: Point, _now: Instant) -> Outcome {
        self.seek(point.x)
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let colors = &tokens.color;
        let visual = paint.visual(0);
        let disabled = self.status == Status::Disabled;
        let rect = self.rect;
        let track = self.track;
        let full = Outline::Rounded {
            radius: tokens.radius.full,
        };
        let center = Point::new(track.x + self.fraction() * track.width, rect.center().y);
        let ink = if disabled {
            colors.fg.disabled
        } else {
            colors.fg.default
        };
        let thumb_size = tokens.icon.size.md
            * if visual.pressed {
                look.thumb_press_scale
            } else {
                1.0
            };
        let thumb = Rect::new(
            center.x - thumb_size / 2.0,
            center.y - thumb_size / 2.0,
            thumb_size,
            thumb_size,
        );
        let text = line(
            &(self.format)(self.value),
            tokens.type_.caption.md,
            Color::token(ink),
            Point::new(
                track.x + track.width + tokens.space.inline.sm,
                centered_top(rect, self.value_height),
            ),
        );
        scaled(scene, rect, outline_reach(look), paint.scale(0), |scene| {
            if disabled {
                scene.push(
                    Shape::new(rect, Outline::Rounded { radius: 0.0 })
                        .fill(Fill::None)
                        .shadow(BoxShadow::ring(
                            Color::token(colors.border.subtle),
                            tokens.border.width.thin,
                        )),
                );
            }
            scene.push(
                Shape::new(track, full)
                    .fill(Fill::Solid(Color::token(colors.surface.control)))
                    .shadow(BoxShadow::ring(
                        Color::token(colors.border.default),
                        tokens.border.width.thin,
                    )),
            );
            scene.push(
                Shape::new(
                    Rect::new(track.x, track.y, center.x - track.x, track.height),
                    full,
                )
                .fill(Fill::Solid(Color::token(ink))),
            );
            if visual.pointer_over {
                scene.push(
                    Shape::new(thumb.grow(tokens.dimension._4), full)
                        .fill(Fill::Solid(Color::token(colors.surface.control))),
                );
            }
            scene.push(
                Shape::new(thumb, full)
                    .fill(Fill::Solid(Color::token(colors.surface.default)))
                    .shadow(BoxShadow::ring(
                        Color::token(colors.fg.default),
                        tokens.border.width.focus,
                    )),
            );
            scene.push(text);
            cursor_outline(scene, rect, 0.0, visual, look);
        });
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::Slider);
        node.set_label(self.label.as_str());
        node.set_bounds(access_rect(self.rect));
        node.set_numeric_value(f64::from(self.value));
        node.set_min_numeric_value(f64::from(self.min));
        node.set_max_numeric_value(f64::from(self.max));
        node.set_numeric_value_step(f64::from(self.step));
        node.set_value((self.format)(self.value));
        if let Some(note) = &self.note {
            node.set_description(note.as_str());
        }
        if self.status == Status::Disabled {
            node.set_disabled();
        } else {
            node.add_action(Action::Increment);
            node.add_action(Action::Decrement);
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
