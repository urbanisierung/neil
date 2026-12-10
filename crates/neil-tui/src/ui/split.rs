//! Split panes (plan 0.8): sizes of n panes along one axis, a draggable divider leaf, and
//! the clamp for a drag resize. The panes themselves are ordinary nodes in a row/col.

use super::{RenderCx, Role, Widget};
use crate::rt::hits::{self, Target};
use ratatui::buffer::Buffer;
use ratatui::layout::{Direction, Rect};
use std::borrow::Cow;

/// Sizes of panes with `weights` in `total` cells, `dividers` one cell each between them,
/// none under `min` cells when there is room.
pub fn sizes(total: u16, weights: &[u16], min: u16) -> Vec<u16> {
    let n = weights.len() as u16;
    if n == 0 {
        return Vec::new();
    }
    let room = total.saturating_sub(n - 1);
    let sum: u32 = weights.iter().map(|w| u32::from((*w).max(1))).sum();
    let mut out: Vec<u16> = weights
        .iter()
        .map(|w| (u32::from(room) * u32::from((*w).max(1)) / sum) as u16)
        .collect();
    let used: u16 = out.iter().sum();
    if let Some(last) = out.last_mut() {
        *last += room - used;
    }
    if room >= min * n {
        // lift small panes to `min`, taking from the largest
        for i in 0..out.len() {
            while out[i] < min {
                let big = (0..out.len()).max_by_key(|&j| out[j]).unwrap_or(0);
                if out[big] <= min {
                    break;
                }
                out[big] -= 1;
                out[i] += 1;
            }
        }
    }
    out
}

/// A drag of the divider between pane `i` and `i + 1` by `d` cells: the new pair of sizes,
/// each kept at least `min`.
pub fn resize(a: u16, b: u16, d: i32, min: u16) -> (u16, u16) {
    let total = i32::from(a) + i32::from(b);
    let min = i32::from(min).min(total / 2);
    let na = (i32::from(a) + d).clamp(min, total - min);
    (na as u16, (total - na) as u16)
}

/// Which of the spans that start at `starts` (ascending; the last one ends before `end`)
/// holds `x`.
pub fn index_at(starts: &[u16], end: u16, x: u16) -> Option<usize> {
    if x >= end || starts.first().is_none_or(|s| x < *s) {
        return None;
    }
    Some(starts.iter().rposition(|s| *s <= x).unwrap_or(0))
}

/// The divider leaf: a one-cell line that can be dragged (hit target `id`, draggable).
pub struct Divider {
    pub id: Cow<'static, str>,
    pub axis: Direction,
}

impl<M> Widget<M> for Divider {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let st = cx.style().fg(cx.theme.color(Role::Border));
        let sym = if self.axis == Direction::Horizontal {
            "│"
        } else {
            "─"
        };
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                buf[(x, y)].set_symbol(sym).set_style(st);
            }
        }
        hits::push(area, Target::new(self.id.clone()).draggable());
    }
    fn intrinsic(&self, axis: Direction) -> u16 {
        u16::from(axis == self.axis)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_fill_and_respect_min() {
        let s = sizes(100, &[1, 1, 1], 10);
        assert_eq!(s.iter().sum::<u16>() + 2, 100);
        let s = sizes(60, &[8, 1], 20);
        assert!(s.iter().all(|&x| x >= 20), "{s:?}");
        assert_eq!(s.iter().sum::<u16>() + 1, 60);
    }

    #[test]
    fn drag_resize_clamps() {
        assert_eq!(resize(40, 40, 10, 10), (50, 30));
        assert_eq!(resize(40, 40, 100, 10), (70, 10));
        assert_eq!(resize(40, 40, -100, 10), (10, 70));
    }

    #[test]
    fn index_at_finds_the_span() {
        let starts = [0, 10, 25];
        assert_eq!(index_at(&starts, 40, 0), Some(0));
        assert_eq!(index_at(&starts, 40, 9), Some(0));
        assert_eq!(index_at(&starts, 40, 10), Some(1));
        assert_eq!(index_at(&starts, 40, 39), Some(2));
        assert_eq!(index_at(&starts, 40, 40), None);
        assert_eq!(index_at(&[5], 9, 2), None);
    }
}
