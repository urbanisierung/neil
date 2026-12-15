//! A windowed list over shared rows (plan 0.8, E1): paints only the visible rows, so a frame
//! costs O(viewport) whatever the length. The rows stay in the model (`Arc`/`Rc`, H4); the
//! leaf holds a row painter and the shared scroll state.

use super::{RenderCx, Widget};
use crate::rt::hits::{self, Target};
use cascivo_tui::widgets as kit;
use cascivo_tui::widgets::{NavKeys, Scroll};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::{Direction, Rect};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Scroll state shared between the model and the leaf. The window math, the deferred wheel
/// delta and the detach are the kit's [`Scroll`]; this adds what the model needs: a one-shot
/// "follow the selection" flag (the window otherwise stays put) and the visible row count
/// for page keys.
#[derive(Debug, Default)]
pub struct ListState {
    pub(super) scroll: Scroll,
    follow: Cell<bool>,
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
            .saturating_add_signed(self.scroll.pending())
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
        self.scroll.scroll_by_deferred(d as isize);
    }
    /// Starts a frame: records the view, adopts `len`, applies the wheel and attaches the
    /// window to the selection only when [`Self::follow`] asked for it.
    pub(super) fn sync(&self, area: Rect, len: usize) {
        let s = &self.scroll;
        s.set_view(area, 1);
        s.detach(); // the window stays put unless asked to follow
        s.follow(0, len, usize::from(area.height)); // adopt `len`, apply the wheel, clamp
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

/// The new selection for a navigation key, or `None` when it is not one (kit
/// [`NavKeys::apply`]: `j`/`k`, arrows, `g`/`G`, Home/End, pages). An empty list still
/// answers `0` for a nav key, as callers expect: the kit's documented recipe with
/// [`NavKeys::handles`].
pub fn nav(key: &KeyEvent, selected: usize, len: usize, page: u16) -> Option<usize> {
    let keys = NavKeys::default().jump(true).page(true);
    keys.apply(key, selected, len, usize::from(page))
        .or((len == 0 && keys.handles(key)).then_some(0))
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
            .selection_mono("reverse")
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
        for (line, i) in rows.into_inner() {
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

    /// Rows painted for one frame of `n` rows in a 60-line list.
    fn painted(n: usize) -> usize {
        let calls = Rc::new(Cell::new(0usize));
        let c = calls.clone();
        let area = Rect::new(0, 0, 200, 60);
        let v = Node::leaf(
            "grow",
            VList::new(
                "l",
                n,
                n / 2,
                ListState::new(),
                Rc::new(move |_, _, _: &mut Buffer, _: &RenderCx<'_>, _| c.set(c.get() + 1)),
                Rc::new(|i: usize| i),
            ),
        )
        .id("l");
        render(
            &v,
            area,
            &mut Buffer::empty(area),
            &Theme::default(),
            Some("l"),
        )
        .unwrap();
        calls.get()
    }

    /// The proof is the work done, not the clock: a frame paints the viewport's rows, whatever
    /// the length. Exact, so a noisy runner cannot move it.
    #[test]
    fn hundred_k_rows_paint_what_ten_k_paint() {
        assert_eq!(painted(10_000), 60);
        assert_eq!(painted(100_000), 60);
    }

    /// The clock check on top: 10k and 100k frames cost the same (O(n) would be 10x). The two
    /// sizes are sampled interleaved, so a slow patch on a shared runner hits both; the best
    /// of many frames is compared, and a noisy attempt is retried (a real regression fails
    /// every attempt).
    #[test]
    fn hundred_k_rows_cost_what_ten_k_cost() {
        let area = Rect::new(0, 0, 200, 60);
        let theme = Theme::default();
        let (r10, r100) = (rows(10_000), rows(100_000));
        let frame = |rows: &Arc<Vec<String>>, st: &Rc<ListState>, i: usize| {
            let mut b = Buffer::empty(area);
            let t = std::time::Instant::now();
            st.follow();
            let v = list(rows.clone(), (i * 977) % rows.len(), st.clone());
            render(&v, area, &mut b, &theme, Some("l")).unwrap();
            t.elapsed()
        };
        let (s10, s100) = (ListState::new(), ListState::new());
        for i in 0..20 {
            frame(&r10, &s10, i); // warm-up
            frame(&r100, &s100, i);
        }
        let mut last = String::new();
        for _ in 0..5 {
            let (mut small, mut big) = (std::time::Duration::MAX, std::time::Duration::MAX);
            for i in 0..200 {
                small = small.min(frame(&r10, &s10, i));
                big = big.min(frame(&r100, &s100, i));
            }
            if big.as_secs_f64() <= small.as_secs_f64() * 1.5 + 50e-6 {
                return;
            }
            last = format!("10k {small:?} vs 100k {big:?}");
        }
        panic!("{last}");
    }
}
