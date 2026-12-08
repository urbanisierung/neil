//! Cloud loop UI (roadmap-next 4.2 steps 3-4, 5.3): the usage pill, the local request card,
//! the local terminal tab and the result preview.
mod common;
use common::*;
use neil_core::Light;
use neil_ui::UiState;
use neil_ui::registry::ViewId;
use neil_ui::views::ledger::limits::{Level, LimitLine, LimitsView};

fn line(profile: &str, label: &str, pct: f64, level: Level) -> LimitLine {
    LimitLine {
        profile: profile.into(),
        label: label.into(),
        pct: Some(pct),
        level,
        reset: "resets 14:20 · in 1h 40m".into(),
        ..Default::default()
    }
}

fn usage_pill(st: &UiState) -> neil_ui::view::Pill {
    neil_ui::view::top_bar_for(st)
        .pills
        .into_iter()
        .find(|p| p.label.starts_with("usage") || p.label.contains('%'))
        .expect("usage pill")
}

#[test]
fn usage_pill_without_data_says_unknown_and_opens_ledger() {
    let st = UiState::default();
    let p = usage_pill(&st);
    assert_eq!(p.label, "usage: unknown");
    assert_eq!(p.light, None);
    assert_eq!(p.action, Some(neil_ui::Action::GoView(ViewId::Ledger)));
}

#[test]
fn usage_pill_shows_the_active_profile_and_its_worst_level() {
    let mut st = UiState {
        profile: "work".into(),
        ..Default::default()
    };
    st.hub.data.ledger.limits = LimitsView {
        lines: vec![
            line("home", "5h", 95.0, Level::Hot),
            line("work", "5h", 80.0, Level::Warn),
            line("work", "7d", 31.0, Level::Quiet),
        ],
        ..Default::default()
    };
    let p = usage_pill(&st);
    assert_eq!(p.label, "5h 80% · 14:20 | 7d 31% · 14:20");
    assert_eq!(p.light, Some(Light::Yellow));
    // red from 90 % or rejected
    st.profile = "home".into();
    let p = usage_pill(&st);
    assert_eq!(p.light, Some(Light::Red));
    assert!(p.active);
    // quiet: no colour
    st.hub.data.ledger.limits.lines = vec![line("home", "5h", 10.0, Level::Quiet)];
    assert_eq!(usage_pill(&st).light, None);
    // stale: grey
    st.hub.data.ledger.limits.stale = true;
    assert_eq!(usage_pill(&st).light, Some(Light::Grey));
}

#[test]
fn usage_pill_falls_back_to_every_profile() {
    let mut st = UiState {
        profile: "other".into(),
        ..Default::default()
    };
    st.hub.data.ledger.limits.lines = vec![line("home", "5h", 50.0, Level::Quiet)];
    assert_eq!(usage_pill(&st).label, "5h 50% · 14:20");
    let _ = cfg();
}

// ---- local request card, terminal tab, preview ----

use neil_core::{Location, SessionId};
use neil_orchestrator::handoff::{Capture, LocalRequest};
use neil_runner::PtyGuard;
use neil_ui::shells::{MAX_PER_SESSION, ShellTab, TermTab};
use neil_ui::view::{LocalCmd, ResultPreview};
use neil_ui::{Action, Cmd, Mode, ReduceCtx, reduce};

const ID: &str = "01890000-0000-7000-8000-000000000001";

fn no_guard(_: &SessionId) -> Option<PtyGuard> {
    None
}

fn waiting() -> neil_board::SessionView {
    let mut v = view(ID, Light::Red, "cloud_waiting", None);
    v.location = Location::Cloud;
    v.facts.status = "exited".into();
    v.cloud_session_id = Some("session_01AbCdEfGhIjKl".into());
    v.work_dir = Some("/home/u/src/api".into());
    v
}

fn req() -> LocalRequest {
    LocalRequest {
        question: "Please run the migration on your machine".into(),
        command: "npm run migrate".into(),
        explicit: true,
    }
}

fn state() -> UiState {
    let mut st = UiState {
        selected: Some(sid(ID)),
        ..Default::default()
    };
    st.cloud_loop.req = Some((sid(ID), req()));
    st
}

fn run(st: &mut UiState, v: &neil_board::SessionView, a: Action) -> Vec<Cmd> {
    let c = cfg();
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
    reduce(st, a, &ctx)
}

