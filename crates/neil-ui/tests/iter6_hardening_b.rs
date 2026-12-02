//! Iteration 6 hardening (holistic review): a list highlight never leaks into the spawn
//! wizard, the answer hold runs on real time, a terminal snapshot only shows for the session
//! it was taken for, a history search belongs to one session, and the stylesheet stays
//! within what blitz paints.
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::{Light, SessionId};
use neil_runner::PtyGuard;
use neil_ui::{
    Action::*,
    model::{HOLD_MS, hold_step, same_views, snap_for, tick_dt},
    *,
};
use std::time::Instant;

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

fn views() -> Vec<SessionView> {
    vec![
        view("a", Light::Red, "needs_me", None),
        view("b", Light::Green, "working", None),
    ]
}

/// Two repositories, so a leaked highlight would pick the wrong one.
fn cfg2() -> neil_core::config::Config {
    let mut c = cfg();
    let mut web = c.repos[0].clone();
    web.slug = "acme/web".parse().unwrap();
    c.repos.push(web);
    c
}

fn state(c: &neil_core::config::Config, v: &[SessionView]) -> UiState {
    let mut st = UiState::default();
    set_board(&mut st, board(c, v, BoardFilter::default()));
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
            now: 0,
        }
    };
}

fn spawn_repo(st: &mut UiState, c: &neil_core::config::Config, v: &[SessionView]) -> String {
    reduce(st, OpenWizard("spawn".into()), &ctx!(c, v));
    let p = view::prompt_view(st, c).unwrap();
    assert_eq!(p.choices.len(), 2);
    assert_eq!(p.picked, Some(0), "the first repo is highlighted");
    assert_eq!(st.choice, 0);
    reduce(st, Submit, &ctx!(c, v));
    // where: the highlighted (profile default) location
    reduce(st, Submit, &ctx!(c, v));
    st.input = "do it".into();
    match &reduce(st, Submit, &ctx!(c, v))[..] {
        [Cmd::Spawn(r)] => r.repo.as_ref().unwrap().to_string(),
        o => panic!("{o:?}"),
    }
}

#[test]
fn a_highlight_from_another_list_never_reaches_the_spawn_wizard() {
    let (c, v) = (cfg2(), views());
    // snooze-for… leaves its preset highlight behind
    let mut st = state(&c, &v);
    reduce(&mut st, SnoozeCustom, &ctx!(c, v));
    assert!(matches!(st.mode, Mode::Snooze { .. }));
    st.choice = 1;
    reduce(&mut st, Cancel, &ctx!(c, v));
    assert_eq!(st.choice, 0, "Esc drops the highlight");
    assert_eq!(spawn_repo(&mut st, &c, &v), "acme/api");
    // straight from one list into the wizard (no Esc in between)
    let mut st = state(&c, &v);
    reduce(&mut st, SnoozeCustom, &ctx!(c, v));
    st.choice = 1;
    st.mode = Mode::Normal;
    assert_eq!(spawn_repo(&mut st, &c, &v), "acme/api");
    // the notification trace: j j Esc
    let mut st = state(&c, &v);
    reduce(&mut st, ToggleNotices, &ctx!(c, v));
    reduce(&mut st, ChoiceNext, &ctx!(c, v));
    reduce(&mut st, ChoiceNext, &ctx!(c, v));
    st.choice = st.choice.max(1);
    reduce(&mut st, Cancel, &ctx!(c, v));
    assert_eq!(spawn_repo(&mut st, &c, &v), "acme/api");
    // the palette
    let mut st = state(&c, &v);
    reduce(&mut st, Palette, &ctx!(c, v));
    reduce(&mut st, ChoiceNext, &ctx!(c, v));
    reduce(&mut st, Cancel, &ctx!(c, v));
    assert_eq!(spawn_repo(&mut st, &c, &v), "acme/api");
}

