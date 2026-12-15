use super::backend::*;
use super::proto;
use super::serve;
use serde_json::Value;
use std::cell::RefCell;
use std::io::Cursor;

pub struct Fake {
    pub projects: Vec<Project>,
    pub dirs: Vec<Dir>,
    pub running: bool,
    pub err: Option<String>,
    pub instance: Option<String>,
    pub calls: RefCell<Vec<String>>,
}

fn proj(
    id: i64,
    name: &str,
    parent: Option<i64>,
    path: &str,
    children: u32,
    archived: bool,
) -> Project {
    Project {
        id,
        name: name.into(),
        parent_id: parent,
        depth: u32::from(parent.is_some()),
        path: path.into(),
        account: Some("work".into()),
        repos: vec![format!("acme/{name}")],
        archived,
        children,
        activities: id as u32 * 2,
        ..Default::default()
    }
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            projects: vec![
                proj(1, "Billing", None, "Billing", 1, false),
                proj(2, "api", Some(1), "Billing / api", 0, false),
                proj(3, "Old", None, "Old", 0, true),
            ],
            dirs: vec![Dir {
                path: "/src/acme/api".into(),
                label: "acme/api".into(),
                source: "repo".into(),
            }],
            running: true,
            err: None,
            instance: None,
            calls: RefCell::default(),
        }
    }
}

impl Fake {
    fn log(&self, s: String) -> Res<()> {
        self.calls.borrow_mut().push(s);
        self.err.clone().map_or(Ok(()), Err)
    }
    pub fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
}

impl Neil for Fake {
    fn list(&self) -> Res<Vec<Project>> {
        self.log("list".into())?;
        Ok(self.projects.clone())
    }
    fn new_project(&self, name: &str, parent: Option<i64>) -> Res<i64> {
        self.log(format!("new {name} {parent:?}"))?;
        Ok(9)
    }
    fn move_(&self, id: i64, parent: Option<i64>) -> Res<()> {
        self.log(format!("move {id} {parent:?}"))
    }
    fn rename(&self, id: i64, name: &str) -> Res<()> {
        self.log(format!("rename {id} {name}"))
    }
    fn archive(&self, id: i64, undo: bool) -> Res<()> {
        self.log(format!("archive {id} {undo}"))
    }
    fn rm(&self, id: i64) -> Res<()> {
        self.log(format!("rm {id}"))
    }
    fn dirs(&self, id: i64) -> Res<Vec<Dir>> {
        self.log(format!("dirs {id}"))?;
        Ok(self.dirs.clone())
    }
    fn spawn_detach(&self, project: i64, dir: &str, task: &str) -> Res<Spawned> {
        self.log(format!("spawn {project} {dir} {task}"))?;
        Ok(Spawned {
            queued: true,
            running: self.running,
            instance: None,
            request: None,
        })
    }
    fn open(&self, link: &str) -> Res<Opened> {
        self.log(format!("open {link}"))?;
        Ok(Opened {
            delivered: self.running,
            running: self.running,
        })
    }
    fn bin(&self) -> String {
        "/usr/bin/neil".into()
    }
    fn instance(&self) -> Option<String> {
        self.instance.clone()
    }
}

const HELLO: &str = r#"{"type":"hello","v":1,"host":"magic-palette/0.1","locale":"en","dirs":{"config":"","data":"","state":"","cache":""},"caps":["terminal","clipboard","confirm","preview"]}"#;
const HELLO_BARE: &str = r#"{"type":"hello","v":1,"host":"magic-palette/0.1","locale":"en","dirs":{"config":"","data":"","state":"","cache":""},"caps":[]}"#;

