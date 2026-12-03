//! Iteration 4: foldable subtrees, marks + bulk archive, unarchive, archived drawer,
//! snooze prompt, wheel-scrolled rail, terminal scrollback state, notification trace,
//! rule trace wording, accessibility names, fleet perf budget.
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::{Light, SessionId};
use neil_orchestrator::OverlayEdit;
use neil_runner::PtyGuard;
use neil_ui::{Action::*, duration::parse_duration, view::*, *};
use std::{collections::BTreeSet, time::Instant};

fn guard(id: &SessionId) -> Option<PtyGuard> {
    Some(PtyGuard {
        session_id: id.clone(),
        pid: 9,
        state: "working".into(),
        generation: 3,
        fingerprint: None,
        issued_at: Instant::now(),
    })
}

/// a (running, needs you) ─ a1 ─ a2 ; b (running) ; c, d (ended) ; z (ended, archived)
fn views() -> Vec<SessionView> {
    let mut v = vec![
        view("a", Light::Red, "needs_me", None),
        view("a1", Light::Green, "working", Some("a")),
        view("a2", Light::Yellow, "stalled", Some("a1")),
        view("b", Light::Green, "working", None),
        view("c", Light::Grey, "done", None),
        view("d", Light::Grey, "done", None),
        view("z", Light::Grey, "done", None),
    ];
    for i in [4, 5, 6] {
        v[i].facts.status = "exited".into();
    }
    v[6].archived = true;
    v
}

#[test]
fn refresh_context_sends_guarded_slash_context() {
    let v = views();
    let c = cfg();
    let mut st = state(&v, BoardFilter::default());
    st.selected = Some(sid("b"));
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &guard,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    let cmds = reduce(&mut st, RefreshContext, &ctx);
    assert!(
        matches!(&cmds[..], [Cmd::SendLine { line, guard }] if line == "/context" && guard.session_id == sid("b"))
    );
    let none = ReduceCtx {
        guard: &|_| None,
        ..ctx
    };
    assert!(reduce(&mut st, RefreshContext, &none).is_empty());
}

fn state(v: &[SessionView], f: BoardFilter) -> UiState {
    let c = cfg();
    let mut st = UiState {
        filter: f,
        archived: v
            .iter()
            .filter(|s| s.archived)
            .map(|s| s.facts.id.clone())
            .collect(),
        ..Default::default()
    };
    let b = archive_drawer(board(&c, v, f), &st.archived);
    set_board(&mut st, b);
    st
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

fn ids(st: &UiState) -> Vec<String> {
    visible_ids(st).iter().map(|i| i.to_string()).collect()
}

#[test]
fn subtree_folds_and_unfolds_with_arrows() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v, BoardFilter::default());
    st.selected = Some(sid("a"));
    reduce(&mut st, FoldTree, &ctx!(c, v));
    assert!(!ids(&st).contains(&"a1".to_string()), "children hidden");
    let rows = fleet_rows_for(&st);
    let a = rows.iter().find(|r| r.id == Some(sid("a"))).unwrap();
    assert!(a.folded);
    assert_eq!(a.kids, 2);
    // unfold, step into the first child, fold from the grandchild walks up
    reduce(&mut st, UnfoldTree, &ctx!(c, v));
    assert!(ids(&st).contains(&"a2".to_string()));
    reduce(&mut st, UnfoldTree, &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("a1")));
    reduce(&mut st, UnfoldTree, &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("a2")));
    reduce(&mut st, FoldTree, &ctx!(c, v));
    assert_eq!(
        st.selected,
        Some(sid("a1")),
        "leaf: left goes to the parent"
    );
}

#[test]
fn folded_parent_shows_the_worst_light_below_and_says_so() {
    let (c, mut v) = (cfg(), views());
    v[0].facts.light = Light::Green;
    v[0].facts.state = "working".into();
    v[1].facts.light = Light::Red;
    v[1].facts.state = "needs_me".into();
    let mut st = state(&v, BoardFilter::default());
    st.selected = Some(sid("a"));
    reduce(&mut st, FoldTree, &ctx!(c, v));
    let mut rows = fleet_rows_for(&st);
    annotate_rows(&mut rows, &v, 1000, &[]);
    let a = rows.iter().find(|r| r.id == Some(sid("a"))).unwrap();
    assert_eq!(a.light, Light::Red, "a red child is never hidden by a fold");
    assert_eq!(a.needs, 1);
    assert!(
        row_a11y(a).contains("2 child sessions folded"),
        "{}",
        row_a11y(a)
    );
}

