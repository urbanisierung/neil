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

fn err(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn yes_writes_valid_file() {
    let e = Env::new(true);
    let o = e.neil(&["init", "--yes"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert!(e.cfg().is_file());
    let c = e.neil(&["config", "check"]);
    assert_eq!(c.status.code(), Some(0), "{}", err(&c));
}

#[test]
fn yes_twice_exit_3() {
    let e = Env::new(true);
    assert_eq!(e.neil(&["init", "--yes"]).status.code(), Some(0));
    let before = std::fs::read(e.cfg()).unwrap();
    let o = e.neil(&["init", "--yes"]);
    assert_eq!(o.status.code(), Some(3));
    let s = err(&o);
    assert!(s.contains("--merge") && s.contains("--force"), "{s}");
    assert_eq!(std::fs::read(e.cfg()).unwrap(), before);
}

#[test]
fn merge_keeps_existing() {
    let e = Env::new(true);
    std::fs::create_dir_all(e.cfg().parent().unwrap()).unwrap();
    std::fs::write(
        e.cfg(),
        "# my note\n[global]\nmax_concurrent_sessions = 7 # mine\n",
    )
    .unwrap();
    let o = e.neil(&["init", "--yes", "--merge", "--no-notify", "--repo", "o/r"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let t = std::fs::read_to_string(e.cfg()).unwrap();
    assert!(t.contains("# my note") && t.contains("max_concurrent_sessions = 7 # mine"));
    assert!(t.contains("o/r") && t.contains("enabled = false"), "{t}");
    assert_eq!(e.neil(&["config", "check"]).status.code(), Some(0));
}

#[test]
fn force_keeps_bak() {
    let e = Env::new(true);
    std::fs::create_dir_all(e.cfg().parent().unwrap()).unwrap();
    std::fs::write(e.cfg(), "[global]\nmax_concurrent_sessions = 7\n").unwrap();
    let o = e.neil(&["init", "--yes", "--force"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let bak = e.cfg().with_file_name("neil.toml.bak");
    assert_eq!(
        std::fs::read_to_string(bak).unwrap(),
        "[global]\nmax_concurrent_sessions = 7\n"
    );
    assert!(
        !std::fs::read_to_string(e.cfg())
            .unwrap()
            .contains("max_concurrent_sessions")
    );
}

#[test]
fn print_writes_nothing() {
    let e = Env::new(true);
    let o = e.neil(&["init", "--print"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert!(!e.cfg().exists());
    let text = String::from_utf8(o.stdout).unwrap();
    let p = e.home.path().join("printed.toml");
    std::fs::write(&p, text).unwrap();
    assert_eq!(
        e.neil(&["config", "check", p.to_str().unwrap()])
            .status
            .code(),
        Some(0)
    );
}

#[test]
fn flags_override_detection() {
    let e = Env::new(true);
    let d = e.home.path().join("work");
    std::fs::create_dir_all(&d).unwrap();
    let o = e.neil(&[
        "init",
        "--print",
        "--location",
        "local",
        "--work-dir",
        d.to_str().unwrap(),
        "--repo",
        "o/r",
        "--no-notify",
    ]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let t = String::from_utf8(o.stdout).unwrap();
    assert!(t.contains("local"), "{t}");
    assert!(t.contains(d.to_str().unwrap()), "{t}");
    assert!(t.contains("o/r"), "{t}");
    assert!(t.contains("enabled = false"), "{t}");
}

#[test]
fn bad_flag_values_exit_2() {
    let e = Env::new(true);
    assert_eq!(
        e.neil(&["init", "--print", "--repo", "nope"]).status.code(),
        Some(2)
    );
    assert_eq!(
        e.neil(&["init", "--print", "--work-dir", "/no/such/dir"])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn no_tty_no_yes_exit_2() {
    let e = Env::new(true);
    let o = e.neil(&["init"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(
        err(&o).contains(
            "not a terminal: run `neil init --yes` (accept detected values) or pass flags"
        ),
        "{}",
        err(&o)
    );
    assert!(!e.cfg().exists());
}

#[test]
fn claude_missing_still_writes() {
    let e = Env::new(false);
    let o = e.neil(&["init", "--yes"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert!(err(&o).contains("Claude Code was not found"), "{}", err(&o));
    assert!(e.cfg().is_file());
}

#[test]
fn step_only() {
    let e = Env::new(true);
    let o = e.neil(&["init", "--step", "notify", "--yes", "--no-notify"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let t = std::fs::read_to_string(e.cfg()).unwrap();
    assert!(
        t.contains("[notify]") && t.contains("enabled = false"),
        "{t}"
    );
    assert!(
        !t.contains("work_dirs") && !t.contains("repos") && !t.contains("default_location"),
        "{t}"
    );
}

#[test]
fn unknown_step_exit_2() {
    let e = Env::new(true);
    assert_eq!(
        e.neil(&["init", "--step", "bogus", "--yes"]).status.code(),
        Some(2)
    );
}

#[test]
fn invalid_existing_config() {
    let e = Env::new(true);
    std::fs::create_dir_all(e.cfg().parent().unwrap()).unwrap();
    // A syntax error has no automatic repair.
    let broken = "[global\nmax_sessions = 1\n";
    std::fs::write(e.cfg(), broken).unwrap();
    for args in [&["init", "--yes"][..], &["init", "--yes", "--merge"][..]] {
        let o = e.neil(args);
        assert_eq!(o.status.code(), Some(2), "{}", err(&o));
        assert!(err(&o).contains("--force"), "{}", err(&o));
        assert_eq!(std::fs::read_to_string(e.cfg()).unwrap(), broken);
    }
    assert_eq!(e.neil(&["init", "--yes", "--force"]).status.code(), Some(0));
    assert_eq!(e.neil(&["config", "check"]).status.code(), Some(0));
}

#[test]
fn yes_repairs_invalid_file_keeping_comments() {
    let e = Env::new(true);
    std::fs::create_dir_all(e.cfg().parent().unwrap()).unwrap();
    std::fs::write(
        e.cfg(),
        "# my note\n[global]\nbogus_key = 1 # drop me\nmax_concurrent_sessions = 7 # mine\n\n[profiles.x]\nnotify = [\"slack\"]\n",
    )
    .unwrap();
    assert_eq!(e.neil(&["config", "check"]).status.code(), Some(2));
    let o = e.neil(&["init", "--yes"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let t = std::fs::read_to_string(e.cfg()).unwrap();
    assert!(t.contains("# my note"), "{t}");
    assert!(t.contains("max_concurrent_sessions = 7 # mine"), "{t}");
    assert!(!t.contains("bogus_key") && !t.contains("slack"), "{t}");
    assert!(e.cfg().with_extension("toml.bak").is_file());
    assert_eq!(e.neil(&["config", "check"]).status.code(), Some(0));
    assert_eq!(e.neil(&["doctor"]).status.code(), Some(0));
}

#[test]
fn resume_asks_nothing_when_complete() {
    let e = Env::new(true);
    assert_eq!(e.neil(&["init", "--yes"]).status.code(), Some(0));
    let before = std::fs::read(e.cfg()).unwrap();
    // No terminal and no flags: a complete setup needs no questions, so no terminal.
    let o = e.neil(&["init"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert!(
        String::from_utf8_lossy(&o.stdout).contains("nothing to ask"),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    assert_eq!(std::fs::read(e.cfg()).unwrap(), before);
}

#[test]
fn page_name_steps() {
    let e = Env::new(true);
    assert_eq!(
        e.neil(&["init", "--step", "config", "--yes"]).status.code(),
        Some(0)
    );
    assert!(!e.cfg().exists());
}

#[test]
fn saves_setup_state() {
    let e = Env::new(true);
    assert_eq!(e.neil(&["init", "--yes"]).status.code(), Some(0));
    let st = e.home.path().join(".local/share/neil/onboarding.toml");
    let t = std::fs::read_to_string(st).unwrap();
    assert!(t.contains("notify = \"done\""), "{t}");
}
