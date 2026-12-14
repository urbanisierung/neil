//! The views, one module per area, and the view registry (plan sec. 5): one line per area
//! in [`update`]. Lanes change their own module, never these lines.

pub mod action_row;
pub mod dialogs;
pub mod facts;
pub mod home;
pub mod lanes;
pub mod layers;
pub mod left;
pub mod lens;
pub mod line;
pub mod stage;
pub mod status;
pub mod toasts;

use crate::rt::Fx;
use crate::ui::{Node, Text, col, row, text};
use crate::{App, Msg};

/// A key that types into a text field: a character with no `Ctrl`, `Alt` or meta (`Shift`
/// types too). The input rule (docs/design/tui/07-best-practices.md §5): while a text field
/// has the keyboard, every such key is text, never a shortcut.
pub fn types(k: &ratatui::crossterm::event::KeyEvent) -> bool {
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};
    matches!(k.code, KeyCode::Char(_))
        && !k
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
}

/// Whether a text field of the stage or of a hub lens has the keyboard (the fields of the
/// modal layers, dialogs, settings, home and lanes own every key already).
pub fn typing(app: &App) -> bool {
    let l = &app.lenses;
    !matches!(
        stage::drive::scope(app, app.now_ms()).focus(),
        neil_ui::ChordFocus::Object
    ) || (lens::open_hub(app).is_some()
        && (l.feed.0.editing()
            || l.ledger.0.editing()
            || l.diary.0.editing()
            || l.artifacts.editing
            || l.notices.editing
            || l.allow.editing
            || l.review_queue.preview.as_ref().is_some_and(|p| p.editable)))
        || app.watched.reply.is_some()
}

/// Routes a message to its area.
pub fn update(app: &mut App, msg: Msg, fx: &mut Fx) {
    match msg {
        Msg::Rt(m) => app.rt(m, fx),
        Msg::Line(m) => line::update(app, m, fx),
        Msg::Stage(m) => {
            if let stage::Msg::In(stage::drive::In::Focus(g), at) = &m {
                lanes::catchup::focus(app, *g, *at / 1000);
            }
            stage::update(app, m, fx)
        }
        Msg::Term(m) => crate::term::update(app, m, fx),
        Msg::Lens(m) => lens::update(app, m, fx),
        Msg::Layer(m) => layers::update(app, m, fx),
        Msg::Dialog(m) => dialogs::update(app, m, fx),
        Msg::Home(m) => home::update(app, m, fx),
        Msg::Lanes(m) => lanes::update(app, m, fx),
    }
}

/// Routes a pointer event to the area whose hit id it carries (`<area>` or `<area>.<part>`).
/// Each area maps its own targets; a click on the stage is a stage event (`drive::In`).
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<Msg> {
    let id = ev.target.as_ref()?.id.as_ref();
    let area = id.split('.').next().unwrap_or(id);
    if matches!(ev.act, crate::rt::MouseAct::Right) && area != "lanes" {
        return action_row::right_click(app, ev);
    }
    match area {
        "line" => line::mouse(app, ev),
        "left" => left::mouse(app, ev),
        "stage" | "pane" => stage::mouse(app, ev),
        "facts" => facts::mouse(app, ev),
        "actions" => action_row::mouse(app, ev),
        "layer" => layers::mouse(app, ev),
        "home" => home::mouse(app, ev),
        "lanes" => lanes::mouse(app, ev),
        "dlg" => dialogs::mouse(app, ev),
        _ => None,
    }
}

/// The shell: Line, then Left · Stage · Facts by width class, then the action row; layers
/// on top.
pub fn view(app: &App) -> Node<Msg> {
    let _memo = stage::drive::ViewBuild::start(app);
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
    if let Some(n) = stage::session::full(app) {
        return n;
    }
    let lanes = lanes::on(app);
    let mut root = vec![line::view(app)];
    if let Some(b) = layers::setup::banner(app) {
        root.push(b);
    }
    if lanes {
        root.push(lanes::view::body(app));
        root.push(match app.layers.is_empty() && app.dialogs.open.is_none() {
            true => lanes::view::footer(app),
            false => action_row::view(app),
        });
    } else {
        let mut body: Vec<Node<Msg>> = Vec::with_capacity(3);
        if let Some(w) = app.fit.left {
            body.push(left::view(app, w));
        }
        body.push(stage::view(app));
        if let Some(w) = app.fit.facts.filter(|_| facts::on(app)) {
            body.push(facts::view(app, w));
        }
        root.push(row("grow", body));
        root.push(action_row::view(app));
    }
    if !lanes && app.fit.left.is_none() && app.left_open {
        root.push(left::overlay(app));
    }
    if !lanes && app.fit.facts.is_none() && facts::on_overlay(app) {
        root.push(facts::overlay(app));
    }
    if let Some(n) = lanes.then(|| lanes::view::overlay(app)).flatten() {
        root.push(n);
    }
    if let Some(n) = layers::stage_layer(app) {
        root.push(n);
    }
    if let Some(n) = layers::confirm::view(app) {
        root.push(n);
    }
    if let Some(l) = app.layers.last() {
        root.push(layers::view(app, *l));
    }
    if let Some(d) = dialogs::view(app) {
        root.push(d);
    }
    if let Some(p) = home::paste::view(app) {
        root.push(p);
    }
    root.extend(toasts::perf_view(app));
    root.extend(toasts::toast_view(app));
    // Last: the kit's context menu traps the keyboard while open.
    if let Some(m) = &app.term.menu {
        root.push(crate::term::menu::view(m, |m| {
            Msg::Term(crate::term::Msg::Menu(m))
        }));
    }
    col("", root)
}
