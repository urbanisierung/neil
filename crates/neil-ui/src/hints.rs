//! Footer fitting: the hint bar must never overflow its row. Widths are estimated the same
//! way `view::ellipsize` does (blitz paints what overflows only as a clipped half-word, so
//! the cut is made here, on whole hints). All sizes are logical px at 100 % zoom: callers pass
//! the window width already divided by the zoom (`zoom::logical`).
use crate::view::{Hint, char_em};

const PAD_X: f32 = 12.0 * 2.0;
const GAP: f32 = 16.0;
const KBD_PAD: f32 = 6.0 * 2.0 + 2.0;
const KBD_FONT: f32 = 11.0;
const LABEL_FONT: f32 = 12.0;
const INNER_GAP: f32 = 8.0;
/// Estimates err on the wide side.
const SLACK: f32 = 1.05;

fn text_px(s: &str, font: f32) -> f32 {
    s.chars().map(char_em).sum::<f32>() * font * SLACK
}

/// Width of the mode badge (`NORMAL`, bold 11 px, +0.06 em tracking, 8 px side padding).
pub fn badge_px(label: &str) -> f32 {
    16.0 + text_px(label, KBD_FONT) * 1.06 + label.chars().count() as f32 * 0.66
}

/// Width of one hint: key cap (mono) and, when `labels`, its label.
pub fn hint_px(h: &Hint, labels: bool) -> f32 {
    let caps = (h.keys.chars().count() as f32 * KBD_FONT * 0.602 * SLACK).max(8.0) + KBD_PAD;
    if labels {
        caps + INNER_GAP + text_px(&h.label, LABEL_FONT)
    } else {
        caps
    }
}

/// Estimated width of the whole footer row; `show[i]` says whether hint `i` keeps its label.
pub fn footer_px(mode: &str, hints: &[Hint], show: &[bool]) -> f32 {
    PAD_X
        + badge_px(mode)
        + hints
            .iter()
            .zip(show)
            .map(|(h, l)| GAP + hint_px(h, *l))
            .sum::<f32>()
}

#[derive(Clone, Debug, PartialEq)]
pub struct FooterFit {
    pub hints: Vec<Hint>,
    /// Per hint: label shown.
    pub show: Vec<bool>,
}

impl FooterFit {
    pub fn labels(&self) -> usize {
        self.show.iter().filter(|s| **s).count()
    }
}

/// Fit `hints` (most important first, the last one — `?` / `Esc` — is kept) into a window
/// `width` px wide. Order of sacrifice: labels one at a time from the lowest priority up
/// (the last hint's label goes last), then whole hints from the back (second to last first).
/// The mode badge and the last hint always stay, even when nothing fits at all.
pub fn fit_hints(hints: Vec<Hint>, mode: &str, width: f32, labels_wanted: bool) -> FooterFit {
    let n = hints.len();
    let mut show = vec![labels_wanted; n];
    // lowest priority first: n-2, n-3, … 0, then the pinned last one
    let order: Vec<usize> = (0..n.saturating_sub(1))
        .rev()
        .chain(n.checked_sub(1))
        .collect();
    for i in order {
        if footer_px(mode, &hints, &show) <= width {
            return FooterFit { hints, show };
        }
        show[i] = false;
    }
    let mut hints = hints;
    while footer_px(mode, &hints, &vec![false; hints.len()]) > width && hints.len() > 1 {
        hints.remove(hints.len() - 2);
    }
    let show = vec![false; hints.len()];
    FooterFit { hints, show }
}
