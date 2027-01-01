use std::{any::Any, ops::Range, time::Instant};

use accesskit::{
    Action, ActionData, ActionRequest, Invalid, Node, NodeId, Role, TextDirection, TextPosition,
    TextSelection,
};
use codehud_core::InputEvent;
use codehud_render::{
    Affinity, Align, BoxShadow, Caret, Color, Fill, Layer, MeasureText, Motion, Outline, Point,
    Rect, Scene, Shape, Size, TextBlock, TextLayout, Transform,
};
use unicode_segmentation::UnicodeSegmentation;

use super::{cursor_outline, scroll_bar::ScrollBar};
use crate::{
    control::{Control, Editing, Outcome, Paint, access_rect},
    editing::{Lines, TextEdit},
    input::Click,
    keymap::Command,
    look::Look,
    state::{Status, Visual},
};

/// The composer's text field (D102-D106, D109): typed text in the HUD's text color on the
/// field's dark well, with a blinking caret, the selection in the inverse colors, the
/// underlines of an input method's composition, and lines that take their direction from
/// their first letter. A field of many lines grows to `size.composer.max-lines`, then
/// scrolls with the thin bar. Return acts ([`Outcome::Acted`]); Shift+Return starts a new
/// line. It keeps the layout it last made for the pointer, so its owner places it again
/// after [`Self::set_text`].
#[derive(Debug, Clone)]
pub struct TextField {
    label: String,
    kind: Kind,
    edit: TextEdit,
    status: Status,
    note: Option<String>,
    rect: Rect,
    view: Rect,
    wrap: Option<f32>,
    layout: Option<TextLayout>,
    scroll: Point,
    look: Option<Look>,
    bar: ScrollBar,
    target: bool,
    since: Instant,
    blink_at: Option<Instant>,
    drag: Option<Range<usize>>,
}

/// What a field is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The composer's editable text, in its own box.
    Composer,
    /// A value to select and copy, not to edit, in the code font without a box of its own:
    /// the copy field's (D102).
    Value,
}

impl TextField {
    /// An empty field named `label` for assistive technologies, such as "Your answer".
    #[must_use]
    pub fn new(label: impl Into<String>, lines: Lines) -> Self {
        Self::of_kind(label.into(), Kind::Composer, lines)
    }

    /// A read-only `value` named `label`, drawn in the code font on its owner's box.
    pub(crate) fn value(label: impl Into<String>, value: &str) -> Self {
        let mut field = Self::of_kind(label.into(), Kind::Value, Lines::Single);
        field.edit.set_text(value);
        field
    }

    fn of_kind(label: String, kind: Kind, lines: Lines) -> Self {
        let now = Instant::now();
        Self {
            label,
            kind,
            edit: TextEdit::new(lines),
            status: Status::Ready,
            note: None,
            rect: Rect::default(),
            view: Rect::default(),
            wrap: None,
            layout: None,
            scroll: Point::default(),
            look: None,
            bar: ScrollBar::new(now),
            target: false,
            since: now,
            blink_at: None,
            drag: None,
        }
    }

    /// The text, without what an input method is composing.
    #[must_use]
    pub fn text(&self) -> &str {
        self.edit.text()
    }

    /// Replaces the text (the owner clears it after sending), with the caret at its end and
    /// no history; place the field again to lay it out.
    pub fn set_text(&mut self, text: &str) {
        self.edit.set_text(text);
        self.scroll = Point::default();
    }

    /// The editing state: selection, composition and history.
    #[must_use]
    pub fn edit(&self) -> &TextEdit {
        &self.edit
    }

    /// Selects `range` of the text, the caret at its end.
    pub fn select(&mut self, range: Range<usize>) {
        self.edit.select(range.start, Caret::before(range.end));
        self.reveal();
    }

    /// Sets the line its owner shows when it fails, read as its description.
    pub fn set_note(&mut self, note: Option<String>) {
        self.note = note;
    }

    /// How far its text has scrolled, in logical px across and down.
    #[must_use]
    pub fn scroll(&self) -> Point {
        self.scroll
    }

    /// The height it takes `width` wide with its text: one control high at least, then a line
    /// at a time up to its most lines.
    pub fn height_for(&self, width: f32, look: &Look, text: &mut dyn MeasureText) -> f32 {
        let (layout, _) = self.lay_out(width, look, text);
        self.field_height(&layout, look)
    }

    fn lines(&self) -> Lines {
        self.edit.lines()
    }

    fn max_lines(&self, look: &Look) -> usize {
        match self.lines() {
            Lines::Single => 1,
            Lines::Multi => look.tokens.size.composer.max_lines.max(1.0) as usize,
        }
    }

    fn block(&self, look: &Look, origin: Point, wrap: Option<f32>) -> TextBlock {
        let tokens = look.tokens;
        let (style, color) = match self.kind {
            Kind::Composer => (tokens.type_.body.md, tokens.hud.plate.text),
            Kind::Value => (tokens.type_.code.md, tokens.color.fg.default),
        };
        TextBlock {
            text: self.edit.display_text().into_owned(),
            style,
            color: Color::token(color),
            origin,
            width: wrap,
            align: Align::Start,
        }
    }

    fn editable(&self) -> bool {
        self.kind == Kind::Composer
    }

