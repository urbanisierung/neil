mod common;
use common::*;
use neil_core::SessionId;
use neil_runner::PtyGuard;
use neil_ui::{Action, Cmd, ReduceCtx, UiState, reduce};

fn no_guard(_: &SessionId) -> Option<PtyGuard> {
    None
}

#[test]
fn palette_offers_resume_for_sessions_left_by_a_restart() {
    let c = cfg();
    let id = SessionId::new();
    let mut s = UiState {
        resumable: vec![(id.clone(), "fix the build".into())],
        ..Default::default()
    };
    let items = neil_ui::palette::snapshot(&s, &c, None, None, 0);
    let it = items
        .iter()
        .find(|i| i.label == "Resume session: fix the build")
        .expect("palette lists the session");
    assert_eq!(it.action, Action::ResumeSession(id.clone()));
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &no_guard,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    let cmds = reduce(&mut s, it.action.clone(), &ctx);
    assert!(matches!(&cmds[..], [Cmd::Resume(i)] if *i == id));
    // nothing left → no entry
    let none = neil_ui::palette::snapshot(&UiState::default(), &c, None, None, 0);
    assert!(none.iter().all(|i| !i.label.starts_with("Resume session")));
}
