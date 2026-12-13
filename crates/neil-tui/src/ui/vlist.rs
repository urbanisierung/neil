//! A windowed list over shared rows (plan 0.8, E1): paints only the visible rows, so a frame
//! costs O(viewport) whatever the length. The rows stay in the model (`Arc`/`Rc`, H4); the
//! leaf holds a row painter and the shared scroll state.

use super::{RenderCx, Widget};
use crate::rt::hits::{self, Target};
use cascivo_tui::prelude::ColorDepth;
use cascivo_tui::widgets as kit;
use cascivo_tui::widgets::{NavKeys, Scroll};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Direction, Rect};
use ratatui::style::{Modifier, Style};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Scroll state shared between the model and the leaf. The window math is the kit's
/// [`Scroll`]; this adds what the model needs: a one-shot "follow the selection" flag (the
/// window otherwise stays put), a wheel offset applied against the *next* frame's length,
/// and the visible row count for page keys.
#[derive(Debug, Default)]
pub struct ListState {
    pub(super) scroll: Scroll,
    follow: Cell<bool>,
    /// Wheel rows not yet applied (the length they clamp against is the next frame's).
    pending: Cell<isize>,
    rows: Cell<u16>,
}

impl ListState {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }
    /// First visible row, wheel included (clamped by the next frame).
    pub fn top(&self) -> usize {
        self.scroll
            .offset()
            .saturating_add_signed(self.pending.get())
    }
    /// Visible rows in the last frame.
    pub fn rows(&self) -> u16 {
        self.rows.get()
    }
    /// The next frame scrolls the selection into view.
    pub fn follow(&self) {
        self.follow.set(true);
    }
    /// Scroll by `d` rows (wheel); the selection stays where it is.
    pub fn scroll(&self, d: i32) {
        self.pending
            .set(self.pending.get().saturating_add(d as isize));
    }
    /// Starts a frame: records the view, adopts `len`, applies the wheel and attaches the
    /// window to the selection only when [`Self::follow`] asked for it.
    pub(super) fn sync(&self, area: Rect, len: usize) {
        let s = &self.scroll;
        s.set_view(area, 1);
        s.scroll_by(0); // detach: the window stays put unless asked to follow
        s.follow(0, len, usize::from(area.height)); // adopt `len`, clamp the offset
        let d = self.pending.take();
        if d != 0 {
            s.scroll_by(d);
        }
        if self.follow.replace(false) {
            s.follow_once();
        }
        self.rows.set(area.height);
    }
    /// [`Self::window`] for a list painted in `area` (remembers where, see [`Self::row_at`]).
    pub fn window_in(&self, area: Rect, len: usize, selected: usize) -> std::ops::Range<usize> {
        self.sync(area, len);
        let rows = usize::from(area.height);
        if rows == 0 {
            let top = self.scroll.offset();
            return top..top;
        }
        let top = self
            .scroll
            .follow(selected.min(len.saturating_sub(1)), len, rows);
        top..len.min(top + rows)
    }
    /// The screen cell of row `i` in the last frame, when it was visible.
    pub fn row_at(&self, i: usize) -> Option<(u16, u16)> {
        self.scroll.row_at(i)
    }
    /// The window for `len` rows in `rows` lines with `selected`; updates the state.
    pub fn window(&self, len: usize, rows: u16, selected: usize) -> std::ops::Range<usize> {
        self.window_in(Rect::new(0, 0, 0, rows), len, selected)
    }
}

/// The new selection for a navigation key, or `None` when it is not one.
pub fn nav(key: &KeyEvent, selected: usize, len: usize, page: u16) -> Option<usize> {
    if key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    let last = len.saturating_sub(1);
    let page = usize::from(page.max(1));
    Some(match key.code {
        KeyCode::Char('j') | KeyCode::Down => (selected + 1).min(last),
        KeyCode::Char('k') | KeyCode::Up => selected.saturating_sub(1),
        KeyCode::PageDown => (selected + page).min(last),
        KeyCode::PageUp => selected.saturating_sub(page),
        KeyCode::Char('G') | KeyCode::End => last,
        KeyCode::Char('g') | KeyCode::Home => 0,
        _ => return None,
    })
}