#[test]
fn card_shows_for_a_waiting_cloud_session_only() {
    let (st, km) = (state(), neil_ui::Keymap::defaults());
    let c = neil_ui::view::local_card(&st, &waiting(), &km).expect("card");
    assert_eq!(c.command, "npm run migrate");
    assert!(c.explicit && !c.open && !c.needs_person);
    assert_eq!(c.actions[0].action, Action::LocalRun);
    assert!(c.actions[0].primary);
    let mut busy = waiting();
    busy.facts.state = "cloud_busy".into();
    assert!(neil_ui::view::local_card(&st, &busy, &km).is_none());
    // a request read for another session never shows
    let mut other = waiting();
    other.facts.id = sid("01890000-0000-7000-8000-000000000002");
    assert!(neil_ui::view::local_card(&st, &other, &km).is_none());
}

#[test]
fn enter_opens_the_local_terminal_prefilled_never_run() {
    let mut st = state();
    let cmds = run(&mut st, &waiting(), Action::AnswerEnter);
    match &cmds[..] {
        [
            Cmd::Local(LocalCmd::Open {
                for_id,
                n: 1,
                profile,
                work_dir,
                command,
            }),
            Cmd::Record(ev),
        ] => {
            assert_eq!(ev.kind, "local_request.run");
            assert_eq!(for_id, &sid(ID));
            assert_eq!(profile, &waiting().profile);
            assert_eq!(work_dir.as_deref(), Some("/home/u/src/api"));
            assert_eq!(command, "npm run migrate");
        }
        c => panic!("{c:?}"),
    }
    // nothing is started by the reducer itself: the tab waits for the GUI's shell
    let t = st.shells.handoff(&sid(ID)).unwrap();
    assert!(!t.up && t.command == "npm run migrate");
    assert_eq!(st.shells.selected(&sid(ID)), TermTab::Shell(1));
    // Enter again focuses the same shell, no second one
    st.mode = Mode::Normal;
    assert!(run(&mut st, &waiting(), Action::LocalRun).is_empty());
    assert!(matches!(&st.mode, Mode::Terminal { id } if *id == sid(ID)));
    assert_eq!(st.shells.tabs(&sid(ID)).len(), 1);
}

#[test]
fn skip_hides_the_card_and_keeps_the_session_waiting() {
    let mut st = state();
    assert!(run(&mut st, &waiting(), Action::LocalSkip).is_empty());
    let km = neil_ui::Keymap::defaults();
    assert!(neil_ui::view::local_card(&st, &waiting(), &km).is_none());
    // Enter is a plain "no pending prompt" again
    assert!(run(&mut st, &waiting(), Action::AnswerEnter).is_empty());
}

fn tab(n: u8, command: &str) -> ShellTab {
    ShellTab {
        n,
        dir: "~/x".into(),
        command: command.into(),
        up: true,
        ended: false,
        recording: false,
        job: neil_ui::shells::Job::Idle,
    }
}

#[test]
fn hand_off_shell_is_a_tab_of_its_session_and_limits_apply() {
    let mut st = state();
    // another session's shells do not block this one (D7: one per cloud session)
    let other = sid("01890000-0000-7000-8000-000000000002");
    st.shells.open.insert(other, vec![tab(1, "")]);
    let cmds = run(&mut st, &waiting(), Action::LocalRun);
    assert!(
        matches!(&cmds[0], Cmd::Local(LocalCmd::Open { n: 1, .. })),
        "{cmds:?}"
    );
    // focus works although the session has no PTY here
    st.mode = Mode::Normal;
    assert!(run(&mut st, &waiting(), Action::TermFocus).is_empty());
    assert!(matches!(&st.mode, Mode::Terminal { id } if *id == sid(ID)));
    let km = neil_ui::Keymap::defaults();
    let c = neil_ui::view::local_card(&st, &waiting(), &km).unwrap();
    assert!(c.open);
    assert!(
        c.actions
            .iter()
            .any(|a| a.action == Action::LocalResult && a.primary)
    );
    // close: the shell stops, focus ends
    let cmds = run(&mut st, &waiting(), Action::LocalClose);
    assert!(
        matches!(&cmds[..], [Cmd::Local(LocalCmd::Close { for_id, n: 1 })] if *for_id == sid(ID))
    );
    assert!(!st.shells.has(&sid(ID)));
    assert!(matches!(st.mode, Mode::Normal));
    // the per-session limit (D8) stops a new hand-off shell too
    st.shells.open.insert(
        sid(ID),
        (1..=MAX_PER_SESSION as u8).map(|n| tab(n, "")).collect(),
    );
    assert!(run(&mut st, &waiting(), Action::LocalRun).is_empty());
    assert!(st.toast.as_ref().unwrap().text.contains("limit"));
}

