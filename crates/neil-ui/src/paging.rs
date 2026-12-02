//! Paging for a pane without scroll containers (blitz has none): a pane is a list of blocks
//! with estimated heights; a page is a run of whole blocks that fits, with "↑ n more /
//! ↓ n more" markers for what is cut off. Used by the inspector. Sizes are logical px at
//! 100 % zoom (callers divide by the zoom first).

/// One marker row, as in the rail.
pub const MORE_PX: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    /// Blocks `from..to` are shown.
    pub from: usize,
    pub to: usize,
    pub above: usize,
    pub below: usize,
}

fn total(h: &[f32]) -> f32 {
    h.iter().sum()
}

/// Last block index a page may start at: the final page is as full as the first.
fn last_start(h: &[f32], room: f32) -> usize {
    let (mut i, mut used) = (h.len(), 0.0);
    while i > 0 && used + h[i - 1] <= room {
        i -= 1;
        used += h[i];
    }
    i.min(h.len().saturating_sub(1))
}

/// The page starting at block `top` (clamped to the content) in `avail` px.
pub fn page(h: &[f32], top: usize, avail: f32) -> Page {
    if h.is_empty() || total(h) <= avail {
        return Page {
            from: 0,
            to: h.len(),
            above: 0,
            below: 0,
        };
    }
    let room = (avail - 2.0 * MORE_PX).max(1.0);
    let from = top.min(last_start(h, room));
    let (mut to, mut used) = (from, 0.0);
    while to < h.len() && (used + h[to] <= room || to == from) {
        used += h[to];
        to += 1;
    }
    Page {
        from,
        to,
        above: from,
        below: h.len() - to,
    }
}

/// Move the window by `by` blocks and return the clamped position to store: a scroll
/// position is view state, clamped against what the content really has.
pub fn scroll(h: &[f32], top: usize, by: i32, avail: f32) -> usize {
    let cur = page(h, top, avail);
    if cur.above == 0 && cur.below == 0 {
        return 0;
    }
    let want = (cur.from as i64 + i64::from(by)).clamp(0, h.len() as i64 - 1) as usize;
    page(h, want, avail).from
}

/// Estimated height of wrapped text: `text` at `font` px in a column `width` px wide.
pub fn text_h(text: &str, font: f32, width: f32, line: f32) -> f32 {
    let w: f32 = text.chars().map(crate::view::char_em).sum::<f32>() * font * 1.05;
    (w / width.max(1.0)).ceil().max(1.0) * line
}
