use std::{borrow::Cow, ops::Range};

use codehud_render::{Caret, Side, TextLayout};
use unicode_segmentation::UnicodeSegmentation;

/// The system clipboard's text. Each system brings its own; tests use [`MemoryClipboard`].
pub trait Clipboard {
    /// The text on the clipboard, if it holds any.
    fn read_text(&mut self) -> Option<String>;

    /// Puts `text` on the clipboard.
    fn write_text(&mut self, text: &str);
}

/// A clipboard kept in memory, for tests and for systems with none of their own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryClipboard {
    text: Option<String>,
}

impl Clipboard for MemoryClipboard {
    fn read_text(&mut self) -> Option<String> {
        self.text.clone()
    }

    fn write_text(&mut self, text: &str) {
        self.text = Some(text.to_owned());
    }
}

/// Whether a field keeps its text on one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Lines {
    /// One line: line breaks typed or pasted become spaces.
    Single,
    /// Many lines, broken where the person asks (Shift+Return in the composer, D106).
    Multi,
}

/// Where a caret move goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Movement {
    /// One grapheme toward a side on screen (the arrows); with a selection and no Shift, to
    /// the selection's edge on that side.
    Grapheme(Side),
    /// One word toward a side, in the reading order of the caret's line: back to the start of
    /// a word, forward to the end of one (Option+arrow on macOS, Control+arrow on Linux).
    Word(Side),
    /// As [`Self::Word`], but forward to the start of the next word (Control+arrow on
    /// Windows).
    WordStart(Side),
    /// The start of the line on screen.
    LineStart,
    /// The end of the line on screen.
    LineEnd,
    /// The line's edge toward a side on screen: its end on that side in a right-to-left line
    /// (Command+arrow on macOS).
    LineEdge(Side),
    /// One line up, keeping the column; from the first line, to the start of the text.
    Up,
    /// One line down, keeping the column; from the last line, to the end of the text.
    Down,
    /// The start of the text.
    TextStart,
    /// The end of the text.
    TextEnd,
}

/// How far a deletion reaches from the caret when nothing is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Reach {
    /// One grapheme (Backspace, Delete).
    Grapheme,
    /// To the start of the word before or the end of the word after (Option+Backspace on
    /// macOS, Control+Backspace elsewhere).
    Word,
    /// To the start or the end of the line on screen (Command+Backspace on macOS).
    Line,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Selection {
    anchor: usize,
    caret: Caret,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    at: usize,
    removed: String,
    inserted: String,
    before: Selection,
    after: Selection,
}

/// What kind of edit a change was: typing and single-grapheme deletions in a row undo
/// together, everything else alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Typing,
    DeleteBack,
    DeleteForward,
    Other,
}

#[derive(Debug, Clone, Default)]
struct History {
    undo: Vec<Vec<Change>>,
    redo: Vec<Vec<Change>>,
    open: Option<Kind>,
}

impl History {
    fn record(&mut self, change: Change, kind: Kind) {
        self.redo.clear();
        match self.undo.last_mut() {
            Some(group) if kind != Kind::Other && self.open == Some(kind) => group.push(change),
            _ => self.undo.push(vec![change]),
        }
        self.open = (kind != Kind::Other).then_some(kind);
    }