    /// The text laid out for a field `width` wide, with the wrap width it used, narrowed for
    /// the bar when the text runs past the field's most lines.
    fn lay_out(
        &self,
        width: f32,
        look: &Look,
        text: &mut dyn MeasureText,
    ) -> (TextLayout, Option<f32>) {
        let space = &look.tokens.space.inset;
        let wrap = match self.lines() {
            Lines::Single => None,
            Lines::Multi => Some((width - 2.0 * space.sm).max(1.0)),
        };
        let layout = text.text_layout(&self.block(look, Point::default(), wrap), 1.0);
        if wrap.is_none() || layout.lines().len() <= self.max_lines(look) {
            return (layout, wrap);
        }
        let narrow = Some((width - space.sm - space.lg).max(1.0));
        (
            text.text_layout(&self.block(look, Point::default(), narrow), 1.0),
            narrow,
        )
    }

    fn line_height(layout: &TextLayout) -> f32 {
        layout.lines().first().map_or(0.0, |line| line.height)
    }

    fn view_height(&self, layout: &TextLayout, look: &Look) -> f32 {
        let line = Self::line_height(layout);
        layout
            .size()
            .height
            .clamp(line, line * self.max_lines(look) as f32)
    }

    /// One line sits centered in a control's height, as the sheet's `.field`; more lines take
    /// `space.inset.xs` above and below, as its `.field-text`.
    fn field_height(&self, layout: &TextLayout, look: &Look) -> f32 {
        let tokens = look.tokens;
        let view = self.view_height(layout, look);
        let padding = if view > Self::line_height(layout) + 0.5 {
            2.0 * tokens.space.inset.xs
        } else {
            0.0
        };
        (view + padding).max(tokens.size.control.default)
    }

    fn scrolls(&self) -> bool {
        self.max_scroll().y > 0.0
    }

    fn max_scroll(&self) -> Point {
        let Some(layout) = &self.layout else {
            return Point::default();
        };
        let size = layout.size();
        let across = match self.lines() {
            Lines::Single => (size.width - self.view.width).max(0.0),
            Lines::Multi => 0.0,
        };
        Point::new(across, (size.height - self.view.height).max(0.0))
    }

    /// Lays the text out again in the placed rectangle and keeps the caret in view.
    fn relayout(&mut self, look: &Look, text: &mut dyn MeasureText) {
        let space = &look.tokens.space.inset;
        let (layout, wrap) = self.lay_out(self.rect.width, look, text);
        let height = self.view_height(&layout, look);
        let narrowed = wrap.is_some_and(|wrap| wrap < self.rect.width - 2.0 * space.sm - 0.5);
        let right = if narrowed { space.lg } else { space.sm };
        self.view = Rect::new(
            self.rect.x + space.sm,
            self.rect.y + (self.rect.height - height) / 2.0,
            (self.rect.width - space.sm - right).max(1.0),
            height,
        );
        self.wrap = wrap;
        self.layout = Some(layout);
        self.reveal();
    }

    /// Scrolls so the caret shows.
    fn reveal(&mut self) {
        let Some(layout) = &self.layout else {
            return;
        };
        let spot = layout.caret_spot(self.edit.display_caret());
        let Some(line) = layout.lines().get(spot.line) else {
            return;
        };
        let mut scroll = self.scroll;
        if line.top < scroll.y {
            scroll.y = line.top;
        } else if line.top + line.height > scroll.y + self.view.height {
            scroll.y = line.top + line.height - self.view.height;
        }
        if spot.x < scroll.x {
            scroll.x = spot.x;
        } else if spot.x > scroll.x + self.view.width {
            scroll.x = spot.x - self.view.width;
        }
        let max = self.max_scroll();
        self.scroll = Point::new(scroll.x.clamp(0.0, max.x), scroll.y.clamp(0.0, max.y));
    }

    /// The top-left corner of the laid-out text in the window.
    fn text_origin(&self) -> Point {
        Point::new(self.view.x - self.scroll.x, self.view.y - self.scroll.y)
    }

    fn hit(&self, point: Point) -> Option<Caret> {
        let layout = self.layout.as_ref()?;
        let origin = self.text_origin();
        Some(layout.hit(Point::new(point.x - origin.x, point.y - origin.y)))
    }

    /// The caret's rectangle in the window: 2 px wide, 1.2 times the font size tall, centered
    /// on its line (D109).
    fn caret_rect(&self, look: &Look) -> Option<Rect> {
        let layout = self.layout.as_ref()?;
        let spot = layout.caret_spot(self.edit.display_caret());
        let line = layout.lines().get(spot.line)?;
        let tokens = look.tokens;
        let width = tokens.size.caret.width;
        let height = tokens.size.caret.height * layout.font_size();
        let origin = self.text_origin();
        Some(Rect::new(
            origin.x + spot.x - width / 2.0,
            origin.y + line.top + (line.height - height) / 2.0,
            width,
            height,
        ))
    }

    /// Whether the caret is on at `now`: while the cursor is on the field, blinking from the
    /// last key or move until `timing.caret-rest`, still without motion (D105).
    fn caret_on(&self, look: &Look, now: Instant) -> bool {
        if !self.editable() || !self.target || !self.status.takes_input() {
            return false;
        }
        let Some(phase) = self.blink_phase(look, now) else {
            return true;
        };
        phase % 2 == 0
    }

