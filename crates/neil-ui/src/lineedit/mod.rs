//! Renderer-free text-field model (hub-plan-3 D18): one type for single-line inputs and
//! multi-line prompts. Callers feed it [`KeyChord`]s, clicks and pasted text, then draw
//! [`LineEdit::view`].
//!
//! Text and positions: `cursor` and `anchor` are byte offsets on grapheme boundaries. A
//! grapheme cluster is a base char plus following combining marks / variation selectors;
//! `U+200D` joins the next char into the same cluster. The selection is `anchor..cursor`
//! normalised ([`LineEdit::selection`]); a non-shift move clears it.
//!
//! Words (ctrl/alt+left/right, ctrl+w, ctrl+delete): a word is a run of alphanumeric
//! chars; everything else separates words.
//!
//! Soft wrap: with `multiline` and `wrap > 0` a logical line breaks into visual lines of at
//! most `wrap` columns (1 per grapheme, 2 for East-Asian wide / emoji), after the last space
//! that fits (the space stays on the upper line) or else at a grapheme boundary. A caret at
//! the exact wrap point belongs to the start of the next visual line, except at the end of
//! the text or before a `\n`. Single-line fields never wrap. Up/down, home/end and clicks
//! work on visual lines; up/down keep a sticky goal column.
//!
//! Window: `rows` visual rows are visible starting at `scroll`; every `handle`, `insert_text`,
//! `paste`, `click` and `set_text` scrolls minimally so the caret stays visible.
//!
//! Keys (`handle`): arrows/home/end move (shift extends); ctrl+a select all; ctrl+c /
//! ctrl+insert copy (`Copied`, text in `yank`); ctrl+x / shift+delete cut (`Edited`, `yank`
//! set); ctrl+v / shift+insert return `Paste` (caller reads the clipboard and calls
//! [`LineEdit::paste`]); backspace/delete; ctrl+backspace / ctrl+w / ctrl+delete delete by
//! word; ctrl+u / ctrl+k delete to the start / end of the logical line; ctrl+z undo,
//! ctrl+shift+z / ctrl+y redo; enter and ctrl+enter `Commit` (shift+enter inserts `\n` in
//! multiline; Neil's commit key `Ctrl+S` is the caller's, E1); esc `Cancel`; ctrl+e `External` in multiline. Up/down on the first/last
//! visual line (or single-line) return `Ignored` without moving so a caller can use them.
//!
//! Undo: snapshots of text, cursor and anchor, capped at 200. Consecutive non-whitespace
//! typing is one step; any delete, cut, paste, newline or `set_text` is its own step; a new
//! edit clears redo.

mod edit;
mod keys;
mod wrap;

use wrap::{layout, next_boundary, prev_boundary, str_width};

