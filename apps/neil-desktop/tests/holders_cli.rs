//! `neil sessions holders [--stop]` (improve PLAN 10.4): the kept sessions of a data
//! folder, and one command that leaves none.
#![cfg(target_os = "linux")]
use assert_cmd::Command;
use neil_backend::{HolderLayer, PtyHost, PtySize, holder};
use neil_core::ids::SessionId;
use portable_pty::CommandBuilder;
use std::time::{Duration, Instant};

const EXAMPLE: &str = include_str!("../../../examples/neil.toml");

fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|s| {
            s.rsplit(')')
                .next()
                .map(|r| !r.trim_start().starts_with('Z'))
        })
        .unwrap_or(false)
}

#[test]
fn holders_stop_leaves_none() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    let cfg = d.path().join("neil.toml");
    std::fs::write(
        &cfg,
        EXAMPLE.replace("~/.local/share/neil", data.to_str().unwrap()),
    )
    .unwrap();
    let keep = HolderLayer {
        dir: HolderLayer::dir_in(&data),
        exe: env!("CARGO_BIN_EXE_neil").into(),
        ttl: Duration::from_secs(600),
    };
    let run = |a: &[&str]| {
        let mut c = Command::cargo_bin("neil").unwrap();
        c.args(["--config", cfg.to_str().unwrap(), "sessions", "holders"])
            .args(a)
            .env("HOME", d.path())
            .timeout(Duration::from_secs(30));
        let o = c.output().unwrap();
        (
            o.status.success(),
            String::from_utf8_lossy(&o.stdout).to_string(),
            String::from_utf8_lossy(&o.stderr).to_string(),
        )
    };
    let (ok, out, err) = run(&[]);
    assert!(ok, "{err}");
    assert!(out.contains("no kept sessions"), "{out}");

    // Two kept sessions, one of them with a background child; their Neil "is gone".
    let host = PtyHost::new();
    let mut pids = vec![];
    let mut ids = vec![];
    for script in ["sleep 300", "sleep 300 & wait"] {
        let id = SessionId::new();
        let mut cmd = CommandBuilder::new("/bin/sh");
        cmd.env_clear();
        cmd.env("PATH", "/usr/bin:/bin");
        cmd.args(["-c", script]);
        let s = host
            .spawn_command_keep(&id, cmd, PtySize { rows: 24, cols: 80 }, None, Some(&keep))
            .unwrap();
        let holder_pid: u32 = std::fs::read_to_string(format!("/proc/{}/stat", s.pid))
            .unwrap()
            .rsplit(')')
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        pids.extend([s.pid, holder_pid]);
        ids.push(id);
        std::mem::forget(s);
    }
    // A stale socket (its holder died hard) is cleaned up, not reported as running.
    let stale = SessionId::new();
    drop(std::os::unix::net::UnixListener::bind(holder::sock_path(&keep.dir, &stale)).unwrap());
    std::fs::write(
        holder::key_path(&keep.dir, &stale),
        "0123456789abcdef0123456789abcdef",
    )
    .unwrap();

    let (ok, out, err) = run(&["--json"]);
    assert!(ok, "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let rows = v.as_array().unwrap();
    assert_eq!(rows.len(), 2, "{out}");
    for id in &ids {
        let r = rows
            .iter()
            .find(|r| r["id"] == id.as_str())
            .expect("listed");
        assert!(pids.contains(&(r["pid"].as_u64().unwrap() as u32)));
        assert_eq!(r["state"], "attached");
    }
    assert!(
        !out.contains("0123456789abcdef"),
        "the key is never printed"
    );
    assert!(
        !holder::sock_path(&keep.dir, &stale).exists(),
        "stale socket removed"
    );
    assert!(pids.iter().all(|p| alive(*p)), "listing stops nothing");

    let (ok, out, err) = run(&["--stop"]);
    assert!(ok, "{out}{err}");
    assert!(out.contains("stopped 2"), "{out}");
    let end = Instant::now() + Duration::from_secs(10);
    while pids.iter().any(|p| alive(*p)) {
        assert!(
            Instant::now() < end,
            "a holder or its program is still running"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(holder::list(&keep.dir).is_empty());
    assert!(
        std::fs::read_dir(&keep.dir).unwrap().next().is_none(),
        "no socket, no key left"
    );
    let (ok, out, _) = run(&[]);
    assert!(ok && out.contains("no kept sessions"), "{out}");
}
