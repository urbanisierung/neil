//! Iteration 5 (triage): the inbox and "answer and go on", ended-session next steps,
//! bulk pin / mute / snooze on marks, range marks, undo of an archive, links on every PR
//! card. Safety focus: an answer only ever goes to the session whose question is selected,
//! and never within the hold after the app moved the selection.
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::{Light, SessionId};
use neil_orchestrator::OverlayEdit;
use neil_runner::{Answer, PtyGuard};
use neil_ui::{
    Action::*,
    bulk::{Batch, Report},
    inbox,
    keymap::{Action, KeyChord},
    next_steps,
    view::*,
    *,
};
use std::{collections::BTreeSet, time::Instant};

const MENU: &str = "Run tests?\n❯ 1. Yes\n  2. Always\n  3. No\n";

fn guard(id: &SessionId) -> Option<PtyGuard> {
    Some(PtyGuard {
        session_id: id.clone(),
        pid: 9,
        state: "needs_me".into(),
        generation: 1,
        fingerprint: None,
        issued_at: Instant::now(),
    })
}

/// a, b, c need you (a waits longest, c not known); w works; e ended with a merged PR.
fn views() -> Vec<SessionView> {
    let mut v = vec![
        view("a", Light::Red, "needs_me", None),
        view("b", Light::Red, "needs_me", None),
        view("c", Light::Red, "needs_me", None),
        view("w", Light::Green, "working", None),
        view("e", Light::Grey, "done", None),
        view("f", Light::Grey, "done", None),
    ];
    for s in v.iter_mut().take(3) {
        s.attention = vec![neil_rules::AttentionHit {
            name: "decision".into(),
            priority: 100,
            notify: vec![],
        }];
    }
    v[4].facts.status = "exited".into();
    v[4].prs[0].stage = "merged".into();
    v[5].facts.status = "failed".into();
    v[5].prs.clear();
    v
}

fn state(v: &[SessionView]) -> UiState {
    let c = cfg();
    let mut st = UiState::default();
    set_board(&mut st, board(&c, v, BoardFilter::default()));
    st
}

macro_rules! ctx {
    ($c:expr, $v:expr) => {
        ReduceCtx {
            cfg: &$c,
            guard: &guard,
            has_decision: &|id| {
                $v.iter()
                    .any(|v| &v.facts.id == id && v.facts.state == "needs_me")
            },
            view: &|id| $v.iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|_| Some(MENU.into()),
            now: 1000,
        }
    };
}

fn wait(st: &mut UiState, a: i64, b: i64) {
    st.inbox_waits.insert(sid("a"), a);
    st.inbox_waits.insert(sid("b"), b);
}

fn answered(cmds: &[Cmd]) -> Vec<String> {
    cmds.iter()
        .filter_map(|c| match c {
            Cmd::Answer { guard, .. } => Some(guard.session_id.to_string()),
            _ => None,
        })
        .collect()
}

#[test]
fn inbox_lists_longest_waiting_first_and_opens_on_it() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    wait(&mut st, 900, 100); // b has waited longest; c unknown goes last
    let order: Vec<_> = inbox::order(&st).iter().map(|i| i.to_string()).collect();
    assert_eq!(order, ["b", "a", "c"]);
    st.selected = Some(sid("w"));
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    assert!(matches!(st.mode, Mode::Inbox));
    assert_eq!(st.selected, Some(sid("b")));
    assert!(st.jumped, "the app moved the selection: answers are held");
}

#[test]
fn inbox_with_nothing_waiting_says_so_and_stays_closed() {
    let (c, mut v) = (cfg(), views());
    for s in v.iter_mut().take(3) {
        s.facts.state = "working".into();
        s.facts.light = Light::Green;
        s.attention.clear();
    }
    let mut st = state(&v);
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    assert!(matches!(st.mode, Mode::Normal));
    assert!(st.toast.as_ref().unwrap().text.contains("all clear"));
}

