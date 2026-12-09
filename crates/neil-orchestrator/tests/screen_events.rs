//! Screen probes (`neil_vt::screen_state`) become edge-triggered events: `vt.blocked`
//! (first-run / trust / login screens), `vt.working` and `vt.idle` (a finished turn).
mod common;
use common::*;
use neil_core::{Light, ids::SessionId};

/// A whole screen: clear, home, then `lines`.
fn frame(lines: &[&str]) -> Vec<u8> {
    let mut v = b"\x1b[2J\x1b[H".to_vec();
    v.extend(lines.join("\r\n").into_bytes());
    v
}

const RULE: &str = "────────────────────────────────────────";

fn working() -> Vec<u8> {
    frame(&[
        "⏺ Reading the repository",
        "",
        "✻ Pondering… (3s)",
        RULE,
        "❯ ",
        RULE,
        "  esc to interrupt",
    ])
}

fn done() -> Vec<u8> {
    frame(&[
        "⏺ The most recent commit is abc123.",
        "",
        "✻ Baked for 3s",
        RULE,
        "❯ ",
        RULE,
        "  ? for shortcuts",
    ])
}

fn trust() -> Vec<u8> {
    frame(&[
        " Accessing workspace:",
        "",
        " /work/api",
        "",
        " Quick safety check: Is this a project you created or one you trust?",
        "",
        " ❯ No, exit",
        "   Yes, I trust this folder",
        "",
        " Enter to confirm · Esc to cancel",
    ])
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
async fn finished_turn_is_idle_once_and_never_stalls() {
    let h = harness(cfg(), vec![working()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().state, "working");
    assert!(kinds(&h, &id).contains(&"vt.working".to_string()));
    h.fake.push_output(&id, &done()).unwrap();
    h.o.tick().await;
    assert!(
        !kinds(&h, &id).contains(&"vt.idle".to_string()),
        "idle must hold for IDLE_AFTER"
    );
    h.o.tick().await;
    assert!(
        !kinds(&h, &id).contains(&"vt.idle".to_string()),
        "a second read at once is not a longer idle"
    );
    h.clock.advance(1);
    h.o.tick().await;
    let ev = h.db.events_since(&id, 0).unwrap();
    let idle: Vec<_> = ev.iter().filter(|e| e.kind == "vt.idle").collect();
    assert_eq!(idle.len(), 1);
    assert_eq!(idle[0].data["turn_done"], "✻ Baked for 3s");
    let r = h.db.get_session(&id).unwrap();
    assert_eq!((r.state.as_str(), r.light), ("idle", Light::Blue));
    // sitting idle for an hour is not a stall, and idle is not reported again
    h.clock.advance(3600);
    h.o.tick().await;
    h.clock.advance(3600);
    h.o.tick().await;
    let k = kinds(&h, &id);
    assert!(!k.contains(&"vt.stall".to_string()), "{k:?}");
    assert_eq!(k.iter().filter(|k| *k == "vt.idle").count(), 1);
    assert_eq!(h.db.get_session(&id).unwrap().state, "idle");
    // the next turn starts working again
    h.fake.push_output(&id, &working()).unwrap();
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().state, "working");
    assert_eq!(
        kinds(&h, &id).iter().filter(|k| *k == "vt.working").count(),
        2
    );
}

#[tokio::test]
async fn blocking_screen_needs_the_user_and_notifies() {
    let h = harness(cfg(), vec![trust()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let ev = h.db.events_since(&id, 0).unwrap();
    let b: Vec<_> = ev.iter().filter(|e| e.kind == "vt.blocked").collect();
    assert_eq!(b.len(), 1, "{:?}", kinds(&h, &id));
    assert_eq!(b[0].data["kind"], "TrustFolder");
    assert_eq!(b[0].data["summary"], "Trust this folder? /work/api");
    let r = h.db.get_session(&id).unwrap();
    assert_eq!((r.state.as_str(), r.light), ("needs_me", Light::Red));
    let sent = h.os.sent();
    assert_eq!(sent.len(), 1, "same attention path as a decision");
    // I10: the toast never carries the screen's question.
    assert!(
        !format!("{} {}", sent[0].title, sent[0].text).contains("/work/api"),
        "{:?}",
        sent[0]
    );
    // the screen stays: no repeat, no stall, not "working"
    h.clock.advance(5000);
    h.o.tick().await;
    let k = kinds(&h, &id);
    assert_eq!(k.iter().filter(|k| *k == "vt.blocked").count(), 1);
    assert!(!k.contains(&"vt.stall".to_string()), "{k:?}");
    assert_eq!(h.db.get_session(&id).unwrap().state, "needs_me");
    // answered in the terminal: the screen goes, the session leaves needs_me
    h.fake.push_output(&id, &working()).unwrap();
    h.o.tick().await;
    assert!(kinds(&h, &id).contains(&"vt.blocked_cleared".to_string()));
    assert_eq!(h.db.get_session(&id).unwrap().state, "working");
}

#[tokio::test]
async fn pr_links_on_a_cloud_screen_are_recorded_once_each() {
    let h = harness(
        cfg(),
        vec![b"Created https://github.com/acme/api/pull/42 for you.\r\n".to_vec()],
    );
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    h.o.tick().await;
    // cut at the right margin (claude breaks the line itself): never recorded
    h.fake
        .push_output(
            &id,
            format!(
                "{:>width$}\r\n3\r\n",
                "https://github.com/acme/api/pull/4",
                width = 120
            )
            .as_bytes(),
        )
        .unwrap();
    h.fake
        .push_output(&id, b"and https://github.com/acme/web/pull/7 too\r\n")
        .unwrap();
    h.o.tick().await;
    h.o.tick().await;
    let urls: Vec<String> =
        h.db.events_since(&id, 0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "session.pr_url")
            .map(|e| e.data["url"].as_str().unwrap().to_string())
            .collect();
    assert_eq!(
        urls,
        [
            "https://github.com/acme/api/pull/42",
            "https://github.com/acme/web/pull/7"
        ]
    );
}
