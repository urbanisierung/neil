//! Stall detection (improve PLAN 2.3): on a monotonic clock, with its own screen hash that
//! ignores the spinner / timer rows. Answer guards stay bound to the whole screen.
mod common;
use common::*;
use neil_board::Surface;
use neil_core::ids::SessionId;
use neil_orchestrator::OrchError;
use neil_runner::{Answer, GuardError};
use sha2::{Digest, Sha256};

const RULE: &str = "────────────────────────────────────────";

fn working(secs: u32, glyph: char) -> Vec<u8> {
    let mut v = b"\x1b[2J\x1b[H".to_vec();
    v.extend(
        [
            "⏺ Running the demo build",
            "",
            &format!("{glyph} Pondering… ({secs}s · ↑ {secs}k tokens)"),
            RULE,
            "❯ ",
            RULE,
            "  esc to interrupt",
        ]
        .join("\r\n")
        .into_bytes(),
    );
    v
}

fn kinds(h: &H, id: &SessionId) -> Vec<String> {
    h.db.events_since(id, 0)
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .filter(|k| k.starts_with("vt."))
        .collect()
}

#[tokio::test]
async fn no_false_stall_after_clock_jump() {
    let h = harness(cfg(), vec![b"compiling the demo".to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    // The wall clock jumps (NTP step, resume from suspend): no time passed for the session.
    h.clock.jump_wall(100_000);
    h.o.tick().await;
    assert!(
        !kinds(&h, &id).contains(&"vt.stall".to_string()),
        "{:?}",
        kinds(&h, &id)
    );
    // Real quiet time still stalls.
    h.clock.advance(1000);
    h.o.tick().await;
    assert!(kinds(&h, &id).contains(&"vt.stall".to_string()));
}

#[tokio::test]
async fn hung_spinner_session_stalls() {
    let h = harness(cfg(), vec![working(3, '✻')]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    // Only the spinner glyph, the timer and the token count move, for 20 minutes.
    for (i, glyph) in ['✶', '✳', '✢', '✻'].into_iter().enumerate() {
        h.fake
            .push_output(&id, &working(303 + 300 * i as u32, glyph))
            .unwrap();
        h.clock.advance(300);
        h.o.tick().await;
    }
    let k = kinds(&h, &id);
    assert_eq!(k.iter().filter(|k| *k == "vt.stall").count(), 1, "{k:?}");
    assert_eq!(h.db.get_session(&id).unwrap().state, "stalled", "{k:?}");
    // The spinner going on is not progress: it stays stalled.
    h.fake.push_output(&id, &working(1503, '✶')).unwrap();
    h.clock.advance(300);
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().state, "stalled");
    // Real output is.
    h.fake
        .push_output(&id, b"\x1b[1;1H\x1b[2K\xe2\x8f\xba Build finished")
        .unwrap();
    h.o.tick().await;
    assert!(kinds(&h, &id).contains(&"vt.resumed".to_string()));
    assert_ne!(h.db.get_session(&id).unwrap().state, "stalled");
}

#[tokio::test]
async fn guard_fingerprint_unchanged() {
    let h = harness(
        cfg(),
        vec!["✻ Pondering… (3s)\r\nDo you want to proceed? (y/n)".into()],
    );
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let g = h.o.issue_guard(&id).unwrap();
    // Bound to the whole screen, spinner row included.
    let screen = h.o.screen_text(&id).unwrap();
    let whole: [u8; 32] = Sha256::digest(screen.as_bytes()).into();
    assert_eq!(g.fingerprint, Some(whole));
    // Only the spinner row moves: the guard is stale all the same.
    h.fake
        .push_output(
            &id,
            "\x1b7\x1b[1;1H\x1b[2K✶ Pondering… (4s)\x1b8".as_bytes(),
        )
        .unwrap();
    h.o.tick().await;
    let r = h.o.answer(g, Answer::Yes, Surface::Local).await;
    assert!(
        matches!(r, Err(OrchError::Guard(GuardError::Stale(_)))),
        "{r:?}"
    );
}
