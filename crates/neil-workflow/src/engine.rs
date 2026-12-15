//! Runs one workflow: inputs → steps (if / timeout / retries) → history + live log.
use crate::{
    discover::Loaded,
    dur,
    history::{History, LogRow, NewRun, Start, StepRow},
    host::Host,
    kinds::{Outputs, Registry, StepCx, vars},
    redact::RunRedactor,
    template,
};
use neil_rules::Expr;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc::UnboundedSender;

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30 * 60);
pub const DEFAULT_BACKOFF: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq)]
pub struct LogLine {
    pub run_id: String,
    pub workflow: String,
    pub step: Option<String>,
    pub line: String,
    pub ts: i64,
}

#[derive(Default)]
pub struct RunOpts {
    pub inputs: BTreeMap<String, String>,
    /// Event that fired the run (`event.*` in templates / CEL).
    pub event: Option<Value>,
    /// `manual`, `cron`, `event:<kind>`, `palette`.
    pub trigger: String,
    /// At most one run per (workflow, dedupe), e.g. the event id.
    pub dedupe: Option<String>,
    pub dry_run: bool,
    /// The person starting this run confirmed its approve steps. Set only by an explicit,
    /// interactive request (`neil wf run --confirm-approve`); never by a schedule or event.
    pub confirm_approve: bool,
    /// Whole-run limit (`[schedule] max_runtime`); exceeded ⇒ the run fails.
    pub max_runtime: Option<Duration>,
    pub sink: Option<UnboundedSender<LogLine>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StepReport {
    pub id: String,
    pub status: String,
    pub attempts: u32,
    pub outputs: Outputs,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunReport {
    pub run_id: String,
    /// `ok`, `failed`, `dry-run`, `skipped` (already running / duplicate event).
    pub status: String,
    pub steps: Vec<StepReport>,
    pub error: Option<String>,
}

pub struct Engine {
    pub registry: Registry,
    pub host: Arc<dyn Host>,
    pub history: Option<History>,
    pub clock: Arc<dyn Fn() -> i64 + Send + Sync>,
}

/// Whether any step of `l` needs the person's confirmation (`gh` `approve`).
pub fn needs_confirm(reg: &Registry, l: &Loaded) -> bool {
    l.wf.steps
        .iter()
        .any(|s| reg.get(&s.kind).is_some_and(|k| k.needs_confirm(&s.params)))
}

pub fn now_unix() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// Declared defaults + given values; unknown or missing required ⇒ error.
pub fn resolve_inputs(
    l: &Loaded,
    given: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for k in given.keys() {
        if !l.wf.inputs.contains_key(k) {
            return Err(format!("unknown input {k:?}"));
        }
    }
    for (k, d) in &l.wf.inputs {
        match given.get(k).or(d.default.as_ref()) {
            Some(v) => {
                out.insert(k.clone(), v.clone());
            }
            None if d.required => return Err(format!("input {k:?} is required")),
            None => {
                out.insert(k.clone(), String::new());
            }
        }
    }
    Ok(out)
}

struct Logger<'a> {
    run_id: String,
    workflow: String,
    seq: AtomicI64,
    history: Option<&'a History>,
    sink: Option<UnboundedSender<LogLine>>,
    redact: &'a RunRedactor,
    clock: &'a (dyn Fn() -> i64 + Send + Sync),
}
impl Logger<'_> {
    fn line(&self, step: Option<&str>, s: &str) {
        let line = self.redact.redact(s);
        let ts = (self.clock)();
        let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(h) = self.history {
            let _ = h.log(
                &self.run_id,
                &LogRow {
                    seq,
                    ts,
                    step: step.map(String::from),
                    line: line.clone(),
                },
            );
        }
        if let Some(tx) = &self.sink {
            let _ = tx.send(LogLine {
                run_id: self.run_id.clone(),
                workflow: self.workflow.clone(),
                step: step.map(String::from),
                line,
                ts,
            });
        }
    }
}

impl Engine {
    pub fn new(registry: Registry, host: Arc<dyn Host>, history: Option<History>) -> Self {
        Self {
            registry,
            host,
            history,
            clock: Arc::new(now_unix),
        }
    }

