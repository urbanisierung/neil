#![cfg(unix)]
//! `neil palette serve` against the real binary (lane N ↔ P contract C1–C9): temp config/data,
//! JSON lines on stdin/stdout. Plugin → `neil project …` subprocesses → real storage.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Palette {
    child: Child,
    tx: ChildStdin,
    rx: BufReader<ChildStdout>,
    id: u64,
}

impl Palette {
    fn start(home: &Path, caps: &[&str], backend: Option<&str>) -> Self {
        let bin = assert_cmd::cargo::cargo_bin("neil");
        let mut child = Command::new(&bin)
            .args(["palette", "serve"])
            .env("HOME", home)
            .env("NEIL_CONFIG", home.join("neil.toml"))
            .env("NEIL_BIN", &bin)
            .env("NEIL_PALETTE_BACKEND", backend.unwrap_or("store"))
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_DATA_HOME")
            .env_remove("NEIL_PROFILE")
            .env_remove("NEIL_INSTANCE")
            .env("NEIL_NO_UPDATE_CHECK", "1")
            .env("PATH", "/nonexistent")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let tx = child.stdin.take().unwrap();
        let rx = BufReader::new(child.stdout.take().unwrap());
        let mut p = Palette {
            child,
            tx,
            rx,
            id: 0,
        };
        p.send(json!({"type":"hello","v":1,"host":"t/0","locale":"en",
            "dirs":{"config":"","data":"","state":"","cache":""},"caps":caps}));
        assert_eq!(p.line()["type"], "ready");
        p
    }
    fn send(&mut self, v: Value) {
        writeln!(self.tx, "{v}").unwrap();
    }
    fn line(&mut self) -> Value {
        let mut s = String::new();
        assert!(self.rx.read_line(&mut s).unwrap() > 0, "palette closed");
        serde_json::from_str(&s).unwrap_or_else(|e| panic!("bad line {s:?}: {e}"))
    }
    /// Send a request; return its lines up to and including the terminal one.
    fn req(&mut self, mut v: Value) -> Vec<Value> {
        self.id += 1;
        v["id"] = json!(self.id);
        self.send(v);
        let mut out = vec![];
        loop {
            let l = self.line();
            let term = match l["type"].as_str() {
                Some("effect") => false,
                Some("items") => l["more"] != json!(true),
                _ => true,
            };
            out.push(l);
            if term {
                return out;
            }
        }
    }
    fn action(&mut self, item: &str, action: &str, inputs: Value) -> Vec<Value> {
        self.req(json!({"type":"action","item":item,"action":action,"inputs":inputs}))
    }
    fn rows(&mut self, text: &str) -> Vec<Value> {
        let r = self.req(json!({"type":"query","mode":"projects","text":text}));
        assert_eq!(r[0]["type"], "items", "{r:?}");
        r[0]["items"].as_array().unwrap().clone()
    }
    fn finish(mut self) {
        self.send(json!({"type":"shutdown"}));
        drop(self.tx);
        assert!(self.child.wait().unwrap().success());
    }
}

fn titles(rows: &[Value]) -> Vec<String> {
    rows.iter()
        .map(|r| r["title"].as_str().unwrap().to_string())
        .collect()
}
fn id_of(rows: &[Value], title: &str) -> String {
    rows.iter()
        .find(|r| r["title"] == title)
        .unwrap_or_else(|| panic!("no row {title}"))["id"]
        .as_str()
        .unwrap()
        .to_string()
}
fn setup(home: &Path, work: &Path) {
    std::fs::write(
        home.join("neil.toml"),
        format!(
            "[global]\ndefault_profile = \"work\"\n\n[profiles.work]\nwork_dirs = [\"{}\"]\n",
            work.display()
        ),
    )
    .unwrap();
}
fn last(r: &[Value]) -> &Value {
    r.last().unwrap()
}

#[test]
fn project_round_trip() {
    project_round_trip_on(None);
}

#[test]
fn project_round_trip_cli() {
    project_round_trip_on(Some("cli"));
}

