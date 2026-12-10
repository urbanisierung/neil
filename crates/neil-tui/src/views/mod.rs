//! The views, one module per area, and the view registry (plan sec. 5): one line per area
//! in [`update`]. Lanes change their own module, never these lines.

pub mod action_row;
pub mod dialogs;
pub mod facts;
pub mod home;
pub mod layers;
pub mod left;
pub mod lens;
pub mod line;
pub mod stage;

use crate::rt::Fx;
use crate::ui::{Node, Text, col, row, text};
use crate::{App, Msg};

/// Routes a message to its area.
pub fn update(app: &mut App, msg: Msg, fx: &mut Fx) {
    match msg {
        Msg::Rt(m) => app.rt(m, fx),
        Msg::Line(m) => line::update(app, m, fx),
        Msg::Stage(m) => stage::update(app, m, fx),
        Msg::Term(m) => crate::term::update(app, m, fx),
        Msg::Lens(m) => lens::update(app, m, fx),
        Msg::Layer(m) => layers::update(app, m, fx),
        Msg::Dialog(m) => dialogs::update(app, m, fx),
        Msg::Home(m) => home::update(app, m, fx),
    }
}

/// The shell: Line, then Left · Stage · Facts by width class, then the action row; layers
/// on top.
pub fn view(app: &App) -> Node<Msg> {
    if app.fit.too_small || app.rows < neil_ui::stage::fit::MIN_ROWS {
        let t: Text = text(format!(
            "Neil needs at least {}x{} cells (now {}x{}). Ctrl+Q quits.",
            neil_ui::stage::fit::MIN_COLS,
            neil_ui::stage::fit::MIN_ROWS,
            app.cols,
            app.rows
        ))
        .class("wrap");
        return col("p-1", [Node::from(t)]);
    }
    let mut body: Vec<Node<Msg>> = Vec::with_capacity(3);
    if let Some(w) = app.fit.left {
        body.push(left::view(app, w));
    }
    body.push(
        app.lenses
            .open
            .map_or_else(|| stage::view(app), |w| lens::view(app, w)),
    );
    if let Some(w) = app.fit.facts {
        body.push(facts::view(app, w));
    }
    let mut root = vec![line::view(app), row("grow", body), action_row::view(app)];
    if app.fit.left.is_none() && app.left_open {
        root.push(left::overlay(app));
    }
    if app.fit.facts.is_none() && app.facts_open {
        root.push(facts::overlay(app));
    }
    if let Some(l) = app.layers.last() {
        root.push(layers::view(app, *l));
    }
    if let Some(d) = dialogs::view(app) {
        root.push(d);
    }
    col("", root)
}
