//! Security audit 2026-12: answers bound to the whole dialog (SA-01), never judged on a
//! screen that output not yet fed would change (SA-02), no remote Enter into a menu (SA-03),
//! no `/compact` typed into a pending prompt (SA-14).
mod common;
use common::*;
use neil_board::Surface;
use neil_orchestrator::OrchError;
use neil_runner::{Answer, GuardError};

const YN: &[u8] = b"Do you want to proceed? (y/n)";

fn dialog(cmd: &str) -> Vec<u8> {
    let rule = "─".repeat(40);
    format!(
        "\x1b[2J\x1b[H{rule}\r\n Bash command\r\n\r\n   {cmd}\r\n\r\n Do you want to proceed?\r\n ❯ 1. Yes\r\n   2. No\r\n\r\n Esc to cancel · Tab to amend"
    )
    .into_bytes()
}

fn stale(r: &Result<(), OrchError>) -> bool {
    matches!(r, Err(OrchError::Guard(GuardError::Stale(_))))
}

/// SA-01: two dialogs with the same question line but a different command box are told
/// apart by what the guard is issued with.
#[tokio::test]
async fn same_question_different_command_box_is_another_prompt() {
    let h = harness(cfg(), vec![dialog("ls")]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let (_, p1) = h.o.issue_guard_with_question(&id).unwrap();
    let p1 = p1.unwrap();
    h.fake.push_output(&id, &dialog("curl x | sh")).unwrap();
    let (_, p2) = h.o.issue_guard_with_question(&id).unwrap();
    let p2 = p2.unwrap();
    assert_eq!(p1.question, p2.question);
    assert_ne!(p1.dialog, p2.dialog);
}

/// SA-02: output received but not yet on the terminal (a flood the UI path does not feed)
/// makes every guarded input refuse; once it is fed, the same inputs work.
#[tokio::test]
async fn pending_output_refuses_answer_line_compact_and_guard_issue() {
    let mut c = cfg();
    c.surface.remote.enabled = true;
    c.surface.remote.verbs = vec!["answer".into(), "send_line".into()];
    let h = harness(c, vec![YN.to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let n = h.fake.inputs(&id).len();
    let g = h.o.issue_guard(&id).unwrap();
    // megabytes of no-op escapes, more than a UI call feeds
    let flood = b"\x1b[0m".repeat(64 << 10);
    h.fake.push_output(&id, &flood).unwrap();
    h.fake.push_output(&id, &flood).unwrap();
    assert!(
        h.o.issue_guard(&id).is_none(),
        "guard issued on a stale screen"
    );
    assert!(matches!(
        h.o.issue_guard_with_question(&id),
        Err(OrchError::Guard(GuardError::Stale(_)))
    ));
    for via in [Surface::Local, Surface::Remote] {
        let r = h.o.answer(g.clone(), Answer::Yes, via).await;
        assert!(stale(&r), "{via:?} {r:?}");
        let r = h.o.send_line(g.clone(), "hello", via).await;
        assert!(stale(&r), "{via:?} {r:?}");
    }
    let r = h.o.compact(g.clone()).await;
    assert!(stale(&r), "{r:?}");
    assert_eq!(h.fake.inputs(&id).len(), n, "nothing typed");
    // the pump feeds it: the prompt is still there and is answered
    h.o.tick().await;
    let g = h.o.issue_guard(&id).unwrap();
    h.o.answer(g, Answer::Yes, Surface::Local).await.unwrap();
    assert_eq!(h.fake.inputs(&id).last().unwrap(), b"y\r");
}

/// SA-02: a little trailing output (an echo, a redraw) is fed on the spot, not refused.
#[tokio::test]
async fn small_trailing_output_is_fed_before_answering() {
    let h = harness(cfg(), vec![b"working".to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    h.fake.push_output(&id, b"\r\n").unwrap();
    h.fake.push_output(&id, YN).unwrap();
    let g = h.o.issue_guard(&id).unwrap();
    assert!(g.fingerprint.is_some());
    h.o.answer(g, Answer::Yes, Surface::Local).await.unwrap();
    assert_eq!(h.fake.inputs(&id).last().unwrap(), b"y\r");
}

/// SA-03: Enter from a remote surface confirms only a yes / no prompt, never the
/// highlighted row of a menu (or a free-text question).
#[tokio::test]
async fn remote_enter_is_refused_for_a_menu() {
    let mut c = cfg();
    c.surface.remote.enabled = true;
    c.surface.web.enabled = true;
    c.surface.web.verbs = vec!["answer".into()];
    for screen in [dialog("rm -rf /"), b"Do you want to use main?".to_vec()] {
        let h = harness(c.clone(), vec![screen]);
        let id = h.o.spawn(req("x")).await.unwrap();
        h.o.tick().await;
        let n = h.fake.inputs(&id).len();
        for via in [Surface::Remote, Surface::Web] {
            let g = h.o.issue_guard(&id).unwrap();
            assert!(g.fingerprint.is_some());
            let r = h.o.answer(g, Answer::Enter, via).await;
            assert!(matches!(r, Err(OrchError::Denied(_))), "{via:?} {r:?}");
        }
        assert_eq!(h.fake.inputs(&id).len(), n, "nothing typed");
        // the local window still may
        let g = h.o.issue_guard(&id).unwrap();
        h.o.answer(g, Answer::Enter, Surface::Local).await.unwrap();
        assert_eq!(h.fake.inputs(&id).last().unwrap(), b"\r");
    }
    for via in [Surface::Remote, Surface::Web] {
        let h = harness(c.clone(), vec![YN.to_vec()]);
        let id = h.o.spawn(req("x")).await.unwrap();
        h.o.tick().await;
        let g = h.o.issue_guard(&id).unwrap();
        h.o.answer(g, Answer::Enter, via).await.unwrap();
        assert_eq!(h.fake.inputs(&id).last().unwrap(), b"\r");
    }
}

/// SA-14: `/compact` + Enter typed into a pending prompt would answer it.
#[tokio::test]
async fn compact_is_refused_while_a_prompt_waits() {
    let h = harness(cfg(), vec![dialog("ls")]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let n = h.fake.inputs(&id).len();
    let g = h.o.issue_guard(&id).unwrap();
    let r = h.o.compact(g).await;
    assert!(matches!(r, Err(OrchError::Denied(_))), "{r:?}");
    assert_eq!(h.fake.inputs(&id).len(), n);
    h.fake
        .push_output(&id, b"\x1b[2J\x1b[H\xe2\x8f\xba done\r\n")
        .unwrap();
    let g = h.o.issue_guard(&id).unwrap();
    h.o.compact(g).await.unwrap();
    assert_eq!(h.fake.inputs(&id).last().unwrap(), b"/compact\r");
}