    /// Which half-period of the blink `now` falls in; `None` while the caret stays on.
    fn blink_phase(&self, look: &Look, now: Instant) -> Option<u128> {
        let timing = &look.tokens.timing;
        let elapsed = now.saturating_duration_since(self.since);
        let still = look.motion != Motion::Full || timing.caret_blink.is_zero();
        if still || elapsed >= timing.caret_rest {
            return None;
        }
        Some(elapsed.as_nanos() / timing.caret_blink.as_nanos())
    }

    fn restart_blink(&mut self, now: Instant) {
        self.since = now;
    }

    fn bar_rects(&self) -> Option<(Rect, Rect)> {
        let layout = self.layout.as_ref()?;
        self.bar.rects(
            self.rect.x + self.rect.width,
            self.rect.y,
            self.rect.height,
            layout.size().height + self.rect.height - self.view.height,
            self.scroll.y,
            self.max_scroll().y,
        )
    }

    fn run(&mut self, command: Command, editing: &mut Editing<'_>) -> Outcome {
        let Some(layout) = self.layout.clone() else {
            return Outcome::Unchanged;
        };
        let changed = |changed: bool| {
            if changed {
                Outcome::Changed
            } else {
                Outcome::Unchanged
            }
        };
        match command {
            Command::Move { movement, extend } => {
                self.edit.move_caret(movement, extend, &layout);
                Outcome::Unchanged
            }
            Command::DeleteBack(reach) => changed(self.edit.delete_back(reach, &layout)),
            Command::DeleteForward(reach) => changed(self.edit.delete_forward(reach, &layout)),
            Command::SelectAll => {
                self.edit.select_all();
                Outcome::Unchanged
            }
            Command::Copy => {
                self.edit.copy(editing.clipboard);
                Outcome::Unchanged
            }
            Command::Cut => changed(self.edit.cut(editing.clipboard)),
            Command::Paste => changed(self.edit.paste(editing.clipboard)),
            Command::Undo => changed(self.edit.undo()),
            Command::Redo => changed(self.edit.redo()),
            Command::NewLine => changed(self.edit.new_line()),
            Command::Submit => Outcome::Acted,
            Command::Type(text) => changed(self.edit.insert(&text)),
        }
    }

    /// Takes a key, typed text or a composition; a value takes only moves, Select All and
    /// Copy, and passes on the rest (Return and Space use its owner).
    pub(crate) fn type_in(
        &mut self,
        event: &InputEvent,
        editing: &mut Editing<'_>,
        now: Instant,
    ) -> Option<Outcome> {
        let look = self.look?;
        let outcome = match event {
            InputEvent::Preedit { text, cursor } if self.editable() => {
                self.edit
                    .set_preedit(text, cursor.map(|(start, end)| start..end));
                Outcome::Unchanged
            }
            InputEvent::Text(text) if self.editable() => {
                if self.edit.commit(text) {
                    Outcome::Changed
                } else {
                    Outcome::Unchanged
                }
            }
            InputEvent::Key(input) => {
                let command = editing.keymap.command(input, self.lines())?;
                let reads = matches!(
                    command,
                    Command::Move { .. } | Command::SelectAll | Command::Copy
                );
                if !self.editable() && !reads {
                    return None;
                }
                if self.edit.is_composing() {
                    return Some(Outcome::Unchanged);
                }
                self.run(command, editing)
            }
            _ => return None,
        };
        self.relayout(&look, editing.text);
        self.restart_blink(now);
        Some(outcome)
    }

    /// Draws the text, its composition's underlines, the selection and the caret, clipped to
    /// the text's view: everything but the box.
    pub(crate) fn paint_text(&self, scene: &mut Scene, look: &Look, now: Instant) {
        let Some(layout) = &self.layout else {
            return;
        };
        let tokens = look.tokens;
        let colors = &tokens.color;
        let origin = self.text_origin();
        let block = self.block(look, origin, self.wrap);
        let composition = &tokens.border.composition;
        let mut text = Scene::new();
        text.push(block.clone());
        if let Some(range) = self.edit.composition() {
            self.underlines(&mut text, look, range, composition.width);
        }
        if let Some(range) = self.edit.converting() {
            self.underlines(&mut text, look, range, composition.converting_width);
        }
        let size = layout.size();
        let fits = self.scroll == Point::default()
            && size.width <= self.view.width + 0.5
            && size.height <= self.view.height + 0.5;
        if fits {
            for item in text.items() {
                scene.push(item.clone());
            }
        } else {
            scene.push(clip(self.view, text));
        }
        for rect in layout.range_rects(self.edit.display_selection()) {
            let rect = Rect::new(
                origin.x + rect.x,
                origin.y + rect.y,
                rect.width,
                rect.height,
            );
            let Some(bounds) = intersect(rect, self.view) else {
                continue;
            };
            let mut selected = Scene::new();
            selected.push(
                Shape::new(rect, Outline::Rounded { radius: 0.0 })
                    .fill(Fill::Solid(Color::token(colors.selection.fill))),
            );
            selected.push(TextBlock {
                color: Color::token(colors.selection.text),
                ..block.clone()
            });
            scene.push(clip(bounds, selected));
        }
        if self.caret_on(look, now)
            && let Some(caret) = self.caret_rect(look)
        {
            let room = Rect::new(
                self.view.x - caret.width,
                self.view.y,
                self.view.width + 2.0 * caret.width,
                self.view.height,
            );
            if let Some(bounds) = intersect(caret, room) {
                let mut bar = Scene::new();
                bar.push(
                    Shape::new(caret, Outline::Rounded { radius: 0.0 })
                        .fill(Fill::Solid(Color::token(tokens.hud.plate.text))),
                );
                scene.push(clip(bounds, bar));
            }
        }
    }

