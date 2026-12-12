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
    let mut open = 0;
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim_start();
        if t.starts_with("missing") || t.starts_with("broken") {
            open += 1;
            assert!(
                lines
                    .get(i + 1)
                    .is_some_and(|n| n.trim_start().starts_with("fix:")),
                "no fix line after {l:?} in {text}"
            );
        }
    }
    assert!(open >= 1, "{text}");
    assert!(text.contains("agent.claude"), "{text}");
}

/// Item ids of the setup checklist in `doctor --json`.
fn setup_ids(e: &Env) -> (Option<i32>, Vec<(String, String)>) {
    let o = e.neil(&["doctor", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    let ids = v
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "setup")
        .map(|c| {
            (
                c["id"].as_str().unwrap().to_string(),
                c["state"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    (o.status.code(), ids)
}

fn state_of(ids: &[(String, String)], id: &str) -> String {
    ids.iter()
        .find(|(i, _)| i == id)
        .unwrap_or_else(|| panic!("{id} in {ids:?}"))
        .1
        .clone()
}

#[test]
fn doctor_empty_partial_complete_list_same_items() {
    let e = Env::new(true);
    let (code, empty) = setup_ids(&e);
    assert_eq!(code, Some(0));
    assert_eq!(state_of(&empty, "config.file"), "done");
    assert_eq!(state_of(&empty, "agent.claude"), "done");
    e.write_cfg("[notify]\nenabled = false\n");
    let (code, partial) = setup_ids(&e);
    assert_eq!(code, Some(0));
    let ids = |v: &[(String, String)]| v.iter().map(|(i, _)| i.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&empty), ids(&partial));
    e.write_cfg("# mine\n[global]\nmax_concurrent_sessions = 7\n\n[notify]\nenabled = false\n");
    let (code, complete) = setup_ids(&e);
    assert_eq!(code, Some(0));
    assert_eq!(ids(&empty), ids(&complete));
    let o = e.neil(&["doctor"]);
    let t = out(&o);
    for id in ids(&empty) {
        assert!(t.contains(&id), "{id} missing from {t}");
    }
    assert!(t.contains("Config\n") && t.contains("Agents\n"), "{t}");
}

#[test]
fn doctor_invalid_config_lists_repairs() {
    let e = Env::new(true);
    e.write_cfg("[global]\nbogus_key = 1\n\n[profiles.x]\nnotify = [\"slack\"]\n");
    let (code, ids) = setup_ids(&e);
    assert_eq!(code, Some(1));
    assert_eq!(state_of(&ids, "config.parse"), "broken");
    let o = e.neil(&["doctor"]);
    assert_eq!(o.status.code(), Some(1));
    let t = out(&o);
    assert!(t.contains("broken"), "{t}");
    assert!(t.contains("neil init fixes this"), "{t}");
    assert!(t.contains("remove global.bogus_key"), "{t}");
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
            "config",
            "files",
            "claude",
            "login",
            "git",
            "gh",
            "data_dir",
            "keychain",
            "notify",
            "opencode",
            "detection"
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
        assert!(
            ["ok", "warn", "fail", "skip"].contains(&c["status"].as_str().unwrap_or("?")),
            "{c}"
        );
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

/// Started like a Finder/Dock app (no terminal, PATH=/usr/bin:/bin:/usr/sbin:/sbin): Neil
/// takes the login shell's PATH, so it finds the `claude` the user's shell finds.
#[test]
fn gui_launch_imports_the_login_shell_path() {
    let e = Env::new(true);
    let shell = e.home.path().join("loginshell");
    std::fs::write(
        &shell,
        format!(
            "#!/bin/sh\n[ \"$1\" = -ilc ] || exit 9\necho 'rc noise'\necho x >> {}/shell-runs\nPATH={}:$PATH\neval \"$2\"\n",
            e.home.path().display(),
            e.bin.display()
        ),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let run = |shell: &Path| {
        Command::cargo_bin("neil")
            .unwrap()
            .args(["doctor", "--json"])
            .current_dir(e.home.path())
            .env("HOME", e.home.path())
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("SHELL", shell)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("NEIL_CONFIG")
            .env_remove("NEIL_PROFILE")
            .env_remove("NEIL_LOGIN_PATH_IMPORTED")
            .env_remove("NEIL_LOGIN_PATH_CACHED")
            .env_remove("XDG_CACHE_HOME")
            .write_stdin("")
            .output()
            .unwrap()
    };
    let claude = |o: &std::process::Output| -> serde_json::Value {
        let v: serde_json::Value = serde_json::from_str(&out(o)).unwrap();
        v.as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == "claude")
            .cloned()
            .unwrap()
    };
    let o = run(&shell);
    let c = claude(&o);
    assert_eq!(c["status"], "ok", "{c}\n{}", err(&o));
    let want = e.bin.join("claude").display().to_string();
    assert!(c["detail"].as_str().unwrap().contains(&want), "{c}");
    // PLAN 6.4: a warm start takes the PATH from the cache and runs no shell.
    let c = claude(&run(&shell));
    assert_eq!(c["status"], "ok", "{c}");
    let runs = std::fs::read_to_string(e.home.path().join("shell-runs")).unwrap();
    assert_eq!(runs.lines().count(), 1, "the second start ran the shell");
    let cache: Vec<_> = std::fs::read_dir(e.home.path().join(".cache/neil"))
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|f| {
            f.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("login-path-")
        })
        .collect();
    assert_eq!(cache.len(), 1, "{cache:?}");
    let text = std::fs::read_to_string(&cache[0]).unwrap();
    assert!(
        text.starts_with(&e.bin.display().to_string()) && !text.contains('\n'),
        "{text}"
    );
    // A shell that prints no PATH changes nothing.
    let broken = e.home.path().join("broken");
    fake(e.home.path(), "broken", "exit 1");
    let c = claude(&run(&broken));
    assert_ne!(c["status"], "ok", "{c}");
}

#[test]
fn unknown_notify_channel_warns_but_config_loads() {
    let e = Env::new(true);
    e.write_cfg("[profiles.work]\nnotify = [\"pager\"]\n");
    let o = e.neil(&["doctor"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", out(&o), err(&o));
    let t = out(&o);
    assert!(t.contains("config.warnings"), "{t}");
    assert!(t.contains("unknown notification channel"), "{t}");
    let o = e.neil(&["config", "check"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", out(&o), err(&o));
    assert!(
        err(&o).contains("warning:") && err(&o).contains("pager"),
        "{}",
        err(&o)
    );
}

#[test]
fn config_schema_json_lists_notify_sound() {
    let e = Env::new(true);
    let o = e.neil(&["config", "schema", "--format", "json"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert!(
        v["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["path"] == "notify.sound")
    );
    let md = out(&e.neil(&["config", "schema"]));
    assert!(md.contains("`notify.sound`"));
}

#[test]
fn config_prompt_item_is_scoped() {
    let e = Env::new(true);
    e.write_cfg("[notify]\nsound = false\n");
    let o = e.neil(&["config", "prompt", "--item", "notifications"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let t = out(&o);
    assert!(t.contains("notify.sound"), "{t}");
    assert!(!t.contains("surface."), "{t}");
    assert!(t.contains(&e.cfg().display().to_string()), "{t}");
    assert!(t.contains("neil secret set"));
}

#[test]
fn config_prompt_unknown_item_exits_2() {
    let e = Env::new(true);
    let o = e.neil(&["config", "prompt", "--item", "notificatons"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("notifications"), "{}", err(&o));
}

#[test]
fn config_prompt_redacts_token_in_prompts_base() {
    let e = Env::new(true);
    let tok = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    e.write_cfg(&format!("[prompts]\nbase = \"use {tok} please\"\n"));
    let o = e.neil(&["config", "prompt", "--item", "prompts"]);
    let t = out(&o);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert!(t.contains("prompts.base"), "{t}");
    assert!(!t.contains(tok), "{t}");
}

#[test]
fn doctor_warns_about_ignored_repo_files() {
    let e = Env::new(true);
    e.write_cfg("");
    let repo = e.home.path().join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(repo.join(".neil/workflows")).unwrap();
    std::fs::write(repo.join(".neil/workflows/w.toml"), "name = \"w\"\n").unwrap();
    std::fs::write(repo.join(".neil/subscriptions.toml"), "").unwrap();
    std::fs::write(
        repo.join("neil.toml"),
        "[[attention]]\nname = \"a\"\nwhen = \"true\"\n[notify]\nenabled = false\n",
    )
    .unwrap();
    let o = Command::cargo_bin("neil")
        .unwrap()
        .args(["doctor"])
        .current_dir(&repo)
        .env("HOME", e.home.path())
        .env("PATH", &e.bin)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("NEIL_CONFIG")
        .env_remove("NEIL_PROFILE")
        .write_stdin("")
        .output()
        .unwrap();
    let t = format!("{}{}", out(&o), err(&o));
    assert!(t.contains("local"), "{t}");
    assert!(t.contains("ignored attention, notify"), "{t}");
    assert!(t.contains("w.toml") && t.contains("copy to"), "{t}");
    assert!(t.contains("may not add subscriptions"), "{t}");
}

/// PLAN 6.1: with the probe's switch every start step reports its time; without it, nothing.
#[test]
fn perf_switch_prints_start_spans() {
    let e = Env::new(true);
    let run = |perf: bool| {
        let mut c = Command::cargo_bin("neil").unwrap();
        c.args(["config", "check"])
            .current_dir(e.home.path())
            .env("HOME", e.home.path())
            .env("PATH", &e.bin)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("NEIL_CONFIG")
            .env_remove("NEIL_PERF");
        if perf {
            c.env("NEIL_PERF", "1");
        }
        err(&c.write_stdin("").output().unwrap())
    };
    let t = run(true);
    let spans: Vec<&str> = t
        .lines()
        .filter_map(|l| l.strip_prefix("neil-perf span "))
        .map(|l| l.split(' ').next().unwrap())
        .collect();
    assert_eq!(spans, ["exec", "login-path", "runtime", "config"], "{t}");
    for l in t.lines().filter(|l| l.starts_with("neil-perf span ")) {
        let f: Vec<&str> = l.split(' ').collect();
        assert!(f.len() == 6 && f[4] == "at", "{l}");
        assert!(
            f[3].parse::<f64>().is_ok() && f[5].parse::<f64>().is_ok(),
            "{l}"
        );
    }
    assert!(
        !run(false).contains("neil-perf"),
        "silent without the switch"
    );
}

#[test]
fn doctor_lists_configured_agents_only() {
    let e = Env::new(true);
    fake(&e.bin, "codex", "echo codex");
    e.write_cfg("[[agent]]\nname = \"codex\"\n\n[[agent]]\nname = \"aider\"\n");
    let o = e.neil(&["doctor"]);
    let text = out(&o);
    assert!(text.contains("agent codex:"), "{text}");
    assert!(text.contains("agent aider: aider not found"), "{text}");
    assert!(!text.contains("agent gemini"), "{text}");
}

#[test]
fn doctor_lists_a_profiles_agent_bin() {
    let e = Env::new(true);
    fake(&e.bin, "codex", "echo codex");
    e.write_cfg(
        "[[agent]]\nname = \"codex\"\n\n[profiles.work]\n[profiles.work.agent_bin]\ncodex = \"/nonexistent/codex\"\n",
    );
    let text = out(&e.neil(&["doctor"]));
    assert!(text.contains("agent codex:"), "{text}");
    assert!(
        text.contains("agent codex (profile work): /nonexistent/codex not found"),
        "{text}"
    );
}
