//! Iteration 5: needs-you ends when a prompt is answered in the terminal, anchored menus with
//! a known footer / hidden cursor, subtree unarchive, scrollback search + text, policy verdicts.
mod common;
use common::*;
use neil_board::Surface;
use neil_core::{Light, PrRef};
use neil_orchestrator::{GhAction, OrchError, SpawnRequest};
use neil_runner::{Answer, MenuDigit};
use neil_storage::SessionStatus;
use serde_json::json;

const YN: &[u8] = b"Do you want to proceed? (y/n)";

/// A Claude Code style permission menu: footer hint line, then the cursor hidden and parked
/// on the last row, below the frame (Ink-style redraw).
const FOOTED_HIDDEN: &[u8] = b"log\r\n Do you want to proceed?\r\n \xE2\x9D\xAF 1. Yes\r\n   2. Yes, and don't ask again\r\n   3. No, and tell Claude what to do differently (esc)\r\n\r\n Esc to cancel \xC2\xB7 Tab to amend\x1b[?25l\x1b[999;1H";

#[tokio::test]
async fn a_prompt_answered_in_the_terminal_leaves_needs_you() {
    for first in [YN, FOOTED_HIDDEN] {
        let h = harness(cfg(), vec![first.to_vec()]);
        let id = h.o.spawn(req("x")).await.unwrap();
        h.o.tick().await;
        let row = h.db.get_session(&id).unwrap();
        assert_eq!((row.state.as_str(), row.light), ("needs_me", Light::Red));
        let typed = h.fake.inputs(&id).len();

        // the person answers in the terminal itself: the agent moves on
        h.fake
            .push_output(&id, b"\x1b[2J\x1b[H\x1b[?25h> running cargo test\r\n")
            .unwrap();
        h.o.tick().await;
        let row = h.db.get_session(&id).unwrap();
        assert_ne!(row.state, "needs_me", "{first:?}");
        assert_ne!(row.light, Light::Red);
        let evs = h.db.events_since(&id, 0).unwrap();
        let c = evs
            .iter()
            .find(|e| e.kind == "vt.decision_cleared")
            .unwrap();
        assert_eq!(c.data, json!({}), "kind only");
        assert!(
            evs.iter().all(|e| e.kind != "user.answered"),
            "Neil sent nothing"
        );
        // it is `vt.decision_cleared` itself that ends needs-you (not only the activity
        // event that usually follows it): replay the log up to it
        let upto = evs
            .iter()
            .position(|e| e.kind == "vt.decision_cleared")
            .unwrap();
        let sm = neil_rules::StateMachine::compile(&cfg()).unwrap();
        let facts = neil_rules::SessionFacts {
            id: id.clone(),
            repo: None,
            status: "running".into(),
            state: String::new(),
            light: Light::Unknown,
            age_secs: 0,
            unread: 0,
            context: None,
            blocked_children: 0,
        };
        let (st, light, _) = sm.replay(&evs[..=upto], &facts).unwrap();
        assert_ne!((st.as_str(), light), ("needs_me", Light::Red));
        assert_eq!(h.fake.inputs(&id).len(), typed, "nothing typed");
        // and nothing can be answered any more
        let g = h.o.issue_guard(&id).unwrap();
        assert!(g.fingerprint.is_none());
        let r = h.o.answer(g, Answer::Enter, Surface::Local).await;
        assert!(matches!(r, Err(OrchError::NoDecision)), "{r:?}");
    }
}