#[test]
fn jumping_to_a_folded_child_unfolds_its_ancestors() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v, BoardFilter::default());
    st.folded.insert(sid("a"));
    st.folded.insert(sid("a1"));
    reduce(&mut st, Select(sid("a2")), &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("a2")));
    assert!(st.folded.is_empty());
    assert!(ids(&st).contains(&"a2".to_string()));
}

#[test]
fn space_marks_and_walks_down_esc_clears() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v, BoardFilter::default());
    st.selected = Some(sid("c"));
    reduce(&mut st, ToggleMark, &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("d")));
    reduce(&mut st, ToggleMark, &ctx!(c, v));
    assert_eq!(st.marked, BTreeSet::from([sid("c"), sid("d")]));
    let bar = top_bar_for(&st);
    assert!(bar.filters.iter().any(|p| p.label == "2 marked"));
    assert!(fleet_rows_for(&st).iter().filter(|r| r.marked).count() == 2);
    reduce(&mut st, Cancel, &ctx!(c, v));
    assert!(st.marked.is_empty());
}

#[test]
fn bulk_archive_asks_once_and_skips_running_sessions() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v, BoardFilter::default());
    st.marked = BTreeSet::from([sid("b"), sid("c"), sid("d")]);
    assert!(
        reduce(&mut st, Archive, &ctx!(c, v)).is_empty(),
        "asks first"
    );
    let cv = confirm_view(&st).unwrap();
    assert_eq!(cv.title, "Archive 2 ended sessions?");
    assert!(
        cv.body.contains("1 marked session is still running"),
        "{}",
        cv.body
    );
    let cmds = reduce(&mut st, Submit, &ctx!(c, v));
    let got: Vec<_> = match &cmds[..] {
        [Cmd::Batch(neil_ui::bulk::Batch::Archive(ids))] => {
            ids.iter().map(|id| id.to_string()).collect()
        }
        o => panic!("unexpected {o:?}"),
    };
    assert_eq!(got, ["c", "d"], "the running session is not archived");
    assert!(st.marked.is_empty());
}

#[test]
fn bulk_archive_of_only_running_sessions_is_refused_in_words() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v, BoardFilter::default());
    st.marked = BTreeSet::from([sid("a"), sid("b")]);
    assert!(reduce(&mut st, Archive, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::Normal));
    assert!(st.toast.as_ref().unwrap().text.contains("terminate them"));
}

#[test]
fn bulk_confirm_never_archives_what_was_marked_after_the_question() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v, BoardFilter::default());
    st.marked = BTreeSet::from([sid("c")]);
    reduce(&mut st, Archive, &ctx!(c, v));
    // a mark that appears while the question is open is not part of the answer
    st.marked.insert(sid("d"));
    let cmds = reduce(&mut st, Submit, &ctx!(c, v));
    assert_eq!(cmds.len(), 1);
    assert!(
        matches!(&cmds[0], Cmd::Batch(neil_ui::bulk::Batch::Archive(ids)) if ids == &[sid("c")])
    );
}

#[test]
fn archived_sessions_sit_in_a_drawer_and_a_unarchives_without_asking() {
    let (c, v) = (cfg(), views());
    let f = BoardFilter {
        show_archived: true,
        ..Default::default()
    };
    let mut st = state(&v, f);
    let rows = fleet_rows_for(&st);
    let last = rows.iter().rposition(|r| r.id.is_none()).unwrap();
    assert_eq!(rows[last].title, "Archived");
    assert!(rows[last].archived);
    assert_eq!(rows[last + 1].id, Some(sid("z")));
    assert!(rows[last + 1].archived);
    assert!(
        rows[..last].iter().all(|r| r.id != Some(sid("z"))),
        "not mixed into the fleet"
    );
    st.selected = Some(sid("z"));
    let cmds = reduce(&mut st, Archive, &ctx!(c, v));
    assert!(matches!(&cmds[..], [Cmd::Unarchive(id)] if id == &sid("z")));
    assert!(
        matches!(st.mode, Mode::Normal),
        "no confirm for a reversible step"
    );
    assert_eq!(
        cmd_label(&cmds[0], &st.all).unwrap(),
        "Back in the fleet: “t-z<x>”"
    );
    // chips and palette offer the same
    let acts = session_actions(&v[6], &c, &Keymap::defaults(), 1000, false);
    assert!(
        acts.iter()
            .any(|a| a.label == "unarchive" && a.action == Archive)
    );
}

