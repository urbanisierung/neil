#![cfg(unix)]
//! `neil sessions list|resume` against a data folder a previous run left behind
//! (a fake `claude`; no real agent).
use assert_cmd::Command;
use neil_core::{Light, SessionId};
use neil_storage::{Db, SessionRow, SessionStatus};
use std::path::Path;

const EXAMPLE: &str = include_str!("../../../examples/neil.toml");

fn left_behind(db: &Db, location: &str, work_dir: Option<&Path>) -> SessionId {
    let id = SessionId::new();
    db.insert_session(&SessionRow {
        id: id.clone(),
        parent_id: None,
        env_id: "default".into(),
        repo: None,
        title: "left behind".into(),
        status: SessionStatus::Running,
        state: "unknown".into(),
        light: Light::Unknown,
        pid: Some(1),
        cloud_session_id: None,
        prompt_sha: "x".into(),
        created_at: 1,
        updated_at: 1,
        archived_at: None,
        profile: "default".into(),
        location: location.into(),
        work_dir: work_dir.map(|p| p.to_string_lossy().into_owned()),
        agent: "claude".into(),
    })
    .unwrap();
    db.set_resume_claude_id(&id, id.as_str()).unwrap();
    id
}

#[test]
fn sessions_list_and_resume_run_claude_resume() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let work = std::fs::canonicalize(d.path()).unwrap();
    let args = d.path().join("args.txt");
    let bin = d.path().join("fake-claude");
    std::fs::write(
        &bin,
        format!("#!/bin/sh\necho \"$@\" > {}\nexit 0\n", args.display()),
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cfg = d.path().join("neil.toml");
    std::fs::write(
        &cfg,
        EXAMPLE
            .replace(
                "~/.local/share/neil",
                d.path().join("data").to_str().unwrap(),
            )
            .replace(
                "claude_bin = \"claude\"",
                &format!("claude_bin = \"{}\"", bin.display()),
            ),
    )
    .unwrap();
    std::fs::create_dir_all(d.path().join("data")).unwrap();
    let db = Db::open(&d.path().join("data/neil.db")).unwrap();
    let ok = left_behind(&db, "local", Some(&work));
    let cloud = left_behind(&db, "cloud", None);
    drop(db);
    let run = |a: &[&str]| {
        let mut c = Command::cargo_bin("neil").unwrap();
        c.args(["--config", cfg.to_str().unwrap(), "sessions"])
            .args(a)
            .env("HOME", d.path())
            .timeout(std::time::Duration::from_secs(30));
        c.output().unwrap()
    };
    let out = run(&["list", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let state = |id: &SessionId| {
        v.as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id.as_str())
            .map(|e| e["state"].as_str().unwrap().to_string())
    };
    assert_eq!(state(&ok).as_deref(), Some("resumable"));
    assert_eq!(state(&cloud).as_deref(), Some("not_resumable"));
    // not resumable: refused, record kept
    let out = run(&["resume", cloud.as_str()]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot resume"));
    // resumable: claude is started with --resume <id>
    let out = run(&["resume", ok.as_str()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got = std::fs::read_to_string(&args).unwrap();
    assert!(got.contains(&format!("--resume {ok}")), "{got}");
}
