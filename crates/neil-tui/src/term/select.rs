//! Text selection in a terminal pane (plan 2.4): drag, word, line; copy via OSC 52.
//!
//! Coordinates are `(line, col)`: `line` counts from the oldest history line (history
//! then the live screen), so a selection stays on its text while output scrolls. The rows
//! of a frame start at line `Frame::first_line()`.

use neil_vt::grid::{CONT, Grid, GridCell, GridRow, WIDE};

/// A `(line, col)` cell position.
pub type Pos = (usize, u16);

/// Copies longer than this many bytes are cut (on a char boundary) before OSC 52: many
/// terminals refuse or drop bigger clipboard sequences.
pub const OSC52_MAX: usize = 100_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Char,
    Word,
    Line,
}

/// `anchor` and `head` are inclusive cells (`ordered()` sorts them); a wide glyph is never
/// split (the low end never sits on a right half, the high end never on a left half). A
/// click without a drag in [`Mode::Char`] selects nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Pos,
    pub head: Pos,
    pub mode: Mode,
    /// The cells first clicked (a char, word or line), inclusive: the selection keeps them.
    pub unit: (Pos, Pos),
}

fn row(grid: &Grid, first: usize, line: usize) -> Option<&GridRow> {
    line.checked_sub(first).and_then(|i| grid.rows.get(i))
}

fn is_word(cell: &GridCell) -> bool {
    cell.flags & CONT != 0
        || cell.ch.chars().next().is_some_and(|c| {
            !c.is_whitespace()
                && !"()[]{}<>'\"|,;".contains(c)
                && !('\u{2500}'..='\u{259F}').contains(&c)
        })
}

/// The cells `at` stands for in `mode` (inclusive), wide glyphs whole.
fn unit(at: Pos, mode: Mode, grid: &Grid, first: usize) -> (Pos, Pos) {
    let (l, c) = at;
    if mode == Mode::Line {
        return ((l, 0), (l, u16::MAX));
    }
    let Some(r) = row(grid, first, l) else {
        return (at, at);
    };
    let cell = |c: u16| r.cells.get(usize::from(c));
    let flag = |c: u16, f: u8| cell(c).is_some_and(|x| x.flags & f != 0);
    let (mut a, mut b) = (
        if flag(c, CONT) {
            c.saturating_sub(1)
        } else {
            c
        },
        c,
    );
    if mode == Mode::Word && cell(a).is_some_and(is_word) {
        while a > 0 && cell(a - 1).is_some_and(is_word) {
            a -= 1;
        }
        while cell(b + 1).is_some_and(is_word) {
            b += 1;
        }
    }
    if flag(b, WIDE) {
        b += 1;
    }
    ((l, a), (l, b))
}

impl Selection {
    /// A press at `at`: a char, the word under it, or its line.
    pub fn start(at: Pos, mode: Mode, grid: &Grid, first: usize) -> Self {
        let unit = unit(at, mode, grid, first);
        Self {
            anchor: unit.0,
            head: unit.1,
            mode,
            unit,
        }
    }

    /// A drag to `to` (before or after the press), snapped to the mode's units.
    pub fn extend(&mut self, to: Pos, grid: &Grid, first: usize) {
        let t = unit(to, self.mode, grid, first);
        (self.anchor, self.head) = if t.0 >= self.unit.0 {
            (self.unit.0, t.1.max(self.unit.1))
        } else {
            (self.unit.1, t.0)
        };
    }

    /// `(start, end)`, both inclusive.
    pub fn ordered(&self) -> (Pos, Pos) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }

    pub fn is_empty(&self) -> bool {
        self.mode == Mode::Char && self.ordered() == self.unit
    }

    /// The selected columns `c0..c1` of `line` in a pane `cols` wide.
    pub fn span(&self, line: usize, cols: u16) -> Option<(u16, u16)> {
        let (s, e) = self.ordered();
        if self.is_empty() || line < s.0 || line > e.0 {
            return None;
        }
        let c0 = if line == s.0 { s.1 } else { 0 };
        let c1 = if line == e.0 {
            e.1.saturating_add(1).min(cols)
        } else {
            cols
        };
        (c0 < c1).then_some((c0, c1))
    }
}

