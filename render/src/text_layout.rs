use std::ops::Range;

use glyphon::{Buffer, LayoutRun};
use unicode_segmentation::UnicodeSegmentation;

use crate::{
    scene::{Point, Rect, Size},
    text::line_offset,
};

/// Which character a caret belongs with where one byte offset has two places on screen: the
/// end of a wrapped line and the start of the next, or the edge between a left-to-right and a
/// right-to-left run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Affinity {
    /// The character before the offset.
    Before,
    /// The character after it.
    #[default]
    After,
}

/// A caret in a text block: a byte offset into its text, on a grapheme boundary, and the
/// character it belongs with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Caret {
    /// The byte offset.
    pub index: usize,
    /// The character it belongs with.
    pub affinity: Affinity,
}

impl Caret {
    /// The caret at `index`, belonging with the character before it.
    #[must_use]
    pub const fn before(index: usize) -> Self {
        Self {
            index,
            affinity: Affinity::Before,
        }
    }

    /// The caret at `index`, belonging with the character after it.
    #[must_use]
    pub const fn after(index: usize) -> Self {
        Self {
            index,
            affinity: Affinity::After,
        }
    }
}

/// Which way an arrow moves the caret on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Side {
    /// Toward the left edge.
    Left,
    /// Toward the right edge.
    Right,
}

/// Where a caret draws: its line and its distance from the block's left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CaretSpot {
    /// The index of its line in [`TextLayout::lines`].
    pub line: usize,
    /// Its distance from the block's left, in logical px.
    pub x: f32,
}

/// One grapheme as laid out.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Cell {
    /// Its bytes in the block's text.
    pub range: Range<usize>,
    /// Its left edge, from the block's left, in logical px.
    pub x: f32,
    /// Its width, in logical px.
    pub width: f32,
    /// Whether it runs right to left.
    pub rtl: bool,
}

impl Cell {
    fn left_edge(&self) -> Caret {
        if self.rtl {
            Caret::before(self.range.end)
        } else {
            Caret::after(self.range.start)
        }
    }

    fn right_edge(&self) -> Caret {
        if self.rtl {
            Caret::after(self.range.start)
        } else {
            Caret::before(self.range.end)
        }
    }
}

/// One line on screen: a whole paragraph, or the part of one before it wraps.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct LayoutLine {
    /// Its top, from the block's top, in logical px.
    pub top: f32,
    /// Its height, in logical px.
    pub height: f32,
    /// Its baseline, from the block's top, in logical px.
    pub baseline: f32,
    /// Whether its paragraph runs right to left.
    pub rtl: bool,
    /// The bytes it holds: up to the next line's start, with the spaces dropped where it
    /// wraps, and without a line break.
    pub range: Range<usize>,
    /// Its graphemes, from left to right on screen.
    pub cells: Vec<Cell>,
    width: f32,
    empty_x: f32,
    paragraph: usize,
    paragraph_end: usize,
}

/// A place between two graphemes on a line, or at one of its ends, with the caret of the
/// grapheme on each side.
#[derive(Debug, Clone, Copy)]
struct Stop {
    x: f32,
    left: Option<Caret>,
    right: Option<Caret>,
}

impl Stop {
    fn caret(&self, prefer_left: bool) -> Caret {
        let (first, second) = if prefer_left {
            (self.left, self.right)
        } else {
            (self.right, self.left)
        };
        first.or(second).unwrap_or_default()
    }
}

impl LayoutLine {
    fn blank(height: f32, baseline: f32, empty_x: f32) -> Self {
        Self {
            top: 0.0,
            height,
            baseline,
            rtl: false,
            range: 0..0,
            cells: Vec::new(),
            width: 0.0,
            empty_x,
            paragraph: 0,
            paragraph_end: 0,
        }
    }