#[test]
fn drawer_takes_the_subtree_and_never_needs_you() {
    let (c, mut v) = (cfg(), views());
    v[0].archived = true; // a (with a1, a2 below)
    v[0].attention = vec![neil_rules::AttentionHit {
        name: "decision".into(),
        priority: 1,
        notify: vec![],
    }];
    let f = BoardFilter {
        show_archived: true,
        ..Default::default()
    };
    let arch: BTreeSet<_> = [sid("a"), sid("z")].into();
    let b = archive_drawer(board(&c, &v, f), &arch);
    let g = b.groups.last().unwrap();
    assert_eq!(g.key, ARCHIVED_KEY);
    assert_eq!(g.roots.len(), 2);
    assert_eq!(g.roots[0].children[0].children[0].id, sid("a2"));
    assert!(!b.needs_me.contains(&sid("a")));
    // nothing archived: the board is untouched
    let plain = board(&c, &v, f);
    assert_eq!(
        fleet_rows(&archive_drawer(plain.clone(), &BTreeSet::new()), None),
        fleet_rows(&plain, None)
    );
}

#[test]
fn durations_parse_strictly() {
    assert_eq!(parse_duration("45m"), Ok(2700));
    assert_eq!(parse_duration(" 1h 30m "), Ok(5400));
    assert_eq!(parse_duration("2H"), Ok(7200));
    assert_eq!(parse_duration("3d"), Ok(259_200));
    assert_eq!(parse_duration("1w"), Ok(604_800));
    assert_eq!(parse_duration("30d"), Ok(2_592_000));
    for bad in [
        "",
        "90",
        "0m",
        "31d",
        "5w",
        "h",
        "2x",
        "-1h",
        "1.5h",
        "99999999d",
        "1h30",
    ] {
        assert!(parse_duration(bad).is_err(), "{bad:?} must be refused");
    }
}

#[test]
fn snooze_prompt_takes_typed_text_or_the_highlighted_preset() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v, BoardFilter::default());
    st.selected = Some(sid("b"));
    reduce(&mut st, SnoozeCustom, &ctx!(c, v));
    let p = prompt_view(&st, &c).unwrap();
    assert_eq!(p.choices, ["15m", "1h", "4h", "1d", "1w"]);
    assert_eq!(p.picked, Some(1), "1h is the default");
    reduce(&mut st, ChoiceNext, &ctx!(c, v));
    let cmds = reduce(&mut st, Submit, &ctx!(c, v));
    assert!(matches!(
        &cmds[..],
        [Cmd::Overlay { id, edit: OverlayEdit::Snooze(Some(14_400)) }] if id == &sid("b")
    ));
    // typed text wins over the preset; rubbish keeps the prompt open and says why
    reduce(&mut st, SnoozeCustom, &ctx!(c, v));
    type_text(&mut st, "90");
    assert_eq!(prompt_view(&st, &c).unwrap().picked, None);
    assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::Snooze { .. }));
    assert!(st.toast.as_ref().unwrap().text.contains("Add a unit"));
    type_text(&mut st, "m");
    let cmds = reduce(&mut st, Submit, &ctx!(c, v));
    assert!(matches!(
        &cmds[..],
        [Cmd::Overlay {
            edit: OverlayEdit::Snooze(Some(5400)),
            ..
        }]
    ));
}

#[test]
fn snooze_prompt_respects_overlay_allow() {
    let (mut c, v) = (cfg(), views());
    c.overlay.allow.retain(|k| k != "snooze");
    let mut st = state(&v, BoardFilter::default());
    reduce(&mut st, SnoozeCustom, &ctx!(c, v));
    assert!(matches!(st.mode, Mode::Normal));
    assert!(st.toast.as_ref().unwrap().text.contains("switched off"));
}

fn many(n: usize) -> Vec<SessionView> {
    (0..n)
        .map(|i| view(&format!("s{i:04}"), Light::Green, "working", None))
        .collect()
}

