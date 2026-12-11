//! Cell charts (braille / blocks) from `neil_ui::chart` series. Phase 3 (3.5).
//!
//! [`cells`] is pure: a `Chart` and a size in, a grid of characters out (line and area in
//! braille, bars and sparks in eighth blocks). [`CellChart`] is the widget: title, axis
//! labels and the grid, coloured per series. Series are already downsampled by the loader.

use super::{RenderCx, Role, Widget};
use neil_ui::chart::{Chart, Kind, fmt_value, fmt_x};
use ratatui::buffer::Buffer;
use ratatui::layout::{Direction, Rect};
use std::sync::Arc;

/// One cell: the character and the series that drew it last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub series: u8,
}

/// `w` x `h` cells, row-major.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    pub w: u16,
    pub h: u16,
    pub cells: Vec<Cell>,
}

impl Grid {
    fn new(w: u16, h: u16) -> Self {
        let blank = Cell { ch: ' ', series: 0 };
        Self {
            w,
            h,
            cells: vec![blank; usize::from(w) * usize::from(h)],
        }
    }
    pub fn at(&self, x: u16, y: u16) -> Cell {
        self.cells[usize::from(y) * usize::from(self.w) + usize::from(x)]
    }
    /// Row `y` as text.
    pub fn row(&self, y: u16) -> String {
        (0..self.w).map(|x| self.at(x, y).ch).collect()
    }
}

const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
/// Braille dot bits by (dx, dy).
const DOT: [[u32; 4]; 2] = [[0x01, 0x02, 0x04, 0x40], [0x08, 0x10, 0x20, 0x80]];

fn bounds(c: &Chart) -> Option<((f64, f64), (f64, f64))> {
    let mut it = c.series.iter().flat_map(|s| s.points.iter());
    let f = *it.next()?;
    let (mut x, mut y) = ((f.0, f.0), (f.1, f.1));
    for &(a, b) in it {
        (x.0, x.1) = (x.0.min(a), x.1.max(a));
        (y.0, y.1) = (y.0.min(b), y.1.max(b));
    }
    Some((x, y))
}

/// Linear interpolation of sorted `pts` at `x` (clamped at the ends).
fn at(pts: &[(f64, f64)], x: f64) -> f64 {
    let i = pts.partition_point(|p| p.0 < x);
    match (i.checked_sub(1).map(|j| pts[j]), pts.get(i)) {
        (Some(a), Some(b)) if b.0 > a.0 => a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0),
        (_, Some(b)) => b.1,
        (Some(a), None) => a.1,
        _ => 0.0,
    }
}

/// The cells of `c` in `w` x `h`: braille for line and area, blocks for bar and spark
/// (a spark is one row, whatever `h` is). An empty chart is blank.
pub fn cells(c: &Chart, w: u16, h: u16) -> Grid {
    let h = if c.kind == Kind::Spark { h.min(1) } else { h };
    let mut g = Grid::new(w, h);
    let Some(((x0, x1), (mut lo, mut hi))) = bounds(c).filter(|_| w > 0 && h > 0) else {
        return g;
    };
    if matches!(c.kind, Kind::Bar | Kind::Area) {
        lo = lo.min(0.0);
    }
    if hi <= lo {
        hi = lo + 1.0;
    }
    let norm = |y: f64| ((y - lo) / (hi - lo)).clamp(0.0, 1.0);
    match c.kind {
        Kind::Line | Kind::Area => braille(c, &mut g, (x0, x1), norm),
        Kind::Bar => bars(c, &mut g, norm),
        Kind::Spark => {
            let pts = &c.series[0].points;
            for col in 0..w {
                let x = x0 + (f64::from(col) + 0.5) / f64::from(w) * (x1 - x0);
                let k = (norm(at(pts, x)) * 7.0).round() as usize;
                g.cells[usize::from(col)] = Cell {
                    ch: BLOCKS[k],
                    series: 0,
                };
            }
        }
    }
    g
}

