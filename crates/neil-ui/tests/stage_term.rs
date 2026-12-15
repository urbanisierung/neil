//! The scrollback and the history search of a session's terminal in Stage (stage-spec §8,
//! §12.3, §12.5; B53): `Shift+PgUp` `Shift+PgDn` page the terminal of the hosted session
//! in the pane, `End` goes back to live, `/` finds in its history (`Enter` an older match,
//! `Shift+Enter` a newer one, `Down` leaves the field and keeps the search, `Esc` clears).
//! Every test drives the real reducer on fixture F. The reducer reads no terminal: the
//! window's loop finds the matches off the UI thread and writes them to the state, as it
//! did for the classic search; here the test writes them.
#[path = "support/stage_driver.rs"]
mod stage_driver;
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_ui::stage::{
    Layer,
    keys::{ObjectKind, Scope, act},
    term_find,
};
use stage_driver::*;

const PAGE: usize = 20;

fn term_shown(h: &H) -> bool {
    h.fx.state.stage_vm.pane().is_some_and(|p| p.term)
}

/// §12.3: the keys are bound on a hosted session and its ask, and in terminal focus every
/// one of them is the PTY's (§12.2: only the eight reserved chords stay with Neil).
#[test]
fn the_keys_are_hosted_keys_and_never_the_terminals() {
    let keys = [
        ("shift+pageup", &act::TERM_BACK),
        ("shift+pagedown", &act::TERM_FORWARD),
        ("end", &act::TERM_LIVE),
    ];
    for kind in [
        ObjectKind::HostedSession,
        ObjectKind::HostedAskYesNo,
        ObjectKind::HostedAskNumbered,
    ] {
        for (k, a) in keys {
            assert_eq!(
                Scope::Object(kind).resolve(&chord(k)),
                Some(a),
                "{k} {kind:?}"
            );
        }
    }
    for (k, _) in keys {
        assert!(!Scope::Terminal.reserves(&chord(k)), "{k} goes to the PTY");
        assert_eq!(
            Scope::Object(ObjectKind::WatchedSession).resolve(&chord(k)),
            None,
            "a watched session has no terminal here: {k}"
        );
    }
    let find = Scope::Field(neil_ui::stage::keys::FieldKind::Filter);
    assert_eq!(find.resolve(&chord("shift+enter")), Some(&act::FIND_PREV));
    assert_eq!(find.resolve(&chord("enter")), Some(&act::FILTER_ACCEPT));
}

/// `Shift+PgUp` shows the terminal and pages it back, `Shift+PgDn` forward, never below
/// the live tail; `End` is live again. Nothing leaves, nothing locks.
#[test]
fn shift_page_keys_scroll_the_terminal_and_end_is_live() {
    let mut h = H::on(STUCK);
    h.press("shift+pageup");
    assert!(term_shown(&h), "the terminal is shown");
    assert_eq!(h.fx.state.term_back, PAGE);
    h.press("shift+pageup");
    assert_eq!(h.fx.state.term_back, 2 * PAGE);
    h.press("shift+pagedown");
    assert_eq!(h.fx.state.term_back, PAGE);
    h.press("shift+pagedown shift+pagedown");
    assert_eq!(h.fx.state.term_back, 0, "never below the live tail");
    h.press("shift+pageup shift+pageup end");
    assert_eq!(h.fx.state.term_back, 0, "End: live");
    assert!(h.take().is_empty(), "nothing leaves Neil");
    assert!(!h.locked());
}

/// The focus on another session starts at its live tail with no search (§8: "the focus
/// brings it back to the bottom").
#[test]
fn another_session_starts_live() {
    let mut h = H::on(STUCK);
    h.press("shift+pageup / e r r");
    h.press("down");
    assert_eq!(h.fx.state.search.as_str(), "err");
    let other = h.id(STUCK + 1);
    h.event(neil_ui::stage::Input::Click(&neil_ui::stage::Click::Row(
        other,
    )));
    assert_eq!(h.fx.state.term_back, 0);
    assert!(
        h.fx.state.search.is_empty(),
        "the search was the other one's"
    );
}

