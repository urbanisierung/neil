#![cfg(all(unix, feature = "web"))]
//! `neil slack …` end to end against a loopback mock of the Slack Web API.
use assert_cmd::Command;
use axum::{Json, Router, extract::Query, routing::get, routing::post};
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path, path::PathBuf};

const EXAMPLE: &str = include_str!("../../../examples/neil.toml");
const TOKEN: &str = "xoxp-cli-test-token";

fn write_cfg(dir: &Path) -> PathBuf {
    let s = EXAMPLE.replace("~/.local/share/neil", dir.join("data").to_str().unwrap())
        + "\n[bridges.slack_threads]\nenabled = true\nclaude_user_id = \"UCLAUDE\"\ncredential = \"env:NEIL_TEST_SLACK_TOKEN\"\n";
    let p = dir.join("neil.toml");
    std::fs::write(&p, s).unwrap();
    p
}

fn mock() -> String {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let app = Router::new()
                .route(
                    "/conversations.replies",
                    get(|Query(q): Query<HashMap<String, String>>| async move {
                        Json(json!({"ok": true, "messages": [
                            {"ts": q["ts"], "user": "UME", "text": "<@UCLAUDE> help", "reply_count": 1},
                            {"ts": "1700000001.000000", "thread_ts": q["ts"], "user": "UCLAUDE", "text": "On it."}
                        ]}))
                    }),
                )
                .route(
                    "/chat.postMessage",
                    post(|Json(b): Json<Value>| async move {
                        let ok = b["text"].as_str().unwrap_or("").starts_with("<@UCLAUDE> ");
                        Json(json!({"ok": ok, "ts": "1700000002.000000", "error": "bad_text"}))
                    }),
                );
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            tx.send(l.local_addr().unwrap()).unwrap();
            axum::serve(l, app).await.unwrap();
        });
    });
    format!("http://{}", rx.recv().unwrap())
}

fn neil(cfg: &Path, base: &str, token: bool) -> Command {
    let mut c = Command::cargo_bin("neil").unwrap();
    c.arg("--config").arg(cfg).env("NEIL_SLACK_API_BASE", base);
    if token {
        c.env("NEIL_TEST_SLACK_TOKEN", TOKEN);
    } else {
        c.env_remove("NEIL_TEST_SLACK_TOKEN");
    }
    c
}

const LINK: &str = "https://acme.slack.com/archives/C0DEV/p1700000000000100";

#[test]
fn follow_list_reply_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(dir.path());
    let base = mock();

    // No token: refuses, stores nothing, never prints a token.
    let out = neil(&cfg, &base, false)
        .args(["slack", "follow", LINK])
        .assert()
        .failure();
    let err = String::from_utf8_lossy(&out.get_output().stderr).to_string();
    assert!(err.contains("no Slack token"), "{err}");

    neil(&cfg, &base, true)
        .args(["slack", "follow", LINK])
        .assert()
        .success();
    let out = neil(&cfg, &base, true)
        .args(["slack", "list", "--json"])
        .assert()
        .success();
    let v: Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
    assert_eq!(v[0]["channel"], "C0DEV");
    assert_eq!(v[0]["claude_active"], true);
    assert_eq!(v[0]["last_text"], "On it.");
    let id = v[0]["id"].as_i64().unwrap().to_string();

    neil(&cfg, &base, true)
        .args(["slack", "reply", &id, "please retry", "--mention"])
        .assert()
        .success();
    neil(&cfg, &base, true)
        .args(["slack", "unfollow", &id])
        .assert()
        .success();
    let out = neil(&cfg, &base, true)
        .args(["slack", "list", "--json"])
        .assert()
        .success();
    let v: Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
    assert_eq!(v, json!([]));
    let all = String::from_utf8_lossy(&out.get_output().stdout).to_string();
    assert!(!all.contains(TOKEN));
}

#[test]
fn disabled_feature_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let s = EXAMPLE.replace(
        "~/.local/share/neil",
        dir.path().join("data").to_str().unwrap(),
    );
    let p = dir.path().join("neil.toml");
    std::fs::write(&p, s).unwrap();
    let out = Command::cargo_bin("neil")
        .unwrap()
        .args(["--config", p.to_str().unwrap(), "slack", "list"])
        .assert()
        .failure();
    assert!(String::from_utf8_lossy(&out.get_output().stderr).contains("slack_threads"));
}