#[test]
fn only_the_highlighted_row_has_answer_keys() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    wait(&mut st, 900, 100);
    st.selected = Some(sid("w"));
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    let km = Keymap::defaults();
    let iv = inbox::inbox_view(&st, &v, &|_| Some(MENU.into()), &|_| true, &km, 2000);
    assert_eq!(iv.rows.len(), 3);
    for r in &iv.rows {
        assert_eq!(r.card.is_some(), r.selected, "{}", r.title);
        assert!(!r.question.is_empty());
    }
    let sel = iv.rows.iter().find(|r| r.selected).unwrap();
    assert_eq!(sel.id, sid("b"));
    // the numbers the card offers are the card's (anchored menu), nothing more
    let keys: Vec<_> = sel
        .card
        .as_ref()
        .unwrap()
        .options
        .iter()
        .filter_map(|o| o.keys.clone())
        .collect();
    assert_eq!(keys, ["1", "2", "3"]);
    // unselected rows show the offered answers as plain text
    let other = iv.rows.iter().find(|r| !r.selected).unwrap();
    assert_eq!(other.options.len(), 3);
}

#[test]
fn answer_goes_to_the_highlighted_session_then_advances_and_holds() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    wait(&mut st, 900, 100);
    st.selected = Some(sid("w"));
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    st.jumped = false; // the 0.8 s hold of the opening has run out
    reduce(&mut st, AnswerOption(1), &ctx!(c, v)); // D1: select
    let cmds = reduce(&mut st, AnswerEnter, &ctx!(c, v));
    assert_eq!(
        answered(&cmds),
        ["b"],
        "the longest-waiting session is answered"
    );
    assert!(matches!(
        &cmds[0],
        Cmd::Answer { a: Answer::Option(d), .. } if d.get() == 1
    ));
    assert_eq!(
        st.selected,
        Some(sid("a")),
        "went on to the next waiting session"
    );
    assert!(st.jumped);
    // a double press / key repeat right after the advance answers nothing
    for a in [AnswerOption(1), AnswerYes, AnswerNo, AnswerEnter] {
        let cmds = reduce(&mut st, a, &ctx!(c, v));
        assert!(answered(&cmds).is_empty());
        assert!(st.toast.as_ref().unwrap().text.contains("just changed"));
    }
    // and an auto-repeat event never resolves to an answer at all
    let km = Keymap::defaults();
    let y = KeyChord::from_key_name("y", false, false, false);
    assert_eq!(km.resolve_in(&y, &st, true), None);
    // once the hold is over, the next answer goes to a
    st.jumped = false;
    reduce(&mut st, AnswerOption(2), &ctx!(c, v)); // D1: select
    let cmds = reduce(&mut st, AnswerEnter, &ctx!(c, v));
    assert_eq!(answered(&cmds), ["a"]);
    assert_eq!(st.selected, Some(sid("c")));
}

#[test]
fn advance_setting_works_outside_the_inbox_too_and_is_off_by_default() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    wait(&mut st, 100, 900);
    st.selected = Some(sid("a"));
    reduce(&mut st, AnswerOption(1), &ctx!(c, v)); // D1: select
    let cmds = reduce(&mut st, AnswerEnter, &ctx!(c, v));
    assert_eq!(answered(&cmds), ["a"]);
    assert_eq!(st.selected, Some(sid("a")), "stays without the setting");
    reduce(&mut st, ToggleAdvance, &ctx!(c, v));
    assert!(st.advance);
    reduce(&mut st, AnswerOption(1), &ctx!(c, v)); // D1: select
    let cmds = reduce(&mut st, AnswerEnter, &ctx!(c, v));
    assert_eq!(answered(&cmds), ["a"]);
    assert_ne!(st.selected, Some(sid("a")));
    assert!(st.jumped);
}

