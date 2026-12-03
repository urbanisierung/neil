#![cfg(unix)]
use assert_cmd::Command;
use std::path::{Path, PathBuf};

struct Env {
    home: tempfile::TempDir,
    bin: PathBuf,
}

impl Env {
    fn new(with_claude: bool) -> Self {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join("fakebin");
        std::fs::create_dir_all(&bin).unwrap();
        if with_claude {
            fake(&bin, "claude", "echo '2.0.0 (Claude Code)'");
        }
        Self { home, bin }
    }
    fn cfg(&self) -> PathBuf {
        self.home.path().join(".config/neil/neil.toml")
    }
    fn write_cfg(&self, text: &str) {
        std::fs::create_dir_all(self.cfg().parent().unwrap()).unwrap();
        std::fs::write(self.cfg(), text).unwrap();
    }
    fn neil(&self, args: &[&str]) -> std::process::Output {
        Command::cargo_bin("neil")
            .unwrap()
            .args(args)
            .current_dir(self.home.path())
            .env("HOME", self.home.path())
            .env("PATH", &self.bin)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("NEIL_CONFIG")
            .env_remove("NEIL_PROFILE")
            .write_stdin("")
            .output()
            .unwrap()
    }
}

fn fake(dir: &Path, name: &str, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn out(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn err(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn doctor_ok_exit_0() {
    let e = Env::new(true);
    let o = e.neil(&["doctor"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", out(&o), err(&o));
    assert!(out(&o).contains("claude"), "{}", out(&o));
}

#[test]
fn doctor_missing_claude_exit_1() {
    let e = Env::new(false);
    let o = e.neil(&["doctor"]);
    assert_eq!(o.status.code(), Some(1), "{}{}", out(&o), err(&o));
    let text = out(&o);
    let lines: Vec<&str> = text.lines().collect();
    let mut fails = 0;
    for (i, l) in lines.iter().enumerate() {
        if l.starts_with("fail") {
            fails += 1;
            assert!(
                lines
                    .get(i + 1)
                    .is_some_and(|n| n.trim_start().starts_with("fix:")),
                "no fix line after {l:?} in {text}"
            );
        }
    }
    assert!(fails >= 1, "{text}");
}

#[test]
fn doctor_json() {
    let e = Env::new(true);
    let o = e.neil(&["doctor", "--json"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    // Built-in checks first, then one line per integration that is not off.
    let ids: Vec<&str> = v
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "check")
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "config", "files", "claude", "login", "git", "gh", "data_dir", "keychain", "notify",
            "opencode"
        ]
    );
    let integ: Vec<&str> = v
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "integration")
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert!(integ.contains(&"claude"), "{integ:?}");
    // Other unavailable integrations are not listed; Slack always is (via Claude, or off).
    assert!(integ.contains(&"slack"), "{integ:?}");
    let slack = v
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "slack")
        .unwrap();
    assert_eq!(slack["detail"], "disabled for now");
    assert_eq!(slack["status"], "ok");
    for c in v.as_array().unwrap() {
        assert!(["ok", "warn", "fail", "skip"].contains(&c["status"].as_str().unwrap()));
        assert!(c["detail"].is_string());
        assert!(c.get("fix").is_some());
    }
}

#[test]
fn doctor_json_fail_has_fix() {
    let e = Env::new(false);
    let o = e.neil(&["doctor", "--json"]);
    assert_eq!(o.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    let claude = v
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "claude")
        .unwrap();
    assert_eq!(claude["status"], "fail");
    assert!(claude["fix"].as_str().is_some_and(|f| !f.is_empty()));
}

#[test]
fn doctor_broken_config() {
    let e = Env::new(true);
    e.write_cfg("[global]\nmax_sessions = 3\n");
    let o = e.neil(&["doctor", "--json"]);
    assert_eq!(o.status.code(), Some(1), "{}", err(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    let a = v.as_array().unwrap();
    let cfg = a.iter().find(|c| c["id"] == "config").unwrap();
    assert_eq!(cfg["status"], "fail");
    let d = cfg["detail"].as_str().unwrap();
    assert!(d.contains("neil.toml:2:"), "{d}");
    // Other checks still ran.
    let claude = a.iter().find(|c| c["id"] == "claude").unwrap();
    assert_eq!(claude["status"], "ok");
}

#[test]
fn explain_key() {
    let e = Env::new(true);
    let o = e.neil(&["config", "explain", "global.max_concurrent_sessions"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let t = out(&o);
    assert!(t.contains("How many sessions run at once"), "{t}");
    assert!(t.contains("default: `4`"), "{t}");
    assert!(t.contains("set by: default"), "{t}");

    e.write_cfg("[global]\nmax_concurrent_sessions = 7\n");
    let o = e.neil(&["config", "explain", "global.max_concurrent_sessions"]);
    let t = out(&o);
    assert!(t.contains("current: 7"), "{t}");
    assert!(t.contains("neil.toml"), "{t}");
    assert!(!t.contains("set by: default"), "{t}");
}

#[test]
fn explain_unknown_suggests() {
    let e = Env::new(true);
    let o = e.neil(&["config", "explain", "global.max_sessions"]);
    assert_eq!(o.status.code(), Some(2));
    let t = err(&o);
    assert!(t.contains("unknown setting"), "{t}");
    assert!(t.contains("global.max_concurrent_sessions"), "{t}");
}

#[test]
fn explain_all() {
    let e = Env::new(true);
    let o = e.neil(&["config", "explain"]);
    assert_eq!(o.status.code(), Some(0));
    let t = out(&o);
    assert!(t.contains("[global]"), "{t}");
    assert!(t.contains("global.claude_bin"), "{t}");
    assert!(t.contains("[profiles]"), "{t}");
}

#[test]
fn config_path() {
    let e = Env::new(true);
    let o = e.neil(&["config", "path"]);
    assert_eq!(o.status.code(), Some(0));
    let t = out(&o);
    assert!(t.contains("missing"), "{t}");
    assert!(t.contains("/etc/neil/neil.toml"), "{t}");
    let target = t
        .lines()
        .find(|l| l.contains("write target"))
        .unwrap_or_else(|| panic!("{t}"));
    assert!(target.contains(".config/neil/neil.toml"), "{t}");
    e.write_cfg("");
    let t = out(&e.neil(&["config", "path"]));
    let l = t.lines().find(|l| l.contains("write target")).unwrap();
    assert!(l.contains("exists"), "{t}");
}