    /// Fail closed: errors before anything runs come back as `Err`.
    pub async fn run(&self, l: &Loaded, o: RunOpts) -> Result<RunReport, String> {
        if !l.errors.is_empty() {
            return Err(format!(
                "{} is invalid:\n  {}",
                l.wf.name,
                l.errors.join("\n  ")
            ));
        }
        if !l.trusted && !o.dry_run {
            return Err(format!(
                "{} is an untrusted repository workflow; review it, then `neil wf trust {}`",
                l.wf.name,
                l.path.display()
            ));
        }
        let inputs = resolve_inputs(l, &o.inputs)?;
        if !o.dry_run && needs_confirm(&self.registry, l) {
            if o.trigger != "manual" {
                return Err(format!(
                    "{} has an approve step: it runs only by hand (`neil wf run`), not from {}",
                    l.wf.name, o.trigger
                ));
            }
            if !o.confirm_approve {
                return Err(format!(
                    "{} has an approve step: confirm with `neil wf run {} --confirm-approve`",
                    l.wf.name, l.wf.name
                ));
            }
        }
        let redact = RunRedactor::default();
        let run_id = uuid::Uuid::now_v7().to_string();
        let now = (self.clock)();
        let mut inputs_json = json!(inputs);
        redact.redact_json(&mut inputs_json);
        if let Some(h) = &self.history {
            match h.start(&NewRun {
                id: &run_id,
                workflow: &l.wf.name,
                sha256: &l.sha256,
                trigger: &o.trigger,
                dedupe: o.dedupe.as_deref(),
                inputs: &inputs_json,
                dry_run: o.dry_run,
                now,
            })? {
                Start::Started => {}
                Start::AlreadyRunning(id) => {
                    return Ok(RunReport {
                        run_id: id,
                        status: "skipped".into(),
                        steps: vec![],
                        error: Some(format!("{} is already running", l.wf.name)),
                    });
                }
                Start::Duplicate => {
                    return Ok(RunReport {
                        run_id: String::new(),
                        status: "skipped".into(),
                        steps: vec![],
                        error: Some("this event already ran the workflow".into()),
                    });
                }
            }
        }
        let hb = self.history.clone().map(|h| {
            let (id, clock) = (run_id.clone(), self.clock.clone());
            tokio::spawn(neil_core::task::boxed(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    let _ = h.heartbeat(&id, clock());
                }
            }))
        });
        let log = Logger {
            run_id: run_id.clone(),
            workflow: l.wf.name.clone(),
            seq: AtomicI64::new(0),
            history: self.history.as_ref(),
            sink: o.sink.clone(),
            redact: &redact,
            clock: &*self.clock,
        };
        log.line(
            None,
            &format!(
                "{} {} ({})",
                if o.dry_run { "dry-run" } else { "run" },
                l.wf.name,
                o.trigger
            ),
        );
        let ctx = json!({
            "inputs": inputs,
            "steps": {},
            "event": o.event.clone().unwrap_or(json!({})),
            "run": {"id": run_id},
            "workflow": {"name": l.wf.name},
        });
        let (status, steps, error) = match o.max_runtime {
            None => self.steps(l, ctx, &o, &log, &redact).await,
            Some(d) => tokio::time::timeout(d, self.steps(l, ctx, &o, &log, &redact))
                .await
                .unwrap_or_else(|_| {
                    (
                        "failed".into(),
                        vec![],
                        Some(format!("max runtime of {}s exceeded", d.as_secs())),
                    )
                }),
        };
        log.line(
            None,
            &format!(
                "{status}{}",
                error.as_ref().map(|e| format!(": {e}")).unwrap_or_default()
            ),
        );
        if let Some(h) = hb {
            h.abort();
        }
        if let Some(h) = &self.history {
            h.finish(&run_id, &status, error.as_deref(), (self.clock)())?;
        }
        Ok(RunReport {
            run_id,
            status,
            steps,
            error,
        })
    }

    async fn steps(
        &self,
        l: &Loaded,
        mut ctx: Value,
        o: &RunOpts,
        log: &Logger<'_>,
        redact: &RunRedactor,
    ) -> (String, Vec<StepReport>, Option<String>) {
        let sessions = Mutex::new(vec![]);
        let default_timeout =
            l.wf.defaults
                .timeout
                .as_deref()
                .and_then(|t| dur::parse(t).ok())
                .unwrap_or(DEFAULT_TIMEOUT);
        let mut reports = vec![];
        for s in &l.wf.steps {
            let sid = Some(s.id.as_str());
            let set = |ctx: &mut Value, status: &str, out: &Outputs| {
                ctx["steps"][&s.id] = json!({"status": status, "outputs": out});
            };
            let mut rep = StepReport {
                id: s.id.clone(),
                status: "skipped".into(),
                attempts: 0,
                outputs: Outputs::new(),
                error: None,
            };
            if let Some(c) = &s.cond {
                match Expr::compile(c).and_then(|e| e.eval_bool(&vars(&ctx))) {
                    Ok(true) => {}
                    Ok(false) => {
                        log.line(sid, &format!("skipped: if {c}"));
                        set(&mut ctx, "skipped", &rep.outputs);
                        self.record(log, s.id.as_str(), 0, &rep);
                        reports.push(rep);
                        continue;
                    }
                    Err(e) if o.dry_run => {
                        log.line(sid, &format!("if {c} (decided at run time: {e})"))
                    }
                    Err(e) => {
                        rep.status = "failed".into();
                        rep.error = Some(format!("if: {e}"));
                    }
                }
            }
            let Some(kind) = self.registry.get(&s.kind).cloned() else {
                return (
                    "failed".into(),
                    reports,
                    Some(format!("unknown kind {}", s.kind)),
                );
            };
            let params = if rep.status == "failed" {
                None
            } else {
                match template::render_table(&s.params, kind.raw_keys(), &ctx, o.dry_run) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        rep.status = "failed".into();
                        rep.error = Some(e);
                        None
                    }
                }
            };
            if let Some(params) = params {
                if o.dry_run {
                    log.line(sid, &format!("would {}", kind.describe(&params)));
                    rep.status = "dry-run".into();
                } else {
                    let timeout = s
                        .timeout
                        .as_deref()
                        .and_then(|t| dur::parse(t).ok())
                        .unwrap_or(default_timeout);
                    let backoff = s
                        .backoff
                        .as_deref()
                        .and_then(|t| dur::parse(t).ok())
                        .unwrap_or(DEFAULT_BACKOFF);
                    // Belt and braces: validation already refuses retries on writes.
                    let tries = if kind.is_write(&params) {
                        1
                    } else {
                        s.retries + 1
                    };
                    let line = |x: &str| log.line(sid, x);
                    for attempt in 1..=tries {
                        rep.attempts = attempt;
                        let started = (self.clock)();
                        log.line(sid, &format!("{} (attempt {attempt}/{tries})", s.kind));
                        let cx = StepCx {
                            host: &*self.host,
                            params: &params,
                            raw: &s.params,
                            step_id: &s.id,
                            ctx: &ctx,
                            log: &line,
                            redact,
                            sessions: &sessions,
                            approve_confirmed: o.confirm_approve && o.trigger == "manual",
                        };
                        let before = sessions.lock().expect("lock").len();
                        let r = match tokio::time::timeout(timeout, kind.run(&cx)).await {
                            Ok(r) => r,
                            Err(_) => {
                                // Stop the sessions this attempt started, not just fail the step.
                                let mine: Vec<String> =
                                    sessions.lock().expect("lock")[before..].to_vec();
                                for id in mine {
                                    match self.host.terminate(&id).await {
                                        Ok(()) => {
                                            log.line(sid, &format!("session {id} terminated"))
                                        }
                                        Err(e) => log.line(
                                            sid,
                                            &format!("session {id} not terminated: {e}"),
                                        ),
                                    }
                                }
                                Err(format!("timed out after {}s", timeout.as_secs()))
                            }
                        };
                        match r {
                            Ok(mut out) => {
                                let mut v = Value::Object(std::mem::take(&mut out));
                                redact.redact_json(&mut v);
                                if let Value::Object(m) = v {
                                    rep.outputs = m;
                                }
                                rep.status = "ok".into();
                                rep.error = None;
                            }
                            Err(e) => {
                                let e = redact.redact(&e);
                                log.line(sid, &format!("error: {e}"));
                                rep.status = "failed".into();
                                rep.error = Some(e);
                            }
                        }
                        self.record_at(log, &s.id, attempt, &rep, started);
                        if rep.status == "ok" || attempt == tries {
                            break;
                        }
                        log.line(sid, &format!("retry in {}s", backoff.as_secs()));
                        tokio::time::sleep(backoff).await;
                    }
                }
            }
            if rep.attempts == 0 {
                self.record(log, &s.id, 0, &rep);
            }
            set(&mut ctx, &rep.status, &rep.outputs);
            let failed = rep.status == "failed";
            let err = rep.error.clone();
            reports.push(rep);
            if failed && !s.continue_on_error {
                return (
                    "failed".into(),
                    reports,
                    Some(format!("step {}: {}", s.id, err.unwrap_or_default())),
                );
            }
        }
        let st = if o.dry_run { "dry-run" } else { "ok" };
        (st.into(), reports, None)
    }

    fn record(&self, log: &Logger, id: &str, attempt: u32, r: &StepReport) {
        self.record_at(log, id, attempt, r, (self.clock)());
    }
    fn record_at(&self, log: &Logger, id: &str, attempt: u32, r: &StepReport, started: i64) {
        if let Some(h) = &self.history {
            let _ = h.step(
                &log.run_id,
                &StepRow {
                    step_id: id.into(),
                    attempt,
                    status: r.status.clone(),
                    started,
                    ended: Some((self.clock)()),
                    outputs: Some(Value::Object(r.outputs.clone())),
                    error: r.error.clone(),
                },
            );
        }
    }
}