#[test]
fn the_hold_runs_on_real_time_whatever_the_tick_length() {
    // dt comes from the clock: never below the nominal tick, never above 250 ms
    assert_eq!(tick_dt(0), 40);
    assert_eq!(tick_dt(41), 41);
    assert_eq!(tick_dt(180), 180);
    assert_eq!(tick_dt(5_000), 250);
    assert_eq!(tick_dt(u128::MAX), 250);
    for dt in [40u32, 55, 100, 180, 250] {
        let (mut seen, mut left) = (0u64, 0u32);
        // the tick that sees the jump starts the full hold
        assert!(!hold_step(true, 1, &mut seen, &mut left, dt));
        assert_eq!(left, HOLD_MS);
        let mut ticks = 0u32;
        while !hold_step(true, 1, &mut seen, &mut left, dt) {
            ticks += 1;
            assert!(ticks < 100);
        }
        let held = (ticks + 1) * dt;
        assert!(held >= HOLD_MS, "{dt}: released after {held} ms");
        assert!(held < HOLD_MS + dt, "{dt}: held {held} ms, a tick too long");
        assert!(
            ticks + 1 >= 4,
            "{dt}: frames are painted before the release"
        );
    }
    // uneven ticks, and a new jump in the middle restarts the whole hold
    let (mut seen, mut left) = (0u64, 0u32);
    hold_step(true, 1, &mut seen, &mut left, 40);
    for dt in [250, 40, 250] {
        assert!(!hold_step(true, 1, &mut seen, &mut left, dt));
    }
    assert_eq!(left, HOLD_MS - 540);
    assert!(!hold_step(true, 2, &mut seen, &mut left, 250));
    assert_eq!(left, HOLD_MS);
    assert!(!hold_step(false, 2, &mut seen, &mut left, 40));
    assert_eq!(left, 0);
}

#[test]
fn a_snapshot_only_shows_for_the_session_it_was_taken_for() {
    let snap = (
        sid("a"),
        TermSnap {
            text: "Proceed? (y/n)".into(),
            ..Default::default()
        },
    );
    assert_eq!(
        snap_for(Some(&snap), Some(&sid("a"))).map(|t| t.text.as_str()),
        Some("Proceed? (y/n)")
    );
    // one tick after the selection moved: nothing of the old session is painted
    assert!(snap_for(Some(&snap), Some(&sid("b"))).is_none());
    assert!(snap_for(Some(&snap), None).is_none());
    assert!(snap_for(None, Some(&sid("a"))).is_none());
}

#[test]
fn a_history_search_belongs_to_one_session() {
    let (c, v) = (cfg(), views());
    let mut st = state(&c, &v);
    st.selected = Some(sid("a"));
    reduce(&mut st, SearchOpen, &ctx!(c, v));
    assert!(matches!(st.mode, Mode::Search));
    type_text(&mut st, "err");
    st.search_matches = vec![3, 9];
    st.search_hit = 1;
    reduce(&mut st, Submit, &ctx!(c, v));
    assert_eq!(st.search, "err", "Enter keeps the search on this session");
    // another session: query, matches and position are gone
    reduce(&mut st, Select(sid("b")), &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("b")));
    assert!(st.search.is_empty() && st.search_matches.is_empty());
    assert_eq!((st.search_hit, st.search_jump, st.term_back), (0, false, 0));

    // backspacing to an empty query drops the matches at once
    reduce(&mut st, SearchOpen, &ctx!(c, v));
    type_text(&mut st, "ab");
    st.search_matches = vec![1, 2, 3];
    st.search_jump = false;
    backspace(&mut st);
    assert_eq!(
        st.search_matches,
        [1, 2, 3],
        "still a query: the shell re-reads"
    );
    assert!(st.search_jump);
    backspace(&mut st);
    assert!(st.search.is_empty() && st.search_matches.is_empty());
    assert!(!st.search_jump && st.search_hit == 0);
}

#[test]
fn equal_board_reads_do_not_count_as_a_change() {
    let (a, mut b) = (views(), views());
    assert!(same_views(&a, &b));
    b[1].facts.unread = 3;
    assert!(!same_views(&a, &b));
    let mut b = views();
    b[0].overlay.pinned = !b[0].overlay.pinned;
    assert!(!same_views(&a, &b));
    assert!(!same_views(&a, &a[..1]));
}

/// The stylesheet without comments.
fn css_rules() -> String {
    let css = include_str!("../assets/neil.css");
    let mut out = String::new();
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        rest = rest[i..].find("*/").map_or("", |j| &rest[i + j + 2..]);
    }
    out.push_str(rest);
    out
}

#[test]
fn stylesheet_uses_nothing_blitz_does_not_paint() {
    let css = css_rules();
    assert!(css.contains(".left {"), "comments stripped, rules kept");
    let flat: String = css.chars().filter(|c| !c.is_whitespace()).collect();
    // no scroll containers (page in the view-model), no ellipsis (cut in the view-model),
    // no hidden subtrees (render conditionally), no media queries (`view::fit` decides)
    for bad in [
        "overflow:auto",
        "overflow-x:auto",
        "overflow-y:auto",
        "overflow:scroll",
        "overflow-x:scroll",
        "overflow-y:scroll",
        "text-overflow",
        "display:none",
        "@media",
    ] {
        assert!(!flat.contains(bad), "neil.css uses `{bad}`");
    }
}
