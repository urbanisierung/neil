mod common;
use common::*;
use neil_board::Surface;
use neil_bridge::Inbound;
use neil_core::Light;
use neil_orchestrator::{OrchError, SpawnRequest};
use neil_runner::{Answer, GuardError};
use neil_storage::SessionStatus;

const PROMPT: &[u8] = b"Do you want to proceed? (y/n)";

#[tokio::test]
async fn decision_notify_answer_flow() {
    let h = harness(cfg(), vec![PROMPT.to_vec()]);
    let id = h.o.spawn(req("fix bug")).await.unwrap();
    // compiled prompt reached the backend
    let first = String::from_utf8(h.fake.inputs(&id)[0].clone()).unwrap();
    assert!(first.contains("fix bug") && first.contains("You are a child session"));

    h.o.tick().await;
    let row = h.db.get_session(&id).unwrap();
    assert_eq!((row.state.as_str(), row.light), ("needs_me", Light::Red));
    assert_eq!(h.bridge.sent().len(), 1);
    h.o.tick().await;
    h.o.tick().await;
    assert_eq!(h.bridge.sent().len(), 1, "one notify per state entry");

    // stale guard: screen changed after issue
    let old = h.o.issue_guard(&id).unwrap();
    h.fake
        .push_output(&id, b"\r\x1b[2KDo you really want to proceed? (y/n)")
        .unwrap();
    let r = h.o.answer(old, Answer::Yes, Surface::Local).await;
    assert!(
        matches!(r, Err(OrchError::Guard(GuardError::Stale(_)))),
        "{r:?}"
    );
    assert!(h.fake.inputs(&id).iter().all(|i| i != b"y\r"));
    h.o.tick().await; // new screen: the prompt was redrawn and still waits, needs_me stays
    assert_eq!(h.db.get_session(&id).unwrap().state, "needs_me");

    // fresh guard works
    let g = h.o.issue_guard(&id).unwrap();
    h.o.answer(g.clone(), Answer::Yes, Surface::Local)
        .await
        .unwrap();
    assert_eq!(h.fake.inputs(&id).last().unwrap(), b"y\r");
    assert_ne!(h.db.get_session(&id).unwrap().state, "needs_me");
    // same guard again is stale (state changed)
    assert!(h.o.answer(g, Answer::Yes, Surface::Local).await.is_err());
    // no events leak content: only kinds + small data
    let evs = h.db.events_since(&id, 0).unwrap();
    assert!(evs.iter().any(|e| e.kind == "user.answered"));
}