    fn seal(&mut self) {
        self.open = None;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Preedit {
    text: String,
    cursor: Option<Range<usize>>,
}

/// The text of an editable field with its selection, the text an input method is composing,
/// and its undo history. The arrows and line moves ask the field's [`TextLayout`]; the rest
/// works on the text alone. Offsets are bytes on grapheme boundaries.
#[derive(Debug, Clone)]
pub struct TextEdit {
    text: String,
    lines: Lines,
    selection: Selection,
    goal_x: Option<f32>,
    preedit: Option<Preedit>,
    history: History,
}

impl TextEdit {
    /// An empty field.
    #[must_use]
    pub fn new(lines: Lines) -> Self {
        Self {
            text: String::new(),
            lines,
            selection: Selection {
                anchor: 0,
                caret: Caret::default(),
            },
            goal_x: None,
            preedit: None,
            history: History::default(),
        }
    }

    /// The text, without what an input method is composing.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether it keeps its text on one line.
    #[must_use]
    pub fn lines(&self) -> Lines {
        self.lines
    }

    /// Replaces the text, with the caret at its end, no composition and no history.
    pub fn set_text(&mut self, text: &str) {
        self.text = self.clean(text).into_owned();
        let end = self.text.len();
        self.selection = Selection {
            anchor: end,
            caret: Caret::before(end),
        };
        self.goal_x = None;
        self.preedit = None;
        self.history = History::default();
    }

    /// The caret: the moving end of the selection.
    #[must_use]
    pub fn caret(&self) -> Caret {
        self.selection.caret
    }

    /// The selection's fixed end, where it started.
    #[must_use]
    pub fn anchor(&self) -> usize {
        self.selection.anchor
    }

    /// The selected bytes, empty when only the caret shows.
    #[must_use]
    pub fn selection(&self) -> Range<usize> {
        let (anchor, caret) = (self.selection.anchor, self.selection.caret.index);
        anchor.min(caret)..anchor.max(caret)
    }

    /// The selected text.
    #[must_use]
    pub fn selected_text(&self) -> &str {
        &self.text[self.selection()]
    }

    /// Selects from `anchor` to `caret`, each moved back to a grapheme boundary (a drag, or
    /// an assistive technology setting the selection).
    pub fn select(&mut self, anchor: usize, caret: Caret) {
        let anchor = floor_grapheme(&self.text, anchor);
        let caret = Caret {
            index: floor_grapheme(&self.text, caret.index),
            ..caret
        };
        self.set_selection(anchor, caret);
    }

    /// Selects all the text.
    pub fn select_all(&mut self) {
        self.set_selection(0, Caret::before(self.text.len()));
    }

    /// Selects the word, or the run of spaces or the mark, at `index` (a double click).
    pub fn select_word(&mut self, index: usize) {
        let segment = self
            .text
            .split_word_bound_indices()
            .find(|(start, word)| index < start + word.len())
            .or_else(|| self.text.split_word_bound_indices().next_back());
        if let Some((start, word)) = segment {
            self.set_selection(start, Caret::before(start + word.len()));
        }
    }

    /// Selects the paragraph at `index`, without its line break (a triple click).
    pub fn select_paragraph(&mut self, index: usize) {
        let index = floor_grapheme(&self.text, index);
        let start = self.text[..index].rfind('\n').map_or(0, |at| at + 1);
        let end = self.text[index..]
            .find('\n')
            .map_or(self.text.len(), |at| index + at);
        self.set_selection(start, Caret::before(end));
    }

    /// Moves the caret, carrying the selection's moving end when `extend` (Shift) and
    /// collapsing it otherwise. `layout` is the field's current text laid out. Nothing moves
    /// while an input method is composing: it takes those keys itself.
    pub fn move_caret(&mut self, movement: Movement, extend: bool, layout: &TextLayout) {
        if self.is_composing() {
            return;
        }
        let caret = self.selection.caret;
        let selection = self.selection();
        let len = self.text.len();
        let mut goal_x = None;
        let target = match movement {
            Movement::Grapheme(side) if !extend && !selection.is_empty() => {
                if (side == Side::Left) != layout.is_rtl(caret) {
                    Caret::after(selection.start)
                } else {
                    Caret::before(selection.end)
                }
            }
            Movement::Grapheme(side) => layout.step(caret, side),
            Movement::Word(side) | Movement::WordStart(side) => {
                if (side == Side::Left) != layout.is_rtl(caret) {
                    Caret::after(word_start_before(&self.text, caret.index))
                } else if matches!(movement, Movement::Word(_)) {
                    Caret::before(word_end_after(&self.text, caret.index))
                } else {
                    Caret::after(word_start_after(&self.text, caret.index))
                }
            }
            Movement::LineStart => layout.line_start(caret),
            Movement::LineEnd => layout.line_end(caret),
            Movement::LineEdge(side) if (side == Side::Left) != layout.is_rtl(caret) => {
                layout.line_start(caret)
            }
            Movement::LineEdge(_) => layout.line_end(caret),
            Movement::Up | Movement::Down => {
                let x = self.goal_x.unwrap_or_else(|| layout.caret_spot(caret).x);
                goal_x = Some(x);
                let (lines, edge) = if movement == Movement::Up {
                    (-1, Caret::after(0))
                } else {
                    (1, Caret::before(len))
                };
                layout.vertical(caret, lines, x).unwrap_or(edge)
            }
            Movement::TextStart => Caret::after(0),
            Movement::TextEnd => Caret::before(len),
        };
        let target = Caret {
            index: floor_grapheme(&self.text, target.index),
            ..target
        };
        let anchor = if extend {
            self.selection.anchor
        } else {
            target.index
        };
        self.set_selection(anchor, target);
        self.goal_x = goal_x;
    }

    /// Types `text` over the selection; whether the text changed. Typing in a row undoes as
    /// one step.
    pub fn insert(&mut self, text: &str) -> bool {
        let text = self.clean(text);
        if text.is_empty() {
            return false;
        }
        self.replace(self.selection(), &text, Kind::Typing)
    }

    /// Breaks the line at the caret in a many-line field; whether the text changed.
    pub fn new_line(&mut self) -> bool {
        match self.lines {
            Lines::Single => false,
            Lines::Multi => self.replace(self.selection(), "\n", Kind::Other),
        }
    }

    /// Deletes the selection, or back from the caret as far as `reach`; whether the text
    /// changed. `layout` is the field's current text laid out, for [`Reach::Line`].
    pub fn delete_back(&mut self, reach: Reach, layout: &TextLayout) -> bool {
        let selection = self.selection();
        if !selection.is_empty() {
            return self.replace(selection, "", Kind::Other);
        }
        let caret = self.selection.caret.index;
        let start = match reach {
            Reach::Grapheme => previous_grapheme(&self.text, caret),
            Reach::Word => word_start_before(&self.text, caret),
            Reach::Line => {
                let start = layout.line_start(self.selection.caret).index.min(caret);
                if start == caret {
                    previous_grapheme(&self.text, caret)
                } else {
                    start
                }
            }
        };
        let kind = if reach == Reach::Grapheme {
            Kind::DeleteBack
        } else {
            Kind::Other
        };
        self.replace(start..caret, "", kind)
    }

    /// Deletes the selection, or forward from the caret as far as `reach`; whether the text
    /// changed. `layout` is the field's current text laid out, for [`Reach::Line`].
    pub fn delete_forward(&mut self, reach: Reach, layout: &TextLayout) -> bool {
        let selection = self.selection();
        if !selection.is_empty() {
            return self.replace(selection, "", Kind::Other);
        }
        let caret = self.selection.caret.index;
        let end = match reach {
            Reach::Grapheme => next_grapheme(&self.text, caret),
            Reach::Word => word_end_after(&self.text, caret),
            Reach::Line => {
                let end = layout
                    .line_end(self.selection.caret)
                    .index
                    .clamp(caret, self.text.len());
                if end == caret {
                    next_grapheme(&self.text, caret)
                } else {
                    end
                }
            }
        };
        let kind = if reach == Reach::Grapheme {
            Kind::DeleteForward
        } else {
            Kind::Other
        };
        self.replace(caret..end, "", kind)
    }

    /// Takes back the last step; whether there was one. Nothing while composing.
    pub fn undo(&mut self) -> bool {
        if self.is_composing() {
            return false;
        }
        let Some(group) = self.history.undo.pop() else {
            return false;
        };
        for change in group.iter().rev() {
            self.text.replace_range(
                change.at..change.at + change.inserted.len(),
                &change.removed,
            );
        }
        if let Some(first) = group.first() {
            self.selection = first.before;
        }
        self.goal_x = None;
        self.history.redo.push(group);
        self.history.seal();
        true
    }

    /// Makes the last step taken back again; whether there was one. Nothing while composing.
    pub fn redo(&mut self) -> bool {
        if self.is_composing() {
            return false;
        }
        let Some(group) = self.history.redo.pop() else {
            return false;
        };
        for change in &group {
            self.text.replace_range(
                change.at..change.at + change.removed.len(),
                &change.inserted,
            );
        }
        if let Some(last) = group.last() {
            self.selection = last.after;
        }
        self.goal_x = None;
        self.history.undo.push(group);
        self.history.seal();
        true
    }

    /// Puts the selected text on `clipboard`; whether anything was selected.
    pub fn copy(&self, clipboard: &mut dyn Clipboard) -> bool {
        let selection = self.selection();
        if selection.is_empty() || self.is_composing() {
            return false;
        }
        clipboard.write_text(&self.text[selection]);
        true
    }

    /// Moves the selected text to `clipboard`; whether the text changed.
    pub fn cut(&mut self, clipboard: &mut dyn Clipboard) -> bool {
        self.copy(clipboard) && self.replace(self.selection(), "", Kind::Other)
    }

    /// Puts the clipboard's text over the selection; whether the text changed.
    pub fn paste(&mut self, clipboard: &mut dyn Clipboard) -> bool {
        if self.is_composing() {
            return false;
        }
        let Some(text) = clipboard.read_text() else {
            return false;
        };
        self.replace_selection(&text)
    }

    /// Puts `text` over the selection in a step of its own (an assistive technology
    /// replacing it); whether the text changed. Nothing while composing.
    pub fn replace_selection(&mut self, text: &str) -> bool {
        let text = self.clean(text);
        if text.is_empty() || self.is_composing() {
            return false;
        }
        self.replace(self.selection(), &text, Kind::Other)
    }

    /// Replaces all the text in a step of its own (an assistive technology setting the
    /// value), with the caret at its end; whether the text changed. Nothing while composing.
    pub fn replace_all(&mut self, text: &str) -> bool {
        let text = self.clean(text);
        if text == self.text || self.is_composing() {
            return false;
        }
        self.replace(0..self.text.len(), &text, Kind::Other)
    }

    /// Shows what an input method is composing at the caret: `text`, with `cursor` the byte
    /// range the input method selects in it (its caret when empty, the part being converted
    /// otherwise). Empty `text` ends the composition. The first composition over a selection
    /// deletes it, in the step the committed text undoes with.
    pub fn set_preedit(&mut self, text: &str, cursor: Option<Range<usize>>) {
        if text.is_empty() {
            self.preedit = None;
            return;
        }
        let selection = self.selection();
        if self.preedit.is_none() && !selection.is_empty() {
            self.history.seal();
            self.replace(selection, "", Kind::Typing);
        }
        let cursor = cursor.filter(|cursor| {
            cursor.start <= cursor.end
                && text.is_char_boundary(cursor.start)
                && text.is_char_boundary(cursor.end)
        });
        self.preedit = Some(Preedit {
            text: text.to_owned(),
            cursor,
        });
    }

    /// Ends the composition with `text` typed at the caret; whether the text changed.
    pub fn commit(&mut self, text: &str) -> bool {
        self.preedit = None;
        self.insert(text)
    }

    /// Whether an input method is composing.
    #[must_use]
    pub fn is_composing(&self) -> bool {
        self.preedit.is_some()
    }

    /// The text the field draws: the text with the composition at the caret.
    #[must_use]
    pub fn display_text(&self) -> Cow<'_, str> {
        let Some(preedit) = &self.preedit else {
            return Cow::Borrowed(&self.text);
        };
        let at = self.selection.caret.index;
        let mut text = String::with_capacity(self.text.len() + preedit.text.len());
        text.push_str(&self.text[..at]);
        text.push_str(&preedit.text);
        text.push_str(&self.text[at..]);
        Cow::Owned(text)
    }

    /// The caret in [`Self::display_text`]: at the input method's caret while composing, and
    /// after the composition while a part of it is being converted.
    #[must_use]
    pub fn display_caret(&self) -> Caret {
        match &self.preedit {
            Some(preedit) => {
                let within = preedit
                    .cursor
                    .as_ref()
                    .filter(|cursor| cursor.is_empty())
                    .map_or(preedit.text.len(), |cursor| cursor.start);
                Caret::before(self.selection.caret.index + within)
            }
            None => self.selection.caret,
        }
    }

    /// The selection in [`Self::display_text`]; empty while composing.
    #[must_use]
    pub fn display_selection(&self) -> Range<usize> {
        if self.is_composing() {
            let at = self.selection.caret.index;
            return at..at;
        }
        self.selection()
    }

    /// The text being composed, in [`Self::display_text`] (the thin underline, D103).
    #[must_use]
    pub fn composition(&self) -> Option<Range<usize>> {
        let preedit = self.preedit.as_ref()?;
        let at = self.selection.caret.index;
        Some(at..at + preedit.text.len())
    }

    /// The part being converted, in [`Self::display_text`] (the thick underline, D103).
    #[must_use]
    pub fn converting(&self) -> Option<Range<usize>> {
        let preedit = self.preedit.as_ref()?;
        let cursor = preedit
            .cursor
            .as_ref()
            .filter(|cursor| !cursor.is_empty())?;
        let at = self.selection.caret.index;
        Some(at + cursor.start..at + cursor.end)
    }

    fn set_selection(&mut self, anchor: usize, caret: Caret) {
        self.selection = Selection { anchor, caret };
        self.goal_x = None;
        self.history.seal();
    }

    fn replace(&mut self, range: Range<usize>, inserted: &str, kind: Kind) -> bool {
        if range.is_empty() && inserted.is_empty() {
            return false;
        }
        let before = self.selection;
        let removed = self.text[range.clone()].to_owned();
        self.text.replace_range(range.clone(), inserted);
        let end = range.start + inserted.len();
        let caret = if inserted.is_empty() {
            Caret::after(end)
        } else {
            Caret::before(end)
        };
        self.selection = Selection { anchor: end, caret };
        self.goal_x = None;
        let change = Change {
            at: range.start,
            removed,
            inserted: inserted.to_owned(),
            before,
            after: self.selection,
        };
        self.history.record(change, kind);
        true
    }

    fn clean<'t>(&self, text: &'t str) -> Cow<'t, str> {
        if !text.contains(['\r', '\n']) {
            return Cow::Borrowed(text);
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        match self.lines {
            Lines::Single => Cow::Owned(text.replace('\n', " ")),
            Lines::Multi => Cow::Owned(text),
        }
    }
}

