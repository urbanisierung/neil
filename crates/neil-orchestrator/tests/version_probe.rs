#![cfg(unix)]
//! Version probe (improve PLAN 3.5): a local claude whose `--version` is not in the tested
//! list is reported once per run as `detect.untested_version`; a tested one is not.
mod common;
use common::*;
use neil_core::{
    Location,
    config::{Config, load_str},
};
use neil_orchestrator::SpawnRequest;
use std::{os::unix::fs::PermissionsExt, path::Path};

fn cfg_with(root: &Path, claude: &Path) -> Config {
    let src = format!(
        "{}\n[profiles.work]\nwork_dirs = [{:?}]\n",
        include_str!("../../../examples/neil.toml")
            .replace(
                "default_environment = \"default\"",
                "default_environment = \"default\"\ndefault_profile = \"work\""
            )
            .replace(
                "claude_bin = \"claude\"",
                &format!("claude_bin = {:?}", claude.to_str().unwrap())
            ),
        root.to_str().unwrap()
    );
    load_str(&src).unwrap()
}

fn fake_claude(dir: &Path, version: &str) -> std::path::PathBuf {
    let p = dir.join(format!("claude-{version}"));
    std::fs::write(&p, format!("#!/bin/sh\necho '{version} (Claude Code)'\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn local(dir: &Path) -> SpawnRequest {
    SpawnRequest {
        task: "demo".into(),
        location: Some(Location::Local),
        dir: Some(dir.to_path_buf()),
        ..Default::default()
    }
}

fn untested(h: &H, id: &neil_core::SessionId) -> Vec<serde_json::Value> {
    let evs = h.db.events_since(id, 0).unwrap();
    evs.into_iter()
        .filter(|e| e.kind == "detect.untested_version")
        .map(|e| e.data)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn untested_version_is_reported_once_per_run() {
    let d = tempfile::tempdir().unwrap();
    let h = harness(
        cfg_with(d.path(), &fake_claude(d.path(), "9.9.9")),
        vec![b"working".to_vec()],
    );
    h.o.enable_version_probe();
    let a = h.o.spawn(local(d.path())).await.unwrap();
    let cloud = h.o.spawn(req("demo")).await.unwrap();
    h.o.tick().await;
    let evs = untested(&h, &a);
    assert_eq!(evs.len(), 1, "{evs:?}");
    assert_eq!(evs[0]["version"], "9.9.9");
    assert!(
        evs[0]["tested"]
            .as_array()
            .unwrap()
            .contains(&"2.1.335".into())
    );
    assert!(evs[0]["message"].as_str().unwrap().contains("9.9.9"));
    assert!(untested(&h, &cloud).is_empty(), "local sessions only");
    // Not a state, not a notification: the session is what its screen says.
    assert_eq!(h.db.get_session(&a).unwrap().state, "working");
    assert!(h.os.sent().is_empty());
    // The same version again: said once.
    let b = h.o.spawn(local(d.path())).await.unwrap();
    h.o.tick().await;
    h.o.tick().await;
    assert!(untested(&h, &b).is_empty());
    assert_eq!(untested(&h, &a).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tested_version_and_probe_off_report_nothing() {
    let d = tempfile::tempdir().unwrap();
    let h = harness(
        cfg_with(d.path(), &fake_claude(d.path(), "2.1.335")),
        vec![b"working".to_vec()],
    );
    h.o.enable_version_probe();
    let a = h.o.spawn(local(d.path())).await.unwrap();
    h.o.tick().await;
    assert!(untested(&h, &a).is_empty());
    // Off unless switched on (the desktop app does).
    let h = harness(
        cfg_with(d.path(), &fake_claude(d.path(), "8.8.8")),
        vec![b"working".to_vec()],
    );
    let a = h.o.spawn(local(d.path())).await.unwrap();
    h.o.tick().await;
    assert!(untested(&h, &a).is_empty());
}
