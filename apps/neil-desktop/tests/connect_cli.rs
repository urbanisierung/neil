#![cfg(unix)]
//! `neil connect` end to end in a temp HOME (no keychain, no network except a loopback mock).
use assert_cmd::Command;
use std::path::{Path, PathBuf};

const TOKEN: &str = "xoxp-1111111111-2222222222-connect-test-token";
const BOT: &str = "xoxb-1111111111-2222222222-connect-bot-token";

struct Env {
    home: tempfile::TempDir,
    bin: PathBuf,
}

impl Env {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join("fakebin");
        std::fs::create_dir_all(&bin).unwrap();
        fake(&bin, "claude", "echo '2.0.0 (Claude Code)'");
        Self { home, bin }
    }
    fn cfg(&self) -> PathBuf {
        self.home.path().join(".config/neil/neil.toml")
    }
    fn write_cfg(&self, text: &str) {
        std::fs::create_dir_all(self.cfg().parent().unwrap()).unwrap();
        std::fs::write(self.cfg(), text).unwrap();
    }
    fn read_cfg(&self) -> String {
        std::fs::read_to_string(self.cfg()).unwrap_or_default()
    }
    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::cargo_bin("neil").unwrap();
        c.args(["connect"])
            .args(args)
            .current_dir(self.home.path())
            .env("HOME", self.home.path())
            .env("PATH", &self.bin)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("NEIL_CONFIG")
            .env_remove("NEIL_PROFILE")
            .env_remove("NEIL_TOOLS_FILE")
            .env_remove("NEIL_ANU_FILE")
            .env_remove("NEIL_SECRET_SLACK_USER")
            .env_remove("SLACK_USER_TOKEN")
            .env_remove("SLACK_TOKEN")
            .env_remove("NEIL_SLACK_API_BASE")
            .env_remove("CLAUDE_CONFIG_DIR");
        c
    }
    fn run(&self, args: &[&str]) -> std::process::Output {
        self.cmd(args).write_stdin("").output().unwrap()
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
fn both(o: &std::process::Output) -> String {
    format!("{}{}", out(o), err(o))
}

fn json(o: &std::process::Output) -> serde_json::Value {
    serde_json::from_str(&out(o)).unwrap_or_else(|e| panic!("{e}: {}", both(o)))
}

const SLACK_READY: &str = "[bridges.slack_threads]\nenabled = true\nclaude_user_id = \"UCLAUDE\"\nchannels = [\"C0DEV\"]\ncredential = \"env:MY_SLACK_TOKEN\"\n";

#[test]
fn table_lists_every_integration() {
    let e = Env::new();
    let o = e.run(&[]);
    assert_eq!(o.status.code(), Some(0), "{}", both(&o));
    let t = out(&o);
    assert!(t.contains("need you") && t.contains("connected"), "{t}");
    for id in [
        "claude",
        "github",
        "slack-threads",
        "slack",
        "notify",
        "anu",
        "narro",
        "tools",
        "web",
        "plugins",
        "workflows",
        "backup",
        "update",
    ] {
        assert!(
            t.lines().any(|l| l.split_whitespace().any(|w| w == id)),
            "{id}: {t}"
        );
    }
    // gh is not on PATH and no source is configured: off, not a problem.
    assert!(
        t.lines()
            .any(|l| l.starts_with("off") && l.contains("github")),
        "{t}"
    );
}

#[test]
fn json_shape() {
    let e = Env::new();
    let o = e.run(&["--json"]);
    assert_eq!(o.status.code(), Some(0), "{}", both(&o));
    let v = json(&o);
    let a = v.as_array().unwrap();
    assert_eq!(a.len(), 13);
    assert_eq!(a[0]["id"], "claude");
    assert_eq!(a[0]["status"], "connected");
    for r in a {
        for k in ["id", "name", "status", "summary", "facts", "problems"] {
            assert!(r.get(k).is_some(), "{k} missing in {r}");
        }
        assert!(
            ["connected", "needs_setup", "error", "off", "unavailable"]
                .contains(&r["status"].as_str().unwrap())
        );
    }
    let slack = a.iter().find(|r| r["id"] == "slack").unwrap();
    assert_eq!(slack["status"], "unavailable");
    // One integration by alias.
    let o = e.run(&["gh", "--json"]);
    assert_eq!(json(&o)["id"], "github");
}

#[test]
fn unknown_name_exit_2() {
    let e = Env::new();
    let o = e.run(&["fax-machine"]);
    assert_eq!(o.status.code(), Some(2), "{}", both(&o));
    assert!(err(&o).contains("unknown integration"), "{}", err(&o));
}

#[test]
fn needs_setup_not_interactive_exit_3_lists_flags() {
    let e = Env::new();
    e.write_cfg("[bridges.slack_threads]\nenabled = true\n");
    let o = e.run(&["slack-threads"]);
    assert_eq!(o.status.code(), Some(3), "{}", both(&o));
    let t = err(&o);
    assert!(t.contains("--set claude_user_id="), "{t}");
    assert!(t.contains("--set channels="), "{t}");
    // No keychain in this build: the token comes from an env var named by `credential`.
    assert!(t.contains("credential=env:NEIL_SECRET_SLACK_USER"), "{t}");
    assert!(out(&o).contains("needs setup"), "{}", out(&o));
}

#[test]
fn set_writes_config_with_backup_and_turns_on() {
    let e = Env::new();
    fake(&e.bin, "narro", "echo 'narro 0.16.3'");
    e.write_cfg("# mine\n[global]\nmax_concurrent_sessions = 3\n");
    let o = e.run(&["browser", "--set", "allowed_hosts=localhost, example.com"]);
    assert_eq!(o.status.code(), Some(0), "{}", both(&o));
    let c = e.read_cfg();
    assert!(c.contains("# mine"), "comments kept: {c}");
    assert!(c.contains("max_concurrent_sessions = 3"), "{c}");
    assert!(c.contains("[integrations.narro]"), "{c}");
    assert!(c.contains("enabled = true"), "{c}");
    assert!(c.contains("\"example.com\""), "{c}");
    let bak = e.cfg().with_file_name("neil.toml.bak");
    assert!(bak.exists(), "a .bak copy is kept");
    assert!(out(&o).contains("connected"), "{}", out(&o));

    // A wrong key or value is refused (exit 2) and nothing changes.
    let before = e.read_cfg();
    let o = e.run(&["narro", "--set", "token=abc"]);
    assert_eq!(o.status.code(), Some(2), "{}", both(&o));
    let o = e.run(&["web", "--set", "port=99999"]);
    assert_eq!(o.status.code(), Some(2), "{}", both(&o));
    assert_eq!(e.read_cfg(), before);
}

#[test]
fn set_creates_a_new_config() {
    let e = Env::new();
    let o = e.run(&["web", "--set", "port=7400"]);
    assert_eq!(o.status.code(), Some(0), "{}", both(&o));
    let c = e.read_cfg();
    assert!(
        c.contains("[surface.web]") && c.contains("port = 7400"),
        "{c}"
    );
    assert!(c.contains("enabled = true"), "{c}");
    let v = json(&e.run(&["web", "--json"]));
    assert_eq!(v["status"], "connected");
    assert!(v["summary"].as_str().unwrap().contains("7400"));
}

#[test]
fn off_and_on_keep_settings() {
    let e = Env::new();
    fake(&e.bin, "narro", "echo 'narro 0.16.3'");
    e.write_cfg("[integrations.narro]\nenabled = true\nallowed_hosts = [\"localhost\"]\n");
    assert_eq!(json(&e.run(&["narro", "--json"]))["status"], "connected");
    let o = e.run(&["narro", "--off"]);
    assert_eq!(o.status.code(), Some(0), "{}", both(&o));
    let c = e.read_cfg();
    assert!(
        c.contains("enabled = false") && c.contains("localhost"),
        "{c}"
    );
    assert_eq!(json(&e.run(&["narro", "--json"]))["status"], "off");
    let o = e.run(&["narro", "--on"]);
    assert_eq!(o.status.code(), Some(0), "{}", both(&o));
    assert_eq!(json(&e.run(&["narro", "--json"]))["status"], "connected");

    // Backups: off is interval 0, on is daily; the folder setting stays.
    e.run(&["backup", "--set", "dir=~/bk"]);
    let o = e.run(&["backup", "--on"]);
    assert_eq!(o.status.code(), Some(0), "{}", both(&o));
    assert!(e.read_cfg().contains("interval_secs = 86400"));
    e.run(&["backup", "--off"]);
    let c = e.read_cfg();
    assert!(c.contains("interval_secs = 0") && c.contains("~/bk"), "{c}");

    // Something without a switch says so.
    let o = e.run(&["claude", "--off"]);
    assert_eq!(o.status.code(), Some(2), "{}", both(&o));
}

#[test]
fn env_token_detected_never_printed() {
    let e = Env::new();
    e.write_cfg(SLACK_READY);
    let o = e
        .cmd(&["slack-threads", "--json"])
        .env("MY_SLACK_TOKEN", TOKEN)
        .output()
        .unwrap();
    let v = json(&o);
    assert_eq!(v["status"], "connected", "{v}");
    let facts = v["facts"].to_string();
    assert!(facts.contains("environment MY_SLACK_TOKEN"), "{facts}");
    assert!(!both(&o).contains(TOKEN));

    // A token in a variable Neil does not read is offered, with the exact fix.
    e.write_cfg("[bridges.slack_threads]\nenabled = true\nclaude_user_id = \"UCLAUDE\"\nchannels = [\"C0DEV\"]\n");
    let o = e
        .cmd(&["slack-threads"])
        .env("SLACK_USER_TOKEN", TOKEN)
        .write_stdin("")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(3), "{}", both(&o));
    let t = both(&o);
    assert!(
        t.contains("neil connect slack-threads --set credential=env:SLACK_USER_TOKEN"),
        "{t}"
    );
    assert!(!t.contains(TOKEN));
}

