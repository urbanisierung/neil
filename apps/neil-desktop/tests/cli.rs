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
    std::fs::write(&p, "[[repos]]\nslug = \"a/b\"\nenvironment = \"zzz\"\n[[repos]]\nslug = \"c/d\"\nenvironment = \"yyy\"\n").unwrap();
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
        location: "cloud".into(),
        work_dir: None,
        agent: "claude".into(),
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
    std::fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cfg = write_cfg(d.path(), bin.to_str().unwrap());
    std::fs::create_dir(d.path().join(".git")).unwrap();
    neil()
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "spawn",
            "--repo",
            "acme/api",
            "--task",
            "hi",
            // a cloud session starts in the repository's checkout (here: inside HOME)
            "--dir",
            d.path().to_str().unwrap(),
        ])
        .env("HOME", d.path())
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

/// `neil spawn` hosts the session's terminal itself (there is no daemon): it prints the id,
/// stays while the agent runs (a real claude never exits by itself), and ends on Ctrl-C.
#[test]
fn spawn_hosts_a_live_session_until_ctrl_c() {
    use std::io::{BufRead, BufReader};
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let bin = d.path().join("fake-claude");
    std::fs::write(&bin, "#!/bin/sh\nsleep 60\n").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cfg = write_cfg(d.path(), bin.to_str().unwrap());
    std::fs::create_dir(d.path().join(".git")).unwrap();
    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("neil"))
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "spawn",
            "--repo",
            "acme/api",
        ])
        .args(["--task", "hi", "--dir", d.path().to_str().unwrap()])
        .env("HOME", d.path())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert!(!line.trim().is_empty(), "prints the session id");
    std::thread::sleep(std::time::Duration::from_secs(1));
    assert!(
        child.try_wait().unwrap().is_none(),
        "still hosting the session"
    );
    let st = std::process::Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(st.success());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let code = loop {
        if let Some(c) = child.try_wait().unwrap() {
            break c;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "did not stop on Ctrl-C"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert!(code.success(), "{code:?}");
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

#[test]
fn plugin_install_needs_explicit_grant_then_lists() {
    let d = tempfile::tempdir().unwrap();
    let cfg = write_cfg(d.path(), "claude");
    let src = d.path().join("p");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("plugin.toml"),
        "name = \"p\"\nversion = \"1\"\napi = 1\ncapabilities = [\"notify\", \"inbox\"]\n",
    )
    .unwrap();
    std::fs::write(src.join("plugin.wasm"), b"\0asm").unwrap();
    let run = |args: &[&str]| {
        neil()
            .arg("--config")
            .arg(&cfg)
            .arg("plugin")
            .args(args)
            .output()
            .unwrap()
    };
    assert!(run(&["install", src.to_str().unwrap()]).status.success());
    // No grant given: fail closed, list what it asks for.
    let out = run(&["enable", "p"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("notify"));
    // A capability it did not ask for cannot be granted.
    assert!(
        !run(&["enable", "p", "--grant", "request-write"])
            .status
            .success()
    );
    assert!(run(&["enable", "p", "--grant", "notify"]).status.success());
    let out = run(&["list", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v[0]["enabled"], true);
    assert_eq!(v[0]["granted"], serde_json::json!(["notify"]));
    assert!(run(&["remove", "p"]).status.success());
}

#[test]
fn version_includes_build_id() {
    let out = neil().arg("--version").output().unwrap();
    let s = String::from_utf8(out.stdout).unwrap();
    let re = format!("neil {} (", env!("CARGO_PKG_VERSION"));
    assert!(s.starts_with(&re), "{s}");
    let id = s.trim().trim_end_matches(')').rsplit('(').next().unwrap();
    assert!(
        id == "unknown"
            || id
                .trim_end_matches("-dirty")
                .chars()
                .all(|c| c.is_ascii_hexdigit()),
        "{s}"
    );
}
