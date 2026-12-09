//! Improve PLAN 11.3, "show the new data" in the Stage layout, one test per row: the states
//! `unknown_screen` (an ask Neil could not read) and `maybe_waiting` (a hint, no item, no
//! count), the events `storage.degraded` and `detect.untested_version` as Neil items, the
//! notification mute in the Line, and `blocked_children` from the facts to the stage.
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::Light;
use neil_ui::rail::{self, ScreenHint};
use neil_ui::stage::lens::MAYBE_WAITING;
use neil_ui::stage::line::{NOTIFY_MUTED, line_vm};
use neil_ui::stage::other_items::{
    self, ClaudeVersion, NeilWhy, STORAGE_ID, StorageWhy, Told, UNTESTED_ID, Why,
};
use neil_ui::stage::pane::{state_facts, state_words};
use neil_ui::stage::queue::{ItemKind, Reason, needs_words, reason, refresh};
use neil_ui::{UiState, model::LayoutKind, set_board};
use std::sync::Arc;

const NOW: i64 = 1_000_000;

fn session(id: &str, light: Light, state: &str) -> SessionView {
    let mut v = view(id, light, state, None);
    v.prs.clear();
    v.last_change = NOW - 600;
    v
}

/// The board read of `views`, as the window does it, then the queue.
fn state(views: &[SessionView]) -> UiState {
    let mut st = UiState {
        layout: LayoutKind::Stage,
        ..Default::default()
    };
    set_board(&mut st, board(&cfg(), views, BoardFilter::default()));
    st.rail = Arc::new(rail::facts(
        views,
        &st.inbox_waits,
        &Default::default(),
        NOW,
    ));
    st.rail_now = NOW;
    st.stage_clock = NOW;
    refresh(&mut st, views, NOW);
    st
}

/// `unknown_screen`: it waits for the person. An ask in the queue and in the count (I16),
/// with its own words from the fixed list (never question text, I10).
#[test]
fn unknown_screen_is_an_ask_that_says_neil_could_not_read_it() {
    let views = vec![
        session("a", Light::Red, "unknown_screen"),
        session("b", Light::Green, "working"),
    ];
    let st = state(&views);
    let q = &st.stage.queue;
    assert_eq!((q.counts.asks, q.counts.total), (1, 1));
    assert_eq!(q.counts.sessions, 2);
    let item = &q.items[0];
    assert_eq!(item.kind, ItemKind::Ask);
    let f = st.rail.get(&views[0].facts.id).unwrap();
    assert_eq!(f.screen, ScreenHint::Unreadable);
    assert_eq!(reason(f, item.ask, None), Reason::Unreadable);
    assert!(Reason::Unreadable.asks());
    assert_eq!(
        needs_words(item, Some(f), NOW),
        "Neil could not read its screen"
    );
    assert_eq!(
        Reason::Unreadable.sentence(false, NOW),
        "It waits for you. Neil could not read its screen."
    );
    assert_eq!(
        state_words("unknown_screen"),
        Some("waits · Neil could not read its screen")
    );
}

/// `maybe_waiting`: a quiet hint on the row and in the facts. No item, and every count is
/// the count of the same fleet without the hint (I16).
#[test]
fn maybe_waiting_is_a_hint_and_changes_no_count() {
    let hint = vec![
        session("a", Light::Blue, "maybe_waiting"),
        session("b", Light::Red, "needs_me"),
    ];
    let plain = vec![
        session("a", Light::Blue, "idle"),
        session("b", Light::Red, "needs_me"),
    ];
    let (h, p) = (state(&hint), state(&plain));
    assert_eq!(h.stage.queue.counts, p.stage.queue.counts);
    assert_eq!(h.stage.queue.items.len(), 1);
    assert_eq!(h.stage.queue.items[0].key.id, "b");
    let f = h.rail.get(&hint[0].facts.id).unwrap();
    assert_eq!(f.screen, ScreenHint::MaybeWaiting);
    assert_eq!(f.bucket, p.rail.get(&plain[0].facts.id).unwrap().bucket);
    assert!(
        state_words("maybe_waiting")
            .unwrap()
            .starts_with("may be waiting")
    );
    assert_eq!(MAYBE_WAITING, "may be waiting");
    assert_eq!(state_words("idle"), None);
}

/// `storage.degraded`: a Neil item with its reason from a fixed list; told once, the
/// first reason kept.
#[test]
fn storage_degraded_is_a_neil_item_with_its_reason() {
    let t = Told::default()
        .with_event("storage.degraded", "full", NOW)
        .expect("told");
    assert_eq!(t.storage, Some((NOW, StorageWhy::Full)));
    assert_eq!(
        t.with_event("storage.degraded", "locked", NOW + 9),
        None,
        "the first fault stays"
    );
    assert_eq!(StorageWhy::of("something new"), StorageWhy::Other);
    let mut st = UiState {
        layout: LayoutKind::Stage,
        ..Default::default()
    };
    st.stage.told = t;
    let items = other_items::items(&st, &[], NOW + 60);
    let it = items.iter().find(|e| e.id == STORAGE_ID).expect("an item");
    assert_eq!(it.kind, ItemKind::Neil);
    assert_eq!(it.why, Some(Why::Neil(NeilWhy::Storage)));
    assert_eq!(it.since, NOW, "the wait counts from the event");
    assert_eq!(it.title, "Data may not be saved · the disk is full");
    assert_eq!(NeilWhy::of_id(STORAGE_ID), Some(NeilWhy::Storage));
    assert_eq!(Why::Neil(NeilWhy::Storage).words(), "data may not be saved");
}