#[test]
fn bot_token_refused_and_nothing_written() {
    let e = Env::new();
    let o = e
        .cmd(&[
            "slack-threads",
            "--token-stdin",
            "--set",
            "claude_user_id=UCLAUDE",
        ])
        .write_stdin(format!("{BOT}\n"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2), "{}", both(&o));
    let t = both(&o);
    assert!(t.contains("bot token") && t.contains("xoxp-"), "{t}");
    assert!(!t.contains(BOT));
    assert!(!e.cfg().exists(), "nothing written");
}

#[test]
fn token_stdin_without_keychain_names_the_variable() {
    let e = Env::new();
    let o = e
        .cmd(&["slack-threads", "--token-stdin"])
        .write_stdin(format!("{TOKEN}\n"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2), "{}", both(&o));
    let t = both(&o);
    assert!(t.contains("NEIL_SECRET_SLACK_USER"), "{t}");
    assert!(!t.contains(TOKEN));
    let o = e.run(&["slack-threads", "--forget"]);
    assert_eq!(o.status.code(), Some(2), "{}", both(&o));
}

#[test]
fn anu_identity_via_set() {
    let e = Env::new();
    let anu = e.home.path().join("anu.toml");
    let o = e
        .cmd(&[
            "anu",
            "--set",
            "identity=octo",
            "--set",
            "handle=github:octocat",
        ])
        .env("NEIL_ANU_FILE", &anu)
        .write_stdin("")
        .output()
        .unwrap();
    // Registered, but no key yet (and no keychain): needs setup.
    assert_eq!(o.status.code(), Some(3), "{}", both(&o));
    assert!(std::fs::read_to_string(&anu).unwrap().contains("octo"));
    let o = e
        .cmd(&["anu", "--json"])
        .env("NEIL_ANU_FILE", &anu)
        .env("NEIL_SECRET_ANU_OCTO", "anu_key_123")
        .output()
        .unwrap();
    let v = json(&o);
    assert_eq!(v["status"], "connected", "{v}");
    assert!(!out(&o).contains("anu_key_123"));
}