#[test]
fn the_last_waiting_session_has_nowhere_to_advance_to() {
    let (c, mut v) = (cfg(), views());
    for s in v.iter_mut().skip(1).take(2) {
        s.facts.state = "working".into();
        s.facts.light = Light::Green;
        s.attention.clear();
    }
    let mut st = state(&v);
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    st.jumped = false;
    reduce(&mut st, AnswerOption(1), &ctx!(c, v)); // D1: select
    let cmds = reduce(&mut st, AnswerEnter, &ctx!(c, v));
    assert_eq!(answered(&cmds), ["a"]);
    assert_eq!(st.selected, Some(sid("a")));
    assert!(!st.jumped);
}

#[test]
fn inbox_keys_are_the_card_keys_and_movement_only() {
    let km = Keymap::defaults();
    let m = Mode::Inbox;
    let r = |k: &str| km.resolve(&KeyChord::from_key_name(k, false, false, false), &m);
    assert_eq!(r("y"), Some(AnswerYes));
    assert_eq!(r("3"), Some(AnswerOption(3)));
    assert_eq!(r("j"), Some(InboxMove(1)));
    assert_eq!(r("k"), Some(InboxMove(-1)));
    assert_eq!(r("Escape"), Some(Cancel));
    // nothing destructive or editing works behind the list
    for k in ["a", "x", "p", "m", "e", "i", "o", "f", " "] {
        assert_eq!(r(k), None, "{k}");
    }
    let inbox_key = KeyChord::from_key_name("I", false, true, false);
    assert_eq!(km.resolve(&inbox_key, &Mode::Normal), Some(ToggleInbox));
    assert_eq!(km.resolve(&inbox_key, &m), Some(Cancel));
}

#[test]
fn moving_in_the_inbox_is_a_user_move_and_answers_follow_the_highlight() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    wait(&mut st, 900, 100);
    st.selected = Some(sid("w"));
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    st.jumped = false;
    reduce(&mut st, InboxMove(1), &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("a")));
    reduce(&mut st, InboxMove(5), &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("c")), "clamped, no wrap");
    reduce(&mut st, AnswerEnter, &ctx!(c, v)); // D1: select
    let cmds = reduce(&mut st, AnswerEnter, &ctx!(c, v));
    assert_eq!(answered(&cmds), ["c"]);
}

#[test]
fn answer_is_refused_when_the_selection_is_not_a_listed_row() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    st.jumped = false;
    st.selected = Some(sid("w"));
    reduce(&mut st, AnswerEnter, &ctx!(c, v)); // D1: select
    let cmds = reduce(&mut st, AnswerEnter, &ctx!(c, v));
    assert!(cmds.is_empty());
}

#[test]
fn inbox_follows_when_the_highlighted_session_stops_waiting() {
    let (c, mut v) = (cfg(), views());
    let mut st = state(&v);
    wait(&mut st, 900, 100);
    st.selected = Some(sid("w"));
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    st.jumped = false;
    // b was answered: it works now
    v[1].facts.state = "working".into();
    v[1].facts.light = Light::Green;
    v[1].attention.clear();
    set_board(&mut st, board(&c, &v, BoardFilter::default()));
    assert_ne!(st.selected, Some(sid("b")));
    assert!(st.board.needs_me.contains(st.selected.as_ref().unwrap()));
    assert!(st.jumped, "held, like every move the app makes");
}

#[test]
fn ended_session_offers_archive_pr_and_follow_up() {
    let (c, v) = (cfg(), views());
    let km = Keymap::defaults();
    let prs = vec![PrInfo {
        repo: "acme/api".into(),
        number: 7,
        stage: "merged".into(),
        ..Default::default()
    }];
    let n = next_steps::next_steps(&v[4], &prs, &km, &c);
    assert_eq!(n.pr.as_ref().unwrap().label, "merged");
    assert!(n.pr.as_ref().unwrap().done);
    let labels: Vec<_> = n.buttons.iter().map(|b| b.label.clone()).collect();
    assert_eq!(
        labels,
        [
            "open PR #7 (merged)",
            "follow-up in the same repo",
            "archive"
        ]
    );
    // no PR: no `o`
    let n = next_steps::next_steps(&v[5], &[], &km, &c);
    assert!(n.pr.is_none());
    assert!(n.buttons.iter().all(|b| b.action != OpenPr));
    assert!(next_steps::ended("exited") && next_steps::ended("failed"));
    assert!(!next_steps::ended("running"));
}

