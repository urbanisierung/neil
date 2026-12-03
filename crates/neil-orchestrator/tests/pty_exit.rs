//! A real PTY session whose agent exits at once (e.g. `claude --cloud` refusing its
//! arguments) must end up failed, with the agent's last words as the reason.
#![cfg(unix)]
mod common;
use common::*;
use neil_backend::CloudCliBackend;
use neil_core::config::load_str;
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