fn floor_grapheme(text: &str, index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    text.grapheme_indices(true)
        .map(|(at, _)| at)
        .take_while(|&at| at <= index)
        .last()
        .unwrap_or(0)
}

fn previous_grapheme(text: &str, index: usize) -> usize {
    text[..index]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(at, _)| at)
}

fn next_grapheme(text: &str, index: usize) -> usize {
    text[index..]
        .graphemes(true)
        .next()
        .map_or(index, |grapheme| index + grapheme.len())
}

fn word_start_before(text: &str, index: usize) -> usize {
    text.unicode_word_indices()
        .rev()
        .map(|(at, _)| at)
        .find(|&at| at < index)
        .unwrap_or(0)
}

fn word_end_after(text: &str, index: usize) -> usize {
    text.unicode_word_indices()
        .map(|(at, word)| at + word.len())
        .find(|&end| end > index)
        .unwrap_or(text.len())
}

fn word_start_after(text: &str, index: usize) -> usize {
    text.unicode_word_indices()
        .map(|(at, _)| at)
        .find(|&at| at > index)
        .unwrap_or(text.len())
}

#[cfg(test)]
mod tests {
    use codehud_core::theme::{DesignId, Theme, tokens};
    use codehud_render::{Align, Color, MeasureText, Point, TextBlock, TextMeasure, TextOptions};