/// Paints row `i` into a one-line rect; `selected` tells it to use the selection style.
pub type RowFn = dyn Fn(usize, Rect, &mut Buffer, &RenderCx<'_>, bool);

/// The windowed list leaf: the kit [`cascivo_tui::widgets::VList`] (window, selection style,
/// keys) with Neil's row painter, shared [`ListState`] and hit map.
pub struct VList<M> {
    pub id: Cow<'static, str>,
    pub len: usize,
    pub selected: usize,
    pub state: Rc<ListState>,
    kit: kit::VList<M>,
}

impl<M: 'static> VList<M> {
    pub fn new(
        id: impl Into<Cow<'static, str>>,
        len: usize,
        selected: usize,
        state: Rc<ListState>,
        row: Rc<RowFn>,
        select: Rc<dyn Fn(usize) -> M>,
    ) -> Self {
        let kit = kit::vlist(len, selected, move |i| select(i), |_| Vec::new())
            .marker("")
            .selection_class("bg-selection bold")
            .nav_keys(NavKeys::default().jump(true).page(true))
            .scroll(&state.scroll)
            .paint(move |i, a, b, cx, sel| row(i, a, b, cx, sel));
        Self {
            id: id.into(),
            len,
            selected,
            state,
            kit,
        }
    }

    /// Letters type instead of moving: `j`/`k`/`g`/`G` are not navigation, for a list under
    /// a text field (arrows and pages still move).
    #[must_use]
    pub fn arrows_only(mut self) -> Self {
        self.kit = self.kit.nav_keys(NavKeys::arrows_only());
        self
    }
}

impl<M> Widget<M> for VList<M> {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        hits::push(area, Target::new(self.id.clone()));
        self.state.sync(area, self.len);
        if self.len == 0 {
            return;
        }
        let rows = RefCell::new(Vec::new());
        self.kit.render(area, buf, &cx.with_item_sink(&rows));
        let mono = cx.theme.depth() == ColorDepth::None;
        for (line, i) in rows.into_inner() {
            if mono && i == self.selected {
                buf.set_style(line, Style::new().add_modifier(Modifier::REVERSED));
            }
            hits::push(line, Target::new(self.id.clone()).item(i));
        }
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
    fn focusable(&self) -> bool {
        true
    }
    fn on_key(&self, key: &KeyEvent) -> Option<M> {
        let msg = self.kit.on_key(key);
        if msg.is_some() {
            self.state.follow();
        }
        msg
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{Node, Theme, render};
    use std::sync::Arc;

    fn list(rows: Arc<Vec<String>>, sel: usize, st: Rc<ListState>) -> Node<usize> {
        let r = rows.clone();
        Node::leaf(
            "grow",
            VList::new(
                "l",
                rows.len(),
                sel,
                st,
                Rc::new(move |i, a, b: &mut Buffer, _: &RenderCx<'_>, _| {
                    b.set_stringn(
                        a.x,
                        a.y,
                        &r[i],
                        usize::from(a.width),
                        ratatui::style::Style::new(),
                    );
                }),
                Rc::new(|i| i),
            ),
        )
        .id("l")
    }

    fn rows(n: usize) -> Arc<Vec<String>> {
        Arc::new((0..n).map(|i| format!("demo row {i:06}")).collect())
    }

    #[test]
    fn window_follows_selection_and_wheel_does_not() {
        let st = ListState::new();
        assert_eq!(st.window(100, 10, 0), 0..10);
        st.follow();
        assert_eq!(st.window(100, 10, 15), 6..16);
        st.scroll(50);
        assert_eq!(st.window(100, 10, 15), 56..66);
        st.scroll(1000);
        assert_eq!(st.window(100, 10, 15), 90..100);
    }

    #[test]
    fn hundred_k_rows_cost_what_ten_k_cost() {
        fn best(n: usize) -> std::time::Duration {
            let rows = rows(n);
            let st = ListState::new();
            let area = Rect::new(0, 0, 200, 60);
            let theme = Theme::default();
            let mut best = std::time::Duration::MAX;
            for i in 0..40 {
                let mut b = Buffer::empty(area);
                let t = std::time::Instant::now();
                st.follow();
                let v = list(rows.clone(), (i * 977) % n, st.clone());
                render(&v, area, &mut b, &theme, Some("l")).unwrap();
                best = best.min(t.elapsed());
            }
            best
        }
        best(1000); // warm-up
        let (small, big) = (best(10_000), best(100_000));
        assert!(
            big.as_secs_f64() <= small.as_secs_f64() * 1.5 + 50e-6,
            "10k {small:?} vs 100k {big:?}"
        );
    }
}
