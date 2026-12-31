use std::{
    any::Any,
    time::{Duration, Instant},
};

use accesskit::{Action, Node, NodeId, Role};
use codehud_core::theme::TypeStyle;
use codehud_render::{
    Align, Color, Fill, Icon, Layer, MeasureText, Outline, Point, Rect, Scene, Shape, Size,
    TextBlock, Transform, Transition,
};

use super::{cursor_outline, icon, line, measure_line};
use crate::{
    control::{Control, Nudge, Outcome, Paint, access_rect, contains},
    input::{Device, Direction},
    look::Look,
    state::{Status, Visual},
};

/// How a line of a change differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DiffKind {
    /// Kept as it is.
    Same,
    /// Added, written after "+" in the done color.
    Added,
    /// Removed, written after "-" in the danger color (D064).
    Removed,
}

/// One line of a change, without its marker.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DiffLine {
    /// How it differs.
    pub kind: DiffKind,
    /// The line.
    pub text: String,
}

impl DiffLine {
    /// A line kept as it is.
    #[must_use]
    pub fn same(text: impl Into<String>) -> Self {
        Self {
            kind: DiffKind::Same,
            text: text.into(),
        }
    }

    /// An added line.
    #[must_use]
    pub fn added(text: impl Into<String>) -> Self {
        Self {
            kind: DiffKind::Added,
            text: text.into(),
        }
    }

    /// A removed line.
    #[must_use]
    pub fn removed(text: impl Into<String>) -> Self {
        Self {
            kind: DiffKind::Removed,
            text: text.into(),
        }
    }

    fn written(&self) -> String {
        let marker = match self.kind {
            DiffKind::Same => ' ',
            DiffKind::Added => '+',
            DiffKind::Removed => '-',
        };
        format!("{marker}{}", self.text)
    }
}

/// The change preview box (D063, D064, D081): the file's path, the exact change in the code
/// font, and the backup line. About `size.preview-box.lines` lines show; the rest scrolls
/// with the arrows, Page Up and Page Down, Home and End, the wheel and a thin bar that shows
/// while the box is pointed at, focused or scrolling (D095). It takes the keyboard's focus
/// only (D097). An error replaces the change; done adds its line under it.
#[derive(Debug, Clone)]
pub struct ChangePreview {
    path: String,
    lines: Vec<DiffLine>,
    backup: Option<String>,
    status: Status,
    note: Option<String>,
    rect: Rect,
    view: Rect,
    line_height: f32,
    header_height: f32,
    backup_height: f32,
    note_height: f32,
    content: Size,
    scroll: Point,
    bar: Bar,
    linger: Duration,
    linger_until: Option<Instant>,
    grab_offset: Option<f32>,
    fade: Transition,
}

/// The scroll bar's sizes (`size.scrollbar.*`, D095).
#[derive(Debug, Clone, Copy, Default)]
struct Bar {
    width: f32,
    inset: f32,
    min_length: f32,
}

impl ChangePreview {
    /// The change `lines` to the file at `path`.
    #[must_use]
    pub fn new(path: impl Into<String>, lines: Vec<DiffLine>) -> Self {
        Self {
            path: path.into(),
            lines,
            backup: None,
            status: Status::Ready,
            note: None,
            rect: Rect::default(),
            view: Rect::default(),
            line_height: 0.0,
            header_height: 0.0,
            backup_height: 0.0,
            note_height: 0.0,
            content: Size::default(),
            scroll: Point::default(),
            bar: Bar::default(),
            linger: Duration::ZERO,
            linger_until: None,
            grab_offset: None,
            fade: Transition::at_rest(0.0, Instant::now()),
        }
    }

    /// Sets the line under the change, such as "CodeHUD saves a copy of this file before it
    /// changes it."
    pub fn set_backup_note(&mut self, note: Option<String>) {
        self.backup = note;
    }

    /// Sets the line its owner shows when it fails or is done.
    pub fn set_note(&mut self, note: Option<String>) {
        self.note = note;
    }

    /// How far it has scrolled, in logical px across and down.
    #[must_use]
    pub fn scroll(&self) -> Point {
        self.scroll
    }

    fn diff_style(look: &Look) -> TypeStyle {
        let tokens = look.tokens;
        TypeStyle {
            line_height: tokens.size.preview_box.line_height,
            ..tokens.type_.code.md
        }
    }

    fn shows_change(&self) -> bool {
        self.status != Status::Error
    }

