//! Ledger lens. Phase 3 (3.5). A thin shell over [`super::feed::Hub`] (the shared hub-view
//! rendering); rows, detail, footer and keys come from `neil_ui::views::ledger`.

use super::feed::{Hub, Ops, mouse_of};
use crate::rt::{Fx, MouseIn};
use crate::ui::Node;
use crate::{App, Msg as RootMsg};
use neil_ui::registry::ViewId;
use neil_ui::views::{DetailLine, LineStyle, ViewData};
use ratatui::crossterm::event::KeyEvent;
use std::sync::Arc;

pub use neil_ui::views::ledger::Data;

/// The focus and hit id of the Ledger list.
pub const ID: &str = "lens.ledger";

/// Messages of this lens.
#[derive(Clone, Debug)]
pub enum Msg {
    /// Fresh data from a job.
    Loaded(Arc<Data>),
    Key(KeyEvent),
    /// A click on visible row `i`.
    Click(usize),
    /// Wheel: rows, positive down; the selection stays.
    Scroll(i32),
}

/// The lens's state, kept in the app (`App::lenses`).
#[derive(Debug)]
pub struct State(pub Hub);

impl Default for State {
    fn default() -> Self {
        Self(Hub::new(ViewId::Ledger, ops()))
    }
}

/// Ledger's own functions only (see [`super::feed::Ops`]).
fn ops() -> Ops {
    use neil_ui::views::ledger as v;
    Ops {
        screen: |ui, km| {
            let lines = v::detail(ui)
                .into_iter()
                .map(|t| DetailLine::new(LineStyle::Plain, t))
                .collect();
            let p = (v::rows(ui), v::title(ui), lines, v::inspector(ui));
            let p = (
                p.0,
                p.1,
                p.2,
                p.3,
                v::empty(ui, km),
                v::error(ui),
                v::footer(ui, km),
            );
            neil_ui::views::screen_from(ui, ViewId::Ledger, p)
        },
        reduce: v::reduce,
        edit: v::edit_key,
    }
}

pub fn update(app: &mut App, m: Msg, _fx: &mut Fx) {
    let h = &mut app.lenses.ledger.0;
    match m {
        Msg::Loaded(d) => h.load(ViewData::Ledger((*d).clone())),
        Msg::Key(k) => {
            h.key(&k);
            super::feed::dispatch(app, |l| &mut l.ledger.0);
        }
        Msg::Click(i) => h.click(i),
        Msg::Scroll(d) => h.list.scroll(d),
    }
}

pub fn view(app: &App) -> Node<RootMsg> {
    app.lenses
        .ledger
        .0
        .view(ID, |k| RootMsg::Lens(super::Msg::Ledger(Msg::Key(k))))
}

/// Maps a mouse event on the Ledger list to a message (the app's `mouse` calls it).
pub fn mouse(ev: &MouseIn) -> Option<Msg> {
    mouse_of(ID, ev, Msg::Click, Msg::Scroll)
}
