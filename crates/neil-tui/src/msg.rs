//! The root message. Complete after phase 0 (plan sec. 5): each area owns its sub-enum in its
//! own module and later lanes extend those, never this file.

use crate::{rt, term, views};

#[derive(Clone, Debug)]
pub enum Msg {
    /// The loop and the app's plumbing (board reads, quit, layers).
    Rt(rt::RtMsg),
    Line(views::line::Msg),
    Stage(views::stage::Msg),
    Term(term::Msg),
    Lens(views::lens::Msg),
    Layer(views::layers::Msg),
    Dialog(views::dialogs::Msg),
    Home(views::home::Msg),
    /// The three lanes (docs/design/tui/05-lanes.md).
    Lanes(views::lanes::Msg),
}