#[test]
fn wheel_scrolls_the_rail_without_moving_the_selection() {
    let v = many(40);
    let mut st = state(&v, BoardFilter::default());
    let sel = st.selected.clone();
    let first = fleet_window_at(fleet_rows_for(&st), 400.0, st.fleet_top);
    assert_eq!(first.first, 0);
    scroll_fleet(&mut st, 400.0, WHEEL_ROWS);
    let w = fleet_window_at(fleet_rows_for(&st), 400.0, st.fleet_top);
    assert_eq!(w.first, 3);
    assert_eq!(st.selected, sel);
    assert!(w.above > 0 && w.below > 0);
    // far past the end: clamped to a full last window, and one notch back reacts at once
    scroll_fleet(&mut st, 400.0, 10_000);
    let end = fleet_window_at(fleet_rows_for(&st), 400.0, st.fleet_top);
    assert_eq!(end.below, 0);
    assert!(end.rows.len() >= first.rows.len() - 1);
    scroll_fleet(&mut st, 400.0, -1);
    let back = fleet_window_at(fleet_rows_for(&st), 400.0, st.fleet_top);
    assert_eq!(back.first, end.first - 1);
    // moving the selection returns the rail to the selection's page
    let (c, vv) = (cfg(), v);
    reduce(&mut st, SelectDown, &ctx!(c, vv));
    assert_eq!(st.fleet_top, None);
    // a rail that fits never keeps a scroll position
    let small = many(3);
    let mut st = state(&small, BoardFilter::default());
    scroll_fleet(&mut st, 400.0, 5);
    assert_eq!(st.fleet_top, None);
}

#[test]
fn every_window_is_within_the_pane_height() {
    let v = many(60);
    let st = state(&v, BoardFilter::default());
    let rows = fleet_rows_for(&st);
    for top in 0..rows.len() + 5 {
        let w = fleet_window_at(rows.clone(), 400.0, Some(top));
        let px: f32 = w
            .rows
            .iter()
            .map(|r| if r.id.is_some() { 42.0 } else { 30.0 })
            .sum();
        assert!(px <= 400.0 - 48.0, "top {top}: {px}px");
        assert!(!w.rows.is_empty());
    }
}

#[test]
fn terminal_scrollback_is_per_selection_and_esc_returns_to_live() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v, BoardFilter::default());
    st.selected = Some(sid("b"));
    reduce(&mut st, ScrollTerm(20), &ctx!(c, v));
    reduce(&mut st, ScrollTerm(20), &ctx!(c, v));
    assert_eq!(st.term_back, 40);
    reduce(&mut st, ScrollTerm(-100), &ctx!(c, v));
    assert_eq!(st.term_back, 0, "never below the live tail");
    reduce(&mut st, ScrollTerm(20), &ctx!(c, v));
    reduce(&mut st, SelectDown, &ctx!(c, v));
    assert_eq!(st.term_back, 0, "another session starts live");
    reduce(&mut st, ScrollTerm(20), &ctx!(c, v));
    st.marked.insert(sid("c"));
    reduce(&mut st, Cancel, &ctx!(c, v));
    assert_eq!(st.term_back, 0);
    assert!(!st.marked.is_empty(), "one Esc peels one layer");
    assert_eq!(
        scroll_label(40, 312, Some("End")).unwrap(),
        "scrolled back 40 of 312 lines · End for live"
    );
    assert_eq!(scroll_label(0, 312, None), None);
}

#[test]
fn held_page_keys_repeat_but_answers_still_do_not() {
    let km = Keymap::defaults();
    let st = UiState::default();
    let pg = KeyChord::from_key_name("PageUp", false, false, false);
    assert_eq!(km.resolve_in(&pg, &st, true), Some(ScrollTerm(20)));
    let y = KeyChord::plain("y");
    assert_eq!(km.resolve_in(&y, &st, true), None);
    let sp = KeyChord::from_key_name("Space", false, false, false);
    assert_eq!(km.resolve_in(&sp, &st, false), Some(ToggleMark));
    assert_eq!(
        km.resolve_in(&sp, &st, true),
        None,
        "a held Space marks once"
    );
    let z = KeyChord::from_key_name("Z", false, true, false);
    assert_eq!(km.resolve_in(&z, &st, false), Some(SnoozeCustom));
    let left = KeyChord::from_key_name("ArrowLeft", false, false, false);
    assert_eq!(km.resolve_in(&left, &st, false), Some(FoldTree));
}

fn notice(id: &str, at: i64, bridge: &str, reason: &str) -> Notice {
    Notice {
        session: sid(id),
        at,
        bridge: bridge.into(),
        reason: reason.into(),
    }
}