#[test]
fn shell_keys_open_select_and_close_tabs() {
    let mut st = state();
    let cmds = run(&mut st, &waiting(), Action::ShellNew);
    assert!(
        matches!(&cmds[..], [Cmd::Local(LocalCmd::Open { n: 1, command, .. })] if command.is_empty())
    );
    run(&mut st, &waiting(), Action::ShellNew);
    assert_eq!(st.shells.selected(&sid(ID)), TermTab::Shell(2));
    run(&mut st, &waiting(), Action::ShellTab(2));
    assert_eq!(st.shells.selected(&sid(ID)), TermTab::Shell(1));
    assert!(matches!(st.mode, Mode::Normal), "a tab switch ends typing");
    run(&mut st, &waiting(), Action::ShellTab(1));
    assert_eq!(st.shells.selected(&sid(ID)), TermTab::Agent);
    run(&mut st, &waiting(), Action::ShellTab(5));
    assert_eq!(st.shells.selected(&sid(ID)), TermTab::Agent, "no such tab");
    run(&mut st, &waiting(), Action::ShellHistory);
    assert_eq!(st.shells.selected(&sid(ID)), TermTab::History);
    run(&mut st, &waiting(), Action::ShellTab(3));
    let cmds = run(&mut st, &waiting(), Action::ShellClose);
    assert!(matches!(
        &cmds[..],
        [Cmd::Local(LocalCmd::Close { n: 2, .. })]
    ));
    assert_eq!(st.shells.selected(&sid(ID)), TermTab::Shell(1));
}

#[test]
fn shell_keys_are_bindable_and_alt_digits_select_tabs() {
    let km = neil_ui::Keymap::defaults();
    assert_eq!(km.key_for(&Action::ShellNew).as_deref(), Some("Alt+T"));
    assert_eq!(Action::parse("shell_tab:3"), Some(Action::ShellTab(3)));
    assert_eq!(Action::parse("shell_tab:9"), None);
    assert_eq!(Action::parse("shell_close"), Some(Action::ShellClose));
}

#[test]
fn the_result_is_previewed_then_copied_and_claude_ai_opened() {
    let mut st = state();
    assert!(
        run(&mut st, &waiting(), Action::LocalResult).is_empty(),
        "no terminal"
    );
    st.shells
        .open
        .insert(sid(ID), vec![tab(1, ""), tab(2, "npm run migrate")]);
    let cmds = run(&mut st, &waiting(), Action::LocalResult);
    assert!(
        matches!(&cmds[..], [Cmd::Local(LocalCmd::Capture { for_id, n: 2 })] if *for_id == sid(ID)),
        "no shell tab selected: the hand-off's shell"
    );
    st.cloud_loop.preview = Some(ResultPreview {
        for_id: sid(ID),
        capture: Capture {
            text: "migrated 3".into(),
            cut: false,
        },
        routes: neil_ui::view::local_routes(&st, &waiting(), "npm run migrate"),
    });
    let cmds = run(&mut st, &waiting(), Action::LocalReturn);
    assert!(
        matches!(&cmds[..], [Cmd::Record(e), Cmd::CopyText(t), Cmd::OpenClaude { .. }]
            if t == "migrated 3" && e.kind == "local_request.returned"),
        "{cmds:?}"
    );
    assert!(st.cloud_loop.preview.is_none());
}

#[test]
fn routes_end_with_copy() {
    let st = state();
    let r = neil_ui::view::local_routes(&st, &waiting(), "npm login");
    assert_eq!(
        r.last().map(|x| x.0),
        Some(neil_orchestrator::handoff::Route::Copy)
    );
}

// ---- Wave 4 / idea 8: the needs-me queue ----

mod needs_queue {
    use neil_core::{NewEvent, SessionId};
    use neil_orchestrator::handoff::{self, LocalRequest};
    use neil_ui::UiState;

    fn req() -> LocalRequest {
        LocalRequest {
            question: "SECRET question".into(),
            command: "npm whoami".into(),
            explicit: true,
        }
    }

