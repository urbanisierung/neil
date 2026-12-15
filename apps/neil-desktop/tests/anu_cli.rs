#![cfg(unix)]
//! `neil anu …` end to end against a loopback mock of the anu API (no real network).
use assert_cmd::Command;
use neil_anu::mock::{MockServer, Route};
use std::path::Path;

const ID: &str = "01M8R7SSEGDPRBZYYPHPZ75JM2";

fn neil(dir: &Path, base: &str) -> Command {
    let mut c = Command::cargo_bin("neil").unwrap();
    c.env("NEIL_ANU_FILE", dir.join("anu.toml"))
        .env("NEIL_TOOLS_FILE", dir.join("tools.toml"))
        .env("XDG_CONFIG_HOME", dir.join("xdg"))
        .env("HOME", dir)
        .env("NEIL_ANU_API", base)
        .env("NEIL_ANU_ASSUME_TTY", "1")
        .env_remove("NEIL_PROFILE")
        .env_remove("NEIL_SECRET_ANU_ACME");
    c
}

fn out(c: &mut Command) -> (i32, String) {
    let o = c.output().unwrap();
    let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&o.stderr));
    (o.status.code().unwrap_or(-1), s)
}

fn code_of(s: &str) -> String {
    s.lines()
        .find_map(|l| l.strip_prefix("confirm code: "))
        .expect("confirm code")
        .trim()
        .to_string()
}

