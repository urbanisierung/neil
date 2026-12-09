//! Improve PLAN 11.4 in the Stage layout: a click on an OS notification is a deep link to
//! its session (`stage::Input::Link`, the path `neil open` takes too); it lands on the
//! stage as an app-driven change (the hold of §11, I6) and arms no answer key (I18). The
//! "while you were away" digest (§17 row 1, §11) counts the notifications shown while the
//! window had no focus.
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::{
    Light,
    deeplink::{Link, Target},
};
use neil_ui::stage::clear::{DIGEST_SEEN_MS, DigestClock, clear_vm};
use neil_ui::stage::queue::refresh;
use neil_ui::stage::{self, HOLD_MS, Input, ObjectRef, PrevEvent};
use neil_ui::{ReduceCtx, UiState, model::LayoutKind, open_link, set_board};
use std::sync::Arc;

const NOW: i64 = 1_000_000;
const MS: i64 = NOW * 1000;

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
    st.rail = Arc::new(neil_ui::rail::facts(
        views,
        &st.inbox_waits,
        &Default::default(),
        NOW,
    ));
    st.rail_now = NOW;
    st.stage_clock = NOW;
    st.source_as_of.cloud = Some(NOW);
    st.source_as_of.github = Some(NOW);
    refresh(&mut st, views, NOW);
    st
}

fn ev(st: &mut UiState, input: Input, at: i64) {
    let c = cfg();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: at / 1000,
    };
    stage::event(st, input, &ctx, at);
}

fn on_stage(st: &UiState) -> Option<ObjectRef> {
    st.stage_vm.pane().map(|p| p.object.clone())
}

/// The gate of 11.4: the click lands on the session, with the hold, and no answer key is
/// armed by it.
#[test]
fn a_notification_click_lands_on_the_session_with_the_hold() {
    let views = vec![
        session("a", Light::Red, "needs_me"),
        session("b", Light::Red, "needs_me"),
        session("c", Light::Green, "working"),
    ];
    let mut st = state(&views);
    assert_eq!(st.stage.queue.items.len(), 2);
    ev(&mut st, Input::Tick, MS);
    let head = on_stage(&st).expect("the head is on the stage");
    let other = if head == ObjectRef::Session(sid("a")) {
        sid("b")
    } else {
        sid("a")
    };
    assert_eq!(st.stage_vm.hold_until, None, "the start holds nothing");

    // The click names the other ask: it is on the stage, held for 0.8 s.
    assert!(open_link::ready(&st));
    let link = Link {
        instance: None,
        target: Target::Session(other.as_str().into()),
    };
    let id = open_link::session(&st, &link, None).unwrap();
    assert_eq!(id, other);
    ev(&mut st, Input::Link(&id), MS + 10);
    assert_eq!(on_stage(&st), Some(ObjectRef::Session(other.clone())));
    assert_eq!(st.stage_vm.hold_until, Some(MS + 10 + HOLD_MS));
    // I18: a click outside Neil arms no answer key; a non-text key must come first.
    assert_eq!(st.stage_vm.pane().unwrap().input.prev, PrevEvent::Text);
    // The stage before is a step back (§6.5).
    assert_eq!(st.stage_vm.back.len(), 1);

    // A session that is no queue item (it is working) opens too.
    ev(&mut st, Input::Tick, MS + 2000);
    ev(&mut st, Input::Link(&sid("c")), MS + 2000);
    assert_eq!(on_stage(&st), Some(ObjectRef::Session(sid("c"))));
    assert_eq!(st.stage_vm.hold_until, Some(MS + 2000 + HOLD_MS));
}

/// A link waits while a layer or a field has the keys (I1): the caller keeps it.
#[test]
fn a_link_waits_while_a_layer_is_open() {
    let mut st = state(&[session("a", Light::Red, "needs_me")]);
    ev(&mut st, Input::Tick, MS);
    st.stage_vm.layer = Some(stage::Layer::DotList);
    assert!(!open_link::ready(&st));
    st.stage_vm.layer = None;
    assert!(open_link::ready(&st));
}

/// A link to a session the board does not have is refused in words.
#[test]
fn an_unknown_session_is_refused() {
    let st = state(&[session("a", Light::Red, "needs_me")]);
    let link = Link {
        instance: None,
        target: Target::Session("ffff".into()),
    };
    assert!(open_link::session(&st, &link, None).is_err());
}

/// §17 row 1, §11: the digest counts the notifications shown while the window was away,
/// and the count is marked seen after 1.5 s in focus.
#[test]
fn the_all_clear_digest_counts_missed_notifications() {
    let mut st = state(&[session("m", Light::Green, "working")]);
    let vm = clear_vm(&st, NOW).expect("all clear");
    assert!(vm.digest.is_empty(), "nothing missed: no digest");

    let mut clock = DigestClock::default();
    // Away: the count follows the notifier.
    assert!(!clock.apply(&mut st, false, 1, 0));
    assert!(!clock.apply(&mut st, false, 3, 100));
    let vm = clear_vm(&st, NOW).unwrap();
    assert_eq!(vm.text, "Nothing needs you.");
    assert_eq!(vm.digest, ["3 notifications while you were away"]);
    // Back: shown, then marked seen after 1.5 s in focus (the caller clears the count).
    assert!(!clock.apply(&mut st, true, 3, 1000));
    assert_eq!(clock.left_ms(1000), DIGEST_SEEN_MS as u32);
    assert!(!clock.apply(&mut st, true, 3, 1000 + DIGEST_SEEN_MS - 1));
    assert!(clock.apply(&mut st, true, 3, 1000 + DIGEST_SEEN_MS));
    assert!(!clock.apply(&mut st, true, 0, 1000 + DIGEST_SEEN_MS + 10));
    assert_eq!(clock.left_ms(1000 + DIGEST_SEEN_MS + 10), 0);
    // It stays while the person is here (no motion), and goes with the next absence.
    assert_eq!(clear_vm(&st, NOW).unwrap().digest.len(), 1);
    clock.apply(&mut st, false, 1, 5000);
    assert_eq!(
        clear_vm(&st, NOW).unwrap().digest,
        ["1 notification while you were away"]
    );
}

/// The digest is a row-1 line only: an item on the stage shows the item, and coming back
/// to items drops the count (the person reads them, not a digest later).
#[test]
fn coming_back_to_items_drops_the_digest() {
    let mut st = state(&[session("a", Light::Red, "needs_me")]);
    let mut clock = DigestClock::default();
    clock.apply(&mut st, false, 2, 0);
    assert!(clear_vm(&st, NOW).is_none());
    assert!(!clock.apply(&mut st, true, 2, 10));
    assert_eq!(st.stage.missed, 0);
    assert!(clock.apply(&mut st, true, 2, 10 + DIGEST_SEEN_MS));
}