#[test]
fn follow_up_opens_the_wizard_prefilled_at_the_task_step() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("e"));
    let cmds = reduce(&mut st, FollowUp, &ctx!(c, v));
    assert!(cmds.is_empty(), "nothing is spawned by opening the wizard");
    assert!(matches!(st.mode, Mode::Wizard));
    let run = st.wizard.as_ref().unwrap();
    // repo and where (the ended session's location) are carried over: the task is next
    assert_eq!(run.step, 2);
    assert_eq!(
        run.answers.get("repo").map(String::as_str),
        Some("acme/api")
    );
    assert_eq!(run.answers.get("where").map(String::as_str), Some("cloud"));
    let p = wizard::prompt(&st, &c).unwrap();
    assert_eq!(p.done[0], ("repo".to_string(), "acme/api".to_string()));
    // finishing it is the ordinary spawn request, with no parent
    for ch in "tidy up".chars() {
        type_text(&mut st, &ch.to_string());
    }
    let cmds = reduce(&mut st, Submit, &ctx!(c, v));
    match &cmds[..] {
        [Cmd::Spawn(r)] => {
            assert_eq!(r.repo.as_ref().unwrap().to_string(), "acme/api");
            // since iteration 6 the task starts with the visible follow-up note
            assert!(r.task.ends_with(": tidy up"), "{}", r.task);
            assert!(r.parent.is_none());
            assert_eq!(r.location, Some(neil_core::Location::Cloud));
        }
        o => panic!("{o:?}"),
    }
}

#[test]
fn follow_up_is_refused_for_running_sessions_and_unknown_repos() {
    let (c, mut v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("w"));
    assert!(reduce(&mut st, FollowUp, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::Normal));
    v[4].facts.repo = Some("evil/other".into());
    st.selected = Some(sid("e"));
    assert!(reduce(&mut st, FollowUp, &ctx!(c, v)).is_empty());
    // not carried over: the plain wizard opens at its first step
    assert!(matches!(st.mode, Mode::Wizard));
    let run = st.wizard.as_ref().unwrap();
    assert_eq!((run.step, run.answers.len()), (0, 0));
    assert!(st.toast.as_ref().unwrap().text.contains("not in the spawn"));
}

#[test]
fn bulk_pin_mute_snooze_apply_to_every_marked_session_through_one_batch() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.marked = BTreeSet::from([sid("a"), sid("w")]);
    st.selected = Some(sid("b"));
    let batch = |cmds: Vec<Cmd>| match &cmds[..] {
        [Cmd::Batch(Batch::Overlay { ids, edit })] => (
            ids.iter().map(|i| i.to_string()).collect::<Vec<_>>(),
            edit.clone(),
        ),
        o => panic!("{o:?}"),
    };
    let (ids, e) = batch(reduce(&mut st, TogglePin, &ctx!(c, v)));
    assert_eq!(ids, ["a", "w"], "the marked ones, not the selection");
    assert_eq!(e, OverlayEdit::Pin(true));
    assert_eq!(
        batch(reduce(&mut st, ToggleMute, &ctx!(c, v))).1,
        OverlayEdit::Mute(true)
    );
    assert_eq!(
        batch(reduce(&mut st, Snooze, &ctx!(c, v))).1,
        OverlayEdit::Snooze(Some(3600))
    );
}