    use super::*;

    struct Layouts {
        measure: TextMeasure,
        width: Option<f32>,
    }

    impl Layouts {
        fn new(width: Option<f32>) -> Self {
            let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
            let options = TextOptions::for_tokens(tokens, "en-US", false);
            Self {
                measure: TextMeasure::new(tokens, &options),
                width,
            }
        }

        fn of(&mut self, edit: &TextEdit) -> TextLayout {
            let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
            self.measure.text_layout(
                &TextBlock {
                    text: edit.display_text().into_owned(),
                    style: tokens.type_.body.md,
                    color: Color::token(tokens.hud.plate.text),
                    origin: Point::default(),
                    width: self.width,
                    align: Align::Start,
                },
                1.0,
            )
        }
    }

    fn from_code_points(points: &[u32]) -> String {
        points
            .iter()
            .filter_map(|&point| char::from_u32(point))
            .collect()
    }

    fn field(text: &str) -> TextEdit {
        let mut edit = TextEdit::new(Lines::Multi);
        edit.set_text(text);
        edit
    }

    #[test]
    fn test_typing_in_a_row_undoes_as_one_step() {
        let mut edit = TextEdit::new(Lines::Multi);

        for letter in ["h", "i", " ", "t", "o"] {
            edit.insert(letter);
        }
        let typed = edit.text().to_owned();
        let undone = edit.undo();
        let after_undo = edit.text().to_owned();
        edit.redo();

        assert_eq!(typed, "hi to");
        assert!(undone);
        assert_eq!(after_undo, "");
        assert_eq!(edit.text(), "hi to");
        assert_eq!(edit.caret(), Caret::before(5));
    }