const UNDO_CAP: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Snap {
    text: String,
    cursor: usize,
    anchor: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineEdit {
    pub text: String,
    /// Byte offset, always on a grapheme boundary.
    pub cursor: usize,
    pub multiline: bool,
    /// Selection anchor; the selection is `anchor..cursor`, normalised.
    pub anchor: Option<usize>,
    /// Set by copy / cut: the caller takes it and puts it on the system clipboard.
    pub yank: Option<String>,
    /// Inserts and pastes are truncated to fit this many chars.
    pub max_chars: Option<usize>,
    /// Soft-wrap columns (multiline only; 0 = no wrap).
    pub wrap: usize,
    /// Visible visual rows (a caller sets e.g. 8 for prompts).
    pub rows: usize,
    /// First visible visual row.
    pub scroll: usize,
    goal_col: Option<usize>,
    /// The last edit was non-whitespace typing, so the next such char joins its undo step.
    typing: bool,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
}

impl Default for LineEdit {
    fn default() -> Self {
        Self {
            text: String::new(),
            cursor: 0,
            multiline: false,
            anchor: None,
            yank: None,
            max_chars: None,
            wrap: 0,
            rows: 1,
            scroll: 0,
            goal_col: None,
            typing: false,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }
}

impl From<&str> for LineEdit {
    /// A single-line field holding `s`, caret at the end.
    fn from(s: &str) -> Self {
        Self::with_text(s, false)
    }
}

/// A field reads as its text (`field.trim()`, `field.starts_with(..)`), never writes through it.
impl std::ops::Deref for LineEdit {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl std::fmt::Display for LineEdit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl PartialEq<&str> for LineEdit {
    fn eq(&self, o: &&str) -> bool {
        self.text == *o
    }
}

impl PartialEq<String> for LineEdit {
    fn eq(&self, o: &String) -> bool {
        self.text == *o
    }
}

impl PartialEq<str> for LineEdit {
    fn eq(&self, o: &str) -> bool {
        self.text == o
    }
}

impl From<String> for LineEdit {
    fn from(s: String) -> Self {
        Self::with_text(&s, false)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Edited,
    Moved,
    Commit,
    Cancel,
    Ignored,
    /// Text copied into `yank`.
    Copied,
    /// The caller should fetch the clipboard and call `paste`.
    Paste,
    /// The caller may open `$EDITOR` on the text (multiline only).
    External,
}

/// One visible visual line, without its newline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisLine {
    pub text: String,
    /// Selected byte range within `text`. An empty line whose newline is selected is
    /// `Some((0, 0))` so a renderer can draw a visible mark.
    pub sel: Option<(usize, usize)>,
    /// Caret byte index within `text`.
    pub caret: Option<usize>,
}

/// Index of the visual line holding byte `pos` (the later line at a wrap point).
fn line_of(lines: &[(usize, usize)], pos: usize) -> usize {
    lines.iter().rposition(|l| l.0 <= pos).unwrap_or(0)
}

impl LineEdit {
    pub fn new(multiline: bool) -> Self {
        Self {
            multiline,
            ..Self::default()
        }
    }

    pub fn with_text(text: &str, multiline: bool) -> Self {
        Self {
            text: text.to_string(),
            cursor: text.len(),
            multiline,
            ..Self::default()
        }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Replace the whole text; cursor to the end, selection cleared, one undo step.
    pub fn set_text(&mut self, s: &str) {
        let s: String = match self.max_chars {
            Some(m) => s.chars().take(m).collect(),
            None => s.to_string(),
        };
        if s != self.text {
            self.push_undo();
            self.text = s;
        }
        self.cursor = self.text.len();
        self.anchor = None;
        self.typing = false;
        self.goal_col = None;
        self.fix_scroll();
    }

    /// Set the soft-wrap columns and visible rows (a renderer's width / height), keeping the
    /// caret in view.
    pub fn set_layout(&mut self, wrap: usize, rows: usize) {
        if (self.wrap, self.rows) != (wrap, rows) {
            self.wrap = wrap;
            self.rows = rows;
            self.clamp();
            self.fix_scroll();
        }
    }

    pub fn clear(&mut self) {
        self.set_text("");
    }

    /// The selection as a normalised byte range (`None` when empty).
    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?.min(self.text.len());
        let c = self.cursor.min(self.text.len());
        (a != c).then_some((a.min(c), a.max(c)))
    }

    pub fn selected_text(&self) -> Option<&str> {
        self.selection().map(|(a, b)| &self.text[a..b])
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.text.len();
        self.typing = false;
        self.goal_col = None;
        self.fix_scroll();
    }

    /// Cursor split for rendering: (text before caret, text after caret).
    pub fn split_at_cursor(&self) -> (&str, &str) {
        let c = self.cursor.min(self.text.len());
        self.text.split_at(c)
    }

    /// Visual lines as byte ranges into `text` (newlines excluded); never empty.
    pub fn visual_lines(&self) -> Vec<(usize, usize)> {
        layout(&self.text, self.wrap, self.multiline)
    }

    /// The visible window: visual rows `scroll .. scroll + rows`.
    pub fn view(&self) -> Vec<VisLine> {
        let lines = self.visual_lines();
        let first = self.scroll.min(lines.len() - 1);
        let cur = self.cursor.min(self.text.len());
        let cur_line = line_of(&lines, cur);
        let sel = self.selection();
        lines
            .iter()
            .enumerate()
            .skip(first)
            .take(self.rows.max(1))
            .map(|(i, &(s, e))| {
                let part = sel.and_then(|(a, b)| {
                    let (lo, hi) = (a.max(s), b.min(e));
                    if lo < hi {
                        Some((lo - s, hi - s))
                    } else if s == e && a <= s && b > e {
                        Some((0, 0))
                    } else {
                        None
                    }
                });
                VisLine {
                    text: self.text[s..e].to_string(),
                    sel: part,
                    caret: (i == cur_line).then(|| cur - s),
                }
            })
            .collect()
    }

    pub fn more_above(&self) -> bool {
        self.scroll.min(self.visual_lines().len() - 1) > 0
    }

    pub fn more_below(&self) -> bool {
        let n = self.visual_lines().len();
        self.scroll.min(n - 1) + self.rows.max(1) < n
    }

    /// Place the caret at visible row `row` (0 = first visible), display column `col`, both
    /// clamped; `extend` (shift-click) selects from the old caret.
    pub fn click(&mut self, row: usize, col: usize, extend: bool) {
        self.clamp();
        let lines = self.visual_lines();
        let first = self.scroll.min(lines.len() - 1);
        let line = lines[(first + row).min(lines.len() - 1)];
        let to = self.pos_at_col(line, col);
        self.move_to(to, extend, false);
        self.fix_scroll();
    }

    fn clamp(&mut self) {
        let snap = |s: &str, mut p: usize| {
            p = p.min(s.len());
            while !s.is_char_boundary(p) {
                p -= 1;
            }
            p
        };
        self.cursor = snap(&self.text, self.cursor);
        self.anchor = self.anchor.map(|a| snap(&self.text, a));
    }

    /// Scroll minimally so the caret row is visible (and no blank rows trail the text).
    fn fix_scroll(&mut self) {
        let lines = self.visual_lines();
        let rows = self.rows.max(1);
        let caret = line_of(&lines, self.cursor.min(self.text.len()));
        let mut s = self.scroll.min(lines.len().saturating_sub(rows));
        if caret < s {
            s = caret;
        } else if caret >= s + rows {
            s = caret + 1 - rows;
        }
        self.scroll = s;
    }

    /// Rightmost caret position of a visual line: a soft-wrapped line stops before its last
    /// grapheme because the position after it belongs to the next line.
    fn max_pos(&self, (s, e): (usize, usize)) -> usize {
        if e < self.text.len() && !self.text[e..].starts_with('\n') {
            prev_boundary(&self.text, e).max(s)
        } else {
            e
        }
    }

    /// Byte position in `line` at display column `col` (never past the line's last column).
    fn pos_at_col(&self, line: (usize, usize), col: usize) -> usize {
        let limit = self.max_pos(line);
        let (mut at, mut acc) = (line.0, 0);
        while at < limit {
            let w = str_width(&self.text[at..next_boundary(&self.text, at)]);
            if acc + w > col {
                break;
            }
            acc += w;
            at = next_boundary(&self.text, at).min(limit);
        }
        at
    }

    /// Move the caret (extending the selection when `extend`). `vertical` keeps the goal column.
    fn move_to(&mut self, to: usize, extend: bool, vertical: bool) -> Outcome {
        let before = (self.cursor, self.selection());
        if extend {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = to;
        if self.anchor == Some(to) {
            self.anchor = None;
        }
        self.typing = false;
        if !vertical {
            self.goal_col = None;
        }
        if before == (self.cursor, self.selection()) {
            Outcome::Ignored
        } else {
            Outcome::Moved
        }
    }
}