#[test]
fn notification_trace_counts_unseen_and_jumps_to_the_session() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v, BoardFilter::default());
    st.notices = vec![
        notice("b", 990, "os", "needs_me"),
        notice(
            "gone",
            900,
            "slack",
            "stalled token=ghp_abcdefghijklmnopqrstuvwxyz0123456789",
        ),
    ];
    assert_eq!(unseen_notices(&st), 2);
    assert!(
        top_bar_for(&st)
            .filters
            .iter()
            .any(|p| p.label == "notices 2" && p.active)
    );
    reduce(&mut st, ToggleNotices, &ctx!(c, v));
    assert_eq!(unseen_notices(&st), 0, "opening the trace marks it seen");
    let nv = notices_view(&st, 1000).unwrap();
    assert_eq!(nv.rows[0].title, "t-b<x>");
    assert_eq!(nv.rows[0].bridge, "desktop notification");
    assert_eq!(nv.rows[0].reason, "needs you");
    assert_eq!(nv.rows[0].ago, "10s ago");
    assert_eq!(nv.rows[1].title, "session no longer on the board");
    assert!(
        !nv.rows[1].reason.contains("ghp_"),
        "redacted: {}",
        nv.rows[1].reason
    );
    // keys in the trace: only list movement, Enter, Esc
    let km = Keymap::defaults();
    assert_eq!(km.resolve(&KeyChord::plain("y"), &st.mode), None);
    assert_eq!(
        km.resolve(&KeyChord::plain("j"), &st.mode),
        Some(ChoiceNext)
    );
    st.selected = Some(sid("c"));
    reduce(&mut st, Submit, &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("b")));
    assert!(matches!(st.mode, Mode::Normal));
    // a newer one makes the bell count again
    st.notices.insert(0, notice("a", 1001, "os", "needs_me"));
    assert_eq!(unseen_notices(&st), 1);
}

#[test]
fn rule_trace_reads_label_first_expression_second() {
    assert_eq!(rule_label("needs_me.enter"), "Enter needs you");
    assert_eq!(rule_label("working.enter"), "Enter working");
    assert_eq!(rule_label("odd_rule"), "Odd rule");
    let w = Why {
        trace: vec![(
            "pending".into(),
            "working".into(),
            "working.enter".into(),
            "event.kind == \"vt.activity\"".into(),
        )],
        considered: vec![
            (
                "needs_me.enter".into(),
                "event.kind == \"vt.decision\"".into(),
                Ok(false),
            ),
            (
                "working.enter".into(),
                "event.kind == \"vt.activity\"".into(),
                Ok(true),
            ),
        ],
        queues: vec![],
    };
    let v = why_view(&w, 6);
    assert_eq!(v.trace[0].label, "pending → working");
    assert_eq!(v.trace[0].verdict, "working.enter");
    assert_eq!(v.considered[0].label, "Enter needs you");
    assert_eq!(v.considered[0].verdict, "no");
    assert_eq!(v.considered[1].verdict, "held");
    assert_eq!(v.considered[1].expr, "event.kind == \"vt.activity\"");
}

#[test]
fn rows_have_accessible_names() {
    let v = views();
    let mut st = state(&v, BoardFilter::default());
    st.selected = Some(sid("a"));
    st.marked.insert(sid("a"));
    let mut rows = fleet_rows_for(&st);
    annotate_rows(&mut rows, &v, 1000, &[]);
    assert!(row_a11y(&rows[0]).starts_with("Group "));
    let a = rows.iter().find(|r| r.id == Some(sid("a"))).unwrap();
    let name = row_a11y(a);
    assert!(name.starts_with("t-a<x>, "), "{name}");
    assert!(
        name.contains("needs you") && name.ends_with("marked, selected"),
        "{name}"
    );
}

#[test]
fn theme_toggles_and_palette_offers_the_new_commands() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v, BoardFilter::default());
    st.selected = Some(sid("b"));
    reduce(&mut st, ToggleTheme, &ctx!(c, v));
    assert!(st.light_theme);
    reduce(&mut st, Palette, &ctx!(c, v));
    let labels: Vec<_> = st.palette.iter().map(|p| p.label.as_str()).collect();
    for want in [
        "Switch to dark theme",
        "Snooze session for…",
        "Notification trace",
        "Open the Archived drawer",
        "Mark session for a bulk action",
        "Fold child sessions",
    ] {
        assert!(labels.contains(&want), "missing {want:?} in {labels:?}");
    }
    assert!(
        st.palette.iter().all(|p| !matches!(
            p.action,
            AnswerYes | AnswerNo | AnswerEnter | AnswerOption(_)
        )),
        "answers stay out of the palette"
    );
}