    #[test]
    fn test_a_move_ends_the_typing_step() {
        let mut layouts = Layouts::new(None);
        let mut edit = TextEdit::new(Lines::Multi);

        edit.insert("a");
        edit.insert("b");
        edit.move_caret(Movement::TextStart, false, &layouts.of(&edit));
        edit.insert("c");
        edit.undo();
        let first = edit.text().to_owned();
        edit.undo();

        assert_eq!(first, "ab");
        assert_eq!(edit.text(), "");
        assert!(!edit.undo());
    }

    #[test]
    fn test_backspace_removes_one_grapheme() {
        let layouts = &mut Layouts::new(None);
        let thumbs = from_code_points(&[0x1F44D, 0x1F3FD]);
        let mut edit = field(&format!("ok{thumbs}"));

        let deleted = edit.delete_back(Reach::Grapheme, &layouts.of(&edit));

        assert!(deleted);
        assert_eq!(edit.text(), "ok");
    }

    #[test]
    fn test_delete_removes_the_grapheme_after_the_caret() {
        let layouts = &mut Layouts::new(None);
        let accented = from_code_points(&[0x65, 0x301, 0x78]);
        let mut edit = field(&accented);
        edit.select(0, Caret::after(0));

        edit.delete_forward(Reach::Grapheme, &layouts.of(&edit));

        assert_eq!(edit.text(), "x");
    }