    /// Its AccessKit nodes: its own with `id`, then one text run per line from `first_run`.
    /// A value is a read-only text input that takes only a new selection.
    pub(crate) fn access(&self, id: NodeId, first_run: NodeId) -> Vec<(NodeId, Node)> {
        let runs = self.runs();
        let caret = self.edit.display_caret();
        let anchor = if self.edit.is_composing() {
            caret.index
        } else {
            self.edit.anchor()
        };
        let anchor_affinity = if anchor == caret.index {
            caret.affinity
        } else {
            Affinity::After
        };
        let selection = TextSelection {
            anchor: self.position(anchor, anchor_affinity, &runs, first_run),
            focus: self.position(caret.index, caret.affinity, &runs, first_run),
        };
        let role = match self.lines() {
            Lines::Single => Role::TextInput,
            Lines::Multi => Role::MultilineTextInput,
        };
        let mut node = Node::new(role);
        if !self.label.is_empty() {
            node.set_label(self.label.as_str());
        }
        node.set_value(self.edit.display_text().as_ref());
        node.set_bounds(access_rect(self.rect));
        if let Some(note) = self
            .note
            .as_deref()
            .filter(|_| self.status == Status::Error)
        {
            node.set_description(note);
        }
        match self.status {
            Status::Disabled => node.set_disabled(),
            Status::Error => node.set_invalid(Invalid::True),
            _ => {}
        }
        if !self.editable() {
            node.set_read_only();
        }
        node.add_action(Action::Focus);
        if self.status.takes_input() {
            node.add_action(Action::SetTextSelection);
            if self.editable() {
                node.add_action(Action::SetValue);
                node.add_action(Action::ReplaceSelectedText);
            }
        }
        node.set_text_selection(selection);
        let children: Vec<NodeId> = (0..runs.len())
            .map(|index| run_node(first_run, index))
            .collect();
        node.set_children(children);
        let mut nodes = vec![(id, node)];
        for (index, run) in runs.iter().enumerate() {
            nodes.push((run_node(first_run, index), self.run_node_of(index, run)));
        }
        nodes
    }

    /// Acts on an assistive technology's text request, its text runs' node ids counting from
    /// `first_run`; a value takes only a new selection.
    pub(crate) fn act(
        &mut self,
        request: &ActionRequest,
        first_run: NodeId,
        editing: &mut Editing<'_>,
        now: Instant,
    ) -> Option<Outcome> {
        let look = self.look?;
        if self.edit.is_composing() {
            return Some(Outcome::Unchanged);
        }
        let outcome = match (&request.action, &request.data) {
            (Action::SetTextSelection, Some(ActionData::SetTextSelection(selection))) => {
                let runs = self.runs();
                let anchor = self.offset_of(selection.anchor, &runs, first_run)?;
                let focus = self.offset_of(selection.focus, &runs, first_run)?;
                self.edit.select(anchor, Caret::before(focus));
                Outcome::Unchanged
            }
            (Action::SetValue, Some(ActionData::Value(value))) if self.editable() => {
                if self.edit.replace_all(value) {
                    Outcome::Changed
                } else {
                    Outcome::Unchanged
                }
            }
            (Action::ReplaceSelectedText, Some(ActionData::Value(value))) if self.editable() => {
                if self.edit.replace_selection(value) {
                    Outcome::Changed
                } else {
                    Outcome::Unchanged
                }
            }
            _ => return None,
        };
        self.relayout(&look, editing.text);
        self.restart_blink(now);
        Some(outcome)
    }

    /// The bytes of the display text each text run holds: one per line on screen, a line's
    /// line break at its end.
    fn runs(&self) -> Vec<Range<usize>> {
        let Some(layout) = &self.layout else {
            return std::iter::once(0..0).collect();
        };
        let text = self.edit.display_text();
        let mut runs: Vec<Range<usize>> = layout
            .lines()
            .iter()
            .take(RUN_LIMIT)
            .map(|line| {
                let end = line.range.end.min(text.len());
                let end = if text[end..].starts_with('\n') {
                    end + 1
                } else {
                    end
                };
                line.range.start.min(end)..end
            })
            .collect();
        if runs.is_empty() {
            runs.push(0..0);
        }
        runs
    }

    /// Where byte `offset` of the display text sits among `runs`: at a wrap, the caret that
    /// belongs before it ends the upper run.
    fn position(
        &self,
        offset: usize,
        affinity: Affinity,
        runs: &[Range<usize>],
        first_run: NodeId,
    ) -> TextPosition {
        let text = self.edit.display_text();
        let count = |range: Range<usize>| text[range].graphemes(true).count();
        let ends_run = runs.iter().position(|run| {
            run.end == offset && run.start < run.end && !text[run.clone()].ends_with('\n')
        });
        let index = match ends_run {
            Some(index) if affinity == Affinity::Before => index,
            _ => runs
                .iter()
                .position(|run| offset < run.end)
                .unwrap_or(runs.len() - 1),
        };
        let run = &runs[index];
        TextPosition {
            node: run_node(first_run, index),
            character_index: count(run.start..offset.clamp(run.start, run.end)),
        }
    }

