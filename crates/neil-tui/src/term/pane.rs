//! The terminal pane (plan 2.1, 2.3): an `Arc<Grid>` from `neil-vt` painted in a leaf.
//!
//! [`paint`] turns grid rows into buffer cells through a [`RowCache`] keyed by
//! `GridRow::hash`: rows that only moved (output scrolled) are copied, not converted again.

use super::Frame;
use crate::rt::cursor::{self, Shape};
use crate::rt::hits::{self, Target};
use crate::ui::Role;
use crate::ui::{ColorDepth, RenderCx, Widget};
use neil_vt::Color as VtColor;
use neil_vt::grid::{BOLD, CONT, Grid, GridRow, INVERSE, ITALIC, UNDERLINE, WIDE};
use ratatui::buffer::Buffer;
use ratatui::buffer::{Cell as BufCell, CellDiffOption};
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::Position;
use ratatui::layout::{Direction, Rect};
use ratatui::style::{Color, Modifier, Style};
use std::borrow::Cow;
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// A highlight over cells of the shown rows (selection, find matches), computed by the
/// term module before the view is built. `row` is the index into `Frame::grid.rows`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub row: u16,
    /// Columns `c0..c1` (end exclusive).
    pub c0: u16,
    pub c1: u16,
    pub kind: MarkKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Selection,
    Match,
    /// The current find match.
    Current,
}

/// What the pane keeps between frames (shared by the model and the leaf, like
/// `ui::vlist::ListState`): the cell rect of the last paint and the per-row cache.
#[derive(Default)]
pub struct PaneState {
    /// The rect the grid was painted into in the last frame (mouse mapping, PTY size).
    pub area: Cell<Rect>,
    pub cache: RowCache,
}

/// Converted rows of the last paint, by row hash (plan E2: rows that only moved are copied).
/// Holds the rows of the last frame only; a new base style, width or depth empties it.
#[derive(Default)]
pub struct RowCache {
    depth: Cell<ColorDepth>,
    misses: Cell<u64>,
    rows: RefCell<Rows>,
}

#[derive(Default)]
struct Rows {
    key: (Style, u16, ColorDepth),
    cur: HashMap<u64, Vec<BufCell>>,
    prev: HashMap<u64, Vec<BufCell>>,
}

impl RowCache {
    /// The colour depth RGB cells are reduced to (the theme's).
    pub fn set_depth(&self, d: ColorDepth) {
        self.depth.set(d);
    }
    /// Rows converted (not found in the cache) since the cache was made.
    pub fn misses(&self) -> u64 {
        self.misses.get()
    }
}

/// The first grid row shown in `area` (the grid is pinned to the bottom when it is taller).
pub fn first_shown(grid: &Grid, area: Rect) -> usize {
    grid.rows.len().saturating_sub(usize::from(area.height))
}

/// Paints `grid` into `area`: rows from the top while they fit, else the last rows (pinned
/// to the bottom). Columns past the area are cut; cells past the grid are blank `base`.
pub fn paint(grid: &Grid, area: Rect, buf: &mut Buffer, base: Style, cache: &RowCache) {
    let area = area.intersection(buf.area);
    let w = grid.cols.min(area.width);
    let depth = cache.depth.get();
    let mut rows = cache.rows.borrow_mut();
    let rows = &mut *rows;
    if rows.key != (base, w, depth) {
        rows.key = (base, w, depth);
        rows.cur.clear();
    }
    std::mem::swap(&mut rows.cur, &mut rows.prev);
    rows.cur.clear();
    let mut blank = BufCell::EMPTY;
    blank.set_style(base);
    let skip = first_shown(grid, area);
    for y in 0..area.height {
        let i = buf.index_of(area.x, area.y + y);
        let line = &mut buf.content[i..i + usize::from(area.width)];
        let mut n = 0;
        if let Some(row) = grid.rows.get(skip + usize::from(y)) {
            if !rows.cur.contains_key(&row.hash) {
                let v = rows.prev.remove(&row.hash).unwrap_or_else(|| {
                    cache.misses.set(cache.misses.get() + 1);
                    convert(row, usize::from(w), base, depth)
                });
                rows.cur.insert(row.hash, v);
            }
            let v = &rows.cur[&row.hash];
            n = v.len();
            line[..n].clone_from_slice(v);
        }
        line[n..].fill(blank.clone());
    }
    rows.prev.clear();
}