    #[test]
    fn test_backspaces_in_a_row_undo_together() {
        let layouts = &mut Layouts::new(None);
        let mut edit = field("abc");

        for _ in 0..3 {
            let layout = layouts.of(&edit);
            edit.delete_back(Reach::Grapheme, &layout);
        }
        let emptied = edit.text().to_owned();
        edit.undo();

        assert_eq!(emptied, "");
        assert_eq!(edit.text(), "abc");
        assert!(!edit.undo());
    }

    #[test]
    fn test_word_deletion_keeps_a_persian_word_with_a_zwnj_whole() {
        let layouts = &mut Layouts::new(None);
        let word = from_code_points(&[0x645, 0x6CC, 0x200C, 0x62E, 0x648, 0x627, 0x647, 0x645]);
        let mut edit = field(&format!("I said {word}"));

        edit.delete_back(Reach::Word, &layouts.of(&edit));

        assert_eq!(edit.text(), "I said ");
    }

    #[test]
    fn test_word_moves_follow_the_reading_order() {
        let mut layouts = Layouts::new(None);
        let mut edit = field("make this change");

        edit.move_caret(Movement::Word(Side::Left), false, &layouts.of(&edit));
        let back = edit.caret().index;
        edit.move_caret(Movement::TextStart, false, &layouts.of(&edit));
        edit.move_caret(Movement::Word(Side::Right), false, &layouts.of(&edit));
        let forward = edit.caret().index;
        edit.move_caret(Movement::TextStart, false, &layouts.of(&edit));
        edit.move_caret(Movement::WordStart(Side::Right), false, &layouts.of(&edit));
        let next_start = edit.caret().index;

        let mut persian = field("سلام دنیا");
        persian.move_caret(Movement::TextStart, false, &layouts.of(&persian));
        persian.move_caret(Movement::Word(Side::Left), false, &layouts.of(&persian));

        assert_eq!((back, forward, next_start), (10, 4, 5));
        assert_eq!(persian.caret().index, "سلام".len());
    }

