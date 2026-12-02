mod common;
use common::*;
use neil_core::SessionId;
use neil_runner::PtyGuard;
use neil_ui::{Action, Cmd, ReduceCtx, UiState, reduce};

fn no_guard(_: &SessionId) -> Option<PtyGuard> {
    None
}

#[test]
fn palette_runs_workflows_and_opens_the_log() {
    let c = cfg();
    let mut s = UiState {
        workflows: vec!["morning-triage".into()],
        ..Default::default()
    };
    let items = neil_ui::palette::snapshot(&s, &c, None, None, 0);
    let run = items
        .iter()
        .find(|i| i.label == "Run workflow: morning-triage")
        .expect("palette lists the workflow");
    assert_eq!(run.action, Action::RunWorkflow("morning-triage".into()));
    assert!(items.iter().any(|i| i.action == Action::ToggleWfLog));

    let ctx = ReduceCtx {
        cfg: &c,
        guard: &no_guard,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    let cmds = reduce(&mut s, run.action.clone(), &ctx);
    assert!(matches!(&cmds[..], [Cmd::RunWorkflow(n)] if n == "morning-triage"));
    assert!(s.wf_log_open, "the live log opens with the run");
    assert!(reduce(&mut s, Action::Cancel, &ctx).is_empty());
    assert!(!s.wf_log_open, "Esc closes it");
    reduce(&mut s, Action::ToggleWfLog, &ctx);
    assert!(s.wf_log_open);
}