/// `/` on a hosted session is the search of its terminal history: typed text is the
/// query (the window then finds the matches and jumps to the newest), `Enter` goes to an
/// older match, `Shift+Enter` to a newer one, and the field stays open for both.
#[test]
fn slash_searches_the_terminal_history() {
    let mut h = H::on(STUCK);
    h.press("/");
    assert_eq!(h.layer(), Some(Layer::Find));
    assert!(term_shown(&h), "the terminal is shown");
    h.text("err");
    let st = &h.fx.state;
    assert_eq!(st.search.as_str(), "err");
    assert!(st.search_jump, "the window jumps to the newest match");
    // The window's loop found three matches (lines back, newest first).
    h.fx.state.search_matches = vec![12, 40, 90];
    h.fx.state.search_jump = false;
    h.fx.state.term_back = 12;
    h.press("enter");
    assert_eq!((h.fx.state.search_hit, h.fx.state.term_back), (1, 40));
    h.press("enter");
    assert_eq!((h.fx.state.search_hit, h.fx.state.term_back), (2, 90));
    h.press("shift+enter shift+enter");
    assert_eq!((h.fx.state.search_hit, h.fx.state.term_back), (0, 12));
    assert_eq!(h.layer(), Some(Layer::Find), "the field stays open");
    assert_eq!(
        h.with(|st, _| term_find::words(st)).as_deref(),
        Some("/ err · match 1/3 · Enter older · Shift+Enter newer")
    );
    assert!(h.take().is_empty(), "the reducer reads and sends nothing");
}

/// `Down` leaves the field and keeps the search; `/` opens it again with the query, and
/// `Enter` goes on. `Esc` clears the search and closes the field; the place stays.
#[test]
fn down_keeps_the_search_and_esc_clears_it() {
    let mut h = H::on(STUCK);
    h.press("/").text("err");
    h.fx.state.search_matches = vec![12, 40];
    h.press("down");
    assert_eq!(h.layer(), None);
    assert_eq!(h.fx.state.search.as_str(), "err");
    h.press("/ enter");
    assert_eq!(h.fx.state.term_back, 40, "an older match");
    h.press("esc");
    assert_eq!(h.layer(), None);
    assert!(h.fx.state.search.is_empty());
    assert!(h.fx.state.search_matches.is_empty());
    assert_eq!(h.fx.state.term_back, 40, "the place stays; End is live");
    assert!(!h.locked());
}

/// The current match is on screen and marked: when the last snapshot drew 30 rows,
/// `Enter` scrolls so the match sits a third above its bottom row (the terminal is pinned
/// to the pane's bottom; its top rows may be covered), and the terminal's view-model
/// carries the search for the window to mark.
#[test]
fn the_current_match_is_placed_on_screen_and_marked() {
    let mut h = H::on(STUCK);
    h.fx.state.term_rows = 30;
    h.press("/").text("err");
    h.fx.state.search_matches = vec![0, 40, 90];
    h.press("enter");
    assert_eq!(h.fx.state.search_hit, 1);
    assert_eq!(
        h.fx.state.term_back,
        40 + 19,
        "match 40 back on row 19 of 30"
    );
    let hits = h.with(|st, _| term_find::hits(st)).expect("marked");
    assert_eq!((hits.query.as_str(), hits.hit), ("err", 1));
    // The window marks the snapshot it read at that offset: row 19 is the current match.
    let row = |t: &str| format!("<div class=\"vt-row\"><span>{t}</span></div>");
    let html: String = (0..30)
        .map(|r| row(if r == 19 { "an err here" } else { "x" }))
        .collect();
    let marked = hits.mark(&html, 59, "");
    assert!(
        marked.contains(
            "<div class=\"vt-row vt-match\"><span>an <span class=\"vt-q\">err</span> here</span>"
        ),
        "{marked}"
    );
    h.press("shift+enter");
    assert_eq!(h.fx.state.term_back, 0, "a live-screen match is live");
    h.press("esc");
    assert!(
        h.with(|st, _| term_find::hits(st)).is_none(),
        "no search, no marks"
    );
}

/// `Enter` with no match says so and moves nothing.
#[test]
fn enter_without_a_match_says_so() {
    let mut h = H::on(STUCK);
    h.press("/ enter");
    assert!(h.toast().contains("No search yet"), "{}", h.toast());
    h.text("zz").press("enter");
    assert!(h.toast().contains("No match"), "{}", h.toast());
    assert_eq!(h.fx.state.term_back, 0);
}

/// A find field holds the keys: an answer key typed there is text, never an answer (I1).
#[test]
fn the_find_field_never_answers() {
    let mut h = H::on(ASK_YES_NO);
    h.press("/ y enter");
    assert_eq!(h.fx.state.search.as_str(), "y");
    assert!(h.take().is_empty(), "nothing was sent");
    assert_eq!(h.layer(), Some(Layer::Find));
}
