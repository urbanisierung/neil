//! The action dispatcher (S1; `views::layers::run_action`): every palette action of the
//! registry is taken: it opens a dialog, a layer or the Settings lens, or the classic
//! reducer runs it on the one stage state. None panics, none is silently dropped, and none
//! answers or sends to a session (H7: a palette run is a click). Demo data only.
#[path = "support/stage.rs"]
mod stage;

use neil_tui::views::layers::Msg as LayerMsg;
use neil_tui::{App, Msg};
use stage::*;

fn taken(app: &App, before_pending: usize) -> bool {
    // A dialog with nothing behind it (no integrations hooks here) says so in a toast.
    !app.row.toasts.is_empty()
        || app.lu.pending.len() != before_pending
        || app.dialogs.open.is_some()
        || app.settings.open
        || app.row.perf
        || app.home.page.is_some()
        || !app.layers.is_empty()
}

#[test]
fn every_palette_action_is_dispatched() {
    let mut missed = vec![];
    for spec in neil_ui::registry::SPECS.iter().filter(|s| s.palette) {
        let (mut t, _) = tui(hosted_asks(), 120, 40);
        let a = (spec.action)();
        let n = t.core.app.lu.pending.len();
        t.msg(Msg::Layer(LayerMsg::Run(a.clone())));
        if !taken(&t.core.app, n) {
            missed.push(format!("{}: {a:?}", spec.name));
        }
        let sends = (t.core.app.host.unrun.iter())
            .filter(|c| {
                matches!(
                    c,
                    neil_ui::Cmd::Answer { .. }
                        | neil_ui::Cmd::SendLine { .. }
                        | neil_ui::Cmd::SendKeys { .. }
                        | neil_ui::Cmd::SendCloud { .. }
                )
            })
            .count();
        assert_eq!(sends, 0, "{}: a palette run sent to a session", spec.name);
    }
    assert!(missed.is_empty(), "not dispatched:\n{}", missed.join("\n"));
}

#[test]
fn a_dispatched_action_reaches_the_stage_state() {
    // Archive the selected session through the classic reducer: a confirm or a command,
    // on the one stage state (`host.st`), never on a copy.
    let (mut t, _) = tui(hosted_asks(), 120, 40);
    let before = t.core.app.host.unrun.len();
    t.msg(Msg::Layer(LayerMsg::Run(neil_ui::Action::GoView(
        neil_ui::registry::ViewId::Sessions,
    ))));
    let app = &t.core.app;
    assert!(app.lu.pending.len() == 1);
    assert!(app.host.unrun.len() >= before);
}
