//! The Charts palette entry and its action.
mod common;
use common::*;
use neil_ui::{Action, Cmd, ReduceCtx, UiState, palette, reduce};

#[test]
fn charts_in_palette_and_reduces() {
    let c = cfg();
    let items = palette::snapshot(&UiState::default(), &c, None, None, 0);
    assert!(
        items
            .iter()
            .any(|i| i.label == "Charts" && i.action == Action::OpenCharts)
    );
    let mut st = UiState::default();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    let cmds = reduce(&mut st, Action::OpenCharts, &ctx);
    assert!(matches!(cmds.as_slice(), [Cmd::OpenCharts]));
}