/// The text of `sel` from the rows of `grid` (its first row is line `first`); lines outside
/// the grid are skipped. Rows end with `\n` (none after the last) and lose trailing spaces,
/// except that a row whose last cell is used and that goes on into the next selected row is
/// taken as wrapped and joined to it (the grid carries no wrap flag).
pub fn text(sel: &Selection, grid: &Grid, first: usize) -> String {
    let (s, e) = sel.ordered();
    let (mut out, mut wrapped) = (String::new(), None);
    for line in s.0.max(first)..=e.0.min((first + grid.rows.len()).saturating_sub(1)) {
        let (Some(r), Some((c0, c1))) = (row(grid, first, line), sel.span(line, grid.cols)) else {
            continue;
        };
        if wrapped == Some(false) {
            out.push('\n');
        }
        let start = out.len();
        for c in r.cells.iter().take(usize::from(c1)).skip(usize::from(c0)) {
            if c.flags & CONT == 0 {
                out.push_str(if c.ch.is_empty() { " " } else { &c.ch });
            }
        }
        out.truncate(start + out[start..].trim_end_matches(' ').len());
        let last = r
            .cells
            .last()
            .is_some_and(|c| !c.ch.is_empty() || c.flags & CONT != 0);
        wrapped = Some(line < e.0 && last && c1 == grid.cols);
    }
    out
}