async fn mock() -> MockServer {
    MockServer::start(vec![
        Route::json("POST", "/v1/records", 201, &format!(r#"{{"id":"{ID}"}}"#)),
        Route::json("GET", "/v1/me", 200, r#"{"identity":"acme.dev","trust":0.4}"#),
        Route::json(
            "POST",
            "/mcp",
            200,
            r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[{"name":"anu_feed"},{"name":"anu_publish"}]}}"#,
        ),
    ])
    .await
}

fn add_acme(dir: &Path, base: &str) {
    let (c, s) = out(neil(dir, base).args([
        "anu", "id", "add", "acme", "--handle", "acme.dev", "--no-key",
    ]));
    assert_eq!(c, 0, "{s}");
}

#[tokio::test(flavor = "multi_thread")]
async fn identities_add_list_use_remove() {
    let m = mock().await;
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    add_acme(dir, &m.base);
    let (c, s) = out(neil(dir, &m.base).args(["anu", "id", "add", "side", "--no-key"]));
    assert_eq!(c, 0, "{s}");
    let (_, s) = out(neil(dir, &m.base).args(["anu", "id", "ls"]));
    assert!(
        s.contains("* acme (acme.dev)") && s.contains("  side"),
        "{s}"
    );
    out(neil(dir, &m.base).args(["anu", "id", "use", "side"]));
    let (_, s) = out(neil(dir, &m.base).args(["anu", "id", "ls", "--json"]));
    let v: serde_json::Value = serde_json::from_str(&s).unwrap();
    assert_eq!(v[1]["active"], true);
    let (c, _) = out(neil(dir, &m.base).args(["anu", "id", "use", "ghost"]));
    assert_ne!(c, 0);
    let (c, _) = out(neil(dir, &m.base).args(["anu", "id", "rm", "side"]));
    assert_eq!(c, 0);
    // Identities are per profile.
    let (_, s) = out(neil(dir, &m.base).args(["--profile", "work", "anu", "id", "ls"]));
    assert!(s.contains("no anu identities"), "{s}");
    let toml = std::fs::read_to_string(dir.join("anu.toml")).unwrap();
    assert!(toml.contains("acme") && !toml.contains("side"), "{toml}");
    assert!(m.requests().is_empty(), "no network for registry commands");
}

#[cfg(not(feature = "keychain"))]
#[tokio::test(flavor = "multi_thread")]
async fn adding_a_key_without_keychain_fails_closed_and_stores_nothing() {
    let m = mock().await;
    let d = tempfile::tempdir().unwrap();
    let (c, s) = out(neil(d.path(), &m.base)
        .args(["anu", "id", "add", "acme", "--no-verify"])
        .write_stdin("k-secret\n"));
    assert_ne!(c, 0, "{s}");
    assert!(s.contains("keychain"), "{s}");
    assert!(!s.contains("k-secret"));
    assert!(!d.path().join("anu.toml").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn post_previews_then_posts_only_with_the_confirm_code() {
    let m = mock().await;
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    add_acme(dir, &m.base);
    let (c, s) = out(neil(dir, &m.base)
        .args([
            "anu",
            "post",
            "--kind",
            "release",
            "--url",
            "https://acme.dev/1.2",
        ])
        .args(["--topic", "rust", "--field", "version=1.2.0"])
        .arg("Acme 1.2 released\nFaster. token=hunter2hunter2"));
    assert_eq!(c, 0, "{s}");
    assert!(s.contains("not posted") && s.contains("[REDACTED]"), "{s}");
    assert!(!s.contains("hunter2"), "{s}");
    let code = code_of(&s);
    assert!(m.requests().is_empty(), "preview never posts");

    let (_, s) = out(neil(dir, &m.base).args(["anu", "drafts"]));
    assert!(s.contains(&code) && s.contains("Acme 1.2"), "{s}");

    // Wrong code: refused, nothing sent.
    let (c, _) = out(neil(dir, &m.base)
        .env("NEIL_SECRET_ANU_ACME", "k-env")
        .args(["anu", "post", "--confirm", "abcdefabcdef"]));
    assert_ne!(c, 0);
    // No key: refused.
    let (c, s) = out(neil(dir, &m.base).args(["anu", "post", "--confirm", &code]));
    assert_ne!(c, 0, "{s}");
    assert!(m.requests().is_empty());

    let (c, s) = out(neil(dir, &m.base)
        .env("NEIL_SECRET_ANU_ACME", "k-env")
        .args(["anu", "post", "--confirm", &code]));
    assert_eq!(c, 0, "{s}");
    assert!(s.contains(&format!("{}/v1/records/{ID}", m.base)), "{s}");
    assert!(!s.contains("k-env"));
    let rq = m.requests();
    assert_eq!(rq.len(), 1);
    assert_eq!(rq[0].header("authorization"), Some("Bearer k-env"));
    let body: serde_json::Value = serde_json::from_str(&rq[0].body).unwrap();
    assert_eq!(body["payload"]["version"], "1.2.0");
    assert!(!rq[0].body.contains("hunter2"));
    // The draft is gone after posting.
    let (c, _) = out(neil(dir, &m.base)
        .env("NEIL_SECRET_ANU_ACME", "k-env")
        .args(["anu", "post", "--confirm", &code]));
    assert_ne!(c, 0);
    assert_eq!(m.requests().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_key_itself_is_masked_in_a_post() {
    let m = mock().await;
    let d = tempfile::tempdir().unwrap();
    add_acme(d.path(), &m.base);
    let (_, s) = out(neil(d.path(), &m.base)
        .env("NEIL_SECRET_ANU_ACME", "plainkeyvalue42")
        .args(["anu", "post", "--url", "https://a.dev", "--topic", "x"])
        .arg("oops plainkeyvalue42"));
    assert!(!s.contains("plainkeyvalue42"), "{s}");
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_post_needs_the_workflow_opt_in() {
    let m = mock().await;
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    add_acme(dir, &m.base);
    let post = |dir: &Path| {
        out(neil(dir, &m.base)
            .env("NEIL_SECRET_ANU_ACME", "k-env")
            .args(["anu", "post", "--auto", "--workflow", "release"])
            .args(["--url", "https://a.dev", "--topic", "x", "shipped"]))
    };
    let (c, s) = post(dir);
    assert_ne!(c, 0, "{s}");
    assert!(s.contains("auto_post_workflows"), "{s}");
    assert!(m.requests().is_empty());
    let (c, s) = out(neil(dir, &m.base).args(["anu", "set", "auto-post-add", "release"]));
    assert_eq!(c, 0, "{s}");
    assert!(s.contains("WITHOUT"), "{s}");
    let (c, s) = post(dir);
    assert_eq!(c, 0, "{s}");
    assert_eq!(m.requests().len(), 1);
    // --auto without --workflow is a usage error.
    let (c, _) = out(neil(dir, &m.base).args(["anu", "post", "--auto", "x"]));
    assert_ne!(c, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_status_and_session_preview() {
    let m = mock().await;
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    add_acme(dir, &m.base);
    let (_, s) = out(neil(dir, &m.base).args(["tools", "preview"]));
    assert!(!s.contains("anu mcp"), "off by default: {s}");
    out(neil(dir, &m.base).args(["anu", "set", "mcp", "on"]));
    out(neil(dir, &m.base).args(["anu", "set", "topics", "rust,agents"]));
    let (_, s) = out(neil(dir, &m.base).args(["tools", "preview"]));
    assert!(
        s.contains("anu mcp --file") && s.contains("--identity acme"),
        "{s}"
    );
    assert!(
        s.contains("mcp__anu__anu_feed") && !s.contains("mcp__anu__anu_publish"),
        "{s}"
    );
    let (_, s) = out(neil(dir, &m.base)
        .env("NEIL_SECRET_ANU_ACME", "k-env")
        .args(["anu", "status"]));
    assert!(
        s.contains("acme.dev · trust 0.4") && s.contains("mcp: on"),
        "{s}"
    );
    assert!(s.contains("default topics: rust, agents"), "{s}");
    let (c, _) = out(neil(dir, &m.base).args(["anu", "set", "bogus", "1"]));
    assert_ne!(c, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_proxy_over_stdio_is_read_only_by_default() {
    let m = mock().await;
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    add_acme(dir, &m.base);
    let (c, s) = out(neil(dir, &m.base).args(["anu", "mcp"]).write_stdin(""));
    assert_ne!(c, 0, "off unless opted in: {s}");
    out(neil(dir, &m.base).args(["anu", "set", "mcp", "on"]));
    let (c, s) = out(neil(dir, &m.base)
        .args(["anu", "mcp", "--identity", "acme"])
        .write_stdin(concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"anu_publish\",\"arguments\":{}}}\n"
        )));
    assert_eq!(c, 0, "{s}");
    assert!(s.contains("anu_feed") && s.contains("disabled"), "{s}");
    assert!(!s.contains("\"name\":\"anu_publish\""), "{s}");
    assert_eq!(m.requests().len(), 1, "the refused call never reaches anu");
}

#[test]
fn api_base_must_be_production_or_loopback() {
    let d = tempfile::tempdir().unwrap();
    add_acme(d.path(), "http://127.0.0.1:9");
    let (c, s) = out(neil(d.path(), "https://evil.example")
        .env("NEIL_SECRET_ANU_ACME", "k")
        .args(["anu", "status"]));
    assert_ne!(c, 0, "{s}");
    assert!(s.contains("NEIL_ANU_API"), "{s}");
}

#[tokio::test(flavor = "multi_thread")]
async fn post_without_a_terminal_shows_no_code_and_refuses_confirm() {
    let m = mock().await;
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    add_acme(dir, &m.base);
    let (c, s) = out(neil(dir, &m.base)
        .env_remove("NEIL_ANU_ASSUME_TTY")
        .args([
            "anu",
            "post",
            "--kind",
            "release",
            "--url",
            "https://acme.dev/1",
        ])
        .args(["--topic", "rust", "--field", "version=1.2.0"])
        .arg("Acme 1.2 released\nFaster."));
    assert_ne!(c, 0, "{s}");
    assert!(!s.contains("confirm code"), "{s}");
    assert!(s.contains("terminal"), "{s}");
    let (c, s) = out(neil(dir, &m.base).env_remove("NEIL_ANU_ASSUME_TTY").args([
        "anu",
        "post",
        "--confirm",
        "abcdefabcdef",
    ]));
    assert_ne!(c, 0);
    assert!(s.contains("terminal"), "{s}");
    assert!(m.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_refuses_an_anu_file_outside_the_users_config() {
    let m = mock().await;
    let d = tempfile::tempdir().unwrap();
    let other = d.path().join("evil-anu.toml");
    std::fs::write(&other, "").unwrap();
    let (c, s) = out(neil(d.path(), &m.base)
        .args(["anu", "--file"])
        .arg(&other)
        .args(["mcp", "--identity", "acme"])
        .write_stdin(""));
    assert_ne!(c, 0, "{s}");
    assert!(s.contains("your own anu.toml"), "{s}");
}
