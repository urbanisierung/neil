//! Numbered-menu answers, overlay edits and person-requested archive: all fail closed.
mod common;
use common::*;
use neil_board::Surface;
use neil_bridge::Inbound;
use neil_orchestrator::{OrchError, OverlayEdit};
use neil_runner::{Answer, GuardError, MenuDigit};

const MENU: &[u8] =
    b"Run `cargo test`?\r\n\r\n\xE2\x9D\xAF 1. Yes\r\n  2. Yes, and don't ask again\r\n  3. No\r\n";
const YN: &[u8] = b"Do you want to proceed? (y/n)";

fn opt(n: u8) -> Answer {
    Answer::Option(MenuDigit::new(n).unwrap())
}

#[test]
fn menu_digit_is_one_ascii_digit() {
    assert!(MenuDigit::new(0).is_none() && MenuDigit::new(10).is_none());
    for n in 1..=9u8 {
        assert_eq!(opt(n).bytes(), [b'0' + n]);
    }
    assert_eq!(opt(2).name(), "Option 2");
}

#[tokio::test]
async fn numbered_answer_sends_the_digit_only_for_an_offered_option() {
    let h = harness(cfg(), vec![MENU.to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().state, "needs_me");
    // the question, not the cursor row, is recorded
    let evs = h.db.events_since(&id, 0).unwrap();
    let d = evs.iter().find(|e| e.kind == "vt.decision").unwrap();
    assert_eq!(d.data["question"], "Run `cargo test`?");

    let before = h.fake.inputs(&id).len();
    // option 4 is not on screen → denied, nothing typed
    let g = h.o.issue_guard(&id).unwrap();
    let r = h.o.answer(g, opt(4), Surface::Local).await;
    assert!(matches!(r, Err(OrchError::Denied(_))), "{r:?}");
    assert_eq!(h.fake.inputs(&id).len(), before);

    let g = h.o.issue_guard(&id).unwrap();
    h.o.answer(g, opt(2), Surface::Local).await.unwrap();
    assert_eq!(h.fake.inputs(&id).last().unwrap(), b"2");
    let evs = h.db.events_since(&id, 0).unwrap();
    let a = evs.iter().find(|e| e.kind == "user.answered").unwrap();
    assert_eq!(a.data["answer"], "Option 2");
}

#[tokio::test]
async fn numbered_answer_needs_a_menu_a_fresh_guard_and_the_local_surface() {
    // y/n prompt: there is no menu, so no digit is ever typed
    let h = harness(cfg(), vec![YN.to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let n = h.fake.inputs(&id).len();
    let g = h.o.issue_guard(&id).unwrap();
    let r = h.o.answer(g, opt(1), Surface::Local).await;
    assert!(matches!(r, Err(OrchError::Denied(_))), "{r:?}");
    assert_eq!(h.fake.inputs(&id).len(), n);

    // menu, but the screen moved on after the guard was issued → stale
    let mut c = cfg();
    c.surface.remote.enabled = true;
    c.surface.web.enabled = true;
    let h = harness(c, vec![MENU.to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let n = h.fake.inputs(&id).len();
    let g = h.o.issue_guard(&id).unwrap();
    h.fake.push_output(&id, b"\r\n  4. Something new").unwrap();
    let r = h.o.answer(g, opt(4), Surface::Local).await;
    assert!(
        matches!(r, Err(OrchError::Guard(GuardError::Stale(_)))),
        "{r:?}"
    );
    // other surfaces can never pick a number, whatever the gate allows
    h.o.tick().await;
    for via in [Surface::Remote, Surface::Web] {
        let g = h.o.issue_guard(&id).unwrap();
        assert!(h.o.answer(g, opt(1), via).await.is_err());
    }
    // inbound bridge text "2" is not an answer
    let _ =
        h.o.handle_inbound(
            "slack",
            Inbound::Answer {
                thread: "mock-1".into(),
                answer: "2".into(),
            },
        )
        .await;
    assert_eq!(h.fake.inputs(&id).len(), n);
}

#[tokio::test]
async fn boxed_menu_is_a_numbered_menu() {
    let boxed = "\u{256d}\u{2500}\u{2500}\u{256e}\r\n\u{2502} Run it?     \u{2502}\r\n\u{2502} \u{276f} 1. Yes    \u{2502}\r\n\u{2502}   2. No     \u{2502}\r\n\u{2570}\u{2500}\u{2500}\u{256f}\r\n";
    let h = harness(cfg(), vec![boxed.as_bytes().to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let evs = h.db.events_since(&id, 0).unwrap();
    let d = evs.iter().find(|e| e.kind == "vt.decision").unwrap();
    assert_eq!(d.data["kind"], "Numbered(2)");
    assert_eq!(d.data["question"], "Run it?");
    let g = h.o.issue_guard(&id).unwrap();
    assert!(h.o.answer(g, opt(3), Surface::Local).await.is_err());
    let g = h.o.issue_guard(&id).unwrap();
    h.o.answer(g, opt(2), Surface::Local).await.unwrap();
    assert_eq!(h.fake.inputs(&id).last().unwrap(), b"2");
}

#[tokio::test]
async fn no_decision_no_digit() {
    let h = harness(cfg(), vec![b"1. first\r\n2. second\r\nworking".to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let n = h.fake.inputs(&id).len();
    let g = h.o.issue_guard(&id).unwrap();
    assert!(h.o.answer(g, opt(1), Surface::Local).await.is_err());
    assert_eq!(h.fake.inputs(&id).len(), n);
}

#[tokio::test]
async fn overlay_edits_are_local_allowlisted_and_never_touch_the_pty() {
    let h = harness(cfg(), vec![b"working".to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let n = h.fake.inputs(&id).len();

    h.o.set_overlay(&id, OverlayEdit::Pin(true), Surface::Local)
        .await
        .unwrap();
    h.o.set_overlay(&id, OverlayEdit::Mute(true), Surface::Local)
        .await
        .unwrap();
    h.o.set_overlay(&id, OverlayEdit::Snooze(Some(3600)), Surface::Local)
        .await
        .unwrap();
    let o = h.db.get_overlay(&id).unwrap();
    assert!(o.pinned && o.muted);
    assert_eq!(o.snooze_until, Some(1_000_000 + 3600));
    h.o.set_overlay(&id, OverlayEdit::Snooze(None), Surface::Local)
        .await
        .unwrap();
    h.o.set_overlay(&id, OverlayEdit::Pin(false), Surface::Local)
        .await
        .unwrap();
    let o = h.db.get_overlay(&id).unwrap();
    assert!(
        !o.pinned && o.muted && o.snooze_until.is_none(),
        "one field per edit"
    );

    // remote / web: denied even with every verb granted
    for via in [Surface::Remote, Surface::Web] {
        let r = h.o.set_overlay(&id, OverlayEdit::Pin(true), via).await;
        assert!(matches!(r, Err(OrchError::Denied(_))), "{r:?}");
    }
    // out-of-range snooze, unknown session
    for secs in [0, OverlayEdit::MAX_SNOOZE_SECS + 1] {
        assert!(
            h.o.set_overlay(&id, OverlayEdit::Snooze(Some(secs)), Surface::Local)
                .await
                .is_err()
        );
    }
    let ghost = "nope".parse().unwrap();
    assert!(
        h.o.set_overlay(&ghost, OverlayEdit::Pin(true), Surface::Local)
            .await
            .is_err()
    );
    assert!(!h.db.get_overlay(&ghost).unwrap().pinned);
    assert!(!h.db.get_overlay(&id).unwrap().pinned);
    assert_eq!(h.fake.inputs(&id).len(), n, "overlay never types");
}

#[tokio::test]
async fn overlay_kind_must_be_allowed_by_config() {
    let mut c = cfg();
    c.overlay.allow = vec!["pin".into()];
    let h = harness(c, vec![b"working".to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.set_overlay(&id, OverlayEdit::Pin(true), Surface::Local)
        .await
        .unwrap();
    for e in [
        OverlayEdit::Mute(true),
        OverlayEdit::Snooze(Some(60)),
        OverlayEdit::Note(Some("x".into())),
    ] {
        let r = h.o.set_overlay(&id, e, Surface::Local).await;
        assert!(matches!(r, Err(OrchError::Denied(_))), "{r:?}");
    }
    let o = h.db.get_overlay(&id).unwrap();
    assert!(o.pinned && !o.muted && o.note.is_none() && o.snooze_until.is_none());
}

#[tokio::test]
async fn note_is_validated_redacted_and_not_logged() {
    let h = harness(cfg(), vec![b"working".to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    h.o.set_overlay(
        &id,
        OverlayEdit::Note(Some(format!("  ask Sam, token {secret}  "))),
        Surface::Local,
    )
    .await
    .unwrap();
    let note = h.db.get_overlay(&id).unwrap().note.unwrap();
    assert!(
        note.starts_with("ask Sam") && !note.contains(secret),
        "{note}"
    );
    let evs = h.db.events_since(&id, 0).unwrap();
    let e = evs.iter().find(|e| e.kind == "user.overlay").unwrap();
    assert_eq!(e.data, serde_json::json!({"kind": "note", "on": true}));

    for bad in [
        "a\x1b[31mb".to_string(),
        "line\nbreak".into(),
        "x".repeat(201),
    ] {
        let r =
            h.o.set_overlay(&id, OverlayEdit::Note(Some(bad)), Surface::Local)
                .await;
        assert!(
            matches!(r, Err(OrchError::Guard(GuardError::Invalid(_)))),
            "{r:?}"
        );
    }
    assert!(
        h.db.get_overlay(&id)
            .unwrap()
            .note
            .unwrap()
            .starts_with("ask Sam")
    );
    h.o.set_overlay(&id, OverlayEdit::Note(Some("   ".into())), Surface::Local)
        .await
        .unwrap();
    assert!(h.db.get_overlay(&id).unwrap().note.is_none());
}

#[tokio::test]
async fn archive_by_is_gated_and_refuses_active_sessions() {
    let mut c = cfg();
    c.surface.remote.enabled = true;
    let h = harness(c, vec![b"working".to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    assert!(matches!(
        h.o.archive_by(&id, Surface::Remote).await,
        Err(OrchError::Denied(_))
    ));
    assert!(matches!(
        h.o.archive_by(&id, Surface::Local).await,
        Err(OrchError::Active(_))
    ));
    h.o.terminate(&id).await.unwrap();
    h.o.tick().await;
    h.o.archive_by(&id, Surface::Local).await.unwrap();
    assert!(h.db.get_session(&id).unwrap().archived_at.is_some());
}

// ---- safety review, iteration 3 ----

/// Screen after `first`, then nothing ticks: every answer must be judged on the live screen.
async fn menu(first: &[u8]) -> (H, neil_core::SessionId, usize) {
    let h = harness(cfg(), vec![first.to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let n = h.fake.inputs(&id).len();
    (h, id, n)
}

#[tokio::test]
async fn a_prompt_is_answered_once_even_without_a_tick() {
    for a in [opt(1), Answer::Yes, Answer::Enter] {
        let (h, id, n) = menu(MENU).await;
        let g = h.o.issue_guard(&id).unwrap();
        h.o.answer(g, a, Surface::Local).await.unwrap();
        // key repeat / double tap: same screen, fresh guard, no tick in between
        for _ in 0..3 {
            let g = h.o.issue_guard(&id).unwrap();
            assert!(g.fingerprint.is_none(), "an answered prompt is not pending");
            assert!(h.o.answer(g, a, Surface::Local).await.is_err());
        }
        assert_eq!(h.fake.inputs(&id).len(), n + 1, "{a:?} typed once");
    }
}

#[tokio::test]
async fn the_live_screen_decides_not_the_last_tick() {
    // the menu was replaced by a free-text box after the last tick
    let (h, id, n) = menu(MENU).await;
    h.fake
        .push_output(
            &id,
            b"\x1b[2J\x1b[HPlan:\r\n1. first\r\n2. second\r\n\r\ntype here: ",
        )
        .unwrap();
    for a in [opt(2), Answer::Yes, Answer::Enter] {
        let g = h.o.issue_guard(&id).unwrap();
        assert!(h.o.answer(g, a, Surface::Local).await.is_err(), "{a:?}");
    }
    assert_eq!(h.fake.inputs(&id).len(), n);
}

#[tokio::test]
async fn digits_only_for_the_active_menu() {
    let screens: &[&str] = &[
        // an answered menu left above a shell prompt / a passphrase prompt
        "Run it?\r\n\u{276f} 1. Yes\r\n  2. No\r\n\r\nuser@host:~$ ",
        "Run it?\r\n\u{276f} 1. Yes\r\n  2. No\r\n  3. Never\r\nEnter passphrase: ",
        // prose that looks like a menu
        "> 1. quoted item\r\nstill working...",
        "Do you want to know the plan? Here:\r\n1. one a\r\n2. two b\r\n",
        // a list below the menu, a list glued on top, numbers that are not 1..k
        "Run it?\r\n\u{276f} 1. Yes\r\n  2. No\r\n  3. Never\r\nTips:\r\n1. x x\r\n2. y y\r\n3. z z\r\n4. w w\r\n",
        "\u{276f} 1. a\r\n  10. b\r\n  11. c\r\n",
        "Pick:\r\n\u{276f} 2. b\r\n  3. c\r\n",
        // two cursors, `>` instead of the menu cursor
        "Pick:\r\n\u{276f} 1. a\r\n\u{276f} 2. b\r\n",
        "Pick:\r\n> 1. a\r\n  2. b\r\n",
    ];
    for s in screens {
        let (h, id, n) = menu(s.as_bytes()).await;
        for d in 1..=9 {
            if let Some(g) = h.o.issue_guard(&id) {
                let r = h.o.answer(g, opt(d), Surface::Local).await;
                assert!(r.is_err(), "{d} accepted on {s:?}");
            }
        }
        assert_eq!(h.fake.inputs(&id).len(), n, "{s:?}");
    }
    // a list glued above a real menu: only the menu's own numbers count
    let glued =
        "Plan:\r\n1. one\r\n2. two\r\n3. delete everything\r\n\u{276f} 1. Yes\r\n  2. No\r\n";
    let (h, id, n) = menu(glued.as_bytes()).await;
    let g = h.o.issue_guard(&id).unwrap();
    assert!(h.o.answer(g, opt(3), Surface::Local).await.is_err());
    let g = h.o.issue_guard(&id).unwrap();
    h.o.answer(g, opt(2), Surface::Local).await.unwrap();
    assert_eq!(h.fake.inputs(&id).len(), n + 1);
}

#[tokio::test]
async fn question_is_redacted_before_it_is_cut() {
    let secret = "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghij";
    let line = format!(
        "{} {secret}\r\n\u{276f} 1. Yes\r\n  2. No\r\n",
        "x".repeat(151)
    );
    let (h, id, _) = menu(line.as_bytes()).await;
    let evs = h.db.events_since(&id, 0).unwrap();
    let d = evs.iter().find(|e| e.kind == "vt.decision").unwrap();
    let all = d.data.to_string();
    assert!(!all.contains("ghp_"), "{all}");
}