#[test]
fn tools_from_registry() {
    let e = Env::new();
    let tools = e.home.path().join("tools.toml");
    std::fs::write(
        &tools,
        "[[tool]]\nname = \"kc\"\nbin = \"kubectl\"\npurpose = \"k8s\"\n[[tool.env]]\nname = \"KUBE_TOKEN\"\nfrom = \"keychain:kube\"\n",
    )
    .unwrap();
    let v = json(
        &e.cmd(&["tools", "--json"])
            .env("NEIL_TOOLS_FILE", &tools)
            .output()
            .unwrap(),
    );
    assert_eq!(v["status"], "error", "kubectl is missing: {v}");
    fake(&e.bin, "kubectl", "echo v1");
    let v = json(
        &e.cmd(&["tools", "--json"])
            .env("NEIL_TOOLS_FILE", &tools)
            .output()
            .unwrap(),
    );
    assert_eq!(v["status"], "needs_setup", "{v}");
    assert_eq!(v["problems"][0]["fix"]["value"], "neil connect tools kc");
}

#[test]
fn github_yes_adds_the_source_when_signed_in() {
    let e = Env::new();
    fake(&e.bin, "gh", "echo 'gh: not logged in' >&2; exit 1");
    let o = e.run(&["gh", "--yes"]);
    assert_eq!(o.status.code(), Some(3), "{}", both(&o));
    assert!(out(&o).contains("gh auth login --web"), "{}", out(&o));
    assert!(!e.cfg().exists());

    fake(
        &e.bin,
        "gh",
        "echo 'github.com'; echo '  ✓ Logged in to github.com account octo (keyring)'",
    );
    let o = e.run(&["github", "--yes"]);
    assert_eq!(o.status.code(), Some(0), "{}", both(&o));
    let c = e.read_cfg();
    assert!(
        c.contains("[[source]]") && c.contains("kind = \"github_pr\""),
        "{c}"
    );
    let v = json(&e.run(&["github", "--json"]));
    assert_eq!(v["status"], "connected");
    assert!(v["summary"].as_str().unwrap().contains("octo"), "{v}");
    // Idempotent.
    e.run(&["github", "--yes"]);
    assert_eq!(e.read_cfg().matches("[[source]]").count(), 1);
}

