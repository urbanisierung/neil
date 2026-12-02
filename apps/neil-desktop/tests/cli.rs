#![cfg(unix)]
use assert_cmd::Command;
use neil_core::{Light, NewEvent, SessionId};
use neil_storage::{Db, SessionFilter, SessionRow, SessionStatus};
use std::path::{Path, PathBuf};

const EXAMPLE: &str = include_str!("../../../examples/neil.toml");

fn neil() -> Command {
    Command::cargo_bin("neil").unwrap()
}

fn write_cfg(dir: &Path, claude_bin: &str) -> PathBuf {
    let s = EXAMPLE
        .replace("~/.local/share/neil", dir.join("data").to_str().unwrap())
        .replace(
            "claude_bin = \"claude\"",
            &format!("claude_bin = \"{claude_bin}\""),
        );
    let p = dir.join("neil.toml");
    std::fs::write(&p, s).unwrap();
    p
}

#[test]
fn config_check_ok() {
    let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/neil.toml");
    neil().args(["config", "check", p]).assert().success();
}

#[test]
fn config_check_lists_all_errors() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("bad.toml");
    std::fs::write(&p, "[[repos]]\nslug = \"a/b\"\nenvironment = \"zzz\"\n").unwrap();
    let out = neil()
        .args(["config", "check", p.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.lines().filter(|l| !l.is_empty()).count() >= 2, "{err}");
}

#[test]
fn explain_prints_trace() {
    let d = tempfile::tempdir().unwrap();
    let cfg = write_cfg(d.path(), "claude");
    std::fs::create_dir_all(d.path().join("data")).unwrap();
    let db = Db::open(&d.path().join("data/neil.db")).unwrap();
    let id = SessionId::new();
    db.insert_session(&SessionRow {
        id: id.clone(),
        parent_id: None,
        env_id: "default".into(),
        repo: None,
        title: "t".into(),
        status: SessionStatus::Running,
        state: "unknown".into(),
        light: Light::Unknown,
        pid: None,
        cloud_session_id: None,
        prompt_sha: "x".into(),
        created_at: 1,
        updated_at: 1,
        archived_at: None,
        profile: "default".into(),
    })
    .unwrap();
    db.append_event(
        &NewEvent {
            session_id: id.clone(),
            kind: "vt.decision".into(),
            data: serde_json::json!({}),
        },
        2,
    )
    .unwrap();
    drop(db);
    let out = neil()
        .args(["--config", cfg.to_str().unwrap(), "explain", id.as_str()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("needs_me"));
}

#[test]
fn spawn_creates_row() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let bin = d.path().join("fake-claude");
    std::fs::write(&bin, "#!/bin/sh\nread x\nexit 0\n").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cfg = write_cfg(d.path(), bin.to_str().unwrap());
    neil()
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "spawn",
            "--repo",
            "acme/api",
            "--task",
            "hi",
        ])
        .timeout(std::time::Duration::from_secs(30))
        .assert()
        .success();
    let db = Db::open(&d.path().join("data/neil.db")).unwrap();
    let rows = db
        .list_sessions(SessionFilter {
            include_archived: true,
            parent: None,
        })
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].repo.as_deref(), Some("acme/api"));
}

#[test]
fn backup_then_restore_round_trip() {
    let d = tempfile::tempdir().unwrap();
    let cfg = write_cfg(d.path(), "claude");
    let data = d.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    Db::open(&data.join("neil.db")).unwrap();
    let out = d.path().join("snap.db");
    neil()
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "backup",
            "--out",
            out.to_str().unwrap(),
        ])
        .assert()
        .success();
    assert!(out.exists());
    let o = neil()
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "restore",
            out.to_str().unwrap(),
        ])
        .assert()
        .success();
    let stdout = String::from_utf8(o.get_output().stdout.clone()).unwrap();
    assert!(stdout.contains("pre-restore"), "{stdout}");
    // refused while the app lock is held
    let _lock = neil_storage::AppLock::acquire(&data).unwrap();
    neil()
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "restore",
            out.to_str().unwrap(),
        ])
        .assert()
        .failure();
}
