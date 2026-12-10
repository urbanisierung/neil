//! The terminal pane (plan E2, phase 2): a `neil-vt` grid painted in a leaf, keys and the
//! mouse into the PTY, selection, find, scrollback, resize and flood pacing.
//!
//! - [`host`]: one terminal behind a trait (a session's agent PTY, a local shell, a test
//!   engine). Only the feed thread calls it: the loop never touches a terminal (H3).
//! - [`feed`]: the feed thread. Reads a terminal when its screen changed, at most one frame
//!   in flight per terminal ([`Frame`] messages: flood pacing), debounces resizes.
//! - [`pane`], [`input`], [`select`], [`find`]: the leaf and the pure parts.

pub mod feed;
pub mod find;
pub mod host;
pub mod input;
pub mod pane;
pub mod select;

use neil_core::SessionId;
use neil_vt::InputModes;
use neil_vt::grid::Grid;
use std::sync::Arc;

/// Which terminal of a session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tab {
    /// The agent's own terminal.
    #[default]
    Agent,
    /// Local shell `n` (`sh n`).
    Shell(u8),
}

/// One terminal: a session and its tab.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TermKey {
    pub session: SessionId,
    pub tab: Tab,
}

/// One read of a terminal, made off the loop.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    /// The used rows of the view `back` lines into history.
    pub grid: Arc<Grid>,
    /// Lines the view is scrolled back, and how far it can go.
    pub back: usize,
    pub max_back: usize,
    pub modes: InputModes,
    /// The application shows its cursor (`DECTCEM`).
    pub cursor_visible: bool,
    /// The program in the terminal ended (the last screen stays readable).
    pub ended: bool,
}

impl Frame {
    /// The history line of the frame's first row (lines count from the oldest kept line).
    pub fn first_line(&self) -> usize {
        self.max_back.saturating_sub(self.back)
    }
}

/// Messages of the terminal area.
#[derive(Clone, Debug)]
pub enum Msg {}

pub fn update(_app: &mut crate::App, m: Msg, _fx: &mut crate::rt::Fx) {
    match m {}
}
