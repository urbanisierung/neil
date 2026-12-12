//! Palette: an ended cloud session with a known claude.ai id can be re-attached or teleported.
mod common;
use common::*;
use neil_core::{Light, Location, SessionId};
use neil_orchestrator::CloudFollow;
use neil_runner::PtyGuard;
use neil_ui::{Action, Cmd, ReduceCtx, UiState, reduce};

fn no_guard(_: &SessionId) -> Option<PtyGuard> {
    None
}

fn labels(s: &UiState, v: &neil_board::SessionView) -> Vec<String> {
    neil_ui::palette::snapshot(s, &cfg(), Some(v), None, 0)
        .into_iter()
        .map(|i| i.label)
        .collect()
}

#[test]
fn ended_cloud_session_offers_attach_and_teleport() {
    let c = cfg();
    let id = "01890000-0000-7000-8000-000000000001";
    let mut v = view(id, Light::Grey, "done", None);
    v.location = Location::Cloud;
    v.facts.status = "exited".into();
    v.cloud_session_id = Some("session_01AbCdEfGhIjKl".into());
    let mut st = UiState {
        selected: Some(sid(id)),
        ..Default::default()
    };
    let l = labels(&st, &v);
    assert!(
        l.iter().any(|x| x == "Send message to cloud session…"),
        "{l:?}"
    );
    assert!(
        l.iter()
            .any(|x| x == "Teleport cloud session to this machine")
    );
    let vv = v.clone();
    let view_of = move |_: &SessionId| Some(vv.clone());
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &no_guard,
        has_decision: &|_| false,
        view: &view_of,
        screen: &|_| None,
        now: 0,
    };
    // claude refuses `--cloud <id>` without `-p`: a prompt asks for the message, and Enter
    // sends it (`claude -p "<message>" --cloud <id>`).
    let cmds = reduce(&mut st, Action::CloudAttach, &ctx);
    assert!(cmds.is_empty(), "{cmds:?}");
    match &mut st.mode {
        neil_ui::model::Mode::CloudSend { buf, id: i } if *i == sid(id) => buf.set_text("hi"),
        m => panic!("{m:?}"),
    }
    let cmds = reduce(&mut st, Action::Submit, &ctx);
    assert!(
        matches!(&cmds[..], [Cmd::SendCloud { id: i, message }] if *i == sid(id) && message == "hi"),
        "{cmds:?}"
    );
    let cmds = reduce(&mut st, Action::CloudTeleport, &ctx);
    assert!(matches!(
        &cmds[..],
        [Cmd::FollowCloud(_, CloudFollow::Teleport)]
    ));

    // running, local, or no id → not offered
    for f in [
        |v: &mut neil_board::SessionView| v.facts.status = "running".into(),
        |v: &mut neil_board::SessionView| v.location = Location::Local,
        |v: &mut neil_board::SessionView| v.cloud_session_id = None,
    ] {
        let mut w = v.clone();
        f(&mut w);
        assert!(
            !labels(&st, &w)
                .iter()
                .any(|x| x.starts_with("Send message to cloud"))
        );
    }
}

#[test]
fn attach_is_hidden_when_the_account_cannot_attach() {
    let c = cfg();
    let id = "01890000-0000-7000-8000-000000000002";
    let mut v = view(id, Light::Green, "in_cloud", None);
    v.location = Location::Cloud;
    v.facts.status = "exited".into();
    v.cloud_session_id = Some("session_013rdtRmtj82hdAobEo7kNqu".into());
    let mut st = UiState {
        selected: Some(sid(id)),
        attach_unavailable: vec![v.profile.clone()],
        ..Default::default()
    };
    let l = labels(&st, &v);
    assert!(
        !l.iter().any(|x| x.starts_with("Send message to cloud")),
        "{l:?}"
    );
    assert!(
        l.iter()
            .any(|x| x == "Teleport cloud session to this machine")
    );
    let vv = v.clone();
    let view_of = move |_: &SessionId| Some(vv.clone());
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &no_guard,
        has_decision: &|_| false,
        view: &view_of,
        screen: &|_| None,
        now: 0,
    };
    assert!(reduce(&mut st, Action::CloudAttach, &ctx).is_empty());
    assert!(st.toast.is_some());
}