fn braille(c: &Chart, g: &mut Grid, (x0, x1): (f64, f64), norm: impl Fn(f64) -> f64) {
    let (dw, dh) = (i64::from(g.w) * 2, i64::from(g.h) * 4);
    let px = |x: f64| {
        let t = if x1 > x0 { (x - x0) / (x1 - x0) } else { 0.5 };
        (t * (dw - 1) as f64).round() as i64
    };
    let py = |y: f64| ((1.0 - norm(y)) * (dh - 1) as f64).round() as i64;
    let mut top = vec![i64::MAX; dw as usize];
    for (si, s) in c.series.iter().enumerate() {
        let mut dots: Vec<(i64, i64)> = vec![];
        let pts: Vec<(i64, i64)> = s.points.iter().map(|p| (px(p.0), py(p.1))).collect();
        for (i, &(ax, ay)) in pts.iter().enumerate() {
            let (bx, by) = pts.get(i + 1).copied().unwrap_or((ax, ay));
            let n = (bx - ax).abs().max((by - ay).abs()).max(1);
            for k in 0..=n {
                dots.push((ax + (bx - ax) * k / n, ay + (by - ay) * k / n));
            }
        }
        for (x, y) in dots {
            top[x as usize] = top[x as usize].min(y);
            put(g, x, y, si);
        }
        if c.kind == Kind::Area {
            for (x, &t) in top.iter().enumerate().filter(|(_, t)| **t != i64::MAX) {
                (t..dh).for_each(|y| put(g, x as i64, y, si));
            }
        }
        top.fill(i64::MAX);
    }
}

fn put(g: &mut Grid, x: i64, y: i64, series: usize) {
    let cell = &mut g.cells[(y / 4) as usize * usize::from(g.w) + (x / 2) as usize];
    let bits = if cell.ch == ' ' {
        0
    } else {
        cell.ch as u32 - 0x2800
    };
    cell.ch = char::from_u32(0x2800 + (bits | DOT[(x % 2) as usize][(y % 4) as usize])).unwrap();
    cell.series = series as u8;
}

fn bars(c: &Chart, g: &mut Grid, norm: impl Fn(f64) -> f64) {
    let mut xs: Vec<f64> = c
        .series
        .iter()
        .flat_map(|s| s.points.iter().map(|p| p.0))
        .collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    let (k, ns, w) = (xs.len(), c.series.len(), usize::from(g.w));
    for (i, &x) in xs.iter().enumerate() {
        for (si, s) in c.series.iter().enumerate() {
            let Some(p) = s.points.iter().find(|p| p.0 == x) else {
                continue;
            };
            let slot = i * ns + si;
            let c0 = slot * w / (k * ns);
            let c1 = ((slot + 1) * w / (k * ns)).max(c0 + 1).min(w);
            let eighths = (norm(p.1) * 8.0 * f64::from(g.h)).round() as i64;
            for col in c0..c1 {
                for r in 0..i64::from(g.h) {
                    let e = (eighths - r * 8).clamp(0, 8);
                    if e > 0 {
                        let y = usize::from(g.h) - 1 - r as usize;
                        g.cells[y * w + col] = Cell {
                            ch: BLOCKS[e as usize - 1],
                            series: si as u8,
                        };
                    }
                }
            }
        }
    }
}

const ROLES: [Role; 4] = [Role::Info, Role::Success, Role::Warning, Role::Accent];

/// A chart in a rect: a title line, then (when there is room) value labels left and the
/// first and last x label below the grid.
pub struct CellChart {
    pub chart: Arc<Chart>,
}

