//! The orchestrator over a real PTY backend running fake `claude` shell scripts.
#![cfg(unix)]
mod common;
use common::*;
use neil_backend::CloudCliBackend;
use neil_core::{config::Config, ids::SessionId};
use neil_orchestrator::Orchestrator;
use neil_storage::SessionStatus;
use std::{os::unix::fs::PermissionsExt, path::Path, sync::Arc, time::Duration};

fn script(dir: &Path, body: &str) -> String {
    let bin = dir.join("fake-claude");
    std::fs::write(&bin, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin.to_str().unwrap().to_string()
}

fn cfg_bin(bin: &str) -> Config {
    neil_core::config::load_str(
        &include_str!("../../../examples/neil.toml")
            .replace("claude_bin = \"claude\"", &format!("claude_bin = {bin:?}")),
    )
    .unwrap()
}

/// Ticks until `id` is no longer running (or 10 s pass); its final status.
async fn until_ended(
    o: &Arc<Orchestrator>,
    db: &neil_storage::Db,
    id: &SessionId,
) -> SessionStatus {
    for _ in 0..200 {
        o.pump_all();
        o.tick().await;
        let st = db.get_session(id).unwrap().status;
        if !matches!(st, SessionStatus::Running | SessionStatus::Spawning) {
            return st;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    db.get_session(id).unwrap().status
}

#[tokio::test]
async fn user_stop_of_a_child_that_exits_zero_on_hangup_is_terminated() {
    let d = tempfile::tempdir().unwrap();
    let bin = script(
        d.path(),
        "trap 'exit 0' HUP TERM\nwhile :; do sleep 1; done\n",
    );
    let (o, db) = harness_backend(cfg_bin(&bin), Arc::new(CloudCliBackend::new()));
    let id = o.spawn(req("stop me")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    o.tick().await;
    assert_eq!(db.get_session(&id).unwrap().status, SessionStatus::Running);
    o.terminate(&id).await.unwrap();
    assert_eq!(until_ended(&o, &db, &id).await, SessionStatus::Terminated);
}

#[tokio::test]
async fn exit_zero_without_stop_is_exited() {
    let d = tempfile::tempdir().unwrap();
    let bin = script(d.path(), "exit 0\n");
    let (o, db) = harness_backend(cfg_bin(&bin), Arc::new(CloudCliBackend::new()));
    let id = o.spawn(req("done")).await.unwrap();
    assert_eq!(until_ended(&o, &db, &id).await, SessionStatus::Exited);
}
