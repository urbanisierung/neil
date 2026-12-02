//! Startup never fails (D1, D3, D4): no config runs on defaults, a broken one is safe mode.
#![cfg(unix)]
use assert_cmd::Command;
use neil_storage::{Db, SessionFilter};
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A temp `HOME` with a fake `claude` on `PATH` and no config file anywhere.
struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let claude = bin.join("claude");
        std::fs::write(&claude, "#!/bin/sh\nread x\nexit 0\n").unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        // the working directory: no ./neil.toml
        std::fs::create_dir_all(dir.path().join("work")).unwrap();
        Self { dir }
    }
    fn path(&self) -> &Path {
        self.dir.path()
    }
    fn user_config(&self) -> PathBuf {
        self.path().join(".config/neil/neil.toml")
    }
    fn write_config(&self, s: &str) {
        let p = self.user_config();
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }
    fn data_db(&self) -> PathBuf {
        self.path().join(".local/share/neil/neil.db")
    }
    fn env(&self) -> Vec<(&'static str, std::ffi::OsString)> {
        let path = format!(
            "{}:{}",
            self.path().join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        vec![
            ("HOME", self.path().into()),
            ("PATH", path.into()),
            ("NEIL_NO_UPDATE_CHECK", "1".into()),
        ]
    }
    fn neil(&self) -> Command {
        let mut c = Command::cargo_bin("neil").unwrap();
        c.current_dir(self.path().join("work"))
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("NEIL_CONFIG")
            .env_remove("NEIL_PROFILE")
            .env_remove("APPDATA");
        for (k, v) in self.env() {
            c.env(k, v);
        }
        c
    }
    fn spawn_app(&self) -> std::process::Child {
        let mut c = std::process::Command::new(assert_cmd::cargo::cargo_bin("neil"));
        c.current_dir(self.path().join("work"))
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("NEIL_CONFIG")
            .env_remove("NEIL_PROFILE")
            .env_remove("APPDATA")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        for (k, v) in self.env() {
            c.env(k, v);
        }
        c.spawn().unwrap()
    }
}

fn session_count(db: &Path) -> usize {
    if !db.exists() {
        return 0;
    }
    Db::open(db)
        .unwrap()
        .list_sessions(SessionFilter {
            include_archived: true,
            parent: None,
        })
        .unwrap()
        .len()
}

/// Stderr lines of a running process, arriving on a channel.
fn stderr_lines(child: &mut std::process::Child) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    let err = child.stderr.take().unwrap();
    std::thread::spawn(move || {
        for l in BufReader::new(err).lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                return;
            }
        }
    });
    rx
}

/// Wait until a line contains `needle`; every line seen so far is returned.
fn wait_for(rx: &mpsc::Receiver<String>, needle: &str, within: Duration, seen: &mut Vec<String>) {
    let end = Instant::now() + within;
    while Instant::now() < end {
        if let Ok(l) = rx.recv_timeout(Duration::from_millis(100)) {
            let hit = l.contains(needle);
            seen.push(l);
            if hit {
                return;
            }
        }
    }
    panic!(
        "no line with {needle:?} within {within:?}; got:\n{}",
        seen.join("\n")
    );
}

fn interrupt(child: &mut std::process::Child) -> std::process::ExitStatus {
    let ok = std::process::Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(ok.success());
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(s) = child.try_wait().unwrap() {
            return s;
        }
        if Instant::now() > end {
            let _ = child.kill();
            panic!("did not exit after SIGINT");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn spawn_without_config_runs_on_defaults() {
    let h = Home::new();
    let out = h
        .neil()
        .args(["spawn", "--task", "hi"])
        .timeout(Duration::from_secs(30))
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let hints: Vec<&str> = err.lines().filter(|l| l.contains("neil init")).collect();
    assert_eq!(hints.len(), 1, "{err}");
    assert_eq!(session_count(&h.data_db()), 1);
    // nothing written to the config folder
    assert!(!h.path().join(".config/neil").exists());
}

#[test]
fn config_check_without_file() {
    let h = Home::new();
    let out = h.neil().args(["config", "check"]).output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("defaults"), "{stdout}");
}

#[test]
fn spawn_with_broken_config_exit_2() {
    let h = Home::new();
    h.write_config("[global]\nmax_sessions = 3\n");
    let out = h
        .neil()
        .args(["spawn", "--task", "hi"])
        .timeout(Duration::from_secs(30))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    let loc = format!("{}:2:1:", h.user_config().display());
    assert!(err.contains(&loc), "{err}");
    assert!(err.contains("neil config check"), "{err}");
    assert_eq!(session_count(&h.data_db()), 0);
}

#[test]
fn invalid_validation_is_located_for_cli() {
    let h = Home::new();
    h.write_config("[global]\ndefault_environment = \"nope\"\n");
    let out = h.neil().args(["backup"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    let loc = format!("{}:2:1:", h.user_config().display());
    assert!(err.contains(&loc), "{err}");
}

#[test]
fn headless_without_config_stays_up() {
    let h = Home::new();
    let mut child = h.spawn_app();
    let rx = stderr_lines(&mut child);
    let mut seen = vec![];
    wait_for(&rx, "neil init", Duration::from_secs(30), &mut seen);
    std::thread::sleep(Duration::from_millis(300));
    assert!(child.try_wait().unwrap().is_none(), "exited: {seen:?}");
    let st = interrupt(&mut child);
    assert_eq!(st.code(), Some(0));
    assert!(!h.path().join(".config/neil").exists());
}

#[test]
fn headless_broken_config_safe_mode() {
    let h = Home::new();
    h.write_config("[global]\nmax_sessions = 3\n");
    let mut child = h.spawn_app();
    let rx = stderr_lines(&mut child);
    let mut seen = vec![];
    wait_for(&rx, "safe mode", Duration::from_secs(30), &mut seen);
    let loc = format!("{}:2:1:", h.user_config().display());
    assert!(seen.iter().any(|l| l.contains(&loc)), "{seen:?}");
    std::thread::sleep(Duration::from_millis(300));
    assert!(child.try_wait().unwrap().is_none(), "exited: {seen:?}");
    // fix the file: safe mode ends without a restart
    h.write_config("[global]\nmax_concurrent_sessions = 3\n");
    wait_for(
        &rx,
        "config ok, leaving safe mode",
        Duration::from_secs(2) + Duration::from_millis(1500),
        &mut seen,
    );
    assert!(child.try_wait().unwrap().is_none(), "exited: {seen:?}");
    let st = interrupt(&mut child);
    assert_eq!(st.code(), Some(0), "{seen:?}");
}
