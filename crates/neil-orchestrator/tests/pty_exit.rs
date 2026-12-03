//! A real PTY session whose agent exits at once (e.g. `claude --cloud` refusing its
//! arguments) must end up failed, with the agent's last words as the reason.
#![cfg(unix)]
mod common;
use common::*;
use neil_backend::CloudCliBackend;
use neil_core::{Light, config::load_str};
use neil_storage::SessionStatus;
use std::{os::unix::fs::PermissionsExt, sync::Arc, time::Duration};

#[tokio::test]
async fn agent_that_exits_with_error_is_failed_with_reason() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("fake-claude");
    std::fs::write(
        &bin,
        "#!/bin/sh\necho 'Error: --cloud requires a description.'\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cfg = load_str(&include_str!("../../../examples/neil.toml").replace(
        "claude_bin = \"claude\"",
        &format!("claude_bin = {:?}", bin.to_str().unwrap()),
    ))
    .unwrap();
    let h = harness_backend(cfg, Arc::new(CloudCliBackend::new()));
    let id =
        h.o.spawn(req("what's the most recent commit?"))
            .await
            .unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        h.o.pump_all();
        h.o.tick().await;
        if h.db.get_session(&id).unwrap().status != SessionStatus::Running {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "still running");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(h.db.get_session(&id).unwrap().status, SessionStatus::Failed);
    let ev = h.db.events_since(&id, 0).unwrap();
    let e = ev
        .iter()
        .find(|e| e.kind == "session.exited")
        .expect("exit event");
    assert_eq!(e.data["code"], 1);
    let reason = e.data["reason"].as_str();
    assert_eq!(reason, Some("Error: --cloud requires a description."));
}

/// Fake `claude` at `dir/fake-claude` running `body`, with the example config pointing at it.
fn fake_cfg(dir: &std::path::Path, body: &str) -> neil_core::config::Config {
    let bin = dir.join("fake-claude");
    std::fs::write(&bin, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    load_str(&include_str!("../../../examples/neil.toml").replace(
        "claude_bin = \"claude\"",
        &format!("claude_bin = {:?}", bin.to_str().unwrap()),
    ))
    .unwrap()
}

/// The fleet row shows the rule state and its light: a session whose agent failed must not
/// keep the "pending" light it was created with, nor look like a clean finish.
#[tokio::test]
async fn failed_exit_leaves_pending_for_a_red_failed_state() {
    for body in [
        // dies before the first tick
        "echo 'Error: boom'\nexit 1",
        // runs a moment, then fails
        "echo 'starting'\nsleep 0.3\necho 'Error: boom'\nexit 3",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let h = harness_backend(fake_cfg(dir.path(), body), Arc::new(CloudCliBackend::new()));
        let id = h.o.spawn(req("x")).await.unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while h.db.get_session(&id).unwrap().status == SessionStatus::Running {
            assert!(tokio::time::Instant::now() < deadline, "still running");
            tokio::time::sleep(Duration::from_millis(50)).await;
            h.o.pump_all();
            h.o.tick().await;
        }
        let r = h.db.get_session(&id).unwrap();
        assert_eq!(r.status, SessionStatus::Failed, "{body}");
        assert_eq!(
            (r.state.as_str(), r.light),
            ("failed", Light::Red),
            "{body}"
        );
    }
}

#[tokio::test]
async fn clean_exit_is_done_not_failed() {
    let dir = tempfile::tempdir().unwrap();
    let h = harness_backend(
        fake_cfg(dir.path(), "echo bye\nexit 0"),
        Arc::new(CloudCliBackend::new()),
    );
    let id = h.o.spawn(req("x")).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while h.db.get_session(&id).unwrap().status == SessionStatus::Running {
        assert!(tokio::time::Instant::now() < deadline, "still running");
        tokio::time::sleep(Duration::from_millis(50)).await;
        h.o.pump_all();
        h.o.tick().await;
    }
    let r = h.db.get_session(&id).unwrap();
    assert_eq!(
        (r.status, r.state.as_str()),
        (SessionStatus::Exited, "done")
    );
}

/// A session the backend could not start at all (`session.failed`) is not left "pending".
#[tokio::test]
async fn session_that_could_not_start_is_failed_not_pending() {
    let h = harness(cfg(), vec![]);
    h.fake
        .fail_spawn("`claude --cloud`: No such file or directory (os error 2)");
    let id = h.o.spawn(req("x")).await.unwrap();
    let r = h.db.get_session(&id).unwrap();
    assert_eq!(r.status, SessionStatus::Failed);
    assert_eq!((r.state.as_str(), r.light), ("failed", Light::Red));
}