impl<M> Widget<M> for CellChart {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let c = &*self.chart;
        let muted = cx.style().fg(cx.theme.color(Role::Muted));
        buf.set_stringn(area.x, area.y, &c.title, usize::from(area.width), muted);
        if c.is_empty() {
            if area.height > 1 {
                buf.set_stringn(area.x, area.y + 1, "no data", 7, muted);
            }
            return;
        }
        let mut plot = Rect::new(
            area.x,
            area.y + 1,
            area.width,
            area.height.saturating_sub(1),
        );
        let x_row = c.kind != Kind::Spark && plot.height >= 4;
        if x_row {
            plot.height -= 1;
        }
        let ((xa, xb), (ya, yb)) = bounds(c).expect("not empty");
        let gutter = if c.kind == Kind::Spark || area.width < 24 {
            0
        } else {
            let lo = if matches!(c.kind, Kind::Bar | Kind::Area) {
                ya.min(0.0)
            } else {
                ya
            };
            let (t, b) = (fmt_value(yb, &c.unit), fmt_value(lo, &c.unit));
            let w = t.chars().count().max(b.chars().count()) as u16;
            buf.set_stringn(plot.x, plot.y, &t, usize::from(w), muted);
            let by = plot.y + plot.height - 1;
            buf.set_stringn(plot.x, by, &b, usize::from(w), muted);
            w + 1
        };
        plot.x += gutter;
        plot.width = plot.width.saturating_sub(gutter);
        if plot.width == 0 || plot.height == 0 {
            return;
        }
        if x_row {
            let y = plot.y + plot.height;
            let (l, r) = (fmt_x(c, xa), fmt_x(c, xb));
            buf.set_stringn(plot.x, y, &l, usize::from(plot.width), muted);
            let rw = r.chars().count() as u16;
            if plot.width > 2 * rw + 2 {
                buf.set_stringn(plot.x + plot.width - rw, y, &r, usize::from(rw), muted);
            }
        }
        let g = cells(c, plot.width, plot.height);
        for y in 0..g.h {
            for x in 0..g.w {
                let cell = g.at(x, y);
                if cell.ch != ' ' {
                    let st = cx
                        .style()
                        .fg(cx.theme.color(ROLES[usize::from(cell.series) % 4]));
                    buf[(plot.x + x, plot.y + y)]
                        .set_char(cell.ch)
                        .set_style(st);
                }
            }
        }
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_ui::chart::Axis;

    fn chart(kind: Kind, pts: &[(f64, f64)]) -> Chart {
        Chart::new("k", "demo", kind, Axis::Time, "").series("a", pts.to_vec())
    }
    fn rows(g: &Grid) -> Vec<String> {
        (0..g.h).map(|y| g.row(y)).collect()
    }

    #[test]
    fn line_is_braille_dots_along_the_diagonal() {
        let g = cells(&chart(Kind::Line, &[(0.0, 0.0), (1.0, 1.0)]), 2, 1);
        assert_eq!(rows(&g), ["⡠⠊"]);
    }

    #[test]
    fn bars_are_eighth_blocks() {
        let g = cells(
            &chart(Kind::Bar, &[(0.0, 0.0), (1.0, 4.0), (2.0, 8.0)]),
            3,
            1,
        );
        assert_eq!(rows(&g), [" ▄█"]);
        let g = cells(&chart(Kind::Bar, &[(0.0, 4.0), (1.0, 16.0)]), 2, 2);
        assert_eq!(rows(&g), [" █", "▄█"]);
    }

    #[test]
    fn spark_is_one_row_whatever_the_height() {
        let pts: Vec<_> = (1..=8).map(|i| (f64::from(i), f64::from(i))).collect();
        let g = cells(&chart(Kind::Spark, &pts), 8, 5);
        assert_eq!(rows(&g), ["▁▂▃▄▅▆▇█"]);
    }

    #[test]
    fn area_fills_below_the_line_and_empty_is_blank() {
        let g = cells(&chart(Kind::Area, &[(0.0, 1.0), (1.0, 1.0)]), 2, 2);
        assert_eq!(rows(&g), ["⣿⣿", "⣿⣿"]);
        let e = cells(&Chart::new("k", "t", Kind::Line, Axis::Time, ""), 4, 2);
        assert_eq!(rows(&e), ["    ", "    "]);
    }

    #[test]
    fn two_series_keep_their_own_colour_index() {
        let c = Chart::new("k", "t", Kind::Bar, Axis::Category, "")
            .series("a", vec![(0.0, 1.0)])
            .series("b", vec![(0.0, 2.0)]);
        let g = cells(&c, 2, 1);
        assert_eq!((g.at(0, 0).series, g.at(1, 0).series), (0, 1));
    }
}