    fn from_run(buffer: &Buffer, run: &LayoutRun<'_>, empty_x: f32) -> Self {
        let offset = line_offset(buffer, run.line_i);
        let mut cells: Vec<Cell> = Vec::new();
        for glyph in run.glyphs {
            let cluster = &run.text[glyph.start..glyph.end];
            let shares = cluster_cells(
                cluster,
                offset + glyph.start,
                glyph.x,
                glyph.w,
                glyph.level.is_rtl(),
            );
            for share in shares {
                match cells
                    .iter_mut()
                    .rev()
                    .find(|cell| cell.range == share.range)
                {
                    Some(cell) => {
                        let right = (cell.x + cell.width).max(share.x + share.width);
                        cell.x = cell.x.min(share.x);
                        cell.width = right - cell.x;
                    }
                    None => cells.push(share),
                }
            }
        }
        cells.sort_by(|a, b| a.x.total_cmp(&b.x));
        let start = cells.iter().map(|cell| cell.range.start).min();
        let end = cells.iter().map(|cell| cell.range.end).max();
        Self {
            top: run.line_top,
            height: run.line_height,
            baseline: run.line_y,
            rtl: run.rtl,
            range: start.unwrap_or(offset)..end.unwrap_or(offset),
            cells,
            width: run.line_w,
            empty_x,
            paragraph: run.line_i,
            paragraph_end: offset + run.text.len(),
        }
    }

    fn stops(&self) -> Vec<Stop> {
        if self.cells.is_empty() {
            return vec![Stop {
                x: self.empty_x,
                left: Some(Caret::before(self.range.start)),
                right: Some(Caret::after(self.range.start)),
            }];
        }
        let mut stops: Vec<Stop> = (0..=self.cells.len())
            .map(|k| {
                let left = k.checked_sub(1).map(|i| &self.cells[i]);
                let right = self.cells.get(k);
                let x = match (left, right) {
                    (Some(cell), _) => cell.x + cell.width,
                    (None, Some(cell)) => cell.x,
                    (None, None) => self.empty_x,
                };
                Stop {
                    x,
                    left: left.map(Cell::right_edge),
                    right: right.map(Cell::left_edge),
                }
            })
            .collect();
        let shown_end = self.cells.iter().map(|cell| cell.range.end).max();
        if shown_end.is_some_and(|end| end < self.range.end) {
            let slot = if self.rtl {
                stops.first_mut().map(|stop| &mut stop.left)
            } else {
                stops.last_mut().map(|stop| &mut stop.right)
            };
            if let Some(slot) = slot {
                *slot = Some(Caret::before(self.range.end));
            }
        }
        stops
    }

    fn hit(&self, x: f32) -> Caret {
        let stops = self.stops();
        let Some(i) = self.cells.iter().position(|cell| x < cell.x + cell.width) else {
            return stops[stops.len() - 1].caret(true);
        };
        let cell = &self.cells[i];
        if x < cell.x + cell.width / 2.0 {
            stops[i].caret(false)
        } else {
            stops[i + 1].caret(true)
        }
    }
}

/// The graphemes of one glyph's cluster (a ligature holds several), each an equal share of
/// the glyph's width, the first on the right when it runs right to left.
fn cluster_cells(cluster: &str, start: usize, x: f32, width: f32, rtl: bool) -> Vec<Cell> {
    let graphemes: Vec<(usize, &str)> = cluster.grapheme_indices(true).collect();
    let count = graphemes.len().max(1);
    let share = width / count as f32;
    graphemes
        .into_iter()
        .enumerate()
        .map(|(i, (at, grapheme))| {
            let slot = if rtl { count - 1 - i } else { i };
            Cell {
                range: start + at..start + at + grapheme.len(),
                x: x + share * slot as f32,
                width: share,
                rtl,
            }
        })
        .collect()
}

/// What a layout is built with besides the shaped text.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Basis {
    pub(crate) len: usize,
    pub(crate) font_size: f32,
    pub(crate) line_height: f32,
    pub(crate) empty_x: f32,
}

