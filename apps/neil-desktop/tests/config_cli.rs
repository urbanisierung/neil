//! `neil config set|unset|add|rm|rename` (docs/design/hub-plan-3.md §4.5) on a temp HOME.
#![cfg(unix)]
use assert_cmd::Command;
use std::path::PathBuf;

struct Env {
    home: tempfile::TempDir,
}

impl Env {
    fn new() -> Self {
        Self {
            home: tempfile::tempdir().unwrap(),
        }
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
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("NEIL_CONFIG")
            .env_remove("NEIL_PROFILE")
            .write_stdin("")
            .output()
            .unwrap()
    }
    fn ok(&self, args: &[&str]) -> String {
        let o = self.neil(args);
        assert_eq!(o.status.code(), Some(0), "{args:?}: {}", err(&o));
        String::from_utf8_lossy(&o.stdout).into_owned()
    }
    fn text(&self) -> String {
        std::fs::read_to_string(self.cfg()).unwrap()
    }
}

fn err(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn add_rename_rm_environments() {
    let e = Env::new();
    let out = e.ok(&[
        "config",
        "add",
        "environments",
        "--id",
        "staging",
        "cloud_env_id=env_abc",
    ]);
    assert!(out.contains("+id = \"staging\""), "diff printed: {out}");
    assert!(
        out.contains("env_abc"),
        "cloud_env_id is shown (D10): {out}"
    );
    e.ok(&["config", "check"]);

    e.ok(&[
        "config",
        "add",
        "repos",
        "--id",
        "acme/api",
        "environment=staging",
    ]);
    e.ok(&["config", "rename", "environments", "staging", "prod"]);
    let t = e.text();
    assert!(t.contains("id = \"prod\""), "{t}");
    assert!(
        t.contains("environment = \"prod\""),
        "repo reference rewritten: {t}"
    );
    e.ok(&["config", "check"]);

    let o = e.neil(&["config", "rm", "environments", "prod"]);
    assert_ne!(o.status.code(), Some(0));
    assert!(
        err(&o).contains("repos[acme/api].environment"),
        "{}",
        err(&o)
    );
    assert!(e.text().contains("id = \"prod\""), "nothing written");

    e.ok(&["config", "add", "environments", "--id", "dev"]);
    e.ok(&[
        "config",
        "rm",
        "environments",
        "prod",
        "--reassign-to",
        "dev",
    ]);
    let t = e.text();
    assert!(!t.contains("\"prod\""), "{t}");
    assert!(t.contains("environment = \"dev\""), "{t}");
    e.ok(&["config", "check"]);
}

#[test]
fn set_and_unset() {
    let e = Env::new();
    e.ok(&["config", "set", "ledger.daily_warn_usd", "20.5"]);
    e.ok(&["config", "set", "diary.summary_model", "sonnet"]);
    let t = e.text();
    assert!(t.contains("daily_warn_usd = 20.5"), "{t}");
    assert!(t.contains("summary_model = \"sonnet\""), "{t}");
    e.ok(&["config", "unset", "ledger.daily_warn_usd"]);
    assert!(!e.text().contains("daily_warn_usd"));
    // an invalid value is refused and nothing is written
    let before = e.text();
    let o = e.neil(&["config", "set", "ledger.daily_warn_usd", "-1"]);
    assert_ne!(o.status.code(), Some(0));
    assert!(err(&o).contains("ledger.daily_warn_usd"), "{}", err(&o));
    assert_eq!(e.text(), before);
    // secret-named keys are refused
    let o = e.neil(&["config", "set", "global.api_token", "x"]);
    assert_ne!(o.status.code(), Some(0));
    assert!(err(&o).contains("secret"), "{}", err(&o));
}

#[test]
fn file_mode_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let e = Env::new();
    e.ok(&["config", "add", "environments", "--id", "staging"]);
    let m = std::fs::metadata(e.cfg()).unwrap().permissions().mode() & 0o777;
    assert_eq!(m, 0o600);
}

/// `neil config check --file X --json`: a dry run of a candidate in place of the user
/// config, with key paths and hints; the user config is not touched.
#[test]
fn check_candidate_json() {
    let e = Env::new();
    e.ok(&["config", "add", "profiles", "--id", "work"]);
    let before = e.text();
    let cand = e.home.path().join("cand.toml");
    std::fs::write(
        &cand,
        "[global]\ndefault_profile = \"work\"\n\n[profiles.work]\n\n[[subscription]]\nid = \"a\"\nkind = \"gitlab\"\n",
    )
    .unwrap();
    let o = e.neil(&[
        "config",
        "check",
        "--file",
        cand.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(o.status.code(), Some(2), "{}", err(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["kind"], "config");
    let e0 = &v["errors"][0];
    assert_eq!(e0["path"], "subscription[a].kind");
    assert_eq!(e0["line"], 8);
    assert!(
        e0["hint"].as_str().unwrap().contains("github, claude"),
        "{e0}"
    );
    assert_eq!(e.text(), before, "a dry run writes nothing");

    std::fs::write(
        &cand,
        "[[subscription]]\nid = \"a\"\nkind = \"github\"\nrepos = [\"acme/api\"]\n",
    )
    .unwrap();
    let o = e.neil(&[
        "config",
        "check",
        "--file",
        cand.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["ok"], true);
}

#[test]
fn check_parse_error_has_path_and_hint() {
    let e = Env::new();
    let cand = e.home.path().join("cand.toml");
    std::fs::write(&cand, "[global]\nmax_sessions = 3\n").unwrap();
    let o = e.neil(&["config", "check", cand.to_str().unwrap(), "--json"]);
    assert_eq!(o.status.code(), Some(2));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["errors"][0]["path"], "global.max_sessions");
    assert_eq!(
        v["errors"][0]["hint"],
        "Rename `max_sessions` to `max_concurrent_sessions`. See: neil config explain global"
    );
}

#[test]
fn check_workflow_file() {
    let e = Env::new();
    let wf = e.home.path().join("wf.toml");
    std::fs::write(
        &wf,
        "name = \"x\"\n[[step]]\nid = \"a\"\nkind = \"notify\"\ntitle = \"t\"\nargv = [\"ls\"]\n",
    )
    .unwrap();
    let o = e.neil(&["config", "check", "--file", wf.to_str().unwrap(), "--json"]);
    assert_eq!(o.status.code(), Some(2));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["kind"], "workflow");
    assert_eq!(v["errors"][0]["path"], "workflow.step[a].argv");
    std::fs::write(
        &wf,
        "name = \"x\"\n[[step]]\nid = \"a\"\nkind = \"notify\"\ntitle = \"t\"\n",
    )
    .unwrap();
    e.ok(&["config", "check", "--file", wf.to_str().unwrap()]);
}

#[test]
fn explain_and_json_schema() {
    let e = Env::new();
    let out = e.ok(&["config", "explain", "subscription.kind"]);
    assert!(out.contains("allowed: github | claude"), "{out}");
    assert!(
        out.contains("[[subscription]]\n    kind = \"github\""),
        "{out}"
    );
    let out = e.ok(&["config", "explain", "workflow.steps"]);
    assert!(
        out.contains("kind = \"claude\": required id | kind | prompt"),
        "{out}"
    );
    let out = e.ok(&["config", "explain", "source"]);
    assert!(out.contains("required: id | kind"), "{out}");
    let s = e.ok(&["config", "schema", "--format", "json-schema"]);
    let v: serde_json::Value = serde_json::from_str(&s).unwrap();
    assert_eq!(v["$schema"], "https://json-schema.org/draft/2020-12/schema");
    assert!(v["$defs"]["Workflow"].is_object());
}