    /// The byte offset in the display text of an assistive technology's text position.
    fn offset_of(
        &self,
        position: TextPosition,
        runs: &[Range<usize>],
        first_run: NodeId,
    ) -> Option<usize> {
        let index = usize::try_from(position.node.0.checked_sub(first_run.0)?).ok()?;
        let run = runs.get(index)?;
        let text = self.edit.display_text();
        let offset = text[run.clone()]
            .grapheme_indices(true)
            .nth(position.character_index)
            .map_or(run.end, |(at, _)| run.start + at);
        Some(offset)
    }

    fn run_node_of(&self, index: usize, run: &Range<usize>) -> Node {
        let text = self.edit.display_text();
        let value = &text[run.clone()];
        let mut node = Node::new(Role::TextRun);
        node.set_value(value);
        let graphemes: Vec<(usize, &str)> = value.grapheme_indices(true).collect();
        node.set_character_lengths(
            graphemes
                .iter()
                .map(|(_, grapheme)| u8::try_from(grapheme.len()).unwrap_or(u8::MAX))
                .collect::<Vec<u8>>(),
        );
        let words: Vec<u8> = value
            .split_word_bound_indices()
            .filter(|(_, word)| !word.chars().all(char::is_whitespace))
            .filter_map(|(at, _)| graphemes.iter().position(|(start, _)| *start == at))
            .filter_map(|index| u8::try_from(index).ok())
            .collect();
        node.set_word_starts(words);
        let Some(layout) = &self.layout else {
            return node;
        };
        let Some(line) = layout.lines().get(index) else {
            return node;
        };
        let origin = self.text_origin();
        let left = line.cells.first().map_or(0.0, |cell| cell.x);
        let right = line.cells.last().map_or(left, |cell| cell.x + cell.width);
        let end_x = if line.rtl { left } else { right };
        let span = (right - left).max(0.0);
        let mut positions = Vec::with_capacity(graphemes.len());
        let mut widths = Vec::with_capacity(graphemes.len());
        for (at, _) in &graphemes {
            let start = run.start + at;
            let (x, width) = line
                .cells
                .iter()
                .find(|cell| cell.range.start == start)
                .map_or((end_x, 0.0), |cell| (cell.x, cell.width));
            let along = if line.rtl {
                right - (x + width)
            } else {
                x - left
            };
            positions.push(along);
            widths.push(width);
        }
        node.set_character_positions(positions);
        node.set_character_widths(widths);
        if line.rtl {
            node.set_text_direction(TextDirection::RightToLeft);
        } else {
            node.set_text_direction(TextDirection::LeftToRight);
        }
        node.set_bounds(access_rect(Rect::new(
            origin.x + left,
            origin.y + line.top,
            span,
            line.height,
        )));
        node
    }

    fn underlines(&self, scene: &mut Scene, look: &Look, range: Range<usize>, thickness: f32) {
        let Some(layout) = &self.layout else {
            return;
        };
        let tokens = look.tokens;
        let origin = self.text_origin();
        for rect in layout.range_rects(range) {
            let Some(line) = layout
                .lines()
                .iter()
                .find(|line| (line.top - rect.y).abs() < 0.01)
            else {
                continue;
            };
            scene.push(
                Shape::new(
                    Rect::new(
                        origin.x + rect.x,
                        origin.y + line.baseline + tokens.border.composition.offset,
                        rect.width,
                        thickness,
                    ),
                    Outline::Rounded { radius: 0.0 },
                )
                .fill(Fill::Solid(Color::token(tokens.hud.plate.text))),
            );
        }
    }
}

/// The most text runs a field describes: each run's node id lives in its control's block of
/// 256 ids.
const RUN_LIMIT: usize = 224;

fn run_node(first_run: NodeId, index: usize) -> NodeId {
    NodeId(first_run.0 + index as u64)
}

fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let left = a.x.max(b.x);
    let top = a.y.max(b.y);
    let right = (a.x + a.width).min(b.x + b.width);
    let bottom = (a.y + a.height).min(b.y + b.height);
    (right > left && bottom > top).then(|| Rect::new(left, top, right - left, bottom - top))
}

fn clip(bounds: Rect, scene: Scene) -> Layer {
    Layer {
        bounds,
        scene,
        transform: Transform::IDENTITY,
        opacity: 1.0,
        raster_scale: 1.0,
    }
}

impl Control for TextField {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let space = &look.tokens.space.inset;
        let block = TextBlock {
            width: None,
            ..self.block(look, Point::default(), None)
        };
        let width = text.measure_text(&block, 1.0).width + 2.0 * space.sm;
        Size::new(width, self.height_for(width, look, text))
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        self.rect = rect;
        self.look = Some(*look);
        self.bar.set_look(look);
        self.relayout(look, text);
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

