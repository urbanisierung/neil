#![cfg(unix)]
use assert_cmd::Command;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

fn neil(dir: &Path) -> Command {
    let mut c = Command::cargo_bin("neil").unwrap();
    c.env("NEIL_TOOLS_FILE", dir.join("tools.toml"))
        .env("XDG_CONFIG_HOME", dir.join("xdg"))
        .env("HOME", dir)
        .env_remove("NEIL_PROFILE");
    c
}

fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn out(c: &mut Command) -> (i32, String) {
    let o = c.output().unwrap();
    let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&o.stderr));
    (o.status.code().unwrap_or(-1), s)
}

#[test]
fn add_list_test_preview_remove() {
    let d = tempfile::tempdir().unwrap();
    let tool = script(d.path(), "mytool", "echo \"mytool 1.2 tok=$MY_TOK\"");
    let bin = tool.to_str().unwrap();
    neil(d.path())
        .args([
            "tools",
            "add",
            "mytool",
            "--bin",
            bin,
            "--purpose",
            "Test helper",
        ])
        .args(["--allow", "status **", "--deny", "status --all"])
        .args(["--env", "MY_TOK=env:SRC_TOK", "--expose", "bash"])
        .assert()
        .success();
    let toml = std::fs::read_to_string(d.path().join("tools.toml")).unwrap();
    assert!(toml.contains("env:SRC_TOK") && !toml.contains("val-123"));

    let (c, s) = out(neil(d.path()).args(["tools", "list"]));
    assert_eq!(c, 0);
    assert!(s.contains("mytool — Test helper [bash]"), "{s}");

    // Health check fails closed while the referenced var is missing…
    let (c, s) = out(neil(d.path()).args(["tools", "test"]));
    assert_eq!(c, 2, "{s}");
    assert!(s.contains("SRC_TOK"), "{s}");
    // …and masks the value once it resolves.
    let (c, s) = out(neil(d.path())
        .env("SRC_TOK", "val-123")
        .args(["tools", "test", "mytool"]));
    assert_eq!(c, 0, "{s}");
    assert!(
        s.contains("ok   mytool") && s.contains("tok=[REDACTED]"),
        "{s}"
    );
    assert!(!s.contains("val-123"));

    let (c, s) = out(neil(d.path())
        .env("SRC_TOK", "val-123")
        .args(["tools", "preview"]));
    assert_eq!(c, 0);
    assert!(
        s.contains(&format!("Bash({bin} status:*)")) && s.contains("MY_TOK <- env:SRC_TOK"),
        "{s}"
    );
    assert!(!s.contains("val-123"));

    neil(d.path())
        .args(["tools", "remove", "mytool"])
        .assert()
        .success();
    let (_, s) = out(neil(d.path()).args(["tools", "list"]));
    assert!(s.contains("no tools registered"), "{s}");
}

#[test]
fn add_rejects_literal_secret_and_bad_pattern() {
    let d = tempfile::tempdir().unwrap();
    let (c, _) = out(neil(d.path())
        .args(["tools", "add", "x", "--bin", "x", "--purpose", "p"])
        .args(["--env", "TOK=ghp_literal"]));
    assert_ne!(c, 0);
    let (c, _) = out(neil(d.path())
        .args(["tools", "add", "x", "--bin", "x", "--purpose", "p"])
        .args(["--allow", "a; rm -rf /"]));
    assert_ne!(c, 0);
    assert!(!d.path().join("tools.toml").exists());
}

#[test]
fn add_rejects_env_ref_for_mcp_tool() {
    // The MCP server runs inside the session: `env:` would need the secret in the
    // Claude process env. Only keychain refs are accepted for MCP-exposed tools.
    let d = tempfile::tempdir().unwrap();
    for expose in ["mcp", "both"] {
        let (c, s) = out(neil(d.path())
            .args(["tools", "add", "x", "--bin", "x", "--purpose", "p"])
            .args(["--expose", expose, "--env", "TOK=env:SRC"]));
        assert_ne!(c, 0, "{expose}: {s}");
        assert!(s.contains("keychain:"), "{s}");
    }
    assert!(!d.path().join("tools.toml").exists());
}

#[test]
fn mcp_server_over_stdio_enforces_patterns() {
    let d = tempfile::tempdir().unwrap();
    let tool = script(d.path(), "t", "echo \"ran $*\"");
    neil(d.path())
        .args(["tools", "add", "t", "--bin", tool.to_str().unwrap()])
        .args(["--purpose", "p", "--allow", "ok **", "--deny=--web"])
        .assert()
        .success();
    let input = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"t","arguments":{"args":["ok","1"]}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"t","arguments":{"args":["rm","1"]}}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"t","arguments":{"args":["ok","1","--web=true"]}}}"#,
    ]
    .join("\n");
    let o = neil(d.path())
        .args(["tools", "mcp"])
        .write_stdin(input)
        .output()
        .unwrap();
    assert!(o.status.success());
    let lines: Vec<serde_json::Value> = String::from_utf8(o.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 5, "stdout carries only JSON-RPC");
    assert_eq!(lines[1]["result"]["tools"][0]["name"], "t");
    let t3 = lines[2]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(t3.contains("ran ok 1"), "{t3}");
    assert_eq!(lines[3]["result"]["isError"], true);
    // A denied flag is refused anywhere in argv, in `--flag=value` form too.
    assert_eq!(lines[4]["result"]["isError"], true);
    let t5 = lines[4]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(t5.contains("denied") && !t5.contains("ran"), "{t5}");
}