/// A text block's lines and graphemes, in logical px from its top-left corner: where a click
/// lands, where the caret and the selection draw, and where the arrows move the caret.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLayout {
    lines: Vec<LayoutLine>,
    len: usize,
    font_size: f32,
}

impl TextLayout {
    pub(crate) fn new(buffer: Option<&Buffer>, basis: Basis) -> Self {
        let mut lines: Vec<LayoutLine> = buffer
            .map(|buffer| {
                buffer
                    .layout_runs()
                    .map(|run| LayoutLine::from_run(buffer, &run, basis.empty_x))
                    .collect()
            })
            .unwrap_or_default();
        let mut next: Option<(usize, usize)> = None;
        for line in lines.iter_mut().rev() {
            let end = match next {
                Some((paragraph, start)) if paragraph == line.paragraph => start,
                _ => line.paragraph_end,
            };
            line.range.end = line.range.end.max(end);
            next = Some((line.paragraph, line.range.start));
        }
        if lines.is_empty() {
            let baseline = (basis.line_height + basis.font_size) / 2.0;
            lines.push(LayoutLine::blank(
                basis.line_height,
                baseline,
                basis.empty_x,
            ));
        }
        Self {
            lines,
            len: basis.len,
            font_size: basis.font_size,
        }
    }

    /// Its lines, top to bottom; never empty.
    #[must_use]
    pub fn lines(&self) -> &[LayoutLine] {
        &self.lines
    }

    /// The length of the block's text, in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the block's text is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The size the text is drawn at, in logical px: the em the caret's height counts in.
    #[must_use]
    pub fn font_size(&self) -> f32 {
        self.font_size
    }

    /// Its widest line by the bottom of its last, in logical px.
    #[must_use]
    pub fn size(&self) -> Size {
        let bottom = self.lines.last().map_or(0.0, |line| line.top + line.height);
        let width = self
            .lines
            .iter()
            .fold(0.0, |width, line| line.width.max(width));
        Size::new(width, bottom)
    }

    /// The caret a click at `point` puts down: on the line at its height (the first above the
    /// text, the last below it), at the nearer edge of the grapheme under it.
    #[must_use]
    pub fn hit(&self, point: Point) -> Caret {
        self.line(self.line_at(point.y)).hit(point.x)
    }

    /// Where `caret` draws.
    #[must_use]
    pub fn caret_spot(&self, caret: Caret) -> CaretSpot {
        let (line, _, x) = self.locate(caret);
        CaretSpot { line, x }
    }

    /// Whether the paragraph `caret` is in runs right to left.
    #[must_use]
    pub fn is_rtl(&self, caret: Caret) -> bool {
        let (line, _, _) = self.locate(caret);
        self.line(line).rtl
    }

    /// The caret one grapheme toward `side` on screen. At a line's edge it goes on in reading
    /// order: to the end of the line before or the start of the line after.
    #[must_use]
    pub fn step(&self, caret: Caret, side: Side) -> Caret {
        let (line, mut at, _) = self.locate(caret);
        let line = self.line(line);
        let stops = line.stops();
        loop {
            let next = match side {
                Side::Left => at.checked_sub(1),
                Side::Right => (at + 1 < stops.len()).then_some(at + 1),
            };
            let Some(next) = next else { break };
            let target = stops[next].caret(side == Side::Right);
            if target.index != caret.index {
                return target;
            }
            at = next;
        }
        self.logical_step(caret, (side == Side::Left) != line.rtl)
    }

    /// The caret `lines` lines below `caret` (above when negative), nearest `x`; `None` past
    /// the first or the last line.
    #[must_use]
    pub fn vertical(&self, caret: Caret, lines: isize, x: f32) -> Option<Caret> {
        let (line, _, _) = self.locate(caret);
        let target = line
            .checked_add_signed(lines)
            .filter(|&target| target < self.lines.len())?;
        Some(self.line(target).hit(x))
    }

