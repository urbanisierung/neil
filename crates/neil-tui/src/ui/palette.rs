//! Type-to-narrow palette list. Phase 4 (4.1) and 6.7 (saved prompts).
//!
//! The pieces the menu layer is made of, free of layer state: the command rows built from the
//! registry (no `UiState` needed) and the row painter (label, quiet detail, key on the right).

use super::{RenderCx, Role, Widget};
use neil_ui::keymap::Action;
use neil_ui::palette::PaletteItem;
use neil_ui::registry;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::{Direction, Rect};
use std::rc::Rc;

/// Every command the registry offers the palette, in registry order. Labels with a
/// `{placeholder}` (they need a live keymap) are left out.
pub fn commands() -> Vec<PaletteItem> {
    registry::SPECS
        .iter()
        .filter(|s| s.palette && !s.label.is_empty() && !s.label.contains('{'))
        .map(|s| {
            let action: Action = (s.action)();
            PaletteItem {
                label: s.label.to_string(),
                detail: "command".into(),
                keys: s.default_chords.first().map(|c| (*c).to_string()),
                action,
                light: None,
            }
        })
        .collect()
}

/// Paints one palette row into a one-line rect.
pub fn paint_row(it: &PaletteItem, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, _sel: bool) {
    let st = cx.style();
    let w = usize::from(a.width);
    let keys = it.keys.as_deref().unwrap_or("");
    let kw = keys.chars().count();
    let (lw, dw) = (w.saturating_sub(kw + 3), w / 4);
    let label_w = it
        .label
        .chars()
        .count()
        .min(lw.saturating_sub(dw + 1).max(8));
    b.set_stringn(a.x + 1, a.y, &it.label, label_w.min(lw), st);
    let dx = label_w + 2;
    if dx + 4 < lw {
        let muted = st.fg(cx.theme.color(Role::Muted));
        b.set_stringn(a.x + dx as u16, a.y, &it.detail, lw - dx, muted);
    }
    if kw > 0 && kw + 2 < w {
        let muted = st.fg(cx.theme.color(Role::Muted));
        b.set_stringn(a.x + (w - kw - 1) as u16, a.y, keys, kw, muted);
    }
}

/// Maps a key to a message.
pub type KeyFn<M> = Rc<dyn Fn(&KeyEvent) -> Option<M>>;

/// A leaf that owns the keyboard while its layer is open: it paints through `inner` (a popup)
/// and answers every key through `keys` (the cascivo dispatcher offers the focused node a key
/// first, so a layer that is not a node of its own would lose typed text to the shell below).
pub struct Keyed<M> {
    pub inner: Box<dyn Widget<M>>,
    pub keys: KeyFn<M>,
}

impl<M> Widget<M> for Keyed<M> {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        self.inner.render(area, buf, cx);
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
    fn focusable(&self) -> bool {
        true
    }
    fn traps_focus(&self) -> bool {
        true
    }
    fn on_key(&self, key: &KeyEvent) -> Option<M> {
        (self.keys)(key)
    }
}
