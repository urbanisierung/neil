#![cfg(unix)]
//! `neil connect` end to end in a temp HOME (no keychain, no network except a loopback mock).
use assert_cmd::Command;
use std::path::{Path, PathBuf};

const KEY: &str = "anu_key_1111111111_connect_test";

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

/// A fake `claude` that answers `mcp list` with `list` and everything else with a version.
fn claude_with_mcp(e: &Env, list: &str) {
    // Shell builtins only: the tests run with a PATH that holds just the fake programs.
    let echo: String = list
        .lines()
        .map(|l| format!("echo '{}'; ", l.replace('\'', "")))
        .collect();
    fake(
        &e.bin,
        "claude",
        &format!("case \"$1\" in mcp) {echo};; *) echo '2.0.0 (Claude Code)';; esac"),
    );
}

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
    assert_eq!(a.len(), 12);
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
    fake(&e.bin, "narro", "echo 'narro 0.16.3'");
    e.write_cfg("[integrations.narro]\nenabled = true\n");
    let o = e.run(&["narro"]);
    assert_eq!(o.status.code(), Some(3), "{}", both(&o));
    let t = err(&o);
    assert!(t.contains("--set allowed_hosts="), "{t}");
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
fn slack_is_found_through_claude_and_read_only() {
    let e = Env::new();
    claude_with_mcp(
        &e,
        "Checking MCP server health...\nclaude.ai Slack: https://mcp.slack.com/mcp - ✓ Connected",
    );
    let v = json(&e.run(&["slack", "--json"]));
    assert_eq!(v["status"], "connected", "{v}");
    assert_eq!(v["summary"], "via Claude (claude.ai Slack)");
    let o = e.run(&["slack"]);
    assert_eq!(o.status.code(), Some(0), "{}", both(&o));
    assert!(
        out(&o).contains("via Claude (claude.ai Slack)"),
        "{}",
        out(&o)
    );
    assert!(out(&o).contains("agent sessions can use it"), "{}", out(&o));
    assert!(out(&o).contains("Slack — via Claude"), "{}", out(&o));
    let o = e.run(&["slack", "--test"]);
    assert_eq!(o.status.code(), Some(0), "{}", both(&o));
    // Nothing to set, store, forget or switch: refused, nothing written.
    for args in [
        vec!["slack", "--set", "channel=C1"],
        vec!["slack", "--off"],
        vec!["slack", "--forget"],
    ] {
        let o = e.run(&args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", both(&o));
    }
    let o = e
        .cmd(&["slack", "--token-stdin"])
        .write_stdin("whatever\n")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2), "{}", both(&o));
    assert!(!e.cfg().exists(), "nothing written");
    // The old name still works as an alias.
    assert_eq!(json(&e.run(&["slack-threads", "--json"]))["id"], "slack");
}

#[test]
fn slack_is_found_in_a_project_mcp_file_without_claude_output() {
    let e = Env::new();
    std::fs::write(
        e.home.path().join(".mcp.json"),
        r#"{"mcpServers":{"team-slack":{"type":"http","url":"https://mcp.slack.com/mcp"}}}"#,
    )
    .unwrap();
    let v = json(&e.run(&["slack", "--json"]));
    // Only in a file: Claude did not say it connects, so it is not reported connected.
    assert_eq!(v["status"], "needs_setup", "{v}");
    assert_eq!(v["summary"], "via Claude (team-slack), not checked");
    assert!(v["facts"].to_string().contains(".mcp.json"), "{v}");
}

#[test]
fn slack_needing_sign_in_or_missing() {
    let e = Env::new();
    claude_with_mcp(
        &e,
        "slack: https://mcp.slack.com/mcp - ! Needs authentication",
    );
    let o = e.run(&["slack"]);
    assert_eq!(o.status.code(), Some(3), "{}", both(&o));
    assert!(both(&o).contains("signing in"), "{}", both(&o));
    // No Slack server anywhere: disabled for now, with the one line on how to add it.
    claude_with_mcp(&e, "github: https://x.example/mcp - ✓ Connected");
    let o = e.run(&["slack"]);
    assert_eq!(o.status.code(), Some(0), "{}", both(&o));
    let t = out(&o);
    assert!(t.contains("disabled for now"), "{t}");
    assert!(t.contains("Add a Slack connector in Claude"), "{t}");
}