fn project_round_trip_on(backend: Option<&str>) {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    let work = h.join("src");
    std::fs::create_dir_all(work.join("api")).unwrap();
    setup(h, &work);
    let mut p = Palette::start(h, &["confirm"], backend);

    // create (global action) → top-level project
    let r = p.action(
        "",
        "new-project-go",
        json!({"name":"Billing","parent":"top"}),
    );
    assert_eq!(last(&r)["type"], "done", "{r:?}");
    let rows = p.rows("");
    assert_eq!(titles(&rows), ["Billing"]);
    let billing = id_of(&rows, "Billing");

    // new-under
    let r = p.action(&billing, "sub-go", json!({"name":"api"}));
    assert_eq!(last(&r)["type"], "done", "{r:?}");
    let r = p.action("", "new-project-go", json!({"name":"Ops","parent":"top"}));
    assert_eq!(last(&r)["type"], "done", "{r:?}");
    let rows = p.rows("");
    assert_eq!(titles(&rows), ["Billing", "api", "Ops"], "tree order");
    assert_eq!(
        rows[1]["subtitle"].as_str().unwrap().split(" · ").next(),
        Some("Billing / api")
    );
    let (api, ops) = (id_of(&rows, "api"), id_of(&rows, "Ops"));

    // rename
    let r = p.action(&api, "rename-go", json!({"name":"gateway"}));
    assert_eq!(last(&r)["type"], "done", "{r:?}");
    // move api under Ops
    let r = p.action(
        &api,
        "move-go",
        json!({"parent": ops.trim_start_matches("p:")}),
    );
    assert_eq!(last(&r)["type"], "done", "{r:?}");
    let rows = p.rows("");
    assert_eq!(titles(&rows), ["Billing", "Ops", "gateway"]);
    assert!(
        rows[2]["subtitle"]
            .as_str()
            .unwrap()
            .starts_with("Ops / gateway")
    );

    // preview
    let r = p.req(json!({"type":"preview","item":api}));
    assert_eq!(last(&r)["type"], "preview", "{r:?}");

    // move into own subtree is refused
    let r = p.action(
        &ops,
        "move-go",
        json!({"parent": api.trim_start_matches("p:")}),
    );
    assert_eq!(last(&r)["type"], "error", "{r:?}");

    // archive, then delete (confirm cap → runs directly)
    let r = p.action(&billing, "archive", json!({}));
    assert_eq!(last(&r)["type"], "done", "{r:?}");
    assert_eq!(p.rows("").last().unwrap()["badge"]["text"], "archived");
    let r = p.action(&ops, "delete", json!({}));
    assert_eq!(last(&r)["type"], "done", "{r:?}");
    assert_eq!(titles(&p.rows("")), ["Billing"]);
    p.finish();
}

#[test]
fn spawn_detach_queues_request_and_open_reports_not_running() {
    spawn_detach_on(None);
}

#[test]
fn spawn_detach_queues_request_and_open_reports_not_running_cli() {
    spawn_detach_on(Some("cli"));
}

fn spawn_detach_on(backend: Option<&str>) {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    let work = h.join("src");
    std::fs::create_dir_all(work.join("api")).unwrap();
    setup(h, &work);
    let mut p = Palette::start(h, &[], backend);
    let r = p.action(
        "",
        "new-project-go",
        json!({"name":"Billing","parent":"top"}),
    );
    assert_eq!(last(&r)["type"], "done", "{r:?}");
    let billing = id_of(&p.rows(""), "Billing");
    let num = billing.trim_start_matches("p:").to_string();

    // step 1: dir choices come from C5 (work_dir root at least)
    let r = p.action(&billing, "session", json!({}));
    assert_eq!(last(&r)["type"], "prompt", "{r:?}");
    let choices = last(&r)["steps"][0]["choices"].as_array().unwrap();
    assert!(choices.len() >= 2, "{choices:?}");

    // step 2: C6 → request file; no Neil running, no caps → queued toast
    let dir = work.join("api").canonicalize().unwrap();
    let r = p.action(
        &billing,
        "session-go",
        json!({"dir": dir.to_str().unwrap(), "task": "add invoices"}),
    );
    assert_eq!(last(&r)["type"], "done", "{r:?}");
    let inbox = h.join(".local/share/neil/spawn-requests");
    let files: Vec<_> = std::fs::read_dir(&inbox).unwrap().flatten().collect();
    assert_eq!(files.len(), 1);
    let v: Value = serde_json::from_slice(&std::fs::read(files[0].path()).unwrap()).unwrap();
    assert_eq!(v["task"], "add invoices");
    assert_eq!(v["project"].to_string(), num);
    assert_eq!(v["dir"], dir.to_str().unwrap());

    // a dir outside work_dirs is refused, nothing queued
    let r = p.action(&billing, "session-go", json!({"dir":"/tmp","task":"x"}));
    assert_eq!(last(&r)["type"], "error", "{r:?}");
    assert_eq!(std::fs::read_dir(&inbox).unwrap().count(), 1);

    // open (Enter): C7 `--no-start --json` with no instance → not running, no caps → toast
    let r = p.action(&billing, "default", json!({}));
    assert_eq!(last(&r)["type"], "done", "{r:?}");
    p.finish();
}