/// The rail must stay cheap for a big fleet: rows for 2 000 sessions, the window, and
/// the annotation of that window (the per-frame work) well inside one frame.
#[test]
fn fleet_frame_cost_does_not_grow_with_the_fleet() {
    let v = many(2000);
    let st = state(&v, BoardFilter::default());
    // warm-up, then the budget: generous for a debug build on a loaded CI box
    let _ = fleet_rows_for(&st);
    let t = Instant::now();
    for _ in 0..10 {
        let mut w = fleet_window_at(fleet_rows_for(&st), 800.0, Some(1000));
        annotate_rows(&mut w.rows, &v, 1000, &[]);
        assert!(w.rows.len() < 30, "only the visible page is produced");
        assert!(w.rows.iter().all(|r| r.id.is_none() || !r.sub.is_empty()));
    }
    let per_frame = t.elapsed() / 10;
    assert!(per_frame.as_millis() < 40, "frame cost {per_frame:?}");
}

#[test]
fn titles_are_cut_with_an_ellipsis_that_fits_the_row() {
    assert_eq!(ellipsize("Short", 200.0, 13.0, false), "Short");
    let cut = ellipsize("Dark mode for settings page and more", 110.0, 13.0, false);
    assert!(cut.ends_with('…') && cut.len() < 30, "{cut}");
    assert!(!cut.contains(" …"), "no space before the ellipsis: {cut}");
    let bold = ellipsize("Dark mode for settings page and more", 110.0, 13.0, true);
    assert!(bold.chars().count() <= cut.chars().count());
    // every badge on the row takes room from the title
    let v = views();
    let st = state(&v, BoardFilter::default());
    let rows = fleet_rows_for(&st);
    let plain = rows
        .iter()
        .find(|r| r.id == Some(sid("b")))
        .unwrap()
        .clone();
    let mut busy = plain.clone();
    busy.pinned = true;
    busy.state = "needs_me".into();
    busy.unread = 12;
    assert!(title_px(&busy, false) < title_px(&plain, false) - 100.0);
    assert!(title_px(&busy, true) >= 40.0);
}

#[test]
fn card_offers_no_answer_when_the_prompt_is_not_the_last_thing_on_screen() {
    let v = views();
    let km = Keymap::defaults();
    let waiting = "Deploy to staging? (y/n) ";
    let d = decision_view(&v[0], Some(waiting), true, &km).unwrap();
    assert!(d.choices.iter().any(|c| c.action == AnswerYes));
    assert_eq!(d.note, None);
    let moved_on = "Deploy to staging? (y/n) \n$ cargo build\n   Compiling api v0.1.0\n";
    let d = decision_view(&v[0], Some(moved_on), true, &km).unwrap();
    let acts: Vec<_> = d.choices.iter().map(|c| c.action.clone()).collect();
    assert_eq!(acts, [LineInput], "only a typed reply is offered");
    assert!(d.note.unwrap().contains("moved on"));
}

#[test]
fn answers_are_held_while_the_terminal_shows_history() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v, BoardFilter::default());
    st.selected = Some(sid("a"));
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &guard,
        has_decision: &|_| true,
        view: &|id| v.iter().find(|v| &v.facts.id == id).cloned(),
        screen: &|_| Some("Proceed? (y/n)\n".into()),
        now: 1000,
    };
    st.term_back = 5;
    for a in [AnswerYes, AnswerNo, AnswerEnter, AnswerOption(1)] {
        st.term_back = 5;
        assert!(reduce(&mut st, a, &ctx).is_empty());
        assert!(st.toast.as_ref().unwrap().text.contains("scrolled back"));
    }
    st.term_back = 0;
    assert!(matches!(
        &reduce(&mut st, AnswerYes, &ctx)[..],
        [Cmd::Answer { .. }]
    ));
}

#[test]
fn card_offers_yes_no_only_for_a_yes_no_prompt() {
    let v = views();
    let km = Keymap::defaults();
    let d = decision_view(&v[0], Some("Do you want to continue?\n"), true, &km).unwrap();
    let acts: Vec<_> = d.choices.iter().map(|c| c.action.clone()).collect();
    assert_eq!(acts, [LineInput, AnswerEnter]);
}
