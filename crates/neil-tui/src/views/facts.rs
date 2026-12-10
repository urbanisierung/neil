//! The Facts column (plan E5). Phase 0: the selected session's title, repo and state;
//! phase 1 (1.5) fills it from the model.

use crate::ui::{Node, Text, col, heading, modal, text};
use crate::{App, Msg, rt::RtMsg};

fn body(app: &App) -> Vec<Node<Msg>> {
    let Some(r) = app.fleet.rows.get(app.selected) else {
        let t: Text = text("No session selected.").class("text-muted");
        return vec![heading("Facts"), Node::from(t)];
    };
    let title: Text = text(r.title.as_str()).class("wrap bold");
    let repo: Text =
        text(r.repo.as_deref().unwrap_or("no repository")).class("text-muted truncate");
    let state: Text = text(format!("state: {}", r.state)).class("truncate");
    vec![heading("Facts"), title.into(), repo.into(), state.into()]
}

pub fn view(app: &App, width: u16) -> Node<Msg> {
    col(&format!("w-{width} border px-1 shrink-0"), body(app))
}

/// Compact and narrow: the column as an overlay (`Alt+B` toggles, `Esc` closes).
pub fn overlay(app: &App) -> Node<Msg> {
    modal("Facts", col("w-40", body(app)), Msg::Rt(RtMsg::CloseLayer))
}

/// A pointer event on the Facts column (1.5).
pub fn mouse(_app: &App, _ev: &crate::rt::MouseIn) -> Option<Msg> {
    None
}