    /// The caret at the start of the line on screen that `caret` is on.
    #[must_use]
    pub fn line_start(&self, caret: Caret) -> Caret {
        let (line, _, _) = self.locate(caret);
        Caret::after(self.line(line).range.start)
    }

    /// The caret at the end of the line on screen that `caret` is on.
    #[must_use]
    pub fn line_end(&self, caret: Caret) -> Caret {
        let (line, _, _) = self.locate(caret);
        Caret::before(self.line(line).range.end)
    }

    /// The rectangles that cover the graphemes in `range`, as many on each line as the runs
    /// it crosses on screen, each its line's height.
    #[must_use]
    pub fn range_rects(&self, range: Range<usize>) -> Vec<Rect> {
        let mut rects = Vec::new();
        for line in &self.lines {
            let mut span: Option<(f32, f32)> = None;
            for cell in &line.cells {
                if cell.range.start >= range.start && cell.range.end <= range.end {
                    let right = cell.x + cell.width;
                    span = Some(span.map_or((cell.x, right), |(left, end)| {
                        (left.min(cell.x), end.max(right))
                    }));
                } else if let Some((left, right)) = span.take() {
                    rects.push(Rect::new(left, line.top, right - left, line.height));
                }
            }
            if let Some((left, right)) = span {
                rects.push(Rect::new(left, line.top, right - left, line.height));
            }
        }
        rects
    }

    fn line(&self, index: usize) -> &LayoutLine {
        &self.lines[index.min(self.lines.len() - 1)]
    }

    fn line_at(&self, y: f32) -> usize {
        self.lines
            .iter()
            .position(|line| y < line.top + line.height)
            .unwrap_or(self.lines.len() - 1)
    }

    /// The line, the stop and the x of `caret`: the stop with its exact caret, else one at its
    /// offset, else the one nearest its offset.
    fn locate(&self, caret: Caret) -> (usize, usize, f32) {
        let mut same_index = None;
        let mut nearest = (usize::MAX, (0, 0, 0.0));
        for (line_i, line) in self.lines.iter().enumerate() {
            for (k, stop) in line.stops().iter().enumerate() {
                for candidate in [stop.left, stop.right].into_iter().flatten() {
                    let found = (line_i, k, stop.x);
                    if candidate == caret {
                        return found;
                    }
                    if candidate.index == caret.index && same_index.is_none() {
                        same_index = Some(found);
                    }
                    let distance = candidate.index.abs_diff(caret.index);
                    if distance < nearest.0 {
                        nearest = (distance, found);
                    }
                }
            }
        }
        same_index.unwrap_or(nearest.1)
    }

    /// The caret one grapheme back or forward in the text, past line breaks.
    fn logical_step(&self, caret: Caret, backward: bool) -> Caret {
        let bounds = self.lines.iter().flat_map(|line| {
            let cells = line
                .cells
                .iter()
                .flat_map(|cell| [cell.range.start, cell.range.end]);
            [line.range.start, line.range.end].into_iter().chain(cells)
        });
        if backward {
            bounds
                .filter(|&bound| bound < caret.index)
                .max()
                .map_or(caret, Caret::before)
        } else {
            bounds
                .filter(|&bound| bound > caret.index)
                .min()
                .map_or(caret, Caret::after)
        }
    }
}

#[cfg(test)]
mod tests {
    use codehud_theme::{DesignId, Theme, Tokens, tokens};

    use super::*;
    use crate::{
        color::Color,
        text::{Align, MeasureText, TextBlock, TextMeasure, TextOptions},
    };

    fn lay_out(text: &str, width: Option<f32>) -> TextLayout {
        let tokens: &Tokens = tokens(Theme::Dark, DesignId::DEFAULT);
        let options = TextOptions::for_tokens(tokens, "en-US", false);
        let mut measure = TextMeasure::new(tokens, &options);
        measure.text_layout(
            &TextBlock {
                text: text.to_owned(),
                style: tokens.type_.body.md,
                color: Color::token(tokens.hud.plate.text),
                origin: Point::default(),
                width,
                align: Align::Start,
            },
            1.0,
        )
    }

