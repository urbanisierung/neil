//! Row painter of the menu list (4.1): label, quiet detail, key on the right.

use super::{RenderCx, Role};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

/// Paints one menu row into a one-line rect.
pub fn paint_cols(
    label: &str,
    detail: &str,
    keys: &str,
    a: Rect,
    b: &mut Buffer,
    cx: &RenderCx<'_>,
) {
    let st = cx.style();
    let w = usize::from(a.width);
    let kw = keys.chars().count();
    let (lw, dw) = (w.saturating_sub(kw + 3), w / 4);
    let label_w = label.chars().count().min(lw.saturating_sub(dw + 1).max(8));
    b.set_stringn(a.x + 1, a.y, label, label_w.min(lw), st);
    let dx = label_w + 2;
    if dx + 4 < lw {
        let muted = st.fg(cx.theme.color(Role::Muted));
        b.set_stringn(a.x + dx as u16, a.y, detail, lw - dx, muted);
    }
    if kw > 0 && kw + 2 < w {
        let muted = st.fg(cx.theme.color(Role::Muted));
        b.set_stringn(a.x + (w - kw - 1) as u16, a.y, keys, kw, muted);
    }
}