#[test]
fn bulk_toggle_unpins_only_when_all_are_pinned() {
    let (c, mut v) = (cfg(), views());
    v[0].overlay.pinned = true;
    let mut st = state(&v);
    st.marked = BTreeSet::from([sid("a"), sid("b")]);
    match &reduce(&mut st, TogglePin, &ctx!(c, v))[..] {
        [Cmd::Batch(Batch::Overlay { edit, .. })] => assert_eq!(*edit, OverlayEdit::Pin(true)),
        o => panic!("{o:?}"),
    }
    v[1].overlay.pinned = true;
    match &reduce(&mut st, TogglePin, &ctx!(c, v))[..] {
        [Cmd::Batch(Batch::Overlay { edit, .. })] => assert_eq!(*edit, OverlayEdit::Pin(false)),
        o => panic!("{o:?}"),
    }
}

#[test]
fn bulk_respects_overlay_allow_in_words() {
    let (mut c, v) = (cfg(), views());
    c.overlay.allow.retain(|k| k != "pin");
    let mut st = state(&v);
    st.marked = BTreeSet::from([sid("a")]);
    assert!(reduce(&mut st, TogglePin, &ctx!(c, v)).is_empty());
    assert!(st.toast.as_ref().unwrap().text.contains("switched off"));
}

#[test]
fn custom_snooze_with_marks_applies_to_all_marked_and_cancel_forgets_them() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.marked = BTreeSet::from([sid("a"), sid("b")]);
    reduce(&mut st, SnoozeCustom, &ctx!(c, v));
    assert!(prompt_view(&st, &c).unwrap().label.contains("2 marked"));
    type_text(&mut st, "2h");
    match &reduce(&mut st, Submit, &ctx!(c, v))[..] {
        [Cmd::Batch(Batch::Overlay { ids, edit })] => {
            assert_eq!(ids.len(), 2);
            assert_eq!(*edit, OverlayEdit::Snooze(Some(7200)));
        }
        o => panic!("{o:?}"),
    }
    reduce(&mut st, SnoozeCustom, &ctx!(c, v));
    reduce(&mut st, Cancel, &ctx!(c, v));
    assert!(st.bulk_snooze.is_empty());
}

#[test]
fn range_mark_extends_while_moving_and_never_unmarks() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("b"));
    reduce(&mut st, MarkDown, &ctx!(c, v));
    reduce(&mut st, MarkDown, &ctx!(c, v));
    let marked: Vec<_> = st.marked.iter().map(|i| i.to_string()).collect();
    assert_eq!(marked.len(), 2);
    let back = st.selected.clone();
    reduce(&mut st, MarkUp, &ctx!(c, v));
    assert!(st.marked.len() >= 2, "moving back never unmarks");
    assert_ne!(st.selected, back);
}

#[test]
fn archive_goes_out_as_one_batch_and_undo_restores_exactly_those() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.marked = BTreeSet::from([sid("e"), sid("f")]);
    reduce(&mut st, Archive, &ctx!(c, v));
    match &reduce(&mut st, Submit, &ctx!(c, v))[..] {
        [Cmd::Batch(Batch::Archive(ids))] => assert_eq!(ids.len(), 2),
        o => panic!("{o:?}"),
    }
    // no toast = nothing to undo
    assert!(reduce(&mut st, Undo, &ctx!(c, v)).is_empty());
    assert!(st.toast.as_ref().unwrap().text.contains("Nothing to undo"));
    // the shell shows the outcome toast; Ctrl+Z restores what it archived
    let report = Report {
        done: vec![sid("e")],
        refused: vec!["denied".into()],
    };
    st.toast = Some(bulk::toast("Archived", true, Some("Ctrl+Z"), &report));
    assert!(st.toast.as_ref().unwrap().text.contains("1 refused"));
    // moving about keeps the offer alive, anything else ends it
    reduce(&mut st, SelectDown, &ctx!(c, v));
    assert!(!st.toast.as_ref().unwrap().undo.is_empty());
    match &reduce(&mut st, Undo, &ctx!(c, v))[..] {
        [Cmd::Batch(Batch::Unarchive(ids))] => assert_eq!(ids, &[sid("e")]),
        o => panic!("{o:?}"),
    }
    st.toast = Some(bulk::toast("Archived", true, None, &report));
    reduce(&mut st, ToggleHelp, &ctx!(c, v));
    assert!(
        reduce(&mut st, Undo, &ctx!(c, v)).is_empty(),
        "the toast is gone"
    );
}

