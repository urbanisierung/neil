//! Anchored popups (plan 0.8): placement next to an anchor (below, else above; kept on
//! screen), and a leaf that paints a framed box there on a higher hit layer. cascivo places
//! overlays only centred or bottom-right; this covers menus and object actions.

use super::{RenderCx, Role, Widget};
use crate::rt::hits::{self, Target};
use ratatui::buffer::Buffer;
use ratatui::layout::{Direction, Rect};
use ratatui::widgets::{Block, BorderType, Clear, Widget as _};
use std::borrow::Cow;
use std::rc::Rc;

/// Where a `w`x`h` popup goes for an anchor rect on `screen`.
pub fn place(anchor: Rect, w: u16, h: u16, screen: Rect) -> Rect {
    let w = w.min(screen.width);
    let h = h.min(screen.height);
    let below = anchor.bottom();
    let y = if below + h <= screen.bottom() {
        below
    } else if anchor.y >= screen.y + h {
        anchor.y - h
    } else {
        screen.bottom() - h
    };
    let x = anchor.x.min(screen.right() - w).max(screen.x);
    Rect::new(x, y, w, h)
}

/// Paints the popup's content into its inner rect.
pub type BodyFn = dyn Fn(Rect, &mut Buffer, &RenderCx<'_>);

/// A popup leaf. Give it the whole frame (an overlay node with `w-full h-full`); it paints
/// only its box, on hit layer `layer`, and blocks the pointer over the box.
pub struct Popup {
    pub id: Cow<'static, str>,
    pub anchor: Rect,
    pub size: (u16, u16),
    pub title: Cow<'static, str>,
    pub layer: u8,
    pub body: Rc<BodyFn>,
}

impl<M> Widget<M> for Popup {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let r = place(self.anchor, self.size.0, self.size.1, area);
        let old = hits::set_layer(self.layer);
        hits::push(r, Target::block());
        Clear.render(r, buf);
        let st = cx.style().bg(cx.theme.color(Role::Surface2));
        buf.set_style(r, st);
        let b = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(st.fg(cx.theme.color(Role::BorderStrong)))
            .title(self.title.as_ref());
        let inner = b.inner(r);
        b.render(r, buf);
        hits::push(inner, Target::new(self.id.clone()));
        (self.body)(inner, buf, cx);
        hits::set_layer(old);
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_below_above_and_clamped() {
        let s = Rect::new(0, 0, 80, 24);
        assert_eq!(
            place(Rect::new(10, 2, 5, 1), 20, 5, s),
            Rect::new(10, 3, 20, 5)
        );
        assert_eq!(
            place(Rect::new(10, 22, 5, 1), 20, 5, s),
            Rect::new(10, 17, 20, 5)
        );
        assert_eq!(
            place(Rect::new(75, 2, 5, 1), 20, 5, s),
            Rect::new(60, 3, 20, 5)
        );
        assert_eq!(place(Rect::new(0, 2, 5, 20), 20, 30, s).height, 24);
    }
}
