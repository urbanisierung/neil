#![cfg(unix)]
//! `neil palette serve` end to end: the real binary, a temp HOME, JSON lines in and out.
//! The default backend is in-process (`StoreNeil`); `NEIL_PALETTE_BACKEND=cli` is the fallback.
use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const HELLO: &str = r#"{"type":"hello","v":1,"host":"magic-palette/0.1","locale":"en","dirs":{"config":"","data":"","state":"","cache":""},"caps":["terminal","clipboard","confirm","preview"]}"#;

fn db(home: &Path) -> neil_storage::Db {
    let dir = home.join(".local/share/neil");
    neil_storage::private_data_dir(&dir).unwrap();
    neil_storage::Db::open(&dir.join("neil.db")).unwrap()
}

fn serve(home: &Path, backend: Option<&str>, lines: &[&str]) -> (Vec<Value>, Duration) {
    let mut c = Command::new(assert_cmd::cargo::cargo_bin("neil"));
    c.args(["palette", "serve"])
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_DATA_HOME")
        .env_remove("NEIL_CONFIG")
        .env_remove("NEIL_PROFILE")
        .env_remove("NEIL_INSTANCE")
        .env("NEIL_NO_UPDATE_CHECK", "1")
        .env("PATH", "/nonexistent")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    match backend {
        Some(b) => c.env("NEIL_PALETTE_BACKEND", b).env_remove("NEIL_BIN"),
        // No usable CLI: only the in-process backend can answer.
        None => c
            .env_remove("NEIL_PALETTE_BACKEND")
            .env("NEIL_BIN", "/nonexistent/neil"),
    };
    let t = Instant::now();
    let mut ch = c.spawn().unwrap();
    let mut i = ch.stdin.take().unwrap();
    for l in lines {
        writeln!(i, "{l}").unwrap();
    }
    writeln!(i, r#"{{"type":"shutdown"}}"#).unwrap();
    drop(i);
    let o = ch.wait_with_output().unwrap();
    let v = String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    (v, t.elapsed())
}

fn titles(out: &[Value], id: u64) -> Vec<String> {
    out.iter()
        .find(|m| m["id"] == id && m["type"] == "items")
        .unwrap_or_else(|| panic!("no items for {id}: {out:?}"))["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap().to_string())
        .collect()
}

const QUERY: &str = r#"{"type":"query","id":1,"mode":"new","text":"","submit":false,"main":false}"#;

fn seeded(backend: Option<&str>) {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    {
        let db = db(h);
        let a = db.project_create("Billing", "", None, &[], 1).unwrap();
        db.project_create_under("api", Some(a), 2).unwrap();
    }
    let (out, _) = serve(h, backend, &[HELLO, QUERY]);
    assert_eq!(out[0]["type"], "ready");
    assert_eq!(titles(&out, 1), ["Billing", "api"]);
}

#[test]
fn serve_lists_projects_in_process_by_default() {
    seeded(None);
}

#[test]
fn serve_lists_projects_with_the_cli_backend() {
    seeded(Some("cli"));
}

#[test]
fn serve_answers_while_another_connection_is_writing() {
    let d = tempfile::tempdir().unwrap();
    let h = d.path().to_path_buf();
    let seed = db(&h);
    seed.project_create("Billing", "", None, &[], 1).unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (s2, h2) = (stop.clone(), h.clone());
    let writer = std::thread::spawn(move || {
        let db = db(&h2);
        let mut n = 0;
        while !s2.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = db.project_create(&format!("w{n}"), "", None, &[], 3);
            n += 1;
        }
        n
    });
    let q2 = r#"{"type":"query","id":2,"mode":"new","text":"","submit":false,"main":false}"#;
    let (out, took) = serve(&h, None, &[HELLO, QUERY, q2]);
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let n = writer.join().unwrap();
    assert!(n > 0);
    assert!(took < Duration::from_secs(5), "took {took:?}");
    assert!(titles(&out, 1).contains(&"Billing".to_string()));
    assert!(titles(&out, 2).contains(&"Billing".to_string()));
    drop(seed);
}