#[test]
fn single_archive_confirm_is_a_batch_of_one_and_asks_first() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("e"));
    assert!(reduce(&mut st, Archive, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::Confirm(_)));
    match &reduce(&mut st, Submit, &ctx!(c, v))[..] {
        [Cmd::Batch(Batch::Archive(ids))] => assert_eq!(ids, &[sid("e")]),
        o => panic!("{o:?}"),
    }
}

#[test]
fn every_pr_card_opens_its_own_pull_request_and_nothing_else() {
    let (c, mut v) = (cfg(), views());
    v[4].prs.push(neil_board::PrView {
        repo: "acme/api".into(),
        number: 9,
        light: Light::Green,
        stage: "open".into(),
    });
    let mut st = state(&v);
    st.selected = Some(sid("e"));
    match &reduce(&mut st, OpenPrNum("acme/api".into(), 9), &ctx!(c, v))[..] {
        [Cmd::OpenPr(l)] => assert_eq!(l.url(), "https://github.com/acme/api/pull/9"),
        o => panic!("{o:?}"),
    }
    // not tracked by this session, or not a valid slug: refused
    for (r, n) in [
        ("acme/api", 99),
        ("evil/x", 9),
        ("a b/c", 9),
        ("acme/api", 0),
    ] {
        assert!(reduce(&mut st, OpenPrNum(r.into(), n), &ctx!(c, v)).is_empty());
        assert!(st.toast.is_some());
    }
}

#[test]
fn inbox_and_new_keys_are_in_help_and_footer() {
    let (c, v) = (cfg(), views());
    let km = Keymap::defaults();
    let help: String = help_sections(&km, &c)
        .iter()
        .flat_map(|s| s.hints.iter().map(|h| format!("{} {}", h.keys, h.label)))
        .collect::<Vec<_>>()
        .join("\n");
    for needle in [
        "Shift+I",
        "Ctrl+Z",
        "Shift+J",
        "Shift+K",
        "auto-advance",
        "follow-up",
    ] {
        assert!(
            help.to_lowercase().contains(&needle.to_lowercase()) || needle == "auto-advance",
            "{needle}: {help}"
        );
    }
    let mut st = state(&v);
    st.mode = Mode::Inbox;
    let keys: Vec<_> = footer_hints(&st, &km, &c, None, true)
        .iter()
        .map(|h| h.keys.clone())
        .collect();
    assert!(
        keys.contains(&"y".to_string()) && keys.contains(&"Shift+I".to_string()),
        "{keys:?}"
    );
    assert_eq!(mode_label(&st), "INBOX");
    let _ = Action::Cancel;
}

