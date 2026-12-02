mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::Light;
use neil_ui::{Action, ToolLine, *};

fn views() -> Vec<SessionView> {
    vec![view("a", Light::Green, "working", None)]
}

fn state(v: &[SessionView]) -> UiState {
    let mut st = UiState::default();
    set_board(&mut st, board(&cfg(), v, BoardFilter::default()));
    st
}

fn guard(_: &neil_core::SessionId) -> Option<neil_runner::PtyGuard> {
    None
}

macro_rules! ctx {
    ($c:expr, $v:expr) => {
        ReduceCtx {
            cfg: &$c,
            guard: &guard,
            has_decision: &|_| false,
            view: &|id| $v.iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|_| None,
            now: 1000,
        }
    };
}

#[test]
fn palette_lists_registered_tools_and_shows_one() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    st.tools = vec![ToolLine {
        name: "gh".into(),
        detail: "GitHub reads [mcp] (2 allow / 0 deny)".into(),
    }];
    let all = neil_ui::palette::snapshot(&st, &c, None, None, 1000);
    let it = all
        .iter()
        .find(|i| i.label == "Tool: gh")
        .expect("tool listed");
    assert!(it.detail.starts_with("tool · GitHub reads"));
    let hits = neil_ui::palette::search(&all, "tool gh");
    assert_eq!(hits[0].label, "Tool: gh");
    let a = it.action.clone();
    assert!(matches!(a, Action::ToolInfo(_)));
    assert!(
        reduce(&mut st, a, &ctx).is_empty(),
        "no command, no process"
    );
    let t = st.toast.clone().unwrap();
    assert!(
        t.text.contains("gh") && t.text.contains("neil tools test gh"),
        "{}",
        t.text
    );
}

#[test]
fn no_tools_no_entries() {
    let (c, v) = (cfg(), views());
    let st = state(&v);
    let all = neil_ui::palette::snapshot(&st, &c, None, None, 1000);
    assert!(!all.iter().any(|i| i.label.starts_with("Tool: ")));
}
