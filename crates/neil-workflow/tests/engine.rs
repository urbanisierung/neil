use async_trait::async_trait;
use neil_runner::Secret;
use neil_storage::Db;
use neil_workflow::{
    ClaudeReq, Engine, GhRead, GhWrite, History, Host, Loaded, Origin, ProcOut, ProcSpec, Registry,
    RunOpts, SessionState, Workflow, validate,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Default)]
struct Mock {
    calls: Mutex<Vec<String>>,
    fail_runs: Mutex<u32>,
    question: Mutex<Option<String>>,
    /// What `session_state` reports, in order; then an exit 0.
    states: Mutex<std::collections::VecDeque<SessionState>>,
}
impl Mock {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    fn push(&self, s: String) {
        self.calls.lock().unwrap().push(s);
    }
}

#[async_trait]
impl Host for Mock {
    async fn spawn_claude(&self, r: ClaudeReq) -> Result<String, String> {
        self.push(format!("claude {:?} {}", r.repo, r.prompt));
        if let Some(a) = r.agent {
            self.push(format!("agent {a}"));
        }
        Ok("s1".into())
    }
    async fn session_state(&self, _: &str) -> Result<SessionState, String> {
        if let Some(s) = self.states.lock().unwrap().pop_front() {
            return Ok(s);
        }
        Ok(SessionState {
            ended: true,
            status: "exited".into(),
            exit_code: Some(0),
            turn_done: false,
        })
    }
    async fn terminate(&self, id: &str) -> Result<(), String> {
        self.push(format!("terminate {id}"));
        Ok(())
    }
    async fn pending_question(&self, _: &str) -> Result<Option<String>, String> {
        Ok(self.question.lock().unwrap().clone())
    }
    async fn answer(&self, id: &str, a: &str) -> Result<(), String> {
        self.push(format!("answer {id} {a}"));
        Ok(())
    }
    async fn run_process(&self, p: ProcSpec) -> Result<ProcOut, String> {
        let env: Vec<String> = p
            .env
            .iter()
            .map(|(k, v)| format!("{k}={}", v.expose()))
            .collect();
        self.push(format!("run {:?} {env:?}", p.argv));
        let mut f = self.fail_runs.lock().unwrap();
        if *f > 0 {
            *f -= 1;
            return Ok(ProcOut {
                code: Some(1),
                stdout: String::new(),
                stderr: "boom".into(),
            });
        }
        Ok(ProcOut {
            code: Some(0),
            stdout: format!("{{\"n\": 3, \"env\": {:?}}}", env.join(",")),
            stderr: String::new(),
        })
    }
    async fn gh_read(&self, w: GhRead, pr: &str) -> Result<Value, String> {
        self.push(format!("gh_read {w:?} {pr}"));
        Ok(json!({"state": "OPEN", "checks": "success"}))
    }
    async fn gh_write(&self, w: GhWrite) -> Result<String, String> {
        self.push(format!("gh_write {w:?}"));
        Ok("verified".into())
    }
    async fn notify(&self, t: &str, x: &str) -> Result<(), String> {
        self.push(format!("notify {t}: {x}"));
        Ok(())
    }
    fn secret(&self, name: &str) -> Result<Secret, String> {
        if name == "tok" {
            Secret::from_reader_line(&mut &b"s3cr3t-value\n"[..]).map_err(|e| e.to_string())
        } else {
            Err("no such secret".into())
        }
    }
    fn poll(&self) -> Duration {
        Duration::from_millis(1)
    }
}

fn load(src: &str, origin: Origin, trusted: bool) -> Loaded {
    let wf = Workflow::parse(src).unwrap();
    let errors = validate(&wf, &Registry::builtin());
    Loaded {
        wf,
        path: "/x/wf.toml".into(),
        sha256: "abc".into(),
        origin,
        trusted,
        errors,
    }
}