    fn middle(line: &LayoutLine) -> f32 {
        line.top + line.height / 2.0
    }

    #[test]
    fn test_empty_text_keeps_one_line_with_its_caret_on_the_left() {
        let layout = lay_out("", None);

        assert_eq!(layout.lines().len(), 1);
        assert_eq!(
            layout.caret_spot(Caret::default()),
            CaretSpot { line: 0, x: 0.0 }
        );
        assert!(layout.lines()[0].height > 0.0);
    }

    #[test]
    fn test_a_click_lands_on_the_nearer_edge_of_a_letter() {
        let layout = lay_out("Allow", None);
        let line = &layout.lines()[0];
        let a = &line.cells[0];
        let y = middle(line);

        let near_start = layout.hit(Point::new(a.x + a.width * 0.25, y));
        let near_end = layout.hit(Point::new(a.x + a.width * 0.75, y));
        let before = layout.hit(Point::new(-20.0, y));
        let after = layout.hit(Point::new(line.cells[4].x + 50.0, y));
        let below = layout.hit(Point::new(a.x + a.width * 0.75, y + 100.0));

        assert_eq!(near_start.index, 0);
        assert_eq!(near_end.index, 1);
        assert_eq!(before.index, 0);
        assert_eq!(after.index, 5);
        assert_eq!(below.index, 1);
    }