    #[test]
    fn found_requests_are_known_and_recorded_once() {
        let id = SessionId::new();
        let mut st = UiState::default();
        assert!(st.cloud_loop.known().is_empty());
        st.cloud_loop.found.insert(id.clone(), req());
        assert_eq!(st.cloud_loop.known().len(), 1);
        let e: NewEvent = neil_ui::view::note_shown(&mut st, &id).expect("first time");
        assert_eq!(e.kind, "local_request.shown");
        assert!(!e.data.to_string().contains("SECRET"));
        assert!(neil_ui::view::note_shown(&mut st, &id).is_none(), "once");
        assert!(neil_ui::view::note_shown(&mut st, &SessionId::new()).is_none());
        let _ = handoff::Stage::Run;
    }

    #[test]
    fn the_selected_read_wins_over_the_inbox_find() {
        let id = SessionId::new();
        let mut st = UiState::default();
        st.cloud_loop.found.insert(id.clone(), req());
        let mut other = req();
        other.command = "ls".into();
        st.cloud_loop.req = Some((id.clone(), other));
        let k = st.cloud_loop.known();
        assert_eq!(k.len(), 1);
        assert_eq!(k[0].1.command, "ls");
    }
}

#[test]
fn queue_lists_the_local_request_and_opens_on_it_without_any_prompt() {
    let v = waiting();
    let mut st = state();
    st.cloud_loop.found.insert(sid(ID), req());
    // inbox view: no session prompt, one "also waiting" row; highlighted: its card
    let km = neil_ui::Keymap::defaults();
    let iv = neil_ui::inbox::inbox_view(
        &st,
        std::slice::from_ref(&v),
        &|_| None,
        &|_| false,
        &km,
        10_000,
    );
    assert!(iv.rows.is_empty());
    assert_eq!(iv.total, 1);
    assert_eq!(iv.also.len(), 1);
    assert_eq!(iv.also[0].extra.kind, neil_ui::needs::Kind::Local);
    assert!(iv.also[0].selected);
    let card = iv.also[0]
        .card
        .as_ref()
        .expect("card on the highlighted row");
    assert_eq!(card.command, "npm run migrate");
    // `g` opens although nothing asks a question
    st.mode = neil_ui::Mode::Normal;
    run(&mut st, &v, Action::ToggleInbox);
    assert!(matches!(st.mode, neil_ui::Mode::Inbox));
    // skipping the request empties the queue again
    st.mode = neil_ui::Mode::Normal;
    run(&mut st, &v, Action::LocalSkip);
    let iv = neil_ui::inbox::inbox_view(
        &st,
        std::slice::from_ref(&v),
        &|_| None,
        &|_| false,
        &km,
        10_000,
    );
    assert_eq!(iv.total, 0);
}

#[test]
fn a_counted_cloud_prompt_is_always_listed() {
    let v = waiting();
    let mut st = state();
    st.board.needs_me = vec![sid(ID)];
    let km = neil_ui::Keymap::defaults();
    let iv = neil_ui::inbox::inbox_view(
        &st,
        std::slice::from_ref(&v),
        &|_| None,
        &|_| false,
        &km,
        10_000,
    );
    assert_eq!(
        iv.total,
        iv.rows.len() + iv.also.len() + iv.below + iv.above
    );
    assert_eq!(iv.rows.len(), 1, "plain row, not dropped");
    assert!(iv.rows[0].card.is_none() && iv.rows[0].question.contains("cloud"));
    assert!(iv.rows[0].local.is_some(), "its request card is on the row");
    assert!(iv.also.is_empty(), "not listed twice");
}

#[test]
fn card_and_event_mask_secrets_in_the_command() {
    neil_runner::register_secret("registered-secret-value");
    let v = waiting();
    let mut st = state();
    let raw = LocalRequest {
        question: "run it on your machine".into(),
        command: "deploy --token=abc123XYZ ghp_abcdefghijklmnop1234 -H 'Bearer tok123456' registered-secret-value"
            .into(),
        explicit: true,
    };
    st.cloud_loop.req = Some((sid(ID), raw.clone()));
    let c = cfg();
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
    let card = neil_ui::view::local_card_for(&st, &ctx).expect("card");
    for s in [
        "abc123XYZ",
        "ghp_abcdefghij",
        "tok123456",
        "registered-secret",
    ] {
        assert!(!card.command.contains(s), "{s}");
    }
    let e = neil_ui::view::note_shown(&mut st, &sid(ID)).expect("shown");
    assert!(!e.data.to_string().contains("abc123XYZ"));
}
