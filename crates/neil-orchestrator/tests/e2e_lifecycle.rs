//! Numbered-menu answers, overlay edits and person-requested archive: all fail closed.
mod common;
use common::*;
use neil_board::Surface;
use neil_bridge::Inbound;
use neil_orchestrator::SpawnRequest;
use neil_orchestrator::{OrchError, OverlayEdit};
use neil_runner::{Answer, GuardError, MenuDigit};
use neil_storage::SessionStatus;
use serde_json::json;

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
    // (Iteration 5: `Answer::Yes` used to be sent into MENU here. `y` / `n` are no longer
    // typed into a menu, so the yes case now runs on the y/n screen.)
    for (first, a) in [(MENU, opt(1)), (YN, Answer::Yes), (MENU, Answer::Enter)] {
        let (h, id, n) = menu(first).await;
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

// ---- anchored probe: y / n / Enter only for the prompt the terminal waits on now ----

#[tokio::test]
async fn yes_no_enter_are_refused_when_the_prompt_is_followed_by_later_output() {
    let later: &[&str] = &[
        // the prompt was answered in the terminal and the session moved on
        "\r\nmore output",
        " y\r\nok\r\nuser@host:~$ ",
        "\r\n\r\n\u{25cf} Bash rm -rf target\r\n  Remove 1482 files? ",
        // blank output only: the cursor left the prompt
        "\r\n\r\n\r\n",
    ];
    for first in [YN, MENU] {
        for more in later {
            let (h, id, n) = menu(first).await;
            assert_eq!(h.db.get_session(&id).unwrap().state, "needs_me");
            h.fake.push_output(&id, more.as_bytes()).unwrap();
            // judged on the live screen, before any tick …
            for a in [Answer::Yes, Answer::No, Answer::Enter] {
                let g = h.o.issue_guard(&id).unwrap();
                assert!(g.fingerprint.is_none(), "{more:?}");
                let r = h.o.answer(g, a, Surface::Local).await;
                assert!(
                    matches!(r, Err(OrchError::NoDecision)),
                    "{a:?} {more:?} {r:?}"
                );
            }
            // … and after it: the watchdog reports the prompt gone. (The example rules
            // leave `needs_me` only on `user.answered`, so the state is not asserted.)
            h.o.tick().await;
            let evs = h.db.events_since(&id, 0).unwrap();
            assert!(evs.iter().any(|e| e.kind == "vt.decision_cleared"));
            for a in [Answer::Yes, Answer::No, Answer::Enter] {
                let g = h.o.issue_guard(&id).unwrap();
                let r = h.o.answer(g, a, Surface::Local).await;
                assert!(
                    matches!(r, Err(OrchError::NoDecision)),
                    "{a:?} {more:?} {r:?}"
                );
            }
            assert_eq!(h.fake.inputs(&id).len(), n, "nothing typed after {more:?}");
        }
    }
}

#[tokio::test]
async fn a_quoted_yes_no_is_never_a_decision() {
    for s in [
        "diff --git a/x.sh b/x.sh\r\n+ read -p \"Continue? (y/n)\" a\r\n+ Continue? (y/n)",
        "12:01 INFO asked: Deploy to prod? (y/n) -> y",
        "$ echo 'Proceed? (y/n)'\r\nProceed? (y/n)\r\n$ ",
    ] {
        let (h, id, n) = menu(s.as_bytes()).await;
        assert_ne!(h.db.get_session(&id).unwrap().state, "needs_me", "{s:?}");
        let g = h.o.issue_guard(&id).unwrap();
        let r = h.o.answer(g, Answer::Yes, Surface::Local).await;
        assert!(matches!(r, Err(OrchError::NoDecision)), "{s:?} {r:?}");
        assert_eq!(h.fake.inputs(&id).len(), n);
    }
}

#[tokio::test]
async fn yes_no_enter_still_answer_a_prompt_that_waits() {
    let boxed = "\u{256d}\u{2500}\u{2500}\u{256e}\r\n\u{2502} Overwrite? (y/n) \u{2502}\r\n\u{2570}\u{2500}\u{2500}\u{256f}\r\n  Esc to cancel\r\n\r\n  41% context used\r\n";
    for (first, a, typed) in [
        (YN, Answer::Yes, &b"y\r"[..]),
        (YN, Answer::No, b"n\r"),
        (MENU, Answer::Enter, b"\r"),
        (boxed.as_bytes(), Answer::Yes, b"y\r"),
        // an old prompt above, a new one waiting below: the answer goes to the lowest
        (
            &b"Delete it? (y/n) n\r\nkept\r\nDo you want to proceed? (y/n) "[..],
            Answer::Yes,
            b"y\r",
        ),
    ] {
        let (h, id, n) = menu(first).await;
        assert_eq!(h.db.get_session(&id).unwrap().state, "needs_me");
        let g = h.o.issue_guard(&id).unwrap();
        h.o.answer(g, a, Surface::Local).await.unwrap();
        assert_eq!(h.fake.inputs(&id).len(), n + 1);
        assert_eq!(h.fake.inputs(&id).last().unwrap(), typed);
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

// ---- iteration 4: unarchive, custom snooze, scrollback, notification trace ----

#[tokio::test]
async fn unarchive_is_gated_restores_the_status_and_only_undoes_an_archive() {
    let mut c = cfg();
    c.surface.remote.enabled = true;
    let h = harness(c, vec![b"working".to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    // running / not archived → refused, nothing written
    let r = h.o.unarchive_by(&id, Surface::Local).await;
    assert!(matches!(r, Err(OrchError::Denied(_))), "{r:?}");
    h.o.terminate(&id).await.unwrap();
    h.o.tick().await;
    let r = h.o.unarchive_by(&id, Surface::Local).await;
    assert!(matches!(r, Err(OrchError::Denied(_))), "{r:?}");
    h.o.archive_by(&id, Surface::Local).await.unwrap();
    let n = h.fake.inputs(&id).len();

    // same gate as archive: remote / web refused
    for via in [Surface::Remote, Surface::Web] {
        let r = h.o.unarchive_by(&id, via).await;
        assert!(matches!(r, Err(OrchError::Denied(_))), "{r:?}");
    }
    assert!(h.db.get_session(&id).unwrap().archived_at.is_some());

    h.o.unarchive_by(&id, Surface::Local).await.unwrap();
    let row = h.db.get_session(&id).unwrap();
    assert_eq!(
        (row.status, row.archived_at),
        (SessionStatus::Terminated, None)
    );
    let evs = h.db.events_since(&id, 0).unwrap();
    let e = evs.iter().find(|e| e.kind == "session.unarchived").unwrap();
    assert_eq!(e.data, json!({}));
    assert!(!h.o.is_live(&id), "never respawned");
    assert_eq!(h.fake.inputs(&id).len(), n, "never types");
    // twice → refused
    assert!(h.o.unarchive_by(&id, Surface::Local).await.is_err());
    let ghost = "nope".parse().unwrap();
    assert!(h.o.unarchive_by(&ghost, Surface::Local).await.is_err());
}

#[tokio::test]
async fn an_unarchived_child_is_not_archived_again_automatically() {
    let h = harness(cfg(), vec![b"x".to_vec()]);
    let parent = h.o.spawn(req("p")).await.unwrap();
    let child =
        h.o.spawn(SpawnRequest {
            parent: Some(parent.clone()),
            ..req("c")
        })
        .await
        .unwrap();
    h.o.tick().await;
    h.fake.exit(&child, 0).unwrap();
    h.o.tick().await;
    h.clock.advance(3600);
    h.o.tick().await;
    assert!(h.db.get_session(&child).unwrap().archived_at.is_some());
    h.o.unarchive_by(&child, Surface::Local).await.unwrap();
    assert_eq!(
        h.db.get_session(&child).unwrap().status,
        SessionStatus::Exited
    );
    h.clock.advance(7200);
    h.o.tick().await;
    assert!(h.db.get_session(&child).unwrap().archived_at.is_none());
}

#[tokio::test]
async fn custom_snooze_is_in_the_future_and_at_most_30_days() {
    let h = harness(cfg(), vec![b"working".to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    assert_eq!(OverlayEdit::MAX_SNOOZE_SECS, 30 * 86_400);
    for secs in [1, 90 * 60, 3 * 86_400 + 17, OverlayEdit::MAX_SNOOZE_SECS] {
        h.o.set_overlay(&id, OverlayEdit::Snooze(Some(secs)), Surface::Local)
            .await
            .unwrap();
        assert_eq!(
            h.db.get_overlay(&id).unwrap().snooze_until,
            Some(1_000_000 + i64::from(secs))
        );
    }
    for secs in [0, OverlayEdit::MAX_SNOOZE_SECS + 1, u32::MAX] {
        let r =
            h.o.set_overlay(&id, OverlayEdit::Snooze(Some(secs)), Surface::Local)
                .await;
        assert!(
            matches!(&r, Err(OrchError::Guard(GuardError::Invalid(m))) if m.contains("snooze")),
            "{secs}: {r:?}"
        );
    }
    assert_eq!(
        h.db.get_overlay(&id).unwrap().snooze_until,
        Some(1_000_000 + i64::from(OverlayEdit::MAX_SNOOZE_SECS)),
        "a refused edit writes nothing"
    );
}

fn history(n: usize) -> Vec<u8> {
    let mut v: Vec<u8> = (0..n)
        .flat_map(|i| format!("log {i}\r\n").into_bytes())
        .collect();
    v.extend_from_slice(MENU);
    v
}

#[tokio::test]
async fn scrollback_is_read_only_and_back_zero_is_the_live_view() {
    let (h, id, n) = menu(&history(100)).await;
    let live = h.o.vt_html(&id).unwrap();
    let (html0, max) = h.o.vt_html_at(&id, 0).unwrap();
    assert_eq!(html0, live, "back = 0 is today's output");
    assert!(max > 0 && !live.contains("log 0<"), "{max}");

    let text = h.o.screen_text(&id).unwrap();
    let g = h.o.issue_guard(&id).unwrap();
    assert!(g.fingerprint.is_some());
    let (old, _) = h.o.vt_html_at(&id, max).unwrap();
    assert!(
        old.contains("log 0") && old.starts_with("<pre class=\"vt\">"),
        "{old}"
    );
    let (clamped, m2) = h.o.vt_html_at(&id, max + 1000).unwrap();
    assert_eq!((clamped, m2), (old, max));
    let (mid, _) = h.o.vt_html_at(&id, 10).unwrap();
    assert_ne!(mid, live);

    // scrolling the view never moves what probes, guards and answers see
    assert_eq!(h.o.screen_text(&id).unwrap(), text);
    assert_eq!(h.o.vt_html(&id).unwrap(), live);
    let g2 = h.o.issue_guard(&id).unwrap();
    assert_eq!(
        (g2.fingerprint, g2.generation),
        (g.fingerprint, g.generation)
    );
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().state, "needs_me");
    h.o.answer(g, opt(1), Surface::Local).await.unwrap();
    assert_eq!(h.fake.inputs(&id).len(), n + 1);
    let ghost = "nope".parse().unwrap();
    assert!(h.o.vt_html_at(&ghost, 0).is_none());
}

#[tokio::test]
async fn os_notification_never_carries_the_question_and_every_send_is_traced() {
    let secret = "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghij";
    let q = format!("Use token {secret} to push {}?", "y".repeat(300));
    let screen = format!("{q}\r\n\u{276f} 1. Yes\r\n  2. No\r\n");
    // wide enough that the whole question is one screen line
    let h = harness(cfg(), vec![]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.resize(&id, 40, 400).await.unwrap();
    h.fake.push_output(&id, screen.as_bytes()).unwrap();
    h.o.tick().await;

    let os = h.os.sent();
    assert_eq!(os.len(), 1);
    let slack = h.bridge.sent();
    assert_eq!(slack.len(), 1);
    // I10: no bridge, the desktop toast included, carries any part of the question.
    for m in os.iter().chain(&slack) {
        let all = format!("{} {} {:?}", m.title, m.text, m);
        assert!(
            !all.contains("Use token") && !all.contains("push") && !all.contains("yyyy"),
            "{all}"
        );
    }

    let trace =
        h.db.recent_events(&["notify.sent", "notify.failed"], 10)
            .unwrap();
    let mut got: Vec<_> = trace.iter().map(|e| e.data.clone()).collect();
    got.sort_by_key(|v| v["bridge"].as_str().map(str::to_string));
    assert_eq!(
        got,
        vec![
            json!({"bridge": "os", "reason": "decision"}),
            json!({"bridge": "slack", "reason": "decision"}),
        ]
    );
    assert!(
        trace
            .iter()
            .all(|e| e.session_id == id && e.kind == "notify.sent")
    );
    // the trace never changes the session's state
    assert_eq!(h.db.get_session(&id).unwrap().state, "needs_me");
}

#[tokio::test]
async fn short_question_is_not_in_the_toast_either() {
    let (h, _, _) = menu(MENU).await;
    let m = &h.os.sent()[0];
    assert!(
        !format!("{} {}", m.title, m.text).contains("cargo test"),
        "{m:?}"
    );
}

// ---- safety review, iteration 5 ----

/// `n` on `❯ 1. Yes / 2. No` would type `n\r`, and that Enter may confirm "1. Yes".
#[tokio::test]
async fn yes_no_are_only_typed_into_a_yes_no_prompt() {
    let mut c = cfg();
    c.surface.remote.enabled = true;
    let boxed = "\u{256d}\u{2500}\u{2500}\u{256e}\r\n\u{2502} Run it?  \u{2502}\r\n\u{2502} \u{276f} 1. Yes \u{2502}\r\n\u{2502}   2. No  \u{2502}\r\n\u{2570}\u{2500}\u{2500}\u{256f}\r\n";
    for first in [MENU, boxed.as_bytes(), b"Do you want to proceed?"] {
        let h = harness(c.clone(), vec![first.to_vec()]);
        let id = h.o.spawn(req("x")).await.unwrap();
        h.o.tick().await;
        assert_eq!(h.db.get_session(&id).unwrap().state, "needs_me");
        let n = h.fake.inputs(&id).len();
        for via in [Surface::Local, Surface::Remote] {
            for a in [Answer::No, Answer::Yes] {
                let g = h.o.issue_guard(&id).unwrap();
                assert!(g.fingerprint.is_some());
                let r = h.o.answer(g, a, via).await;
                // refused for the prompt's kind, not merely by the surface gate
                assert!(
                    matches!(r, Err(OrchError::Denied(why)) if why != "gate"),
                    "{a:?} {via:?} {r:?}"
                );
            }
        }
        // inbound bridge text "n" / "yes" is not an answer to a menu either
        for answer in ["n", "yes"] {
            let _ =
                h.o.handle_inbound(
                    "slack",
                    Inbound::Answer {
                        thread: "mock-1".into(),
                        answer: answer.into(),
                    },
                )
                .await;
        }
        assert_eq!(h.fake.inputs(&id).len(), n, "nothing typed");
        let evs = h.db.events_since(&id, 0).unwrap();
        assert!(evs.iter().all(|e| e.kind != "user.answered"));
        // a refused answer does not use the prompt up: Enter still confirms it, as before
        let g = h.o.issue_guard(&id).unwrap();
        h.o.answer(g, Answer::Enter, Surface::Local).await.unwrap();
        assert_eq!(h.fake.inputs(&id).last().unwrap(), b"\r");
    }
}

/// The `N% context` line below a prompt is chrome: when it ticks, the screen (and so the
/// guard fingerprint) changes, but the prompt above it is the same, already answered one.
#[tokio::test]
async fn an_answered_prompt_stays_answered_when_only_the_status_line_changes() {
    let yn = b"Do you want to proceed? (y/n)\r\n\r\n  41% context used".to_vec();
    let mut m = MENU.to_vec();
    m.extend_from_slice(b"  Esc to cancel\r\n\r\n  41% context used");
    for (first, a) in [(m, Answer::Enter), (yn, Answer::Yes)] {
        for tick in [false, true] {
            let (h, id, n) = menu(&first).await;
            let g = h.o.issue_guard(&id).unwrap();
            h.o.answer(g, a, Surface::Local).await.unwrap();
            for pct in [42, 43] {
                let line = format!("\r\x1b[2K  {pct}% context used");
                h.fake.push_output(&id, line.as_bytes()).unwrap();
                if tick {
                    h.o.tick().await;
                }
                assert!(
                    h.o.screen_text(&id)
                        .unwrap()
                        .contains(&format!("{pct}% context"))
                );
                let g = h.o.issue_guard(&id).unwrap();
                assert!(g.fingerprint.is_none(), "answered, not pending ({pct}%)");
                let r = h.o.answer(g, a, Surface::Local).await;
                assert!(matches!(r, Err(OrchError::NoDecision)), "{pct}% {r:?}");
                // even a guard carrying the new screen's fingerprint does not help
                let mut g = h.o.issue_guard(&id).unwrap();
                g.fingerprint = Some([9; 32]);
                let r = h.o.answer(g, a, Surface::Local).await;
                assert!(matches!(r, Err(OrchError::NoDecision)), "{pct}% {r:?}");
            }
            assert_eq!(h.fake.inputs(&id).len(), n + 1, "typed once (tick: {tick})");
        }
    }
    // a prompt that really is another one (the question changed) can be answered again
    let (h, id, n) = menu(YN).await;
    let g = h.o.issue_guard(&id).unwrap();
    h.o.answer(g, Answer::Yes, Surface::Local).await.unwrap();
    h.fake
        .push_output(&id, b" y\r\nok\r\nDo you want to push? (y/n)")
        .unwrap();
    let g = h.o.issue_guard(&id).unwrap();
    h.o.answer(g, Answer::No, Surface::Local).await.unwrap();
    assert_eq!(h.fake.inputs(&id).len(), n + 2);
}

/// DEC 2026: while the application draws a frame (`CSI ? 2026 h` .. `l`) the shown view
/// keeps the last whole frame; the end shows the new one at once, and a frame never ended
/// is shown after the bound. Probes read the live screen throughout.
#[tokio::test]
async fn a_synchronized_update_holds_the_view_until_it_ends() {
    let text = |g: &neil_vt::grid::Grid| -> String {
        g.rows
            .iter()
            .map(|r| {
                r.text()
                    .0
                    .into_iter()
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect::<Vec<_>>()
            .join("|")
    };
    let (h, id, _) = menu(b"old frame\r\n").await;
    // The fake's output reaches the pump on a thread of its own: wait until it is on screen.
    let fed = |needle: &str| {
        let t0 = std::time::Instant::now();
        while !h.o.screen_text(&id).unwrap().contains(needle) {
            assert!(t0.elapsed().as_secs() < 5, "{needle} never arrived");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    let (before, _) = h.o.vt_grid_at(&id, 0).unwrap();
    assert!(text(&before).starts_with("old frame"), "{}", text(&before));

    h.fake
        .push_output(&id, b"\x1b[?2026h\x1b[2J\x1b[Hhalf a fr")
        .unwrap();
    fed("half a fr");
    let (mid, _) = h.o.vt_grid_at(&id, 0).unwrap();
    assert_eq!(text(&mid), text(&before), "mid-frame: the last whole frame");
    assert!(
        h.o.screen_text(&id).unwrap().contains("half a fr"),
        "probes see it all"
    );
    assert!(
        neil_core::activity::take_hold().is_some(),
        "the window is told when to read"
    );

    h.fake.push_output(&id, b"ame\x1b[?2026l").unwrap();
    fed("half a frame");
    let (end, _) = h.o.vt_grid_at(&id, 0).unwrap();
    assert!(text(&end).starts_with("half a frame"), "{}", text(&end));

    // A frame left open is drawn once the hold ran out.
    h.fake
        .push_output(&id, b"\x1b[?2026h\r\nnever ended")
        .unwrap();
    let (held, _) = h.o.vt_grid_at(&id, 0).unwrap();
    assert_eq!(text(&held), text(&end));
    std::thread::sleep(neil_orchestrator::SYNC_HOLD + std::time::Duration::from_millis(20));
    let (late, _) = h.o.vt_grid_at(&id, 0).unwrap();
    assert!(text(&late).contains("never ended"), "{}", text(&late));
}