/// One grid row as buffer cells, `w` columns.
fn convert(row: &GridRow, w: usize, base: Style, depth: ColorDepth) -> Vec<BufCell> {
    let (bfg, bbg) = (base.fg.unwrap_or_default(), base.bg.unwrap_or_default());
    row.cells
        .iter()
        .take(w)
        .enumerate()
        .map(|(i, g)| {
            let mut c = BufCell::EMPTY;
            if g.flags & CONT != 0 {
                c.set_diff_option(CellDiffOption::Skip);
            } else if !g.ch.is_empty() && (g.flags & WIDE == 0 || i + 1 < w) {
                c.set_symbol(&g.ch);
            }
            c.fg = color(g.fg, bfg, depth);
            c.bg = color(g.bg, bbg, depth);
            c.modifier = base.add_modifier;
            for (f, m) in [
                (BOLD, Modifier::BOLD),
                (ITALIC, Modifier::ITALIC),
                (UNDERLINE, Modifier::UNDERLINED),
                (INVERSE, Modifier::REVERSED),
            ] {
                if g.flags & f != 0 {
                    c.modifier |= m;
                }
            }
            c
        })
        .collect()
}

fn color(c: VtColor, base: Color, depth: ColorDepth) -> Color {
    match (c, depth) {
        (VtColor::Default, _) | (_, ColorDepth::None) => base,
        (VtColor::Idx(i), _) => Color::Indexed(i),
        (VtColor::Rgb(r, g, b), ColorDepth::TrueColor) => Color::Rgb(r, g, b),
        // the xterm 6x6x6 cube
        (VtColor::Rgb(r, g, b), _) => {
            let q = |v: u8| match v {
                0..48 => 0,
                48..115 => 1,
                _ => (v - 35) / 40,
            };
            Color::Indexed(16 + 36 * q(r) + 6 * q(g) + q(b))
        }
    }
}

/// The pane's key handler.
pub type KeyFn<M> = dyn Fn(&KeyEvent) -> Option<M>;

/// The leaf.
pub struct TermPane<M> {
    /// Hit id (the mouse reaches `term::raw_mouse` through it).
    pub id: Cow<'static, str>,
    pub frame: Frame,
    pub state: Rc<PaneState>,
    /// The pane has terminal focus: the host cursor sits at the grid's cursor.
    pub live_focus: bool,
    pub marks: Rc<[Mark]>,
    /// Keys while focused (terminal focus routing lives in `term::input`).
    pub on_key: Rc<KeyFn<M>>,
}