/// The OSC 52 sequence that puts `text` on the host's clipboard (`ESC ] 52 ; c ; <base64>
/// BEL`), cut to [`OSC52_MAX`] bytes.
pub fn osc52(text: &str) -> Vec<u8> {
    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut n = text.len().min(OSC52_MAX);
    while !text.is_char_boundary(n) {
        n -= 1;
    }
    let mut out = b"\x1b]52;c;".to_vec();
    for ch in text.as_bytes()[..n].chunks(3) {
        let v = (ch.iter().enumerate()).fold(0u32, |v, (i, &x)| v | u32::from(x) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= ch.len() {
                B64[(v >> (18 - 6 * i)) as usize & 63]
            } else {
                b'='
            });
        }
    }
    out.push(7);
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use neil_vt::grid::{CONT, GridCell, GridRow, WIDE};

    fn wide(c: char) -> bool {
        ('\u{2E80}'..='\u{9FFF}').contains(&c)
    }

    /// A grid from text: CJK chars take two cells, combining marks join the previous cell.
    pub(crate) fn grid(lines: &[&str], cols: u16) -> Grid {
        let rows = lines
            .iter()
            .map(|l| {
                let mut cells: Vec<GridCell> = vec![];
                for ch in l.chars() {
                    if ('\u{300}'..='\u{36F}').contains(&ch) {
                        let last = cells.last_mut().unwrap();
                        last.ch = format!("{}{ch}", last.ch).into();
                        continue;
                    }
                    let flags = if wide(ch) { WIDE } else { 0 };
                    let ch = if ch == ' ' {
                        "".into()
                    } else {
                        ch.to_string().into()
                    };
                    cells.push(GridCell {
                        ch,
                        flags,
                        ..Default::default()
                    });
                    if flags != 0 {
                        cells.push(GridCell {
                            flags: CONT,
                            ..Default::default()
                        });
                    }
                }
                cells.resize(usize::from(cols), GridCell::default());
                GridRow { cells, hash: 0 }
            })
            .collect();
        Grid {
            cols,
            rows,
            cursor: None,
        }
    }

    fn sel(g: &Grid, from: Pos, to: Pos, mode: Mode) -> Selection {
        let mut s = Selection::start(from, mode, g, 0);
        s.extend(to, g, 0);
        s
    }

    #[test]
    fn click_without_drag_is_empty() {
        let g = grid(&["abc"], 10);
        let s = Selection::start((0, 1), Mode::Char, &g, 0);
        assert!(s.is_empty());
        assert_eq!(s.span(0, 10), None);
        assert_eq!(text(&s, &g, 0), "");
    }

    #[test]
    fn char_drag_forward_and_back() {
        let g = grid(&["hello world"], 20);
        let s = sel(&g, (0, 1), (0, 4), Mode::Char);
        assert_eq!(s.span(0, 20), Some((1, 5)));
        assert_eq!(text(&s, &g, 0), "ello");
        let s = sel(&g, (0, 4), (0, 1), Mode::Char);
        assert_eq!(s.ordered(), ((0, 1), (0, 4)));
        assert_eq!(text(&s, &g, 0), "ello");
    }

    #[test]
    fn wide_glyphs_are_never_split() {
        // a=0, 漢=1-2, 字=3-4, b=5
        let g = grid(&["a漢字b"], 10);
        let s = Selection::start((0, 2), Mode::Char, &g, 0);
        assert_eq!(
            s.unit,
            ((0, 1), (0, 2)),
            "a click on the CONT half takes the glyph"
        );
        let mut s2 = s;
        s2.extend((0, 4), &g, 0);
        assert_eq!(s2.span(0, 10), Some((1, 5)));
        assert_eq!(text(&s2, &g, 0), "漢字");
        // drag ending on a CONT half, then on a WIDE half
        assert_eq!(text(&sel(&g, (0, 0), (0, 2), Mode::Char), &g, 0), "a漢");
        assert_eq!(
            sel(&g, (0, 0), (0, 3), Mode::Char).span(0, 10),
            Some((0, 5))
        );
        // reverse drag ending on a CONT half
        let s = sel(&g, (0, 5), (0, 2), Mode::Char);
        assert_eq!(s.span(0, 10), Some((1, 6)));
        assert_eq!(text(&s, &g, 0), "漢字b");
    }

    #[test]
    fn combining_glyphs_are_kept() {
        let g = grid(&["e\u{301}x y"], 10);
        assert_eq!(
            text(&sel(&g, (0, 0), (0, 3), Mode::Char), &g, 0),
            "e\u{301}x y"
        );
        let s = Selection::start((0, 1), Mode::Word, &g, 0);
        assert_eq!(text(&s, &g, 0), "e\u{301}x");
    }

    #[test]
    fn word_mode() {
        let g = grid(&["foo(bar baz)|漢字x"], 30);
        let w = |c| text(&Selection::start((0, c), Mode::Word, &g, 0), &g, 0);
        assert_eq!(w(5), "bar");
        assert_eq!(w(3), "(");
        assert_eq!(w(16), "漢字x", "CONT half of 字");
        let g2 = grid(&["a ── b"], 10);
        assert_eq!(
            text(&Selection::start((0, 2), Mode::Word, &g2, 0), &g2, 0),
            "─"
        );
        // drags snap to words, both ways
        assert_eq!(text(&sel(&g, (0, 5), (0, 9), Mode::Word), &g, 0), "bar baz");
        assert_eq!(text(&sel(&g, (0, 9), (0, 5), Mode::Word), &g, 0), "bar baz");
        assert_eq!(
            text(&sel(&g, (0, 9), (0, 1), Mode::Word), &g, 0),
            "foo(bar baz"
        );
    }

    #[test]
    fn word_drag_reverse_across_rows() {
        let g = grid(&["one two", "three four"], 12);
        let s = sel(&g, (1, 1), (0, 5), Mode::Word);
        assert_eq!(s.ordered(), ((0, 4), (1, 4)));
        assert_eq!(text(&s, &g, 0), "two\nthree");
    }

    #[test]
    fn line_mode_and_trailing_spaces() {
        let g = grid(&["ab   ", "cd"], 8);
        let s = sel(&g, (1, 1), (0, 4), Mode::Line);
        assert_eq!(s.span(0, 8), Some((0, 8)));
        assert_eq!(text(&s, &g, 0), "ab\ncd");
        assert_eq!(
            text(&Selection::start((0, 0), Mode::Line, &g, 0), &g, 0),
            "ab"
        );
    }

    #[test]
    fn wrapped_rows_join() {
        let g = grid(&["abcde", "fg", "hi"], 5);
        assert_eq!(
            text(&sel(&g, (0, 1), (2, 1), Mode::Char), &g, 0),
            "bcdefg\nhi"
        );
        // a full row that is the last selected one keeps its text only
        assert_eq!(text(&sel(&g, (0, 0), (0, 4), Mode::Char), &g, 0), "abcde");
    }

    #[test]
    fn lines_outside_the_grid_are_skipped() {
        let g = grid(&["xy", "zw"], 4);
        let s = Selection {
            anchor: (8, 0),
            head: (10, 1),
            mode: Mode::Char,
            unit: ((8, 0), (8, 0)),
        };
        assert_eq!(text(&s, &g, 10), "xy");
        assert_eq!(s.span(9, 4), Some((0, 4)));
        assert_eq!(s.span(11, 4), None);
    }

    #[test]
    fn from_the_vt_engine() {
        use neil_vt::{Size, Vt100Engine, VtEngine};
        let mut e = Vt100Engine::new(Size { rows: 3, cols: 10 });
        e.feed("漢字 ok\r\nnext".as_bytes());
        let g = neil_vt::grid::grid_trimmed(&e);
        assert_eq!(
            text(&Selection::start((0, 1), Mode::Word, &g, 0), &g, 0),
            "漢字"
        );
        assert_eq!(
            text(&sel(&g, (0, 0), (1, 1), Mode::Char), &g, 0),
            "漢字 ok\nne"
        );
    }

    #[test]
    fn osc52_bytes() {
        assert_eq!(osc52("hi"), b"\x1b]52;c;aGk=\x07");
        assert_eq!(osc52("é漢"), b"\x1b]52;c;w6nmvKI=\x07");
        assert_eq!(osc52("abc"), b"\x1b]52;c;YWJj\x07");
        assert_eq!(osc52(""), b"\x1b]52;c;\x07");
    }

    #[test]
    fn osc52_caps_on_a_char_boundary() {
        let s = format!("a{}", "é".repeat(60_000));
        let out = osc52(&s);
        // 99_999 bytes kept (100_000 would split an é): 33_333 groups of 4.
        assert_eq!(out.len(), 7 + 133_332 + 1);
        assert!(!out[7..out.len() - 1].contains(&b'='));
    }
}