    #[test]
    fn test_the_caret_moves_right_through_a_latin_word() {
        let layout = lay_out("Allow", None);

        let xs: Vec<f32> = (0..=5)
            .map(|index| layout.caret_spot(Caret::before(index)).x)
            .collect();
        let steps: Vec<usize> = std::iter::successors(Some(Caret::after(0)), |&caret| {
            let next = layout.step(caret, Side::Right);
            (next != caret).then_some(next)
        })
        .map(|caret| caret.index)
        .collect();

        assert!(xs.windows(2).all(|pair| pair[0] < pair[1]), "{xs:?}");
        assert_eq!(steps, vec![0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn test_a_persian_line_runs_right_to_left() {
        let text = "داشتن";
        let layout = lay_out(text, None);
        let start = layout.caret_spot(Caret::after(0)).x;
        let end = layout.caret_spot(Caret::before(text.len())).x;

        let left = layout.step(Caret::after(0), Side::Left);
        let right = layout.step(Caret::after(0), Side::Right);

        assert!(layout.lines()[0].rtl);
        assert!(layout.is_rtl(Caret::after(0)));
        assert!(start > end, "start {start}, end {end}");
        assert_eq!(left.index, "د".len());
        assert_eq!(right, Caret::after(0));
    }

    #[test]
    fn test_the_arrows_move_on_screen_across_a_mixed_line() {
        let text = "ab جد";
        let layout = lay_out(text, None);
        let end = Caret::before(text.len());
        let after_space = Caret::before(3);

        let mut caret = after_space;
        let mut walk = vec![layout.caret_spot(caret).x];
        for _ in 0..2 {
            caret = layout.step(caret, Side::Right);
            walk.push(layout.caret_spot(caret).x);
        }
        let back = layout.step(caret, Side::Left);

        assert!(!layout.lines()[0].rtl);
        assert_eq!(layout.caret_spot(end).x, layout.caret_spot(after_space).x);
        assert!(walk.windows(2).all(|pair| pair[0] < pair[1]), "{walk:?}");
        assert_eq!(caret, Caret::after(3));
        assert_eq!(back.index, "ab ج".len());
    }

    #[test]
    fn test_lam_alef_gives_each_letter_a_cell_from_the_right() {
        let layout = lay_out("لا", None);
        let cells = &layout.lines()[0].cells;

        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0].range, 2..4);
        assert_eq!(cells[1].range, 0..2);
    }

    #[test]
    fn test_a_ligature_shares_its_width_among_its_graphemes() {
        let ltr = cluster_cells("ffi", 4, 10.0, 9.0, false);
        let rtl = cluster_cells("لا", 0, 10.0, 8.0, true);

        let ltr: Vec<(Range<usize>, f32)> = ltr.into_iter().map(|c| (c.range, c.x)).collect();
        let rtl: Vec<(Range<usize>, f32)> = rtl.into_iter().map(|c| (c.range, c.x)).collect();

        assert_eq!(ltr, vec![(4..5, 10.0), (5..6, 13.0), (6..7, 16.0)]);
        assert_eq!(rtl, vec![(0..2, 14.0), (2..4, 10.0)]);
    }

    #[test]
    fn test_a_wrapped_line_keeps_the_caret_where_its_affinity_says() {
        let text = "Make this change";
        let whole = lay_out(text, None).size().width;
        let layout = lay_out(text, Some(whole * 0.75));
        let wrap = layout.lines()[1].range.start;

        let end_of_first = layout.caret_spot(Caret::before(wrap));
        let start_of_second = layout.caret_spot(Caret::after(wrap));
        let right = layout.step(Caret::before(wrap), Side::Right);
        let left = layout.step(Caret::after(wrap), Side::Left);

        assert_eq!(layout.lines().len(), 2);
        assert_eq!(end_of_first.line, 0);
        assert_eq!(end_of_first.x, layout.caret_spot(Caret::before(wrap - 1)).x);
        assert_eq!(start_of_second, CaretSpot { line: 1, x: 0.0 });
        assert_eq!(right.index, wrap + 1);
        assert_eq!(left.index, wrap - 1);
        assert_eq!(
            layout.line_start(Caret::after(wrap + 2)),
            Caret::after(wrap)
        );
        assert_eq!(layout.line_end(Caret::after(2)), Caret::before(wrap));
    }

    #[test]
    fn test_vertical_moves_keep_the_column_and_stop_at_the_edges() {
        let text = "Make this change";
        let whole = lay_out(text, None).size().width;
        let layout = lay_out(text, Some(whole * 0.75));
        let caret = Caret::after(2);
        let x = layout.caret_spot(caret).x;

        let down = layout.vertical(caret, 1, x).expect("a second line");
        let up = layout.vertical(down, -1, x);

        assert_eq!(layout.caret_spot(down).line, 1);
        assert!((layout.caret_spot(down).x - x).abs() < layout.font_size());
        assert_eq!(up, Some(caret));
        assert_eq!(layout.vertical(caret, -1, x), None);
        assert_eq!(layout.vertical(down, 1, x), None);
    }

    #[test]
    fn test_a_trailing_line_break_opens_an_empty_last_line() {
        let layout = lay_out("ab\n", None);

        assert_eq!(layout.lines().len(), 2);
        assert_eq!(
            layout.caret_spot(Caret::after(3)),
            CaretSpot { line: 1, x: 0.0 }
        );
        assert_eq!(layout.step(Caret::after(3), Side::Left), Caret::before(2));
        assert_eq!(layout.step(Caret::before(2), Side::Right), Caret::after(3));
    }

    #[test]
    fn test_range_rects_cover_the_selected_letters() {
        let layout = lay_out("Make this change", None);
        let cells = &layout.lines()[0].cells;

        let rects = layout.range_rects(5..9);

        assert_eq!(rects.len(), 1);
        assert!((rects[0].x - cells[5].x).abs() < 1e-4);
        assert!((rects[0].x + rects[0].width - (cells[8].x + cells[8].width)).abs() < 1e-4);
        assert!(layout.range_rects(5..5).is_empty());
    }

    #[test]
    fn test_range_rects_split_where_a_mixed_line_reorders() {
        let layout = lay_out("ab جد", None);

        let rects = layout.range_rects(1..5);

        assert_eq!(rects.len(), 2, "{rects:?}");
    }
}