impl<M> Widget<M> for TermPane<M> {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        self.state.area.set(area);
        hits::push(area, Target::new(self.id.clone()));
        let grid = &*self.frame.grid;
        let cache = &self.state.cache;
        cache.set_depth(cx.theme.depth());
        paint(grid, area, buf, cx.style(), cache);
        let area = area.intersection(buf.area);
        let skip = first_shown(grid, area);
        // the shown row `r` of the grid, as a screen row
        let at = |r: u16| {
            let y = usize::from(r).checked_sub(skip)?;
            (y < usize::from(area.height)).then(|| area.y + y as u16)
        };
        for m in self.marks.iter() {
            let Some(y) = at(m.row) else { continue };
            let (fg, bg, add) = match m.kind {
                MarkKind::Selection => (None, None, Modifier::REVERSED),
                MarkKind::Match => (Some(Role::Bg), Some(Role::Warning), Modifier::UNDERLINED),
                MarkKind::Current => (
                    Some(Role::AccentFg),
                    Some(Role::Accent),
                    Modifier::UNDERLINED | Modifier::BOLD,
                ),
            };
            for x in m.c0..m.c1.min(area.width) {
                let c = &mut buf[(area.x + x, y)];
                c.modifier |= add;
                if let Some(r) = fg {
                    c.fg = cx.theme.color(r);
                }
                if let Some(r) = bg {
                    c.bg = cx.theme.color(r);
                }
            }
        }
        if self.live_focus
            && self.frame.cursor_visible
            && let Some((r, c)) = grid.cursor
            && let (Some(y), true) = (at(r), c < area.width)
        {
            cursor::request(Position::new(area.x + c, y), Shape::Block);
        }
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
    fn focusable(&self) -> bool {
        true
    }
    fn on_key(&self, key: &KeyEvent) -> Option<M> {
        (self.on_key)(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_vt::grid::{CONT, grid_trimmed};
    use neil_vt::{Size, Vt100Engine, VtEngine};
    use proptest::prelude::*;
    use ratatui::style::{Color, Modifier};

    fn engine(rows: u16, cols: u16, bytes: &str) -> Vt100Engine {
        let mut vt = Vt100Engine::new(Size { rows, cols });
        vt.feed(bytes.as_bytes());
        vt
    }

    fn painted(g: &Grid, w: u16, h: u16) -> Buffer {
        let mut buf = Buffer::empty(Rect::new(0, 0, w, h));
        paint(g, buf.area, &mut buf, Style::new(), &RowCache::default());
        buf
    }

    fn line(buf: &Buffer, y: u16) -> String {
        let a = buf.area;
        (a.left()..a.right())
            .filter(|x| buf[(*x, y)].diff_option != CellDiffOption::Skip)
            .map(|x| buf[(x, y)].symbol())
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    fn want(c: neil_vt::Color) -> Color {
        match c {
            neil_vt::Color::Default => Color::Reset,
            neil_vt::Color::Idx(i) => Color::Indexed(i),
            neil_vt::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
        }
    }

    const TOKENS: &[&str] = &[
        "漢",
        "😀",
        "e\u{301}",
        "\x1b[31m",
        "\x1b[1m",
        "\x1b[0m",
        "\x1b[42m",
        "\x1b[3m",
        "\x1b[4m",
        "\x1b[7m",
        "\x1b[38;5;200m",
        "\x1b[38;2;10;200;30m",
        "\r",
        "\n",
        "\r\n",
        "\x1b[H",
        "\x1b[3;5H",
        "\x1b[2A",
        "\x1b[4C",
        "\x1b[K",
    ];

    fn token() -> impl Strategy<Value = String> {
        prop_oneof![
            "[ -~]{1,8}",
            prop::sample::select(TOKENS).prop_map(str::to_string),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]
        #[test]
        fn painted_cells_match_the_engine(
            rows in 1u16..12,
            cols in 2u16..30,
            toks in prop::collection::vec(token(), 0..60),
        ) {
            let vt = engine(rows, cols, &toks.concat());
            let g = grid_trimmed(&vt);
            let buf = painted(&g, cols, rows);
            for r in 0..rows {
                for c in 0..cols {
                    let b = &buf[(c, r)];
                    let Some(gr) = g.rows.get(usize::from(r)) else {
                        prop_assert_eq!(b.symbol(), " ");
                        prop_assert_eq!(b.bg, Color::Reset);
                        continue;
                    };
                    let cell = vt.cell(r, c).unwrap_or_default();
                    if gr.cells[usize::from(c)].flags & CONT != 0 {
                        prop_assert!(b.diff_option == CellDiffOption::Skip, "CONT half at {r},{c} not skipped");
                    } else {
                        let s = if cell.ch.is_empty() { " " } else { cell.ch.as_str() };
                        prop_assert_eq!(b.symbol(), s, "at {},{}", r, c);
                    }
                    prop_assert_eq!(b.fg, want(cell.fg), "fg at {},{}", r, c);
                    prop_assert_eq!(b.bg, want(cell.bg), "bg at {},{}", r, c);
                    prop_assert_eq!(b.modifier.contains(Modifier::BOLD), cell.bold);
                    prop_assert_eq!(b.modifier.contains(Modifier::REVERSED), cell.inverse);
                }
            }
        }
    }

    #[test]
    fn short_grid_paints_from_the_top_and_tall_grid_is_pinned_to_the_bottom() {
        let vt = engine(10, 20, "l1\r\nl2\r\nl3\r\nl4\r\nl5\r\nl6");
        let g = grid_trimmed(&vt);
        assert_eq!(g.rows.len(), 6);
        let b = painted(&g, 20, 8);
        assert_eq!(line(&b, 0), "l1");
        assert_eq!(line(&b, 5), "l6");
        assert_eq!(line(&b, 6), "");
        let b = painted(&g, 20, 3);
        assert_eq!(first_shown(&g, b.area), 3);
        assert_eq!([line(&b, 0), line(&b, 1), line(&b, 2)], ["l4", "l5", "l6"]);
    }

    #[test]
    fn columns_clip_and_cells_past_the_grid_take_the_base_style() {
        let vt = engine(2, 6, "abcdef");
        let g = grid_trimmed(&vt);
        let base = Style::new().bg(Color::Indexed(4));
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 2));
        paint(
            &g,
            Rect::new(0, 0, 10, 2),
            &mut buf,
            base,
            &RowCache::default(),
        );
        assert_eq!(line(&buf, 0), "abcdef");
        assert_eq!(buf[(8, 0)].bg, Color::Indexed(4));
        assert_eq!(buf[(2, 1)].bg, Color::Indexed(4));
        assert_eq!(
            buf[(2, 0)].bg,
            Color::Indexed(4),
            "Default bg is the base bg"
        );
        let b = painted(&g, 4, 2);
        assert_eq!(line(&b, 0), "abcd");
    }

    #[test]
    fn wide_glyph_skips_its_right_half_and_is_blank_when_cut_at_the_edge() {
        let vt = engine(2, 10, "ab漢c");
        let g = grid_trimmed(&vt);
        let b = painted(&g, 10, 2);
        assert_eq!(b[(2, 0)].symbol(), "漢");
        assert_eq!(b[(3, 0)].diff_option, CellDiffOption::Skip);
        assert_eq!(b[(4, 0)].symbol(), "c");
        // the right half would fall outside a 3-column area
        let b = painted(&g, 3, 2);
        assert_eq!(b[(2, 0)].symbol(), " ");
    }

    #[test]
    fn combining_glyph_stays_in_one_cell() {
        let vt = engine(2, 10, "e\u{301}x");
        let b = painted(&grid_trimmed(&vt), 10, 2);
        assert_eq!(b[(0, 0)].symbol(), "e\u{301}");
        assert_eq!(b[(1, 0)].symbol(), "x");
    }

    #[test]
    fn scrolled_rows_come_from_the_cache() {
        let mut vt = engine(5, 20, "l1\r\nl2\r\nl3\r\nl4\r\nl5");
        let cache = RowCache::default();
        let mut buf = Buffer::empty(Rect::new(0, 0, 20, 5));
        paint(&grid_trimmed(&vt), buf.area, &mut buf, Style::new(), &cache);
        assert_eq!(cache.misses(), 5);
        vt.feed(b"\r\nl6");
        paint(&grid_trimmed(&vt), buf.area, &mut buf, Style::new(), &cache);
        assert_eq!(cache.misses(), 6, "only the new row is converted");
        assert_eq!(line(&buf, 0), "l2");
        assert_eq!(line(&buf, 4), "l6");
        // a new base style converts again
        paint(
            &grid_trimmed(&vt),
            buf.area,
            &mut buf,
            Style::new().bg(Color::Red),
            &cache,
        );
        assert_eq!(cache.misses(), 11);
    }

    #[test]
    fn rgb_follows_the_colour_depth() {
        let vt = engine(1, 4, "\x1b[38;2;255;0;0mR");
        let g = grid_trimmed(&vt);
        let cache = RowCache::default();
        let mut buf = Buffer::empty(Rect::new(0, 0, 4, 1));
        paint(&g, buf.area, &mut buf, Style::new(), &cache);
        assert_eq!(buf[(0, 0)].fg, Color::Rgb(255, 0, 0));
        cache.set_depth(ColorDepth::Ansi256);
        paint(&g, buf.area, &mut buf, Style::new(), &cache);
        assert_eq!(buf[(0, 0)].fg, Color::Indexed(196));
        cache.set_depth(ColorDepth::None);
        paint(&g, buf.area, &mut buf, Style::new(), &cache);
        assert_eq!(buf[(0, 0)].fg, Color::Reset);
    }

    #[test]
    fn full_200x60_paint_is_fast() {
        let mut s = String::new();
        for i in 0..200 {
            s.push_str(&format!(
                "\x1b[3{}m{i:04} {}\x1b[0m\r\n",
                i % 8,
                "x漢".repeat(60)
            ));
        }
        let vt = engine(60, 200, &s);
        let g = grid_trimmed(&vt);
        let mut buf = Buffer::empty(Rect::new(0, 0, 200, 60));
        let t = std::time::Instant::now();
        for _ in 0..20 {
            paint(&g, buf.area, &mut buf, Style::new(), &RowCache::default());
        }
        let per = t.elapsed() / 20;
        // debug build: generous; release is far under 0.3 ms
        assert!(per < std::time::Duration::from_millis(20), "{per:?}");
    }
}