    fn grab(&mut self, _part: usize, click: Click, now: Instant) -> Option<Outcome> {
        let caret = self.hit(click.at)?;
        self.restart_blink(now);
        if self.edit.is_composing() {
            return Some(Outcome::Unchanged);
        }
        match click.count {
            0 | 1 if click.modifiers.shift => {
                let anchor = self.edit.anchor();
                self.edit.select(anchor, caret);
            }
            0 | 1 => self.edit.select(caret.index, caret),
            2 => self.edit.select_word(caret.index),
            _ => self.edit.select_paragraph(caret.index),
        }
        let selection = self.edit.selection();
        self.drag = Some(if click.count <= 1 {
            self.edit.anchor()..self.edit.anchor()
        } else {
            selection
        });
        self.reveal();
        Some(Outcome::Unchanged)
    }

    fn drag(&mut self, point: Point, now: Instant) -> Outcome {
        let (Some(held), Some(caret)) = (self.drag.clone(), self.hit(point)) else {
            return Outcome::Unchanged;
        };
        if caret.index < held.start {
            self.edit.select(held.end, caret);
        } else if caret.index > held.end || held.is_empty() {
            self.edit.select(held.start, caret);
        } else {
            self.edit.select(held.start, Caret::before(held.end));
        }
        self.restart_blink(now);
        self.reveal();
        Outcome::Unchanged
    }

    fn release(&mut self, _now: Instant) {
        self.drag = None;
    }

    fn wheel(&mut self, dx: f32, dy: f32, now: Instant) -> bool {
        let max = self.max_scroll();
        let to = Point::new(
            (self.scroll.x + dx).clamp(0.0, max.x),
            (self.scroll.y + dy).clamp(0.0, max.y),
        );
        if to == self.scroll {
            return false;
        }
        self.scroll = to;
        self.bar.scrolled(now);
        true
    }

    fn takes_text(&self, _part: usize) -> bool {
        true
    }

    fn type_text(
        &mut self,
        _part: usize,
        event: &InputEvent,
        editing: &mut Editing<'_>,
        now: Instant,
    ) -> Option<Outcome> {
        self.type_in(event, editing, now)
    }

    fn text_action(
        &mut self,
        _part: usize,
        request: &ActionRequest,
        editing: &mut Editing<'_>,
        now: Instant,
    ) -> Option<Outcome> {
        let first_run = NodeId(request.target_node.0 + 1);
        self.act(request, first_run, editing, now)
    }

    fn text_caret(&self) -> Option<Rect> {
        self.caret_rect(self.look.as_ref()?)
            .filter(|_| self.editable())
    }

    fn sync(&mut self, look: &Look, visuals: &[Visual], now: Instant) {
        let visual = visuals.first().copied().unwrap_or_default();
        let target = visual.focused || visual.aimed;
        if target && !self.target {
            self.restart_blink(now);
        }
        self.target = target;
        self.blink_at = self
            .blink_phase(look, now)
            .filter(|_| self.target)
            .map(|phase| {
                let period = look.tokens.timing.caret_blink;
                let next = u32::try_from(phase + 1).unwrap_or(u32::MAX);
                self.since + period.saturating_mul(next)
            });
        self.bar.sync(
            look,
            self.scrolls(),
            visual.pointer_over || self.target,
            now,
        );
    }

    fn deadline(&self) -> Option<Instant> {
        [self.blink_at, self.bar.deadline()]
            .into_iter()
            .flatten()
            .min()
    }

    fn animating(&self, now: Instant) -> bool {
        self.bar.animating(now)
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let colors = &tokens.color;
        let visual = paint.visual(0);
        let radius = tokens.radius.control;
        let (ring, width) = if visual.aimed {
            (tokens.hud.plate.text, tokens.border.width.focus)
        } else if visual.pointer_over {
            (colors.neutral._300, tokens.border.width.thin)
        } else {
            (colors.neutral._600, tokens.border.width.thin)
        };
        scene.push(
            Shape::new(self.rect, Outline::Rounded { radius })
                .fill(Fill::Solid(Color::token(colors.neutral._950)))
                .shadow(BoxShadow::ring(Color::token(ring), width)),
        );
        self.paint_text(scene, look, paint.now);
        self.bar.paint(scene, self.bar_rects(), look, paint.now);
        let ring = Visual {
            aimed: false,
            ..visual
        };
        cursor_outline(scene, self.rect, radius, ring, look);
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        self.access(id, NodeId(id.0 + 1))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use accesskit::TreeId;
    use codehud_core::{
        Key, KeyInput, Modifiers,
        theme::{DesignId, Theme, text, tokens},
    };
    use codehud_render::{TextMeasure, TextOptions};

    use super::*;
    use crate::{Button, ButtonKind, Device, Event, Id, Keymap, Kit, PointerEvent};

    const WIDTH: f32 = 300.0;
    const NONE: Modifiers = Modifiers {
        ctrl: false,
        alt: false,
        shift: false,
        meta: false,
    };

    struct Composer {
        kit: Kit,
        field: Id,
        button: Id,
        measure: TextMeasure,
    }

    impl Composer {
        fn new(motion: Motion) -> Self {
            let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
            let measure =
                TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false));
            let mut kit = Kit::new(Look::new(tokens, motion));
            kit.set_keymap(Keymap::Mac);
            let field = kit.add(TextField::new(text::composer_label(), Lines::Multi));
            let button = kit.add(Button::new(text::composer_send(), ButtonKind::Primary));
            let mut composer = Self {
                kit,
                field,
                button,
                measure,
            };
            composer.place();
            composer
        }

