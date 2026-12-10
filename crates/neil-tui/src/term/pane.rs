//! The terminal pane (plan 2.1, 2.3): an `Arc<Grid>` from `neil-vt` painted in a leaf.
//!
//! TASK 2.1 (to implement): see `TermPane` and `paint` below. Only this file (plus its
//! tests and `tests/snapshots/term/`) is in scope.

use super::Frame;
use crate::ui::{RenderCx, Widget};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::Rect;
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

/// A highlight over cells of the shown rows (selection, find matches), computed by the
/// term module before the view is built. `row` is the index into `Frame::grid.rows`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub row: u16,
    /// Columns `c0..c1` (end exclusive).
    pub c0: u16,
    pub c1: u16,
    pub kind: MarkKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Selection,
    Match,
    /// The current find match.
    Current,
}

/// What the pane keeps between frames (shared by the model and the leaf, like
/// `ui::vlist::ListState`): the cell rect of the last paint and the per-row cache.
#[derive(Default)]
pub struct PaneState {
    /// The rect the grid was painted into in the last frame (mouse mapping, PTY size).
    pub area: Cell<Rect>,
}

/// The leaf.
pub struct TermPane<M> {
    /// Hit id (the mouse reaches `term::raw_mouse` through it).
    pub id: Cow<'static, str>,
    pub frame: Frame,
    pub state: Rc<PaneState>,
    /// The pane has terminal focus: the host cursor sits at the grid's cursor.
    pub live_focus: bool,
    pub marks: Rc<[Mark]>,
    /// Keys while focused (terminal focus routing lives in `term::input`).
    pub on_key: Rc<dyn Fn(&KeyEvent) -> Option<M>>,
}

impl<M> Widget<M> for TermPane<M> {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let _ = (area, buf, cx);
        todo!("2.1")
    }
    fn focusable(&self) -> bool {
        true
    }
    fn on_key(&self, key: &KeyEvent) -> Option<M> {
        (self.on_key)(key)
    }
}