/// Run `input` lines through `serve`; returns every output line as JSON.
fn run(input: &[&str], fake: &Fake) -> Vec<Value> {
    let mut s = input.join("\n");
    s.push('\n');
    let mut out = Vec::new();
    serve(Cursor::new(s.into_bytes()), &mut out, fake).unwrap();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// Every request id gets exactly one terminal message.
fn assert_one_terminal(input: &[&str], out: &[Value]) {
    for l in input {
        let Some(r) = proto::parse(l) else { continue };
        let Some(id) = r.id.filter(|_| r.ty != "cancel") else {
            continue;
        };
        let n = out
            .iter()
            .filter(|v| v["id"] == id && proto::is_terminal(v))
            .count();
        assert_eq!(
            n, 1,
            "id {id} ({}) got {n} terminal messages: {out:?}",
            r.ty
        );
    }
}

fn run_ok(input: &[&str], fake: &Fake) -> Vec<Value> {
    let out = run(input, fake);
    assert_one_terminal(input, &out);
    out
}

fn q(id: u64, mode: &str, text: &str, main: bool) -> String {
    format!(
        r#"{{"type":"query","id":{id},"mode":"{mode}","text":"{text}","submit":false,"main":{main}}}"#
    )
}

fn act(id: u64, action: &str, item: &str, inputs: &str) -> String {
    format!(
        r#"{{"type":"action","id":{id},"action":"{action}","item":"{item}","inputs":{inputs}}}"#
    )
}

fn golden(name: &str, fake: &Fake) {
    let path = format!(
        "{}/tests/fixtures/palette/{name}.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let input: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("> ")).collect();
    let out = run_ok(&input, fake);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        let mut s = String::new();
        for l in &input {
            s.push_str(&format!("> {l}\n"));
        }
        for o in &out {
            s.push_str(&format!("< {o}\n"));
        }
        std::fs::write(&path, s).unwrap();
        return;
    }
    let want: Vec<Value> = text
        .lines()
        .filter_map(|l| l.strip_prefix("< "))
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(out, want, "golden {name}");
}

fn types(out: &[Value]) -> Vec<String> {
    out.iter()
        .map(|v| v["type"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn g_hello_ready() {
    golden("hello", &Fake::default());
}
#[test]
fn g_query_empty() {
    golden("query_empty", &Fake::default());
}
#[test]
fn g_query_text() {
    golden("query_text", &Fake::default());
}
#[test]
fn g_query_main_short() {
    golden("query_main_short", &Fake::default());
}
#[test]
fn g_query_new_mode() {
    golden("query_new", &Fake::default());
}
#[test]
fn g_children_preview() {
    golden("children_preview", &Fake::default());
}
#[test]
fn g_session_running() {
    golden("session_running", &Fake::default());
}
#[test]
fn g_session_not_running_terminal() {
    let f = Fake {
        running: false,
        instance: Some("work".into()),
        ..Default::default()
    };
    golden("session_terminal", &f);
}
#[test]
fn g_session_not_running_no_caps() {
    let f = Fake {
        running: false,
        ..Default::default()
    };
    golden("session_nocap", &f);
}
#[test]
fn g_delete_confirm_cap() {
    golden("delete_cap", &Fake::default());
}
#[test]
fn g_delete_no_cap() {
    golden("delete_nocap", &Fake::default());
}
#[test]
fn g_unknown_and_cancel() {
    golden("unknown_cancel", &Fake::default());
}
#[test]
fn g_timeout_error_row() {
    let f = Fake {
        err: Some("neil timed out after 5 s".into()),
        ..Default::default()
    };
    golden("error_row", &f);
}

#[test]
fn open_default_sends_project_link() {
    let f = Fake {
        instance: Some("work".into()),
        ..Default::default()
    };
    let out = run_ok(&[HELLO, &act(1, "default", "p:2", "{}")], &f);
    assert_eq!(f.calls(), ["open neil://project/2?instance=work"]);
    assert_eq!(out[1], serde_json::json!({"type":"done","id":1}));
}

#[test]
fn open_not_running_starts_terminal_with_instance() {
    let f = Fake {
        running: false,
        instance: Some("work".into()),
        ..Default::default()
    };
    let out = run_ok(&[HELLO, &act(1, "default", "p:2", "{}")], &f);
    assert_eq!(out[1]["do"], "run_terminal");
    assert_eq!(
        out[1]["argv"],
        serde_json::json!(["/usr/bin/neil", "--instance", "work"])
    );
}

#[test]
fn new_mode_enter_starts_session_flow() {
    let f = Fake::default();
    let out = run_ok(&[HELLO, &act(1, "default", "n:2", "{}")], &f);
    assert_eq!(out[1]["type"], "prompt");
    assert_eq!(out[1]["action"], "session-go");
    assert_eq!(f.calls(), ["dirs 2"]);
}

#[test]
fn other_dir_token_roundtrip_and_expiry() {
    use super::ui::Ui;
    let f = Fake::default();
    let ui = Ui::new(&f);
    let req = |s: &str| proto::parse(s).unwrap();
    ui.handle(&req(HELLO));
    let p = ui.handle(&req(&act(
        1,
        "session-go",
        "p:2",
        r#"{"dir":"other","task":"t"}"#,
    )));
    let token = p[0]["item"].as_str().unwrap().to_string();
    let out = ui.handle(&req(&act(
        2,
        "session-path",
        &token,
        r#"{"path":"/tmp/x"}"#,
    )));
    assert_eq!(out.last().unwrap()["toast"], "started in /tmp/x");
    assert_eq!(f.calls(), ["spawn 2 /tmp/x t"]);
    // Token is single use.
    let again = ui.handle(&req(&act(
        3,
        "session-path",
        &token,
        r#"{"path":"/tmp/x"}"#,
    )));
    assert_eq!(again[0]["type"], "error");
    // Expired token.
    let mut ui = Ui::new(&f);
    ui.pending_ttl = std::time::Duration::ZERO;
    let p = ui.handle(&req(&act(
        4,
        "session-go",
        "p:2",
        r#"{"dir":"other","task":"t"}"#,
    )));
    let t = p[0]["item"].as_str().unwrap().to_string();
    let out = ui.handle(&req(&act(5, "session-path", &t, r#"{"path":"/tmp/x"}"#)));
    assert_eq!(out[0]["type"], "error");
}

#[test]
fn empty_task_is_refused() {
    let f = Fake::default();
    let out = run_ok(
        &[
            HELLO,
            &act(
                1,
                "session-go",
                "p:2",
                r#"{"dir":"/src/acme/api","task":""}"#,
            ),
        ],
        &f,
    );
    assert_eq!(out[1]["type"], "error");
    assert!(f.calls().is_empty());
}

#[test]
fn mutating_actions_call_backend_and_drop_cache() {
    let f = Fake::default();
    let input = [
        HELLO.to_string(),
        q(1, "projects", "", false),
        act(2, "sub", "p:1", "{}"),
        act(3, "sub-go", "p:1", r#"{"name":"web"}"#),
        act(4, "rename", "p:1", "{}"),
        act(5, "rename-go", "p:1", r#"{"name":"Pay"}"#),
        act(6, "move", "p:2", "{}"),
        act(7, "move-go", "p:2", r#"{"parent":"top"}"#),
        act(8, "move-go", "p:2", r#"{"parent":"3"}"#),
        act(9, "archive", "p:1", "{}"),
        act(10, "archive", "p:3", "{}"),
        q(11, "projects", "", false),
    ];
    let refs: Vec<&str> = input.iter().map(String::as_str).collect();
    let out = run_ok(&refs, &f);
    assert_eq!(
        f.calls(),
        [
            "list",
            "new web Some(1)",
            "list",
            "rename 1 Pay",
            "list",
            "move 2 None",
            "move 2 Some(3)",
            "list",
            "archive 1 false",
            "list",
            "archive 3 true",
            "list"
        ]
    );
    let by = |id: u64| out.iter().find(|v| v["id"] == id).unwrap();
    assert_eq!(by(4)["steps"][0]["value"], "Billing");
    // `move` offers top + projects outside the own subtree: moving Billing excludes api.
    let ch: Vec<&str> = by(6)["steps"][0]["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(ch, ["top", "1"]);
    assert_eq!(by(10)["toast"], "unarchived");
}

#[test]
fn global_actions() {
    let f = Fake::default();
    let out = run_ok(
        &[
            HELLO_BARE,
            r#"{"type":"action","id":1,"action":"new-project"}"#,
            r#"{"type":"action","id":2,"action":"new-project-go","inputs":{"name":"x","parent":"2"}}"#,
            r#"{"type":"action","id":3,"action":"new-session"}"#,
            r#"{"type":"action","id":4,"action":"open"}"#,
        ],
        &f,
    );
    assert_eq!(out[1]["steps"][1]["choices"][0]["id"], "top");
    assert!(f.calls().contains(&"new x Some(2)".to_string()));
    assert_eq!(out.last().unwrap()["id"], 4);
    assert!(f.calls().contains(&"open neil://view/sessions".to_string()));
}

#[test]
fn backend_error_is_an_error_message() {
    let f = Fake {
        err: Some("no such project".into()),
        ..Default::default()
    };
    let out = run_ok(&[HELLO, &act(1, "archive", "p:1", "{}")], &f);
    assert_eq!(out[1]["type"], "error");
    assert_eq!(out[1]["message"], "no such project");
    assert_eq!(types(&out), ["ready", "error"]);
}

// ---- CliNeil against a fake NEIL_BIN script ----

fn script(body: &str) -> (tempfile::TempDir, CliNeil) {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("neil");
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    (d, CliNeil::new(p, None))
}

#[cfg(unix)]
#[test]
fn cli_neil_parses_contract_json() {
    let (_d, n) = script(
        r#"case "$*" in
"project list --json") echo '[{"id":3,"name":"api","parent_id":1,"depth":1,"path":"B / api","note":"","account":"work","repos":["a/api"],"archived":false,"children":0,"activities":4}]';;
"project new --parent 1 -- web") echo 7;;
"project dirs 3 --json") echo '[{"path":"/s/api","label":"a/api","source":"repo"}]';;
"spawn --local --detach --project 3 --dir=/s/api --task=-x y --json") echo '{"queued":true,"running":false,"instance":"main","request":"r"}';;
"open neil://project/3 --no-start --json") echo '{"delivered":false,"running":false}'; exit 1;;
*) echo "Error: bad args: $*" >&2; exit 3;;
esac"#,
    );
    let l = n.list().unwrap();
    assert_eq!((l[0].id, l[0].depth, l[0].path.as_str()), (3, 1, "B / api"));
    assert_eq!(n.new_project("web", Some(1)).unwrap(), 7);
    assert_eq!(n.dirs(3).unwrap()[0].path, "/s/api");
    let s = n.spawn_detach(3, "/s/api", "-x y").unwrap();
    assert!(s.queued && !s.running);
    assert_eq!(
        n.open("neil://project/3").unwrap(),
        Opened {
            delivered: false,
            running: false
        }
    );
    // Error: last stderr line, `Error: ` stripped.
    assert_eq!(n.rm(1).unwrap_err(), "bad args: project rm 1");
}

#[cfg(unix)]
#[test]
fn cli_neil_passes_instance_and_times_out() {
    let (d, _) = script(r#"echo "$*" >&2; exit 4"#);
    let n = CliNeil::new(d.path().join("neil"), Some("work".into()));
    assert_eq!(n.rm(2).unwrap_err(), "--instance work project rm 2");
    let (_d, mut n) = script("sleep 5");
    n.timeout = std::time::Duration::from_millis(100);
    let t = std::time::Instant::now();
    assert!(n.list().unwrap_err().contains("timed out"));
    assert!(t.elapsed() < std::time::Duration::from_secs(2));
}

#[cfg(unix)]
#[test]
fn shim_without_neil_and_with_old_neil() {
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../plugins/magic-palette/neil-palette.sh"
    );
    let run = |bin: &str| {
        use std::io::Write;
        let mut c = std::process::Command::new("sh")
            .arg(root)
            .env("NEIL_BIN", bin)
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", "/nonexistent")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin
            .take()
            .unwrap()
            .write_all(b"{\"type\":\"hello\",\"v\":1}\n{\"type\":\"query\",\"id\":4}\n")
            .unwrap();
        String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap()
    };
    let check = |o: String| {
        let l: Vec<&str> = o.lines().collect();
        assert_eq!(l[0], r#"{"type":"ready","v":1}"#, "{o}");
        assert!(
            l[1].contains(r#""id":4"#) && l[1].contains("too old"),
            "{o}"
        );
    };
    check(run("/nonexistent"));
    let (d, _) = script("exit 2");
    check(run(d.path().join("neil").to_str().unwrap()));
}