        fn place(&mut self) {
            let look = *self.kit.look();
            let height = self
                .kit
                .control::<TextField>(self.field)
                .expect("a field")
                .height_for(WIDTH, &look, &mut self.measure);
            self.kit.place(
                self.field,
                Rect::new(10.0, 10.0, WIDTH, height),
                &mut self.measure,
            );
            self.kit.place(
                self.button,
                Rect::new(10.0, 20.0 + height, 120.0, 32.0),
                &mut self.measure,
            );
        }

        fn field(&self) -> &TextField {
            self.kit.control::<TextField>(self.field).expect("a field")
        }

        fn set_text(&mut self, text: &str) {
            self.kit
                .control_mut::<TextField>(self.field)
                .expect("a field")
                .set_text(text);
            self.place();
        }

        fn focus(&mut self, now: Instant) {
            self.kit.focus(self.field, Device::Keyboard, now);
        }

        fn send(&mut self, event: InputEvent, now: Instant) -> Vec<Event> {
            self.kit.input(&event, &mut self.measure, now)
        }

        fn key(&mut self, key: Key, modifiers: Modifiers, now: Instant) -> Vec<Event> {
            self.send(
                InputEvent::Key(KeyInput {
                    key: Some(key),
                    down: true,
                    repeat: false,
                    modifiers,
                    text: None,
                }),
                now,
            )
        }

        fn type_text(&mut self, text: &str, now: Instant) -> Vec<Event> {
            self.send(
                InputEvent::Key(KeyInput {
                    key: None,
                    down: true,
                    repeat: false,
                    modifiers: NONE,
                    text: Some(text.to_owned()),
                }),
                now,
            )
        }

        /// Where byte `index` of the text sits on screen.
        fn spot(&self, index: usize) -> Point {
            let field = self.field();
            let layout = field.layout.as_ref().expect("a layout");
            let spot = layout.caret_spot(Caret::after(index));
            let line = &layout.lines()[spot.line];
            let origin = field.text_origin();
            Point::new(origin.x + spot.x, origin.y + line.top + line.height / 2.0)
        }