#[test]
fn invalid_config_exit_2() {
    let e = Env::new();
    e.write_cfg("[global]\nmax_sessions = 3\n");
    let o = e.run(&["narro"]);
    assert_eq!(o.status.code(), Some(2), "{}", both(&o));
}

#[cfg(feature = "web")]
mod slack_mock {
    use super::*;
    use axum::{Json, Router, http::HeaderMap, routing::get};
    use serde_json::json;

    fn mock() -> String {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let app = Router::new().route(
                    "/auth.test",
                    get(|h: HeaderMap| async move {
                        let ok = h
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .is_some_and(|v| v == format!("Bearer {TOKEN}"));
                        if ok {
                            Json(json!({"ok": true, "user_id": "UME", "user": "me",
                                "team": "Acme", "url": "https://acme.slack.com/"}))
                        } else {
                            Json(json!({"ok": false, "error": "invalid_auth"}))
                        }
                    }),
                );
                let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                tx.send(l.local_addr().unwrap()).unwrap();
                axum::serve(l, app).await.unwrap();
            });
        });
        format!("http://{}", rx.recv().unwrap())
    }

    #[test]
    fn slack_test_uses_auth_test() {
        let e = Env::new();
        e.write_cfg(SLACK_READY);
        let base = mock();
        let o = e
            .cmd(&["slack-threads", "--test"])
            .env("NEIL_SLACK_API_BASE", &base)
            .env("MY_SLACK_TOKEN", TOKEN)
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(0), "{}", both(&o));
        let t = out(&o);
        assert!(t.contains("connected as me (UME) in Acme"), "{t}");
        assert!(t.contains("acme.slack.com"), "{t}");
        assert!(!both(&o).contains(TOKEN));

        let o = e
            .cmd(&["slack-threads", "--test"])
            .env("NEIL_SLACK_API_BASE", &base)
            .env("MY_SLACK_TOKEN", "xoxp-0000000000-wrong-token-value")
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(1), "{}", both(&o));
        assert!(out(&o).contains("invalid_auth"), "{}", out(&o));
    }
}