    fn shows_note(&self) -> bool {
        self.note.is_some() && matches!(self.status, Status::Error | Status::Done)
    }

    fn visible_lines(&self, look: &Look) -> f32 {
        (self.lines.len() as f32).min(look.tokens.size.preview_box.lines)
    }

    fn max_scroll(&self) -> Point {
        Point::new(
            (self.content.width - self.view.width).max(0.0),
            (self.content.height - self.view.height).max(0.0),
        )
    }

    fn scrolls(&self) -> bool {
        self.shows_change() && self.max_scroll().y > 0.0
    }

    /// Moves to `to`, kept within the change; whether it moved.
    fn scroll_to(&mut self, to: Point, now: Instant) -> bool {
        let max = self.max_scroll();
        let to = Point::new(to.x.clamp(0.0, max.x), to.y.clamp(0.0, max.y));
        if to == self.scroll {
            return false;
        }
        self.scroll = to;
        self.linger_until = Some(now + self.linger);
        true
    }

    /// The bar's track and thumb, when the change scrolls.
    fn bar_rects(&self) -> Option<(Rect, Rect)> {
        if !self.scrolls() {
            return None;
        }
        let bar = self.bar;
        let track = Rect::new(
            self.rect.x + self.rect.width - bar.inset - bar.width,
            self.view.y + bar.inset,
            bar.width,
            (self.view.height - 2.0 * bar.inset).max(0.0),
        );
        let length = (track.height * self.view.height / self.content.height)
            .max(bar.min_length)
            .min(track.height);
        let travel = track.height - length;
        let top = track.y + travel * self.scroll.y / self.max_scroll().y;
        Some((track, Rect::new(track.x, top, track.width, length)))
    }

    /// The width a note may wrap at, after its icon.
    fn note_width(&self, look: &Look, outer: f32) -> f32 {
        let tokens = look.tokens;
        (outer - 2.0 * tokens.space.inset.sm - tokens.icon.size.sm - tokens.space.inline.xs)
            .max(1.0)
    }

    fn wrapped_height(look: &Look, text: &mut dyn MeasureText, value: &str, width: f32) -> f32 {
        text.measure_text(
            &TextBlock {
                text: value.to_owned(),
                style: look.tokens.type_.caption.md,
                color: Color::TRANSPARENT,
                origin: Point::default(),
                width: Some(width),
                align: Align::Start,
            },
            1.0,
        )
        .height
    }

    /// The height of everything but the change, at `width` wide.
    fn frame_heights(
        &self,
        look: &Look,
        text: &mut dyn MeasureText,
        width: f32,
    ) -> (f32, f32, f32) {
        let tokens = look.tokens;
        let header = measure_line(text, &self.path, tokens.type_.code.md).height;
        let backup = match (&self.backup, self.shows_change()) {
            (Some(backup), true) => {
                Self::wrapped_height(look, text, backup, width - 2.0 * tokens.space.inset.sm)
            }
            _ => 0.0,
        };
        let note = match self.note.as_deref().filter(|_| self.shows_note()) {
            Some(note) => Self::wrapped_height(look, text, note, self.note_width(look, width))
                .max(tokens.icon.size.sm),
            None => 0.0,
        };
        (header, backup, note)
    }
}

impl Control for ChangePreview {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        let pad = tokens.space.inset.sm;
        let gap = tokens.space.stack.xs;
        let style = Self::diff_style(look);
        let header = measure_line(text, &self.path, tokens.type_.code.md).width;
        let widest = self
            .lines
            .iter()
            .map(|diff| measure_line(text, &diff.written(), style).width)
            .fold(header, f32::max);
        let width = (widest + 2.0 * pad).min(tokens.size.preview_box.max_width);
        let (header, backup, note) = self.frame_heights(look, text, width);
        let line_height = measure_line(text, "+", style).height;
        let mut height = 2.0 * pad + header;
        if self.shows_change() {
            height += gap + self.visible_lines(look) * line_height;
            if backup > 0.0 {
                height += gap + backup;
            }
        }
        if note > 0.0 {
            height += gap + note;
        }
        Size::new(width, height)
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        let tokens = look.tokens;
        let pad = tokens.space.inset.sm;
        let gap = tokens.space.stack.xs;
        let style = Self::diff_style(look);
        self.rect = rect;
        self.linger = tokens.timing.scrollbar_linger;
        self.bar = Bar {
            width: tokens.size.scrollbar.width,
            inset: tokens.size.scrollbar.inset,
            min_length: tokens.size.scrollbar.min_length,
        };
        self.line_height = measure_line(text, "+", style).height;
        let (header, backup, note) = self.frame_heights(look, text, rect.width);
        self.header_height = header;
        self.backup_height = backup;
        self.note_height = note;
        let view_height = if self.shows_change() {
            self.visible_lines(look) * self.line_height
        } else {
            0.0
        };
        self.view = Rect::new(
            rect.x + pad,
            rect.y + pad + header + gap,
            (rect.width - 2.0 * pad).max(0.0),
            view_height,
        );
        let widest = self
            .lines
            .iter()
            .map(|diff| measure_line(text, &diff.written(), style).width)
            .fold(0.0, f32::max);
        self.content = Size::new(widest, self.lines.len() as f32 * self.line_height);
        let max = self.max_scroll();
        self.scroll = Point::new(self.scroll.x.min(max.x), self.scroll.y.min(max.y));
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