#[tokio::test]
async fn a_redrawn_prompt_that_still_waits_stays_needs_you() {
    let h = harness(cfg(), vec![YN.to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    h.fake
        .push_output(&id, b"\r\x1b[2KDo you really want to proceed? (y/n)")
        .unwrap();
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().state, "needs_me");
    let evs = h.db.events_since(&id, 0).unwrap();
    assert!(evs.iter().all(|e| e.kind != "vt.decision_cleared"));
}

#[tokio::test]
async fn an_anchored_menu_with_a_known_footer_and_hidden_cursor_takes_a_digit() {
    let h = harness(cfg(), vec![FOOTED_HIDDEN.to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().state, "needs_me");
    let n = h.fake.inputs(&id).len();
    // y / n never go into a menu
    let g = h.o.issue_guard(&id).unwrap();
    let r = h.o.answer(g, Answer::Yes, Surface::Local).await;
    assert!(matches!(r, Err(OrchError::Denied(_))), "{r:?}");
    let g = h.o.issue_guard(&id).unwrap();
    let three = Answer::Option(MenuDigit::new(3).unwrap());
    h.o.answer(g, three, Surface::Local).await.unwrap();
    assert_eq!(h.fake.inputs(&id).len(), n + 1);
    assert_eq!(h.fake.inputs(&id).last().unwrap(), b"3");
}

#[tokio::test]
async fn a_hidden_cursor_homed_above_the_question_takes_no_digit() {
    let mut above = FOOTED_HIDDEN.to_vec();
    above.extend_from_slice(b"\x1b[1;1H");
    let h = harness(cfg(), vec![above]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let n = h.fake.inputs(&id).len();
    let g = h.o.issue_guard(&id).unwrap();
    let one = Answer::Option(MenuDigit::new(1).unwrap());
    assert!(h.o.answer(g, one, Surface::Local).await.is_err());
    assert_eq!(h.fake.inputs(&id).len(), n);
}

#[tokio::test]
async fn a_footer_that_is_not_a_known_line_keeps_digits_off() {
    let near = b"log\r\n Do you want to proceed?\r\n \xE2\x9D\xAF 1. Yes\r\n   2. No\r\n\r\n Esc to cancel \xC2\xB7 Tab to amend \xC2\xB7 3 to wipe\r\n";
    let h = harness(cfg(), vec![near.to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let n = h.fake.inputs(&id).len();
    let g = h.o.issue_guard(&id).unwrap();
    let one = Answer::Option(MenuDigit::new(1).unwrap());
    let r = h.o.answer(g, one, Surface::Local).await;
    assert!(r.is_err(), "{r:?}");
    assert_eq!(h.fake.inputs(&id).len(), n);
}

async fn tree(
    h: &H,
) -> (
    neil_core::SessionId,
    neil_core::SessionId,
    neil_core::SessionId,
) {
    let root = h.o.spawn(req("p")).await.unwrap();
    let child =
        h.o.spawn(SpawnRequest {
            parent: Some(root.clone()),
            ..req("c")
        })
        .await
        .unwrap();
    let grand =
        h.o.spawn(SpawnRequest {
            parent: Some(child.clone()),
            ..req("g")
        })
        .await
        .unwrap();
    h.o.tick().await;
    h.fake.exit(&root, 0).unwrap();
    h.fake.exit(&child, 1).unwrap();
    h.o.tick().await;
    h.o.terminate(&grand).await.unwrap();
    h.o.tick().await;
    (root, child, grand)
}

#[tokio::test]
async fn unarchive_subtree_is_gated_and_restores_every_archived_descendant() {
    let mut c = cfg();
    c.surface.remote.enabled = true;
    let h = harness(c, vec![b"x".to_vec()]);
    let (root, child, grand) = tree(&h).await;
    // not archived → refused, nothing written
    let r = h.o.unarchive_subtree_by(&root, Surface::Local).await;
    assert!(matches!(r, Err(OrchError::Denied(_))), "{r:?}");
    h.o.archive_by(&root, Surface::Local).await.unwrap();
    for s in [&root, &child, &grand] {
        assert!(h.db.get_session(s).unwrap().archived_at.is_some());
    }
    let typed: Vec<usize> = [&root, &child, &grand]
        .iter()
        .map(|s| h.fake.inputs(s).len())
        .collect();
    // same gate as archive: remote / web refused
    for via in [Surface::Remote, Surface::Web] {
        let r = h.o.unarchive_subtree_by(&root, via).await;
        assert!(matches!(r, Err(OrchError::Denied(_))), "{r:?}");
    }
    assert!(h.db.get_session(&grand).unwrap().archived_at.is_some());
    // the child was already brought back on its own: skipped, not an error
    h.o.unarchive_by(&child, Surface::Local).await.unwrap();
    let back =
        h.o.unarchive_subtree_by(&root, Surface::Local)
            .await
            .unwrap();
    assert_eq!(back, vec![root.clone(), grand.clone()]);
    for (s, st) in [
        (&root, SessionStatus::Exited),
        (&child, SessionStatus::Failed),
        (&grand, SessionStatus::Terminated),
    ] {
        let row = h.db.get_session(s).unwrap();
        assert_eq!((row.status, row.archived_at), (st, None));
        assert!(!h.o.is_live(s), "never respawned");
    }
    let after: Vec<usize> = [&root, &child, &grand]
        .iter()
        .map(|s| h.fake.inputs(s).len())
        .collect();
    assert_eq!(after, typed, "never types");
    let evs = h.db.events_since(&grand, 0).unwrap();
    let e = evs.iter().find(|e| e.kind == "session.unarchived").unwrap();
    assert_eq!(e.data, json!({}));
    // twice → refused (root not archived any more)
    assert!(
        h.o.unarchive_subtree_by(&root, Surface::Local)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn unarchive_subtree_needs_the_root_itself_archived() {
    let h = harness(cfg(), vec![b"x".to_vec()]);
    let (root, child, grand) = tree(&h).await;
    h.o.archive_by(&child, Surface::Local).await.unwrap();
    assert!(h.db.get_session(&grand).unwrap().archived_at.is_some());
    let r = h.o.unarchive_subtree_by(&root, Surface::Local).await;
    assert!(matches!(r, Err(OrchError::Denied(_))), "{r:?}");
    assert!(h.db.get_session(&child).unwrap().archived_at.is_some());
    let back =
        h.o.unarchive_subtree_by(&child, Surface::Local)
            .await
            .unwrap();
    assert_eq!(back, vec![child, grand]);
    let ghost = "nope".parse().unwrap();
    assert!(
        h.o.unarchive_subtree_by(&ghost, Surface::Local)
            .await
            .is_err()
    );
}

fn history(n: usize) -> Vec<u8> {
    let mut v: Vec<u8> = (0..n)
        .flat_map(|i| format!("log {i:03}\r\n").into_bytes())
        .collect();
    v.extend_from_slice(b"Run it?\r\n\xE2\x9D\xAF 1. Yes\r\n  2. No\r\n");
    v
}

#[tokio::test]
async fn search_and_text_of_history_are_read_only() {
    let h = harness(cfg(), vec![history(100)]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let live = h.o.screen_text(&id).unwrap();
    let g = h.o.issue_guard(&id).unwrap();
    assert!(g.fingerprint.is_some());

    let hits = h.o.vt_search(&id, "LOG 000");
    assert_eq!(hits.len(), 1, "{hits:?}");
    let text = h.o.vt_text_at(&id, hits[0]).unwrap();
    assert!(text.starts_with("log 000\nlog 001"), "{text}");
    let (html, _) = h.o.vt_html_at(&id, hits[0]).unwrap();
    assert!(html.contains("log 000"));
    // newest first; a match on the live screen is offset 0
    let all = h.o.vt_search(&id, "log 0");
    assert!(all.windows(2).all(|w| w[0] < w[1]), "{all:?}");
    assert_eq!(h.o.vt_search(&id, "Run it?"), vec![0]);
    assert!(h.o.vt_search(&id, "").is_empty());
    assert_eq!(h.o.vt_text_at(&id, 0).unwrap(), live);
    // B50: the tail of history and screen, oldest first, ends with the live screen.
    let tail = h.o.vt_tail(&id, 60).unwrap();
    assert_eq!(tail.lines().count(), 60, "{tail}");
    assert!(tail.ends_with(&live), "{tail}");
    assert!(tail.contains("log 096\nlog 097"), "{tail}");

    // nothing moved: the same guard still answers the live prompt
    assert_eq!(h.o.screen_text(&id).unwrap(), live);
    let n = h.fake.inputs(&id).len();
    h.o.answer(
        g,
        Answer::Option(MenuDigit::new(1).unwrap()),
        Surface::Local,
    )
    .await
    .unwrap();
    assert_eq!(h.fake.inputs(&id).len(), n + 1);
    let ghost = "nope".parse().unwrap();
    assert!(h.o.vt_search(&ghost, "log").is_empty());
    assert!(h.o.vt_text_at(&ghost, 0).is_none());
    assert!(h.o.vt_tail(&ghost, 10).is_none());
}

#[test]
fn policy_verdicts_follow_the_repo_config() {
    let h = harness(cfg(), vec![]);
    let pr = |r: &str| PrRef {
        repo: r.parse().unwrap(),
        number: 7,
    };
    let v = h.o.policy_verdicts(&pr("acme/api"));
    let get = |a: GhAction| v.iter().find(|x| x.action == a).unwrap();
    assert!(get(GhAction::Comment).allowed);
    assert_eq!(get(GhAction::Comment).reason, "allowed by keelstack");
    assert!(!get(GhAction::DirectMerge).allowed);
    let unknown = h.o.policy_verdicts(&pr("other/repo"));
    assert!(unknown.iter().all(|x| !x.allowed));
}