    #[test]
    fn test_typing_over_a_selection_replaces_it_in_one_step() {
        let mut edit = field("make this change");
        edit.select(5, Caret::before(9));

        edit.insert("that");
        let replaced = edit.text().to_owned();
        edit.undo();

        assert_eq!(replaced, "make that change");
        assert_eq!(edit.text(), "make this change");
        assert_eq!(edit.selection(), 5..9);
    }

    #[test]
    fn test_the_arrows_collapse_a_selection_to_their_side() {
        let mut layouts = Layouts::new(None);
        let mut edit = field("make this change");

        edit.select(5, Caret::before(9));
        edit.move_caret(Movement::Grapheme(Side::Left), false, &layouts.of(&edit));
        let left = edit.selection();
        edit.select(9, Caret::after(5));
        edit.move_caret(Movement::Grapheme(Side::Right), false, &layouts.of(&edit));

        assert_eq!(left, 5..5);
        assert_eq!(edit.selection(), 9..9);
    }

    #[test]
    fn test_shift_arrows_extend_the_selection() {
        let mut layouts = Layouts::new(None);
        let mut edit = field("make");
        edit.move_caret(Movement::TextStart, false, &layouts.of(&edit));

        for _ in 0..2 {
            let layout = layouts.of(&edit);
            edit.move_caret(Movement::Grapheme(Side::Right), true, &layout);
        }

        assert_eq!(edit.selection(), 0..2);
        assert_eq!(edit.selected_text(), "ma");
    }

    #[test]
    fn test_up_and_down_keep_the_column_and_end_at_the_text_edges() {
        let text = "make this change";
        let whole = Layouts::new(None).of(&field(text)).size().width;
        let mut layouts = Layouts::new(Some(whole * 0.75));
        let mut edit = field(text);

        edit.move_caret(Movement::Up, false, &layouts.of(&edit));
        let up = edit.caret();
        edit.move_caret(Movement::Down, false, &layouts.of(&edit));
        let back = edit.caret().index;
        edit.move_caret(Movement::Up, false, &layouts.of(&edit));
        edit.move_caret(Movement::Up, false, &layouts.of(&edit));
        let start = edit.caret().index;

        assert_eq!(layouts.of(&edit).lines().len(), 2);
        assert_eq!(layouts.of(&edit).caret_spot(up).line, 0);
        assert_eq!(back, text.len());
        assert_eq!(start, 0);
    }

    #[test]
    fn test_clicks_select_a_word_and_a_paragraph() {
        let mut edit = field("one two\nthree");

        edit.select_word(5);
        let word = edit.selected_text().to_owned();
        edit.select_paragraph(9);

        assert_eq!(word, "two");
        assert_eq!(edit.selected_text(), "three");
    }