    fn takes_aim(&self) -> bool {
        false
    }

    fn nudge(
        &mut self,
        _part: usize,
        nudge: Nudge,
        device: Device,
        now: Instant,
    ) -> Option<Outcome> {
        if device != Device::Keyboard || !self.shows_change() {
            return None;
        }
        let step = self.line_height;
        let page = (self.view.height - step).max(step);
        let Point { x, y } = self.scroll;
        let to = match nudge {
            Nudge::Step(Direction::Up) => Point::new(x, y - step),
            Nudge::Step(Direction::Down) => Point::new(x, y + step),
            Nudge::Step(Direction::Left) => Point::new(x - step, y),
            Nudge::Step(Direction::Right) => Point::new(x + step, y),
            Nudge::Page(Direction::Up) => Point::new(x, y - page),
            Nudge::Page(Direction::Down) => Point::new(x, y + page),
            Nudge::Edge(Direction::Up) => Point::new(x, 0.0),
            Nudge::Edge(Direction::Down) => Point::new(x, self.max_scroll().y),
            _ => self.scroll,
        };
        self.scroll_to(to, now);
        Some(Outcome::Unchanged)
    }

    fn grab(&mut self, _part: usize, point: Point, now: Instant) -> Option<Outcome> {
        let (_, thumb) = self.bar_rects()?;
        let zone = Rect::new(
            self.view.x + self.view.width,
            self.view.y,
            self.rect.x + self.rect.width - self.view.x - self.view.width,
            self.view.height,
        );
        if !contains(zone, point) {
            return None;
        }
        let offset = if point.y >= thumb.y && point.y < thumb.y + thumb.height {
            point.y - thumb.y
        } else {
            thumb.height / 2.0
        };
        self.grab_offset = Some(offset);
        self.drag(point, now);
        Some(Outcome::Unchanged)
    }

    fn drag(&mut self, point: Point, now: Instant) -> Outcome {
        let (Some(offset), Some((track, thumb))) = (self.grab_offset, self.bar_rects()) else {
            return Outcome::Unchanged;
        };
        let travel = (track.height - thumb.height).max(1.0);
        let along = ((point.y - offset - track.y) / travel).clamp(0.0, 1.0);
        let to = Point::new(self.scroll.x, along * self.max_scroll().y);
        self.scroll_to(to, now);
        Outcome::Unchanged
    }

    fn release(&mut self, _now: Instant) {
        self.grab_offset = None;
    }

    fn wheel(&mut self, dx: f32, dy: f32, now: Instant) -> bool {
        if !self.shows_change() {
            return false;
        }
        let to = Point::new(self.scroll.x + dx, self.scroll.y + dy);
        self.scroll_to(to, now)
    }

    fn sync(&mut self, look: &Look, visuals: &[Visual], now: Instant) {
        if self.linger_until.is_some_and(|until| now >= until) {
            self.linger_until = None;
        }
        let visual = visuals.first().copied().unwrap_or_default();
        let shown = self.scrolls()
            && (visual.pointer_over
                || visual.focused
                || self.linger_until.is_some()
                || self.grab_offset.is_some());
        let target = if shown { 1.0 } else { 0.0 };
        if (self.fade.target() - target).abs() > f32::EPSILON {
            self.fade = self.fade.retarget(target, look.effects, now);
        }
    }

    fn deadline(&self) -> Option<Instant> {
        self.linger_until
    }

