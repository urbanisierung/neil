//! The one door to cascivo-tui (plan H8, E1). Views import cascivo only through here, so
//! replacing it by plain ratatui (option D) touches this module and nothing else.
//!
//! Neil's own components live next to it; each is a cascivo [`Widget`] over
//! `(Rect, &mut Buffer)` and does not depend on cascivo's tree.

pub use cascivo_tui::prelude::{
    App as CascivoApp, ClassStyle, Col, ColorDepth, Dispatch, Focus, Keymap, Kind, LayoutOut,
    NARROW_COLS, Node, NodeKind, Placement, RenderCx, Role, StateFlags, Text, Theme, Widget,
    button, card, col, dispatch, heading, input, keyhints, list, progress, render, row, spacer,
    sparkline, statusbar, table, tabs, text, toast, toasts,
};
/// Kit helpers that replaced Neil's own: OSC 52 copy, OSC 8 links, spinner, styled runs.
pub use cascivo_tui::widgets::{
    Command, OSC52_MAX, Run, Spinner, clipboard_copy_truncated, context_menu, hyperlink, rich,
    spinner, spinner_frame,
};

pub mod chart;
pub mod form;
pub mod icons;
pub mod palette;
pub mod popup;
pub mod scroll;
pub mod select;
pub mod split;
pub mod textarea;
pub mod theme;
pub mod tone;
pub mod tree;
pub mod vlist;
pub mod vtable;

/// cascivo's modal in the focused frame ([`theme::MODAL`]).
pub fn modal<M: Clone + 'static>(title: &str, body: Node<M>, on_close: M) -> Node<M> {
    cascivo_tui::prelude::modal(title, body, on_close).class(theme::MODAL)
}