        fn click(&mut self, at: Point, count: u32, now: Instant) {
            let click = Click {
                at,
                count,
                modifiers: NONE,
            };
            self.kit.pointer(PointerEvent::Down(click), now);
            self.kit.pointer(PointerEvent::Up(at), now);
        }
    }

    #[test]
    fn test_typing_goes_to_the_field_under_the_cursor() {
        let mut c = Composer::new(Motion::Full);
        let now = Instant::now();
        c.focus(now);

        let first = c.type_text("h", now);
        c.type_text("i", now);

        assert_eq!(first, vec![Event::Changed(c.field)]);
        assert_eq!(c.field().text(), "hi");
    }

    #[test]
    fn test_return_sends_and_shift_return_breaks_the_line() {
        let mut c = Composer::new(Motion::Full);
        let now = Instant::now();
        c.focus(now);
        c.type_text("a", now);

        let sent = c.key(Key::Enter, NONE, now);
        let text = c.field().text().to_owned();
        c.key(
            Key::Enter,
            Modifiers {
                shift: true,
                ..NONE
            },
            now,
        );

        assert_eq!(sent, vec![Event::Activated(c.field)]);
        assert_eq!(text, "a");
        assert_eq!(c.field().text(), "a\n");
    }

    #[test]
    fn test_tab_still_moves_the_cursor_on() {
        let mut c = Composer::new(Motion::Full);
        let now = Instant::now();
        c.focus(now);

        c.key(Key::Tab, NONE, now);

        assert_eq!(c.kit.cursor().map(|(id, _)| id), Some(c.button));
        assert_eq!(c.kit.text_input(), None);
    }

    #[test]
    fn test_arrows_move_the_caret_not_the_cursor() {
        let mut c = Composer::new(Motion::Full);
        let now = Instant::now();
        c.set_text("make");
        c.focus(now);

        c.key(Key::Left, NONE, now);
        c.key(
            Key::Left,
            Modifiers {
                shift: true,
                ..NONE
            },
            now,
        );

        assert_eq!(c.kit.cursor().map(|(id, _)| id), Some(c.field));
        assert_eq!(c.field().edit().selection(), 2..3);
    }

    #[test]
    fn test_a_composition_shows_until_it_commits() {
        let mut c = Composer::new(Motion::Full);
        let now = Instant::now();
        c.focus(now);

        c.send(
            InputEvent::Preedit {
                text: "にほ".to_owned(),
                cursor: Some((6, 6)),
            },
            now,
        );
        let shown = (
            c.field().edit().display_text().into_owned(),
            c.field().text().to_owned(),
        );
        let held = c.key(Key::Enter, NONE, now);
        c.send(InputEvent::Text("日本".to_owned()), now);

        assert_eq!(shown, ("にほ".to_owned(), String::new()));
        assert_eq!(held, Vec::new());
        assert_eq!(c.field().text(), "日本");
        assert!(!c.field().edit().is_composing());
    }

    #[test]
    fn test_the_field_grows_a_line_at_a_time_then_scrolls() {
        let mut c = Composer::new(Motion::Full);
        let look = *c.kit.look();
        let tokens = look.tokens;
        let one = c.field().rect().height;
        let long = format!("{} ", text::composer_example()).repeat(8);

        c.set_text(text::composer_example());
        let two = c.field().rect().height;
        c.set_text(&long);
        let most = c.field().rect().height;
        let line = TextField::line_height(c.field().layout.as_ref().expect("a layout"));

        assert_eq!(one, tokens.size.control.default);
        assert!(two > one, "{two} > {one}");
        assert!(
            (most - (5.0 * line + 2.0 * tokens.space.inset.xs)).abs() < 0.5,
            "{most}"
        );
        assert!(c.field().scrolls());
        assert!(c.field().scroll().y > 0.0, "the caret at the end shows");
    }

    #[test]
    fn test_a_click_puts_the_caret_and_a_double_click_selects_a_word() {
        let mut c = Composer::new(Motion::Full);
        let now = Instant::now();
        c.set_text("make this change");

        let at = c.spot(7);
        c.click(at, 1, now);
        let caret = c.field().edit().caret().index;
        let typing = c.kit.text_input();
        c.click(at, 2, now);

        assert_eq!(caret, 7);
        assert!(typing.is_some());
        assert_eq!(c.field().edit().selected_text(), "this");
    }

    #[test]
    fn test_the_caret_blinks_then_rests() {
        let c = Composer::new(Motion::Full);
        let look = *c.kit.look();
        let timing = &look.tokens.timing;
        let mut field = c.field().clone();
        let start = Instant::now();
        let focused = [Visual {
            focused: true,
            ..Visual::default()
        }];

        field.sync(&look, &focused, start);
        let on = field.caret_on(&look, start);
        let off = field.caret_on(&look, start + timing.caret_blink);
        let again = field.caret_on(&look, start + timing.caret_blink * 2);
        let resting = field.caret_on(&look, start + timing.caret_rest + timing.caret_blink);
        let next = field.deadline();

        assert!(on && !off && again && resting);
        assert_eq!(next, Some(start + timing.caret_blink));
    }

    #[test]
    fn test_the_caret_stays_still_without_motion() {
        let c = Composer::new(Motion::Reduced);
        let look = *c.kit.look();
        let mut field = c.field().clone();
        let start = Instant::now();
        let focused = [Visual {
            focused: true,
            ..Visual::default()
        }];

        field.sync(&look, &focused, start);

        assert!(field.caret_on(&look, start + look.tokens.timing.caret_blink));
        assert!(field.caret_on(&look, start + Duration::from_millis(1590)));
        assert_eq!(field.deadline(), None);
    }

    #[test]
    fn test_access_describes_the_runs_and_the_selection() {
        let mut c = Composer::new(Motion::Full);
        let now = Instant::now();
        c.set_text("one\ntwo");
        c.focus(now);

        let tree = c.kit.accessibility(1.0);
        let (field_id, field) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::MultilineTextInput)
            .expect("the field's node");
        let runs: Vec<&Node> = field
            .children()
            .iter()
            .filter_map(|id| tree.nodes.iter().find(|(node, _)| node == id))
            .map(|(_, node)| node)
            .collect();
        let selection = field.text_selection().expect("a selection");

        assert_eq!(field.value(), Some("one\ntwo"));
        assert_eq!(field.label(), Some("Your answer"));
        assert_eq!(tree.focus, *field_id);
        assert_eq!(
            runs.iter().map(|run| run.value()).collect::<Vec<_>>(),
            vec![Some("one\n"), Some("two")]
        );
        assert_eq!(runs[0].character_lengths(), &[1, 1, 1, 1]);
        assert_eq!(selection.focus.node, field.children()[1]);
        assert_eq!(selection.focus.character_index, 3);
    }

    #[test]
    fn test_assistive_requests_set_the_selection_and_the_value() {
        let mut c = Composer::new(Motion::Full);
        let now = Instant::now();
        c.set_text("make this change");
        let node = c
            .kit
            .accessibility(1.0)
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::MultilineTextInput)
            .map(|(id, node)| (*id, node.children()[0]))
            .expect("the field's node");
        let request = |action: Action, data: ActionData| ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: node.0,
            data: Some(data),
        };
        let select = request(
            Action::SetTextSelection,
            ActionData::SetTextSelection(TextSelection {
                anchor: TextPosition {
                    node: node.1,
                    character_index: 5,
                },
                focus: TextPosition {
                    node: node.1,
                    character_index: 9,
                },
            }),
        );

        c.kit.action(&select, &mut c.measure, now);
        let selected = c.field().edit().selected_text().to_owned();
        let set = request(Action::SetValue, ActionData::Value("done".into()));
        let changed = c.kit.action(&set, &mut c.measure, now);

        assert_eq!(selected, "this");
        assert_eq!(changed, vec![Event::Changed(c.field)]);
        assert_eq!(c.field().text(), "done");
    }

    #[test]
    fn test_copy_and_paste_go_through_the_kit_clipboard() {
        let mut c = Composer::new(Motion::Full);
        let now = Instant::now();
        let command = Modifiers { meta: true, ..NONE };
        c.set_text("abc");
        c.focus(now);

        c.key(Key::A, command, now);
        c.key(Key::C, command, now);
        c.key(Key::Right, NONE, now);
        c.key(Key::V, command, now);
        c.key(Key::Z, command, now);
        let undone = c.field().text().to_owned();

        assert_eq!(undone, "abc");
        c.key(
            Key::Z,
            Modifiers {
                shift: true,
                ..command
            },
            now,
        );
        assert_eq!(c.field().text(), "abcabc");
    }
}
