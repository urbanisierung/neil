//! Browser checks (Narro) in the window: nothing runs before the user typed / confirmed a
//! URL and pressed Enter; result cards come from session events; thumbnails only for
//! well-formed run paths.
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::{Event, Light, SessionId};
use neil_narro::CheckKind;
use neil_runner::PtyGuard;
use neil_ui::{Action::*, narro, palette, *};
use serde_json::json;

fn views() -> Vec<SessionView> {
    vec![view("a", Light::Red, "needs_me", None)]
}

fn state(v: &[SessionView]) -> UiState {
    let c = cfg();
    let mut st = UiState::default();
    set_board(&mut st, board(&c, v, BoardFilter::default()));
    st
}

fn none(_: &SessionId) -> Option<PtyGuard> {
    None
}

macro_rules! ctx {
    ($c:expr, $v:expr) => {
        ReduceCtx {
            cfg: &$c,
            guard: &none,
            has_decision: &|_| false,
            view: &|id| $v.iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|_| None,
            now: 0,
        }
    };
}

fn on() -> neil_core::config::Config {
    let mut c = cfg();
    c.integrations.narro.as_mut().unwrap().enabled = true;
    c
}

#[test]
fn off_by_default_refused_in_words_and_not_in_the_palette() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    for a in [NarroTest, NarroShot] {
        assert!(reduce(&mut st, a, &ctx!(c, v)).is_empty());
        assert!(matches!(st.mode, Mode::Normal));
        assert!(
            st.toast
                .as_ref()
                .unwrap()
                .text
                .contains("integrations.narro")
        );
    }
    let items = palette::snapshot(&st, &c, v.first(), None, 0);
    assert!(
        !items
            .iter()
            .any(|i| matches!(i.action, NarroTest | NarroShot))
    );
    let items = palette::snapshot(&st, &on(), v.first(), None, 0);
    assert!(items.iter().any(|i| i.action == NarroTest));
    assert!(items.iter().any(|i| i.action == NarroShot));
}

#[test]
fn a_check_runs_only_on_enter_with_the_typed_url() {
    let (c, v) = (on(), views());
    let mut st = state(&v);
    st.selected = Some(sid("a"));
    assert!(
        reduce(&mut st, NarroTest, &ctx!(c, v)).is_empty(),
        "opening runs nothing"
    );
    assert!(matches!(&st.mode, Mode::Narro { kind: CheckKind::UiTest, buf, .. } if buf.is_empty()));
    // Enter on an empty URL: nothing runs, the prompt stays.
    assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::Narro { .. }));
    type_text(&mut st, "http://localhost:5173/x");
    backspace(&mut st);
    let cmds = reduce(&mut st, Submit, &ctx!(c, v));
    assert_eq!(cmds.len(), 1);
    assert!(
        matches!(&cmds[0], Cmd::Narro { id, kind: CheckKind::UiTest, url }
        if *id == sid("a") && url == "http://localhost:5173/")
    );
    // The next check of this session starts from the same URL; Esc runs nothing.
    reduce(&mut st, NarroShot, &ctx!(c, v));
    assert!(
        matches!(&st.mode, Mode::Narro { kind: CheckKind::Screenshot, buf, .. } if buf == "http://localhost:5173/")
    );
    assert!(reduce(&mut st, Cancel, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::Normal));
}

#[test]
fn url_input_is_bounded() {
    let (c, v) = (on(), views());
    let mut st = state(&v);
    st.selected = Some(sid("a"));
    reduce(&mut st, NarroShot, &ctx!(c, v));
    for _ in 0..300 {
        type_text(&mut st, "0123456789");
    }
    let Mode::Narro { buf, .. } = &st.mode else {
        panic!()
    };
    assert!(buf.as_str().len() <= neil_narro::target::MAX_URL);
}

fn ev(ago: i64, kind: &str, data: serde_json::Value) -> Event {
    Event {
        id: 0,
        session_id: sid("a"),
        ts: time::OffsetDateTime::from_unix_timestamp(10_000 - ago).unwrap(),
        kind: kind.into(),
        data,
    }
}