#[test]
fn anu_secret_shape_is_checked_and_no_keychain_names_the_variable() {
    let e = Env::new();
    let anu = e.home.path().join("anu.toml");
    let run = |key: &str| {
        e.cmd(&["anu", "--set", "identity=octo", "--token-stdin"])
            .env("NEIL_ANU_FILE", &anu)
            .write_stdin(format!("{key}\n"))
            .output()
            .unwrap()
    };
    let o = run("two words");
    assert_eq!(o.status.code(), Some(2), "{}", both(&o));
    assert!(!both(&o).contains("two words"));
    let o = run(KEY);
    assert_eq!(o.status.code(), Some(2), "{}", both(&o));
    let t = both(&o);
    assert!(t.contains("NEIL_SECRET_ANU_OCTO"), "{t}");
    assert!(!t.contains(KEY));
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
fn tools_added_by_connect_equal_neil_tools_add() {
    // The hub's "Add a tool" saves through `neil connect tools --set …`, which must give the
    // same registry entry as `neil tools add` with the same flags.
    let e = Env::new();
    let a = e.home.path().join("a.toml");
    let b = e.home.path().join("b.toml");
    let o = Command::cargo_bin("neil")
        .unwrap()
        .args([
            "tools",
            "--file",
            a.to_str().unwrap(),
            "add",
            "kctl",
            "--bin",
            "kubectl",
            "--purpose",
            "Inspect the cluster",
            "--allow",
            "get **",
            "--allow",
            "describe **",
            "--env",
            "KUBE_TOKEN=keychain:kube",
            "--pass-env",
            "KUBECONFIG",
            "--test",
            "version",
        ])
        .env("HOME", e.home.path())
        .env("PATH", &e.bin)
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", both(&o));
    let o = e
        .cmd(&[
            "tools",
            "--set",
            "name=kctl",
            "--set",
            "bin=kubectl",
            "--set",
            "purpose=Inspect the cluster",
            "--set",
            "allow=get **, describe **",
            "--set",
            "env=KUBE_TOKEN=keychain:kube",
            "--set",
            "pass_env=KUBECONFIG",
            "--set",
            "test=version",
        ])
        .env("NEIL_TOOLS_FILE", &b)
        .write_stdin("")
        .output()
        .unwrap();
    assert!(
        out(&o).contains("registered kctl") && out(&o).contains("neil connect tools kctl"),
        "{}",
        both(&o)
    );
    assert_eq!(
        std::fs::read_to_string(&a).unwrap(),
        std::fs::read_to_string(&b).unwrap()
    );
    // Missing required steps and bad values are refused, nothing is written.
    let c = e.home.path().join("c.toml");
    for args in [
        vec!["tools", "--set", "name=x", "--set", "bin=y"],
        vec![
            "tools",
            "--set",
            "name=Bad Name",
            "--set",
            "bin=y",
            "--set",
            "purpose=p",
        ],
        vec!["tools", "--set", "nope=1"],
    ] {
        let o = e
            .cmd(&args)
            .env("NEIL_TOOLS_FILE", &c)
            .write_stdin("")
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", both(&o));
    }
    assert!(!c.exists());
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

/// The Claude test checks the login too (`claude auth status`), not only `--version`.
#[test]
fn claude_test_checks_the_login() {
    let e = Env::new();
    fake(
        &e.bin,
        "claude",
        "case \"$1\" in auth) echo '{\"loggedIn\": false}'; exit 1;; *) echo '2.0.0 (Claude Code)';; esac",
    );
    let o = e.run(&["claude", "--test"]);
    assert_eq!(o.status.code(), Some(1), "{}", both(&o));
    assert!(both(&o).contains("claude auth login"), "{}", both(&o));
    let o = e.run(&["claude", "--json"]);
    let v = json(&o);
    assert_eq!(v["status"], "needs_setup", "{v}");
    fake(
        &e.bin,
        "claude",
        "case \"$1\" in auth) echo '{\"loggedIn\": true, \"authMethod\": \"claude.ai\"}';; *) echo '2.0.0 (Claude Code)';; esac",
    );
    let o = e.run(&["claude", "--test"]);
    assert_eq!(o.status.code(), Some(0), "{}", both(&o));
    assert!(both(&o).contains("signed in"), "{}", both(&o));
    let v = json(&e.run(&["claude", "--json"]));
    assert_eq!(v["status"], "connected", "{v}");
}

/// A server added with `claude mcp add` in a project lives under
/// `projects["<dir>"].mcpServers` of `.claude.json`; Neil reads every project inside its
/// work folders from that file. It never runs `claude mcp list` inside a work folder
/// (SA-11: a shared repository's own MCP config must not be started by a health check).
#[test]
fn slack_added_in_a_project_of_the_work_folders() {
    let e = Env::new();
    let src = e.home.path().join("src");
    let api = src.join("api");
    std::fs::create_dir_all(&api).unwrap();
    e.write_cfg(&format!(
        "[profiles.work]\nwork_dirs = [\"{}\"]\n",
        src.display()
    ));
    // A `claude mcp list` that answers only inside the work folder is never asked there.
    fake(
        &e.bin,
        "claude",
        &format!(
            "case \"$1\" in mcp) [ \"$PWD\" = '{}' ] && echo 'slack: https://mcp.slack.com/mcp (HTTP) - ✓ Connected';; *) echo '2.0.0 (Claude Code)';; esac",
            // getcwd() resolves symlinks (/var -> /private/var on macOS).
            src.canonicalize().unwrap().display()
        ),
    );
    let v = json(&e.run(&["slack", "--json"]));
    assert_ne!(v["status"], "connected", "{v}");
    // The project entry in ~/.claude.json still tells.
    fake(&e.bin, "claude", "echo '2.0.0 (Claude Code)'");
    std::fs::write(
        e.home.path().join(".claude.json"),
        format!(
            r#"{{"projects":{{"{}":{{"mcpServers":{{"team-slack":{{"type":"http","url":"https://mcp.slack.com/mcp"}}}}}}}}}}"#,
            api.display()
        ),
    )
    .unwrap();
    let v = json(&e.run(&["slack", "--json"]));
    assert_eq!(v["summary"], "via Claude (team-slack), not checked", "{v}");
}