    #[test]
    fn test_copy_cut_and_paste_go_through_the_clipboard() {
        let mut clipboard = MemoryClipboard::default();
        let mut edit = field("make this change");

        let nothing = edit.copy(&mut clipboard);
        edit.select(5, Caret::before(9));
        edit.copy(&mut clipboard);
        let copied = clipboard.read_text();
        edit.cut(&mut clipboard);
        let cut = edit.text().to_owned();
        edit.select(cut.len(), Caret::before(cut.len()));
        edit.paste(&mut clipboard);

        assert!(!nothing);
        assert_eq!(copied.as_deref(), Some("this"));
        assert_eq!(cut, "make  change");
        assert_eq!(edit.text(), "make  changethis");
    }

    #[test]
    fn test_a_single_line_field_turns_line_breaks_into_spaces() {
        let mut clipboard = MemoryClipboard::default();
        clipboard.write_text("a\r\nb\nc");
        let mut edit = TextEdit::new(Lines::Single);

        edit.paste(&mut clipboard);
        let broke = edit.new_line();

        assert_eq!(edit.text(), "a b c");
        assert!(!broke);
    }

    #[test]
    fn test_a_many_line_field_breaks_the_line_at_the_caret() {
        let mut edit = field("ab");
        edit.select(1, Caret::after(1));

        edit.new_line();

        assert_eq!(edit.text(), "a\nb");
        assert_eq!(edit.caret(), Caret::before(2));
    }

    #[test]
    fn test_a_composition_shows_at_the_caret_until_it_is_committed() {
        let mut edit = field("ab");
        edit.select(1, Caret::after(1));

        edit.set_preedit("にほ", Some(6..6));
        let typing = (
            edit.display_text().into_owned(),
            edit.composition(),
            edit.converting(),
            edit.display_caret(),
        );
        edit.set_preedit("日本", Some(0..6));
        let converting = edit.converting();
        edit.commit("日本");

        assert_eq!(typing.0, "aにほb");
        assert_eq!(typing.1, Some(1..7));
        assert_eq!(typing.2, None);
        assert_eq!(typing.3, Caret::before(7));
        assert_eq!(converting, Some(1..7));
        assert!(!edit.is_composing());
        assert_eq!(edit.text(), "a日本b");
        assert_eq!(edit.caret(), Caret::before(7));
    }

    #[test]
    fn test_composing_over_a_selection_undoes_in_one_step() {
        let mut edit = field("make this change");
        edit.select(5, Caret::before(9));

        edit.set_preedit("x", None);
        let shown = edit.display_text().into_owned();
        edit.commit("x");
        let committed = edit.text().to_owned();
        edit.undo();

        assert_eq!(shown, "make x change");
        assert_eq!(committed, "make x change");
        assert_eq!(edit.text(), "make this change");
        assert_eq!(edit.selection(), 5..9);
    }

    #[test]
    fn test_keys_wait_while_an_input_method_composes() {
        let mut layouts = Layouts::new(None);
        let mut edit = field("ab");
        edit.set_preedit("に", None);

        edit.move_caret(Movement::TextStart, false, &layouts.of(&edit));
        let undone = edit.undo();
        edit.set_preedit("", None);

        assert_eq!(edit.caret(), Caret::before(2));
        assert!(!undone);
        assert!(!edit.is_composing());
        assert_eq!(edit.text(), "ab");
    }

    #[test]
    fn test_line_deletion_reaches_the_start_of_the_line() {
        let text = "make this change";
        let whole = Layouts::new(None).of(&field(text)).size().width;
        let mut layouts = Layouts::new(Some(whole * 0.75));
        let mut edit = field(text);
        let wrap = layouts.of(&edit).lines()[1].range.start;

        edit.delete_back(Reach::Line, &layouts.of(&edit));

        assert_eq!(edit.text(), &text[..wrap]);
    }
}