fn engine(m: Arc<Mock>) -> (Engine, History) {
    let h = History::new(Db::open_in_memory().unwrap()).unwrap();
    (Engine::new(Registry::builtin(), m, Some(h.clone())), h)
}

const FLOW: &str = r#"
name = "demo"
[inputs.repo]
default = "acme/api"
[[step]]
id = "fix"
kind = "claude"
repo = "${{ inputs.repo }}"
prompt = "fix CI in ${{ inputs.repo }}"
[[step]]
id = "count"
kind = "run"
argv = ["tool", "--n", "${{ steps.fix.outputs.session_id }}"]
env = { TOKEN = { secret = "tok" }, PLAIN = "p" }
json = true
[[step]]
id = "tell"
kind = "notify"
if = "steps.count.outputs.json.n == 3"
title = "done"
text = "session ${{ steps.fix.outputs.session_id }}"
[[step]]
id = "never"
kind = "notify"
if = "steps.count.outputs.json.n == 4"
title = "nope"
"#;

#[tokio::test]
async fn runs_steps_passes_outputs_and_redacts_secrets() {
    let m = Arc::new(Mock::default());
    let (e, h) = engine(m.clone());
    let l = load(FLOW, Origin::User, true);
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let r = e
        .run(
            &l,
            RunOpts {
                trigger: "manual".into(),
                sink: Some(tx),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(r.status, "ok", "{:?}", r);
    let st: Vec<_> = r.steps.iter().map(|s| s.status.as_str()).collect();
    assert_eq!(st, ["ok", "ok", "ok", "skipped"]);
    let c = m.calls();
    assert_eq!(c[0], "claude Some(\"acme/api\") fix CI in acme/api");
    assert!(c[1].starts_with("run [\"tool\", \"--n\", \"s1\"]"));
    assert!(
        c[1].contains("TOKEN=s3cr3t-value"),
        "secret reaches the child"
    );
    assert_eq!(c[2], "notify done: session s1");
    // Secret never in outputs, logs or history.
    let out = serde_json::to_string(&r.steps[1].outputs).unwrap();
    assert!(!out.contains("s3cr3t"), "{out}");
    let mut lines = vec![];
    while let Ok(l) = rx.try_recv() {
        lines.push(l.line);
    }
    assert!(lines.iter().all(|l| !l.contains("s3cr3t")));
    let stored = h.logs(&r.run_id, 0).unwrap();
    assert!(!stored.is_empty() && stored.iter().all(|l| !l.line.contains("s3cr3t")));
    let steps = h.steps(&r.run_id).unwrap();
    assert!(
        steps
            .iter()
            .all(|s| !s.outputs.as_ref().unwrap().to_string().contains("s3cr3t"))
    );
    assert_eq!(h.runs(Some("demo"), 5).unwrap()[0].status, "ok");
}

#[tokio::test]
async fn untrusted_repo_workflow_never_runs_but_dry_runs() {
    let m = Arc::new(Mock::default());
    let (e, _) = engine(m.clone());
    let l = load(FLOW, Origin::Repo, false);
    let err = e.run(&l, RunOpts::default()).await.unwrap_err();
    assert!(err.contains("untrusted"), "{err}");
    let r = e
        .run(
            &l,
            RunOpts {
                dry_run: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(r.status, "dry-run");
    assert!(
        m.calls().is_empty(),
        "dry-run executes nothing: {:?}",
        m.calls()
    );
}

#[tokio::test]
async fn invalid_workflow_fails_closed() {
    let m = Arc::new(Mock::default());
    let (e, _) = engine(m.clone());
    let l = load(
        r#"
name = "bad"
[[step]]
id = "a"
kind = "gh"
action = "comment"
pr = "a/b#1"
body = "hi"
retries = 2
[[step]]
id = "b"
kind = "notify"
title = "${{ steps.zzz.outputs.x }}"
[[step]]
id = "c"
kind = "launch_missiles"
"#,
        Origin::User,
        true,
    );
    let all = l.errors.join("\n");
    assert!(all.contains("retries are not allowed on a write"), "{all}");
    assert!(all.contains("steps.zzz.outputs.x"), "{all}");
    assert!(all.contains("unknown kind"), "{all}");
    assert!(e.run(&l, RunOpts::default()).await.is_err());
    assert!(m.calls().is_empty());
}

#[tokio::test(start_paused = true)]
async fn retries_then_succeeds_and_failure_stops_run() {
    let m = Arc::new(Mock::default());
    *m.fail_runs.lock().unwrap() = 2;
    let (e, h) = engine(m.clone());
    let src = r#"
name = "retry"
[[step]]
id = "a"
kind = "run"
argv = ["x"]
retries = 2
backoff = "1s"
[[step]]
id = "b"
kind = "run"
argv = ["y"]
[[step]]
id = "c"
kind = "notify"
title = "after"
"#;
    let r = e
        .run(&load(src, Origin::User, true), RunOpts::default())
        .await
        .unwrap();
    assert_eq!(r.status, "ok");
    assert_eq!(r.steps[0].attempts, 3);
    assert_eq!(
        h.steps(&r.run_id)
            .unwrap()
            .iter()
            .filter(|s| s.step_id == "a")
            .count(),
        3
    );

    *m.fail_runs.lock().unwrap() = 1;
    let src2 = src.replace("retries = 2", "retries = 0");
    let r = e
        .run(&load(&src2, Origin::User, true), RunOpts::default())
        .await
        .unwrap();
    assert_eq!(r.status, "failed");
    assert_eq!(r.steps.len(), 1, "stops after the failed step");
    assert_eq!(
        m.calls().iter().filter(|c| c.starts_with("notify")).count(),
        1
    );
}

#[tokio::test(start_paused = true)]
async fn timeout_fails_step() {
    let m = Arc::new(Mock::default());
    let (e, _) = engine(m);
    let src = r#"
name = "slow"
[[step]]
id = "w"
kind = "wait"
for = "1h"
timeout = "1m"
"#;
    let r = e
        .run(&load(src, Origin::User, true), RunOpts::default())
        .await
        .unwrap();
    assert_eq!(r.status, "failed");
    assert!(r.steps[0].error.as_deref().unwrap().contains("timed out"));
}

#[tokio::test(start_paused = true)]
async fn timeout_terminates_the_steps_session() {
    let m = Arc::new(Mock::default());
    // Never ends: no exit, no finished turn.
    m.states
        .lock()
        .unwrap()
        .extend((0..100_000).map(|_| SessionState {
            ended: false,
            status: "running".into(),
            exit_code: None,
            turn_done: false,
        }));
    let (e, _) = engine(m.clone());
    let src = r#"
name = "slow"
[[step]]
id = "c"
kind = "claude"
prompt = "x"
timeout = "1m"
"#;
    let r = e
        .run(&load(src, Origin::User, true), RunOpts::default())
        .await
        .unwrap();
    assert_eq!(r.status, "failed");
    assert!(r.steps[0].error.as_deref().unwrap().contains("timed out"));
    assert_eq!(m.calls().iter().filter(|c| *c == "terminate s1").count(), 1);
}

#[tokio::test]
async fn second_live_run_and_duplicate_event_are_skipped() {
    let m = Arc::new(Mock::default());
    let (e, h) = engine(m);
    let l = load(FLOW, Origin::User, true);
    let o = || RunOpts {
        dedupe: Some("event:7".into()),
        trigger: "event:x".into(),
        ..Default::default()
    };
    assert_eq!(e.run(&l, o()).await.unwrap().status, "ok");
    assert_eq!(e.run(&l, o()).await.unwrap().status, "skipped");
    // A live run blocks another one.
    h.start(&neil_workflow::history::NewRun {
        id: "live",
        workflow: "demo",
        sha256: "x",
        trigger: "manual",
        dedupe: None,
        inputs: &json!({}),
        dry_run: false,
        now: neil_workflow::engine::now_unix(),
    })
    .unwrap();
    let r = e.run(&l, RunOpts::default()).await.unwrap();
    assert_eq!(r.status, "skipped");
    assert_eq!(r.run_id, "live");
}

#[tokio::test]
async fn answer_only_into_own_sessions_and_when() {
    let m = Arc::new(Mock::default());
    *m.question.lock().unwrap() = Some("Run the tests? (y/n)".into());
    let (e, _) = engine(m.clone());
    let own = r#"
name = "ans"
[[step]]
id = "s"
kind = "claude"
prompt = "go"
[[step]]
id = "a"
kind = "answer"
session = "${{ steps.s.outputs.session_id }}"
answer = "y"
when = "question.contains('tests')"
[[step]]
id = "b"
kind = "answer"
session = "${{ steps.s.outputs.session_id }}"
answer = "n"
when = "question.contains('deploy')"
"#;
    let r = e
        .run(&load(own, Origin::User, true), RunOpts::default())
        .await
        .unwrap();
    assert_eq!(r.status, "ok", "{r:?}");
    assert_eq!(r.steps[1].outputs["answered"], json!(true));
    assert_eq!(r.steps[2].outputs["answered"], json!(false));
    assert_eq!(
        m.calls().iter().filter(|c| c.starts_with("answer")).count(),
        1
    );

    let foreign = r#"
name = "ans2"
[inputs.sid]
required = true
[[step]]
id = "a"
kind = "answer"
session = "${{ inputs.sid }}"
answer = "y"
"#;
    let mut i = BTreeMap::new();
    i.insert("sid".to_string(), "other".to_string());
    let r = e
        .run(
            &load(foreign, Origin::User, true),
            RunOpts {
                inputs: i,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(r.status, "failed");
    assert!(
        r.steps[0]
            .error
            .as_deref()
            .unwrap()
            .contains("not started by this run")
    );
}

#[tokio::test]
async fn inputs_required_and_unknown() {
    let m = Arc::new(Mock::default());
    let (e, _) = engine(m);
    let src = r#"
name = "in"
[inputs.pr]
required = true
[[step]]
id = "v"
kind = "gh"
action = "view"
pr = "${{ inputs.pr }}"
"#;
    let l = load(src, Origin::User, true);
    assert!(
        e.run(&l, RunOpts::default())
            .await
            .unwrap_err()
            .contains("required")
    );
    let mut i = BTreeMap::new();
    i.insert("nope".to_string(), "1".to_string());
    assert!(
        e.run(
            &l,
            RunOpts {
                inputs: i,
                ..Default::default()
            }
        )
        .await
        .unwrap_err()
        .contains("unknown input")
    );
}

#[tokio::test]
async fn templated_value_rendering_to_an_option_is_refused_at_run_time() {
    let src = r#"
name = "opt"
[inputs.r]
required = true
[[step]]
id = "fetch"
kind = "run"
argv = ["git", "fetch", "${{ inputs.r }}"]
[[step]]
id = "safe"
kind = "run"
argv = ["git", "fetch", "--", "${{ inputs.r }}"]
"#;
    let l = load(src, Origin::User, true);
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    let run = |r: &str| {
        let mut inputs = BTreeMap::new();
        inputs.insert("r".to_string(), r.to_string());
        RunOpts {
            trigger: "manual".into(),
            inputs,
            ..Default::default()
        }
    };
    // A value that becomes an option: the step fails, nothing is spawned.
    let m = Arc::new(Mock::default());
    let (e, _) = engine(m.clone());
    let r = e
        .run(&l, run("--upload-pack=touch /tmp/pwned"))
        .await
        .unwrap();
    assert_eq!(r.status, "failed");
    assert!(
        r.steps[0].error.as_deref().unwrap_or("").contains("option"),
        "{:?}",
        r.steps[0]
    );
    assert!(m.calls().is_empty(), "{:?}", m.calls());
    // A plain value runs both steps.
    let m = Arc::new(Mock::default());
    let (e, _) = engine(m.clone());
    let r = e.run(&l, run("origin")).await.unwrap();
    assert_eq!(r.status, "ok", "{r:?}");
    assert_eq!(m.calls().len(), 2);
}

#[tokio::test]
async fn templating_into_a_wrapped_shell_never_runs() {
    let m = Arc::new(Mock::default());
    let (e, _) = engine(m.clone());
    let l = load(
        r#"
name = "wrapped"
[inputs.q]
default = "x; rm -rf ~"
[[step]]
id = "a"
kind = "run"
argv = ["env", "sh", "-c", "echo ${{ inputs.q }}"]
"#,
        Origin::User,
        true,
    );
    assert!(l.errors.join("\n").contains("refused"), "{:?}", l.errors);
    assert!(e.run(&l, RunOpts::default()).await.is_err());
    assert!(m.calls().is_empty());
}

fn agent_flow(extra: &str) -> String {
    format!("name = \"ag\"\n[[step]]\nid = \"a\"\nkind = \"claude\"\nprompt = \"go\"\n{extra}\n")
}

fn errs(src: &str) -> Vec<String> {
    validate(&Workflow::parse(src).unwrap(), &Registry::builtin())
}

#[test]
fn step_agent_is_validated_at_load() {
    assert!(errs(&agent_flow("")).is_empty());
    assert!(errs(&agent_flow("agent = \"claude\"")).is_empty());
    assert!(errs(&agent_flow("agent = \"claude\"\nwhere = \"cloud\"")).is_empty());
    assert!(errs(&agent_flow("agent = \"opencode\"\nwhere = \"local\"")).is_empty());
    for bad in [
        "agent = \"opencode\"",
        "agent = \"opencode\"\nwhere = \"cloud\"",
    ] {
        let e = errs(&agent_flow(bad));
        assert!(
            e.iter()
                .any(|m| m.contains("opencode") && m.contains("local")),
            "{e:?}"
        );
    }
    assert!(errs(&agent_flow("agent = \"codex\"\nwhere = \"local\"")).is_empty());
    let e = errs(&agent_flow("agent = \"codex\""));
    assert!(
        e.iter().any(|m| m.contains("codex") && m.contains("local")),
        "{e:?}"
    );
    let e = errs(&agent_flow("agent = \"Not An Agent\"\nwhere = \"local\""));
    assert!(!e.is_empty(), "an invalid agent name must be refused");
}

#[tokio::test]
async fn step_agent_reaches_the_host() {
    let m = Arc::new(Mock::default());
    let (e, _) = engine(m.clone());
    let wf = load(
        &agent_flow("agent = \"opencode\"\nwhere = \"local\""),
        Origin::User,
        true,
    );
    assert!(wf.errors.is_empty(), "{:?}", wf.errors);
    let r = e
        .run(
            &wf,
            RunOpts {
                trigger: "manual".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(r.status, "ok", "{r:?}");
    assert!(
        m.calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c == "agent opencode")
    );
}

// ---- claude step: a finished turn completes it ----

fn running(turn_done: bool) -> SessionState {
    SessionState {
        ended: false,
        status: "running".into(),
        exit_code: None,
        turn_done,
    }
}

const ONE_CLAUDE: &str = r#"
name = "one"
[[step]]
id = "fix"
kind = "claude"
prompt = "fix it"
timeout = "5s"
"#;

async fn run_one(m: Arc<Mock>) -> neil_workflow::RunReport {
    let (e, _) = engine(m);
    let l = load(ONE_CLAUDE, Origin::User, true);
    e.run(&l, RunOpts::default()).await.unwrap()
}

#[tokio::test]
async fn claude_step_completes_when_the_turn_finishes_and_ends_its_session() {
    let m = Arc::new(Mock::default());
    // working, then blocked on a prompt (still running, no finished turn), then done
    m.states
        .lock()
        .unwrap()
        .extend([running(false), running(false), running(true)]);
    let r = run_one(m.clone()).await;
    assert_eq!(r.status, "ok", "{r:?}");
    let o = &r.steps[0].outputs;
    assert_eq!(o["status"], "done");
    assert_eq!(o["session_id"], "s1");
    assert!(o["exit_code"].is_null());
    assert_eq!(m.calls().last().unwrap(), "terminate s1");
}

#[tokio::test]
async fn claude_step_still_completes_on_exit_and_fails_on_error_exit() {
    let m = Arc::new(Mock::default());
    let r = run_one(m.clone()).await;
    assert_eq!(r.status, "ok");
    assert_eq!(r.steps[0].outputs["status"], "exited");
    assert!(!m.calls().iter().any(|c| c.starts_with("terminate")));
    let m = Arc::new(Mock::default());
    m.states.lock().unwrap().push_back(SessionState {
        ended: true,
        status: "failed".into(),
        exit_code: Some(1),
        turn_done: false,
    });
    let r = run_one(m).await;
    assert_eq!(r.status, "failed");
}

// ---- approve: only in a run the person confirmed by hand ----------------------------------

const APPROVE: &str = r#"
name = "appr"
"#;
const APPROVE_STEP: &str = r#"
[[step]]
id = "ok"
kind = "gh"
action = "approve"
pr = "acme/api#7"
"#;
fn approve_wf(mid: &str) -> String {
    format!("{APPROVE}{mid}{APPROVE_STEP}")
}

#[test]
fn approve_takes_no_body_and_never_a_schedule_or_event() {
    assert!(
        errs(&approve_wf("")).is_empty(),
        "{:?}",
        errs(&approve_wf(""))
    );
    assert!(!errs(&format!("{}body = \"x\"\n", approve_wf(""))).is_empty());
    let sched = approve_wf("[schedule]\nevery = \"1h\"\nprofile = \"p\"\n");
    assert!(
        errs(&sched)
            .iter()
            .any(|e| e.contains("never runs unattended")),
        "{:?}",
        errs(&sched)
    );
    let ev = approve_wf("[[trigger]]\nkind = \"event\"\nevent = \"session.exited\"\n");
    assert!(
        errs(&ev)
            .iter()
            .any(|e| e.contains("never runs unattended")),
        "{:?}",
        errs(&ev)
    );
}

#[tokio::test]
async fn approve_runs_only_when_confirmed_by_hand() {
    let l = load(&approve_wf(""), Origin::User, true);
    for (trigger, confirm) in [("manual", false), ("palette", true), ("schedule", true)] {
        let m = Arc::new(Mock::default());
        let (e, _) = engine(m.clone());
        let r = e
            .run(
                &l,
                RunOpts {
                    trigger: trigger.into(),
                    confirm_approve: confirm,
                    ..Default::default()
                },
            )
            .await;
        assert!(r.is_err(), "{trigger} {confirm}");
        assert!(m.calls().is_empty(), "{trigger}: {:?}", m.calls());
    }
    let m = Arc::new(Mock::default());
    let (e, _) = engine(m.clone());
    let r = e
        .run(
            &l,
            RunOpts {
                trigger: "manual".into(),
                confirm_approve: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(r.status, "ok", "{r:?}");
    assert!(
        m.calls()
            .iter()
            .any(|c| c.contains("Approve") && c.contains("acme/api#7")),
        "{:?}",
        m.calls()
    );
    // A dry run needs no confirmation and writes nothing.
    let m = Arc::new(Mock::default());
    let (e, _) = engine(m.clone());
    let r = e
        .run(
            &l,
            RunOpts {
                trigger: "manual".into(),
                dry_run: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(r.status, "dry-run");
    assert!(m.calls().iter().all(|c| !c.contains("gh_write")));
}