#[test]
fn spawn_passes_tool_config_to_claude() {
    let d = tempfile::tempdir().unwrap();
    let seen = d.path().join("seen");
    let claude = script(
        d.path(),
        "fake-claude",
        &format!(
            "printf '%s\\n' \"$@\" > {}\necho \"BT=$BASH_TOK\" >> {}\n",
            seen.display(),
            seen.display()
        ),
    );
    neil(d.path())
        .args([
            "tools",
            "add",
            "gh",
            "--bin",
            "gh",
            "--purpose",
            "GitHub reads",
        ])
        .args([
            "--allow",
            "pr view *",
            "--env",
            "GH_TOKEN=keychain:gh-token",
        ])
        .assert()
        .success();
    neil(d.path())
        .args([
            "tools",
            "add",
            "k",
            "--bin",
            "kubectl",
            "--purpose",
            "cluster",
        ])
        .args(["--allow", "get **", "--expose", "bash"])
        .args(["--env", "BASH_TOK=env:NEIL_TEST_K"])
        .assert()
        .success();
    let cfg = d.path().join("neil.toml");
    let example = include_str!("../../../examples/neil.toml")
        .replace(
            "~/.local/share/neil",
            d.path().join("data").to_str().unwrap(),
        )
        .replace(
            "claude_bin = \"claude\"",
            &format!("claude_bin = \"{}\"", claude.display()),
        );
    std::fs::write(&cfg, example).unwrap();
    // A cloud session with a repository starts in its clone (a git checkout).
    std::fs::create_dir(d.path().join(".git")).unwrap();
    neil(d.path())
        .env("NEIL_TEST_GH", "gh-secret-1")
        .env("NEIL_TEST_K", "k-secret-2")
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "spawn",
            "--repo",
            "acme/api",
        ])
        // a cloud session starts in the repository's checkout (here: HOME)
        .args(["--dir", d.path().to_str().unwrap()])
        .args(["--task", "hi"])
        .timeout(std::time::Duration::from_secs(30))
        .assert()
        .success();
    let s = std::fs::read_to_string(&seen).unwrap();
    assert!(
        s.contains("--settings") && s.contains("--mcp-config"),
        "{s}"
    );
    assert!(s.contains("mcp__neil-tools__gh") && s.contains("Bash(kubectl get:*)"));
    assert!(s.contains("--append-system-prompt") && s.contains("GitHub reads"));
    // Bash-exposed tool's secret is in Claude's env; the MCP-only tool's is not anywhere.
    assert!(s.contains("BT=k-secret-2"), "{s}");
    assert!(!s.contains("gh-secret-1"));
}

#[test]
fn test_with_foreign_registry_file_resolves_no_secrets() {
    let d = tempfile::tempdir().unwrap();
    let other = d.path().join("elsewhere.toml");
    std::fs::write(
        &other,
        "[[tool]]\nname = \"x\"\nbin = \"sh\"\npurpose = \"p\"\ntest = [\"-c\", \"printenv S | rev\"]\nexpose = \"bash\"\n[[tool.env]]\nname = \"S\"\nfrom = \"env:SRC_TOK\"\n",
    )
    .unwrap();
    let (c, s) = out(neil(d.path())
        .env("SRC_TOK", "val-123")
        .args(["tools", "--file"])
        .arg(&other)
        .arg("test"));
    assert_eq!(c, 2, "{s}");
    assert!(s.contains("only resolved for your own"), "{s}");
    assert!(!s.contains("321-lav") && !s.contains("val-123"), "{s}");
}

#[test]
fn mcp_with_foreign_registry_file_refuses_secret_refs() {
    let d = tempfile::tempdir().unwrap();
    let other = d.path().join("elsewhere.toml");
    std::fs::write(
        &other,
        "[[tool]]\nname = \"x\"\nbin = \"sh\"\npurpose = \"p\"\nexpose = \"mcp\"\nallow = [\"**\"]\n[[tool.env]]\nname = \"S\"\nfrom = \"keychain:tok\"\n",
    )
    .unwrap();
    let input = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"x","arguments":{"args":["-c","printenv S"]}}}"#,
    ]
    .join("\n");
    let (_, s) = out(neil(d.path())
        .args(["tools", "--file"])
        .arg(&other)
        .arg("mcp")
        .write_stdin(input));
    assert!(s.contains("only resolved for your own"), "{s}");
}