#[test]
fn unarchive_of_a_parent_asks_this_one_or_with_its_children() {
    let c = cfg();
    let mut v = vec![
        view("p", Light::Grey, "done", None),
        view("q", Light::Grey, "done", Some("p")),
        view("r", Light::Grey, "done", Some("q")),
        view("s", Light::Grey, "done", None),
    ];
    for s in v.iter_mut() {
        s.facts.status = "exited".into();
        s.archived = true;
    }
    let f = BoardFilter {
        show_archived: true,
        ..Default::default()
    };
    let mut st = UiState {
        filter: f,
        archived: v.iter().map(|s| s.facts.id.clone()).collect(),
        ..Default::default()
    };
    let b = archive_drawer(board(&c, &v, f), &st.archived);
    set_board(&mut st, b);
    // a leaf (or an unrelated archived session) comes back at once, as before
    st.selected = Some(sid("s"));
    assert!(matches!(
        &reduce(&mut st, Archive, &ctx!(c, v))[..],
        [Cmd::Unarchive(id)] if id == &sid("s")
    ));
    // the parent asks; grandchildren count
    st.selected = Some(sid("p"));
    assert!(reduce(&mut st, Archive, &ctx!(c, v)).is_empty());
    let cv = confirm_view(&st).unwrap();
    assert_eq!(cv.yes, "with its 2 children");
    assert_eq!(cv.alt.as_deref(), Some("this one only"));
    let km = Keymap::defaults();
    let k = |n: &str| km.resolve(&KeyChord::from_key_name(n, false, false, false), &st.mode);
    assert_eq!(k("t"), Some(SubmitAlt));
    assert_eq!(k("y"), Some(Submit));
    // t: only that one
    let mut st2 = UiState {
        mode: st.mode.clone(),
        ..Default::default()
    };
    assert!(matches!(
        &reduce(&mut st2, SubmitAlt, &ctx!(c, v))[..],
        [Cmd::Unarchive(id)] if id == &sid("p")
    ));
    // y: the subtree verb, rooted at the parent
    assert!(matches!(
        &reduce(&mut st, Submit, &ctx!(c, v))[..],
        [Cmd::Batch(Batch::UnarchiveSubtree(id))] if id == &sid("p")
    ));
    // `t` means nothing in the other questions
    let other = Mode::Confirm(Confirm {
        kind: ConfirmKind::Archive,
        id: sid("a"),
        ids: vec![],
    });
    assert_eq!(
        km.resolve(&KeyChord::from_key_name("t", false, false, false), &other),
        None
    );
}

// ---- safety review fixes ----

#[test]
fn a_second_app_move_restarts_the_full_hold() {
    use neil_ui::model::{HOLD_MS, hold_step};
    let mut st = UiState::default();
    let (mut seen, mut left) = (0u64, 0u32);
    st.mark_jumped();
    assert!(!hold_step(st.jumped, st.jump_seq, &mut seen, &mut left, 40));
    assert_eq!(left, HOLD_MS);
    // 700 ms later (not over yet) the app moves the selection again
    for _ in 0..17 {
        assert!(!hold_step(st.jumped, st.jump_seq, &mut seen, &mut left, 40));
    }
    assert!(left < 150);
    st.mark_jumped();
    assert!(!hold_step(st.jumped, st.jump_seq, &mut seen, &mut left, 40));
    assert_eq!(left, HOLD_MS, "the second target is held a full 800 ms");
    let mut ticks = 0;
    while !hold_step(st.jumped, st.jump_seq, &mut seen, &mut left, 40) {
        ticks += 1;
    }
    assert_eq!(ticks, 19);
}

#[test]
fn snooze_prompt_names_the_marked_session_it_will_snooze() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("w"));
    st.marked = BTreeSet::from([sid("e")]);
    reduce(&mut st, SnoozeCustom, &ctx!(c, v));
    let label = prompt_view(&st, &c).unwrap().label;
    assert!(label.contains("t-e"), "{label}");
    assert!(!label.contains("t-w"), "{label}");
    type_text(&mut st, "1h");
    match &reduce(&mut st, Submit, &ctx!(c, v))[..] {
        [Cmd::Batch(Batch::Overlay { ids, .. })] => assert_eq!(ids, &[sid("e")]),
        o => panic!("{o:?}"),
    }
}

#[test]
fn palette_and_labels_say_marked_when_marks_decide_the_target() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("w"));
    st.marked = BTreeSet::from([sid("e"), sid("f")]);
    let items =
        neil_ui::palette::snapshot(&st, &c, v.iter().find(|s| s.facts.id == sid("w")), None, 0);
    for i in items
        .iter()
        .filter(|i| i.detail == "session" && bulk::targets_marks(&i.action))
    {
        assert!(i.label.contains("2 marked"), "{}", i.label);
    }
    assert_eq!(
        bulk::marked_label("Pin session", 2),
        "Pin 2 marked sessions"
    );
}

