//! A windowed list over shared rows (plan 0.8, E1): paints only the visible rows, so a frame
//! costs O(viewport) whatever the length. The rows stay in the model (`Arc`/`Rc`, H4); the
//! leaf holds a row painter and the shared scroll state.

use super::{RenderCx, Widget};
use crate::rt::hits::{self, Target};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Direction, Rect};
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

/// Scroll state shared between the model and the leaf (the leaf corrects it while painting).
#[derive(Debug, Default)]
pub struct ListState {
    top: Cell<usize>,
    follow: Cell<bool>,
    rows: Cell<u16>,
    /// Top-left cell of the list in the last frame (anchors popups to a row).
    origin: Cell<(u16, u16)>,
}

impl ListState {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }
    /// First visible row.
    pub fn top(&self) -> usize {
        self.top.get()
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
        self.top
            .set(self.top.get().saturating_add_signed(d as isize));
    }
    /// [`Self::window`] for a list painted in `area` (remembers where, see [`Self::row_at`]).
    pub fn window_in(&self, area: Rect, len: usize, selected: usize) -> std::ops::Range<usize> {
        self.origin.set((area.x, area.y));
        self.window(len, area.height, selected)
    }
    /// The screen cell of row `i` in the last frame, when it was visible.
    pub fn row_at(&self, i: usize) -> Option<(u16, u16)> {
        let (top, n) = (self.top.get(), usize::from(self.rows.get()));
        let (x, y) = self.origin.get();
        (i >= top && i < top + n).then(|| (x, y + (i - top) as u16))
    }
    /// The window for `len` rows in `rows` lines with `selected`; updates the state.
    pub fn window(&self, len: usize, rows: u16, selected: usize) -> std::ops::Range<usize> {
        let n = usize::from(rows);
        let mut top = self.top.get().min(len.saturating_sub(n));
        if self.follow.replace(false) {
            if selected < top {
                top = selected;
            } else if selected >= top + n {
                top = selected + 1 - n;
            }
        }
        self.top.set(top);
        self.rows.set(rows);
        top..len.min(top + n)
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

/// The windowed list leaf.
pub struct VList<M> {
    pub id: Cow<'static, str>,
    pub len: usize,
    pub selected: usize,
    pub state: Rc<ListState>,
    pub row: Rc<RowFn>,
    /// The message for a new selection (keys).
    pub select: Rc<dyn Fn(usize) -> M>,
    /// `false`: letters (`j`/`k`/`g`/`G`) are not navigation, for a list under a text
    /// field that types them (arrows and pages still move).
    pub letters: bool,
}

impl<M> VList<M> {
    pub fn new(
        id: impl Into<Cow<'static, str>>,
        len: usize,
        selected: usize,
        state: Rc<ListState>,
        row: Rc<RowFn>,
        select: Rc<dyn Fn(usize) -> M>,
    ) -> Self {
        Self {
            id: id.into(),
            len,
            selected,
            state,
            row,
            select,
            letters: true,
        }
    }

    /// Letters type instead of moving (see [`VList::letters`]).
    #[must_use]
    pub fn arrows_only(mut self) -> Self {
        self.letters = false;
        self
    }
}

impl<M> Widget<M> for VList<M> {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        hits::push(area, Target::new(self.id.clone()));
        let base = cx.style();
        let sel = crate::ui::theme::selected(cx, base);
        for (y, i) in self
            .state
            .window_in(area, self.len, self.selected)
            .enumerate()
        {
            let line = Rect::new(area.x, area.y + y as u16, area.width, 1);
            let is_sel = i == self.selected;
            if is_sel {
                buf.set_style(line, sel);
            }
            (self.row)(i, line, buf, cx, is_sel);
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
        if !self.letters && matches!(key.code, KeyCode::Char(_)) {
            return None;
        }
        let i = nav(key, self.selected, self.len, self.state.rows())?;
        self.state.follow();
        Some((self.select)(i))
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
