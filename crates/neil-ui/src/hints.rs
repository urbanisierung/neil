//! Hint widths: the Stage hint bar must never overflow its row. Widths are estimated the
//! same way `view::ellipsize` does (blitz paints what overflows only as a clipped half-word,
//! so the cut is made on whole hints). All sizes are logical px at 100 % zoom.
use crate::view::{Hint, char_em};

const KBD_PAD: f32 = 6.0 * 2.0 + 2.0;
const KBD_FONT: f32 = 11.0;
const LABEL_FONT: f32 = 12.0;
const INNER_GAP: f32 = 8.0;
/// Estimates err on the wide side.
const SLACK: f32 = 1.05;

fn text_px(s: &str, font: f32) -> f32 {
    s.chars().map(char_em).sum::<f32>() * font * SLACK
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