/// `detect.untested_version`: a Neil item (PLAN 3.5), named by its version as digits and
/// dots only; the same version again tells nothing, another one replaces it.
#[test]
fn untested_version_is_a_neil_item_with_digits_only() {
    let t = Told::default()
        .with_event("detect.untested_version", "2.1.400 (Claude Code)", NOW)
        .expect("told");
    let v = ClaudeVersion::parse("2.1.400").unwrap();
    assert_eq!(t.untested, Some((NOW, v)));
    assert_eq!(v.to_string(), "2.1.400");
    assert_eq!(
        t.with_event("detect.untested_version", "2.1.400", NOW + 5),
        None
    );
    let t2 = t
        .with_event("detect.untested_version", "v2.2.0", NOW + 5)
        .unwrap();
    assert_eq!(t2.untested.unwrap().1.to_string(), "2.2.0");
    for junk in ["", "rm -rf /", "2..1", "1.2.3.4.5", "2.x"] {
        assert_eq!(ClaudeVersion::parse(junk), None, "{junk}");
        assert_eq!(t.with_event("detect.untested_version", junk, NOW), None);
    }
    let mut st = UiState {
        layout: LayoutKind::Stage,
        ..Default::default()
    };
    st.stage.told = t;
    let items = other_items::items(&st, &[], NOW + 60);
    let it = items.iter().find(|e| e.id == UNTESTED_ID).expect("an item");
    assert_eq!(it.why, Some(Why::Neil(NeilWhy::Untested)));
    assert_eq!(it.title, "Claude 2.1.400 is not a tested version");
    // Other events tell nothing.
    assert_eq!(Told::default().with_event("vt.activity", "full", NOW), None);
}

/// Both items are in the queue and in its one count (I16): Neil items first.
#[test]
fn the_new_neil_items_are_counted_first() {
    let views = vec![session("b", Light::Red, "needs_me")];
    let mut st = state(&views);
    st.stage.told = Told::default()
        .with_event("storage.degraded", "io", NOW - 30)
        .unwrap()
        .with_event("detect.untested_version", "2.1.400", NOW - 20)
        .unwrap();
    assert!(other_items::feed(&mut st, NOW));
    refresh(&mut st, &views, NOW);
    let q = &st.stage.queue;
    assert_eq!((q.counts.neil, q.counts.asks, q.counts.total), (2, 1, 3));
    assert_eq!(q.items.len(), 3);
    assert!(q.items[..2].iter().all(|i| i.kind == ItemKind::Neil));
}

/// The notification mute (palette, until restart) is a chip of the Line while it is on.
#[test]
fn a_muted_notification_is_a_line_chip() {
    let views = vec![session("b", Light::Red, "needs_me")];
    let mut st = state(&views);
    let has = |st: &UiState| (line_vm(st, None, None).chips.iter()).any(|c| c.text == NOTIFY_MUTED);
    assert!(!has(&st));
    st.notify_muted = true;
    assert!(has(&st));
}

/// `blocked_children` reaches the rail fact and the facts of the pane; a repository with
/// muted notifications says so there too.
#[test]
fn blocked_children_and_a_muted_repository_are_facts() {
    let mut v = session("p", Light::Green, "working");
    v.facts.blocked_children = 3;
    let st = state(std::slice::from_ref(&v));
    assert_eq!(st.rail.get(&v.facts.id).unwrap().blocks, 3);
    let rows = state_facts(&v, &["ACME/api".into()]);
    assert_eq!(
        rows,
        vec![
            ("Blocks".to_string(), "3 sessions that wait".to_string()),
            ("Notifications".into(), "muted for this repository".into()),
        ]
    );
    v.facts.blocked_children = 1;
    assert_eq!(state_facts(&v, &[])[0].1, "1 session that waits");
    v.facts.blocked_children = 0;
    assert!(state_facts(&v, &["other/repo".into()]).is_empty());
}

/// The row of a `maybe_waiting` session in the Sessions lens has the quiet hint (and says
/// it to a screen reader); no other row has it.
#[test]
fn the_sessions_lens_row_has_the_hint() {
    use neil_ui::ReduceCtx;
    use neil_ui::stage::{LensId, lens};
    let views = vec![
        session("a", Light::Blue, "maybe_waiting"),
        session("c", Light::Blue, "idle"),
    ];
    let st = state(&views);
    let cfg = cfg();
    let view = |id: &neil_core::SessionId| views.iter().find(|v| &v.facts.id == id).cloned();
    let ctx = ReduceCtx {
        cfg: &cfg,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &view,
        screen: &|_| None,
        now: NOW,
    };
    let vm = lens::lens_vm(&st, LensId::Sessions, &ctx, NOW, false);
    let rows: Vec<&lens::LensRowVm> = vm.columns.iter().flatten().collect();
    let hinted: Vec<&str> = (rows.iter())
        .filter(|r| r.hint == MAYBE_WAITING)
        .map(|r| r.title.as_str())
        .collect();
    assert_eq!(hinted, vec!["T a<x>"], "{rows:#?}");
    let r = rows.iter().find(|r| r.hint == MAYBE_WAITING).unwrap();
    assert!(lens::row_aria(r).contains(MAYBE_WAITING));
}