    fn animating(&self, now: Instant) -> bool {
        !self.fade.is_done(now)
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let colors = &tokens.color;
        let rect = self.rect;
        let pad = tokens.space.inset.sm;
        let gap = tokens.space.stack.xs;
        let radius = tokens.radius.control;
        scene.push(
            Shape::new(rect, Outline::Rounded { radius })
                .fill(Fill::Solid(Color::token(colors.surface.sunken))),
        );
        scene.push(line(
            &self.path,
            tokens.type_.code.md,
            Color::token(colors.fg.muted),
            Point::new(rect.x + pad, rect.y + pad),
        ));
        let mut top = rect.y + pad + self.header_height + gap;
        if self.shows_change() {
            let style = Self::diff_style(look);
            let mut inner = Scene::new();
            let first = (self.scroll.y / self.line_height.max(1.0)).floor() as usize;
            let count = (self.view.height / self.line_height.max(1.0)).ceil() as usize + 1;
            for (index, diff) in self.lines.iter().enumerate().skip(first).take(count) {
                let color = match diff.kind {
                    DiffKind::Same => colors.fg.default,
                    DiffKind::Added => colors.status.done.fg,
                    DiffKind::Removed => colors.status.danger.fg,
                };
                inner.push(line(
                    &diff.written(),
                    style,
                    Color::token(color),
                    Point::new(
                        self.view.x - self.scroll.x,
                        self.view.y + index as f32 * self.line_height - self.scroll.y,
                    ),
                ));
            }
            scene.push(Layer {
                bounds: self.view,
                scene: inner,
                transform: Transform::IDENTITY,
                opacity: 1.0,
                raster_scale: 1.0,
            });
            top = self.view.y + self.view.height + gap;
            if let Some(backup) = &self.backup {
                scene.push(TextBlock {
                    text: backup.clone(),
                    style: tokens.type_.caption.md,
                    color: Color::token(colors.fg.muted),
                    origin: Point::new(rect.x + pad, top),
                    width: Some(rect.width - 2.0 * pad),
                    align: Align::Start,
                });
                top += self.backup_height + gap;
            }
            let opacity = self.fade.value(paint.now).clamp(0.0, 1.0);
            if let Some((track, thumb)) = self.bar_rects().filter(|_| opacity > 0.001) {
                let mut bar = Scene::new();
                bar.push(
                    Shape::new(
                        thumb,
                        Outline::Rounded {
                            radius: tokens.radius.full,
                        },
                    )
                    .fill(Fill::Solid(Color::token(colors.fg.subtle))),
                );
                scene.push(Layer {
                    bounds: track,
                    scene: bar,
                    transform: Transform::IDENTITY,
                    opacity,
                    raster_scale: 1.0,
                });
            }
        }
        if let Some(note) = self.note.as_deref().filter(|_| self.shows_note()) {
            let (glyph, color) = if self.status == Status::Done {
                (Icon::CheckCircle, colors.status.done.fg)
            } else {
                (Icon::WarningCircle, colors.status.danger.fg)
            };
            let size = tokens.icon.size.sm;
            scene.push(icon(
                glyph,
                Point::new(rect.x + pad, top),
                size,
                Color::token(color),
            ));
            scene.push(TextBlock {
                text: note.to_owned(),
                style: tokens.type_.caption.md,
                color: Color::token(color),
                origin: Point::new(rect.x + pad + size + tokens.space.inline.xs, top),
                width: Some(self.note_width(look, rect.width)),
                align: Align::Start,
            });
        }
        cursor_outline(scene, rect, radius, paint.visual(0), look);
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::MultilineTextInput);
        node.set_label(self.path.as_str());
        node.set_read_only();
        node.set_bounds(access_rect(self.rect));
        if self.shows_change() {
            let value: Vec<String> = self.lines.iter().map(DiffLine::written).collect();
            node.set_value(value.join("\n"));
            node.set_scroll_y(f64::from(self.scroll.y));
            node.set_scroll_y_min(0.0);
            node.set_scroll_y_max(f64::from(self.max_scroll().y));
            node.add_action(Action::ScrollUp);
            node.add_action(Action::ScrollDown);
        }
        let description = self
            .note
            .as_deref()
            .filter(|_| self.shows_note())
            .or(self.backup.as_deref().filter(|_| self.shows_change()));
        if let Some(description) = description {
            node.set_description(description);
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