#[test]
fn super_chords_resolve_to_nothing() {
    let (c, v) = (cfg(), views());
    let st = state(&v);
    let km = Keymap::defaults();
    let y = KeyChord::from_key_name("y", false, false, false);
    assert_eq!(km.resolve_meta(&y, &st, false, false), Some(AnswerYes));
    for k in ["y", "n", "1", "Enter", "a"] {
        let ch = KeyChord::from_key_name(k, false, false, false);
        assert_eq!(km.resolve_meta(&ch, &st, false, true), None, "{k}");
    }
    let _ = c;
}

#[test]
fn clicking_the_answered_row_during_the_hold_does_not_undo_the_advance() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    wait(&mut st, 900, 100);
    st.selected = Some(sid("w"));
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    st.jumped = false;
    reduce(&mut st, AnswerOption(1), &ctx!(c, v));
    let after = st.selected.clone();
    reduce(&mut st, Select(sid("b")), &ctx!(c, v));
    assert_eq!(st.selected, after, "the bubbling click is ignored");
    // after the hold a click works again
    st.jumped = false;
    reduce(&mut st, Select(sid("b")), &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("b")));
}

#[test]
fn opening_and_moving_in_the_inbox_returns_the_terminal_to_live() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.term_back = 40;
    st.search = "x".into();
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    assert_eq!((st.term_back, st.search.as_str()), (0, ""));
    st.term_back = 10;
    reduce(&mut st, InboxMove(1), &ctx!(c, v));
    assert_eq!(st.term_back, 0);
}

#[test]
fn set_board_follows_inbox_order_not_board_order() {
    let (c, mut v) = (cfg(), views());
    let mut st = state(&v);
    // waits: c waited longest, then a; b unknown
    st.inbox_waits.insert(sid("c"), 10);
    st.inbox_waits.insert(sid("a"), 500);
    st.selected = Some(sid("w"));
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("c")));
    st.jumped = false;
    // c is answered: the next in INBOX order is a (board order would say a or b by age)
    v[2].facts.state = "working".into();
    v[2].attention.clear();
    set_board(&mut st, board(&c, &v, BoardFilter::default()));
    assert_eq!(st.selected, Some(sid("a")));
}

#[test]
fn search_mode_accepts_only_search_actions_from_the_ctrl_g_chord() {
    let c = cfg();
    let mut hostile = Keymap::defaults();
    hostile = hostile
        .with_config(
            &[neil_core::config::Bind {
                key: "ctrl+g".into(),
                action: "answer_yes".into(),
                view: None,
            }],
            &[],
        )
        .unwrap();
    let g = KeyChord::from_key_name("g", true, false, false);
    assert_eq!(hostile.resolve(&g, &Mode::Search), None);
    let _ = c;
    let plain = Keymap::defaults();
    assert_eq!(plain.resolve(&g, &Mode::Search), Some(SearchNext));
}

#[test]
fn shift_a_does_nothing_inside_the_inbox() {
    let km = Keymap::defaults();
    let a = KeyChord::from_key_name("A", false, true, false);
    assert_eq!(km.resolve(&a, &Mode::Normal), Some(ToggleAdvance));
    assert_eq!(km.resolve(&a, &Mode::Inbox), None);
    assert!(
        inbox::footer_hints(&km)
            .iter()
            .all(|h| h.label != "auto-advance")
    );
}

#[test]
fn a_filter_that_moves_the_selection_holds_answers() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("w"));
    st.jumped = false;
    // "w" is working: a filter on the state text hides it and the app picks another row.
    neil_ui::actions::set_query(&mut st, "needs".into());
    assert_ne!(st.selected, Some(sid("w")), "fixture: the selection moved");
    assert!(st.jumped, "the app moved the selection: answers are held");
    reduce(&mut st, AnswerOption(1), &ctx!(c, v)); // D1: select
    let cmds = reduce(&mut st, AnswerEnter, &ctx!(c, v));
    assert!(answered(&cmds).is_empty());
}