#[test]
fn cards_from_events_newest_first() {
    let shot = "/data/narro/9-1/shot-1.png";
    let evs = vec![
        ev(
            500,
            "narro.requested",
            json!({"run": "8-1", "kind": "screenshot", "url": "http://localhost/"}),
        ),
        ev(
            490,
            "narro.result",
            json!({"run": "8-1", "kind": "screenshot", "verdict": "passed", "shots": ["/data/narro/8-1/shot-1.png"]}),
        ),
        ev(
            100,
            "narro.requested",
            json!({"run": "9-1", "kind": "ui_test", "url": "http://localhost/"}),
        ),
        ev(
            90,
            "narro.result",
            json!({
                "run": "9-1", "kind": "ui_test", "verdict": "failed", "errors": 1, "warnings": 4,
                "findings": [
                    {"rule": "console-error", "severity": "error", "evidence": "boom ghp_abcdefghijklmnopqrstuvwxyz0123456789"},
                    {"rule": "slow-step", "severity": "warning", "evidence": "3 s"},
                    {"rule": "dead-click", "severity": "warning", "evidence": "button"},
                    {"rule": "layout-shift", "severity": "warning", "evidence": "0.2"}
                ],
                "shots": [shot]
            }),
        ),
        ev(
            5,
            "narro.requested",
            json!({"run": "9-2", "kind": "ui_test", "url": "http://localhost/"}),
        ),
    ];
    let c = narro::cards(&evs, 10_000);
    assert_eq!(c.len(), 3);
    assert_eq!(c[0].verdict, "running");
    assert_eq!(c[1].verdict, "failed");
    assert_eq!(c[1].tone, Tone::Attention);
    assert_eq!(c[1].summary, "1 error · 4 warnings");
    assert_eq!(c[1].findings.len(), narro::CARD_FINDINGS);
    assert_eq!(c[1].more, 1);
    assert!(
        !c[1].findings[0].evidence.contains("ghp_abcdefghij"),
        "redacted on display"
    );
    assert_eq!(
        c[1].thumb.as_deref(),
        Some("file:///data/narro/9-1/shot-1.png")
    );
    assert_eq!(c[2].verdict, "passed");
    assert_eq!(c[2].summary, "Captured");

    // A request without a result for long is reported as cut off, not "running" forever.
    let old = vec![ev(
        narro::STALE_SECS + 1,
        "narro.requested",
        json!({"run": "1-1", "kind": "ui_test", "url": "x"}),
    )];
    assert_eq!(narro::cards(&old, 10_000)[0].verdict, "interrupted");
    let err = vec![
        ev(
            10,
            "narro.requested",
            json!({"run": "2-1", "kind": "ui_test", "url": "x"}),
        ),
        ev(
            9,
            "narro.result",
            json!({"run": "2-1", "verdict": "bogus", "error": "narro could not be started"}),
        ),
    ];
    let e = &narro::cards(&err, 10_000)[0];
    assert_eq!(e.verdict, "error");
    assert!(e.summary.contains("could not be started"));
}

#[test]
fn thumbnails_only_for_run_paths() {
    assert!(narro::thumb_url("/d/narro/7-1/shot-1.png", "7-1").is_some());
    for (p, run) in [
        ("/d/narro/7-1/shot-1.png", "7-2"), // other run
        ("d/narro/7-1/shot-1.png", "7-1"),  // relative
        ("/d/narro/7-1/../../etc/shot-1.png", "7-1"),
        ("/etc/passwd", "7-1"),
        ("/d/narro/7-1/shot-1.png?x", "7-1"),
        ("/d/narro/7-1/evil.png", "7-1"),
        ("/d/narro/7-1/shot-1.svg", "7-1"),
        ("https://evil.com/7-1/shot-1.png", "7-1"),
    ] {
        assert!(narro::thumb_url(p, run).is_none(), "{p}");
    }
}

#[test]
fn blocks_go_before_the_timeline_and_timeline_words() {
    let cards = narro::cards(
        &[ev(
            1,
            "narro.requested",
            json!({"run": "1", "kind": "ui_test", "url": "x"}),
        )],
        10_000,
    );
    let mut all = view::inspector_blocks(&[], false, 0, None, &[], &[true]);
    narro::insert_blocks(&mut all, narro::blocks(&cards));
    let pos = |b: view::InspBlock| all.iter().position(|x| x.0 == b).unwrap();
    assert!(pos(view::InspBlock::Narro(0)) < pos(view::InspBlock::Timeline(0)));
    let tl = view::timeline(
        &[
            ev(2, "narro.requested", json!({"kind": "ui_test"})),
            ev(
                1,
                "narro.result",
                json!({"kind": "ui_test", "verdict": "failed"}),
            ),
        ],
        10_000,
        5,
    );
    assert_eq!(tl[0].label, "UI test failed");
    assert_eq!(tl[1].label, "You started a UI test");
}