#[tokio::test]
async fn answer_without_decision_rejected() {
    let h = harness(cfg(), vec![b"just working".to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().state, "working");
    let g = h.o.issue_guard(&id).unwrap();
    assert!(matches!(
        h.o.answer(g, Answer::Yes, Surface::Local).await,
        Err(OrchError::NoDecision)
    ));
}

#[tokio::test]
async fn line_and_compact_and_sanitize() {
    let h = harness(cfg(), vec![b"ok".to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let g = h.o.issue_guard(&id).unwrap();
    assert!(
        h.o.send_line(g.clone(), "bad\x1b[31m", Surface::Local)
            .await
            .is_err()
    );
    h.o.send_line(g, "hello", Surface::Local).await.unwrap();
    assert_eq!(h.fake.inputs(&id).last().unwrap(), b"hello\r");
    let ev = h.db.events_since(&id, 0).unwrap();
    let line = ev.iter().find(|e| e.kind == "user.line").unwrap();
    assert_eq!(line.data, serde_json::json!({"len": 5}));
    let g = h.o.issue_guard(&id).unwrap();
    h.o.compact(g).await.unwrap();
    assert_eq!(h.fake.inputs(&id).last().unwrap(), b"/compact\r");
}

#[tokio::test]
async fn remote_surface_gated() {
    // verbs = [] ⇒ denied; example default (enabled=false) also denied
    let mut c = cfg();
    c.surface.remote.enabled = true;
    c.surface.remote.verbs = vec![];
    let h = harness(c, vec![PROMPT.to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let g = h.o.issue_guard(&id).unwrap();
    assert!(matches!(
        h.o.answer(g, Answer::Yes, Surface::Remote).await,
        Err(OrchError::Denied(_))
    ));
    assert!(h.fake.inputs(&id).iter().all(|i| i != b"y\r"));
    let h2 = harness(cfg(), vec![PROMPT.to_vec()]);
    let id2 = h2.o.spawn(req("x")).await.unwrap();
    h2.o.tick().await;
    let g = h2.o.issue_guard(&id2).unwrap();
    assert!(matches!(
        h2.o.answer(g, Answer::Yes, Surface::Remote).await,
        Err(OrchError::Denied(_))
    ));
}

#[tokio::test]
async fn inbound_answer_via_remote_when_allowed() {
    let mut c = cfg();
    c.surface.remote.enabled = true; // verbs = ["answer"]
    let h = harness(c, vec![PROMPT.to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    // bridge notify registered the thread
    assert_eq!(h.bridge.sent().len(), 1);
    let thread = "mock-1".to_string();
    // garbage answer text is ignored (data, not input)
    h.o.handle_inbound(
        "slack",
        Inbound::Answer {
            thread: thread.clone(),
            answer: "rm -rf /".into(),
        },
    )
    .await
    .unwrap();
    assert!(h.fake.inputs(&id).iter().all(|i| i != b"y\r"));
    h.o.handle_inbound(
        "slack",
        Inbound::Answer {
            thread: thread.clone(),
            answer: "Yes".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(h.fake.inputs(&id).last().unwrap(), b"y\r");
    // free text lines need verb send_line ⇒ denied
    let r =
        h.o.handle_inbound(
            "slack",
            Inbound::Line {
                thread,
                text: "hi".into(),
            },
        )
        .await;
    assert!(matches!(r, Err(OrchError::Denied(_))));
}

#[tokio::test]
async fn stall_then_resume() {
    let h = harness(cfg(), vec![b"working".to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    h.clock.advance(899);
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().state, "working");
    h.clock.advance(1);
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().state, "stalled");
    h.clock.advance(5000);
    h.o.tick().await;
    let n =
        h.db.events_since(&id, 0)
            .unwrap()
            .iter()
            .filter(|e| e.kind == "vt.stall")
            .count();
    assert_eq!(n, 1);
    h.fake.push_output(&id, b" more").unwrap();
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().state, "working");
}

#[tokio::test]
async fn child_auto_archived_parent_untouched() {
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
    assert_eq!(
        h.db.get_session(&child).unwrap().status,
        SessionStatus::Exited
    );
    h.clock.advance(3599);
    h.o.tick().await;
    assert!(h.db.get_session(&child).unwrap().archived_at.is_none());
    // the sweep runs at most once a minute (plan 5.5): due at 3600 s, seen by the next sweep
    h.clock.advance(1);
    h.o.tick().await;
    assert!(h.db.get_session(&child).unwrap().archived_at.is_none());
    h.clock.advance(60);
    h.o.tick().await;
    assert!(h.db.get_session(&child).unwrap().archived_at.is_some());
    assert!(h.db.get_session(&parent).unwrap().archived_at.is_none());
    // running sessions cannot be archived manually
    assert!(matches!(
        h.o.archive(&parent).await,
        Err(OrchError::Active(_))
    ));
}

#[tokio::test]
async fn nonzero_exit_failed_and_terminate() {
    let h = harness(cfg(), vec![b"x".to_vec()]);
    let a = h.o.spawn(req("a")).await.unwrap();
    let b = h.o.spawn(req("b")).await.unwrap();
    h.fake.exit(&a, 2).unwrap();
    h.o.terminate(&b).await.unwrap();
    h.o.tick().await;
    assert_eq!(h.db.get_session(&a).unwrap().status, SessionStatus::Failed);
    assert_eq!(
        h.db.get_session(&b).unwrap().status,
        SessionStatus::Terminated
    );
}

#[tokio::test]
async fn recover_marks_lost() {
    let h = harness(cfg(), vec![]);
    let mut row = {
        let id = h.o.spawn(req("a")).await.unwrap();
        h.db.get_session(&id).unwrap()
    };
    // simulate a row from a previous process
    row.id = "ghost".parse().unwrap();
    row.status = SessionStatus::Running;
    h.db.insert_session(&row).unwrap();
    h.o.recover().await.unwrap();
    let g = h.db.get_session(&"ghost".parse().unwrap()).unwrap();
    assert_eq!(
        (g.status, g.state.as_str()),
        (SessionStatus::Failed, "unknown")
    );
    assert!(
        h.db.events_since(&g.id, 0)
            .unwrap()
            .iter()
            .any(|e| e.kind == "session.lost")
    );
    // live session untouched
    assert!(
        h.o.vt_html(&h.db.list_sessions(Default::default()).unwrap()[0].id)
            .is_some()
    );
}

#[tokio::test]
async fn title_from_task_is_redacted() {
    let h = harness(cfg(), vec![b"ok".to_vec()]);
    let id =
        h.o.spawn(req("use sk-ant-abcdefghijklmnop now"))
            .await
            .unwrap();
    let t = h.db.get_session(&id).unwrap().title;
    assert!(!t.contains("abcdefghijklmnop"), "{t}");
    let mut r = req("x");
    r.title = Some("xoxb-123456789-secret".into());
    let id = h.o.spawn(r).await.unwrap();
    let t = h.db.get_session(&id).unwrap().title;
    assert!(!t.contains("123456789-secret"), "{t}");
}

#[tokio::test]
async fn answer_rejects_other_decision_fingerprint() {
    let h = harness(cfg(), vec![PROMPT.to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let mut g = h.o.issue_guard(&id).unwrap();
    assert!(g.fingerprint.is_some());
    g.fingerprint = Some([0; 32]);
    let r = h.o.answer(g, Answer::Yes, Surface::Local).await;
    assert!(
        matches!(r, Err(OrchError::Guard(GuardError::Stale(_)))),
        "{r:?}"
    );
    assert!(h.fake.inputs(&id).iter().all(|i| i != b"y\r"));
}

#[tokio::test]
async fn inbound_uses_guard_from_notify_time() {
    let mut c = cfg();
    c.surface.remote.enabled = true;
    let h = harness(c, vec![PROMPT.to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    assert_eq!(h.bridge.sent().len(), 1);
    // screen moves on after the notification was sent
    h.fake.push_output(&id, b"\r\nmore").unwrap();
    let r =
        h.o.handle_inbound(
            "slack",
            Inbound::Answer {
                thread: "mock-1".into(),
                answer: "yes".into(),
            },
        )
        .await;
    assert!(
        matches!(r, Err(OrchError::Guard(GuardError::Stale(_)))),
        "{r:?}"
    );
    assert!(h.fake.inputs(&id).iter().all(|i| i != b"y\r"));
}

// ---- security fixes ----

/// S-01: a task or title with a control character is refused before anything is stored or
/// started (it would be typed into the terminal as keystrokes).
#[tokio::test]
async fn spawn_refuses_control_characters_in_task_and_title() {
    let h = harness(cfg(), vec![b"ok".to_vec()]);
    let bad_tasks = [
        "review\x1b[201~\r!rm -rf ~\r",
        "a\rb",
        "stop\x03",
        "csi\u{9b}2J",
        "del\x7f",
    ];
    for t in bad_tasks {
        let r = h.o.spawn(req(t)).await;
        assert!(matches!(r, Err(OrchError::Denied(_))), "{t:?} {r:?}");
    }
    let r =
        h.o.spawn(SpawnRequest {
            title: Some("t\x1b]0;x\x07".into()),
            ..req("fine")
        })
        .await;
    assert!(matches!(r, Err(OrchError::Denied(_))), "{r:?}");
    let rows =
        h.db.list_sessions(neil_storage::SessionFilter::default())
            .unwrap();
    assert!(rows.is_empty(), "nothing stored or spawned");
    // newlines and tabs are text (the backend pastes the prompt as one block)
    h.o.spawn(req("line one\n\tline two")).await.unwrap();
}

const FREE_Q: &[u8] = b"Do you want to use the main branch?";
const MENU_Q: &[u8] =
    b"Run `cargo test`?\r\n\r\n\xE2\x9D\xAF 1. Yes\r\n  2. Yes, and don't ask again\r\n  3. No\r\n";

fn remote_lines() -> neil_core::config::Config {
    let mut c = cfg();
    c.surface.remote.enabled = true;
    c.surface.remote.verbs = vec!["answer".into(), "send_line".into()];
    c
}

/// S-04: a remote line is a free-text answer only: never a menu digit, never typed into a
/// menu, never twice into the same prompt, never a shell / slash command.
#[tokio::test]
async fn remote_send_line_only_answers_a_free_text_question_once() {
    // a numbered menu: "2" (the digit) and any other line are refused
    let h = harness(remote_lines(), vec![MENU_Q.to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let n = h.fake.inputs(&id).len();
    for line in ["2", "hello"] {
        let g = h.o.issue_guard(&id).unwrap();
        let r = h.o.send_line(g, line, Surface::Remote).await;
        assert!(matches!(r, Err(OrchError::Denied(_))), "{line:?} {r:?}");
    }
    let r =
        h.o.handle_inbound(
            "slack",
            Inbound::Line {
                thread: "mock-1".into(),
                text: "2".into(),
            },
        )
        .await;
    assert!(matches!(r, Err(OrchError::Denied(_))), "{r:?}");
    assert_eq!(h.fake.inputs(&id).len(), n, "nothing typed into the menu");

    // a free-text question: commands and lone letters / digits are refused
    let h = harness(remote_lines(), vec![FREE_Q.to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let n = h.fake.inputs(&id).len();
    for line in ["!cmd", " !cmd", "/compact", "Y", "n", "7"] {
        let g = h.o.issue_guard(&id).unwrap();
        let r = h.o.send_line(g, line, Surface::Remote).await;
        assert!(matches!(r, Err(OrchError::Denied(_))), "{line:?} {r:?}");
    }
    assert_eq!(h.fake.inputs(&id).len(), n);
    // the guard stored at notify time answers it once
    let thread = "mock-1".to_string();
    h.o.handle_inbound(
        "slack",
        Inbound::Line {
            thread: thread.clone(),
            text: "main".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(h.fake.inputs(&id).last().unwrap(), b"main\r");
    let n = h.fake.inputs(&id).len();
    // ...and never again: neither the stored guard nor a fresh one
    let r =
        h.o.handle_inbound(
            "slack",
            Inbound::Line {
                thread,
                text: "develop".into(),
            },
        )
        .await;
    assert!(r.is_err(), "{r:?}");
    let g = h.o.issue_guard(&id).unwrap();
    assert!(g.fingerprint.is_none(), "answered");
    let r = h.o.send_line(g, "develop", Surface::Remote).await;
    assert!(matches!(r, Err(OrchError::NoDecision)), "{r:?}");
    assert_eq!(h.fake.inputs(&id).len(), n, "second line not typed");
}

/// S-04: without a pending prompt a remote line is refused (a local one may still type into
/// the session's input).
#[tokio::test]
async fn remote_send_line_needs_a_pending_prompt() {
    let h = harness(remote_lines(), vec![b"just working".to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let g = h.o.issue_guard(&id).unwrap();
    let r = h.o.send_line(g, "hello", Surface::Remote).await;
    assert!(matches!(r, Err(OrchError::NoDecision)), "{r:?}");
    let g = h.o.issue_guard(&id).unwrap();
    h.o.send_line(g, "hello", Surface::Local).await.unwrap();
    assert_eq!(h.fake.inputs(&id).last().unwrap(), b"hello\r");
}

/// S-05: Q1 replaced by Q2 records Q2 as the pending question, and the guard issued now
/// carries Q2 (read from the screen it is bound to).
#[tokio::test]
async fn a_new_prompt_is_recorded_and_bound_to_the_guard() {
    let h = harness(cfg(), vec![b"Do you want to proceed? (y/n)".to_vec()]);
    let id = h.o.spawn(req("x")).await.unwrap();
    h.o.tick().await;
    let (_, q1) = h.o.issue_guard_with_question(&id).unwrap();
    let q1 = q1.map(|p| p.question);
    assert!(
        q1.as_deref().is_some_and(|q| q.contains("proceed")),
        "{q1:?}"
    );
    h.fake
        .push_output(&id, b"\r\x1b[2KDelete the production database? (y/n)")
        .unwrap();
    let (g, q2) = h.o.issue_guard_with_question(&id).unwrap();
    let q2 = q2.map(|p| p.question);
    assert!(
        q2.as_deref().is_some_and(|q| q.contains("Delete")),
        "{q2:?}"
    );
    assert!(g.fingerprint.is_some());
    h.o.tick().await;
    let qs: Vec<String> =
        h.db.events_since(&id, 0)
            .unwrap()
            .iter()
            .filter(|e| e.kind == "vt.decision")
            .filter_map(|e| e.data.get("question")?.as_str().map(String::from))
            .collect();
    assert_eq!(qs.len(), 2, "{qs:?}");
    assert_eq!(Some(&qs[1]), q2.as_ref(), "recorded = bound question");
}
