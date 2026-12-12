//! Schedules (`[schedule]`) and event triggers. Events are read from the shared sqlite event table, so a
//! scheduler in one process sees sessions hosted by another.
use crate::{
    def::Trigger,
    discover::Loaded,
    engine::{Engine, LogLine, RunOpts},
    history::History,
    host::parse_pr,
    kinds::vars,
    schedule::{self, Spec, Why},
    template,
};
use neil_rules::Expr;
use serde_json::{Value, json};
use std::{collections::BTreeMap, future::Future, sync::Arc, time::Duration};
use tokio::sync::mpsc::UnboundedSender;

/// Event as seen by triggers: its data plus `id`, `kind`, `session_id`, and `pr` / `repo`
/// when the data has a pull request URL.
pub fn event_value(id: i64, session_id: &str, kind: &str, data: &Value) -> Value {
    let mut m = data.as_object().cloned().unwrap_or_default();
    m.insert("id".into(), json!(id));
    m.insert("kind".into(), json!(kind));
    m.insert("session_id".into(), json!(session_id));
    if let Some(url) = data.get("url").and_then(Value::as_str)
        && let Ok((repo, n)) = parse_pr(url)
    {
        m.insert("pr".into(), json!(format!("{repo}#{n}")));
        m.insert("repo".into(), json!(repo.to_string()));
    }
    Value::Object(m)
}

/// Inputs for the first event trigger of `l` that matches `ev`, if any.
pub fn event_inputs(l: &Loaded, ev: &Value) -> Option<Result<BTreeMap<String, String>, String>> {
    let kind = ev.get("kind").and_then(Value::as_str)?;
    for t in &l.wf.triggers {
        let Trigger::Event {
            event,
            cond,
            inputs,
        } = t
        else {
            continue;
        };
        if event != kind {
            continue;
        }
        if let Some(c) = cond {
            let v = vars(&json!({})).with("event", ev.clone());
            match Expr::compile(c).and_then(|e| e.eval_bool(&v)) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(e) => return Some(Err(format!("trigger if: {e}"))),
            }
        }
        let ctx = json!({"event": ev, "workflow": {"name": l.wf.name}});
        let mut out = BTreeMap::new();
        for (k, v) in inputs {
            match template::render(v, &ctx, false) {
                Ok(s) => {
                    out.insert(k.clone(), s);
                }
                Err(e) => return Some(Err(e)),
            }
        }
        return Some(Ok(out));
    }
    None
}

pub fn event_kinds(ls: &[Loaded]) -> Vec<String> {
    let mut v: Vec<String> = ls
        .iter()
        .filter(|l| l.runnable())
        .flat_map(|l| &l.wf.triggers)
        .filter_map(|t| match t {
            Trigger::Event { event, .. } => Some(event.clone()),
            _ => None,
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

/// The engine for scheduled runs of one profile. Its host must use exactly that profile
/// (notify bridges, secrets, session profile). `Err` ⇒ the run is not started.
pub type EngineFor = Box<dyn Fn(&str) -> Result<Arc<Engine>, String> + Send + Sync>;

pub struct Scheduler {
    /// Event-triggered runs.
    pub engine: Arc<Engine>,
    /// Scheduled runs: always the schedule's own `profile`.
    pub engine_for: EngineFor,
    pub history: History,
    /// Re-read every tick so edits and new trust pins apply without a restart.
    pub load: Box<dyn Fn() -> Vec<Loaded> + Send + Sync>,
    pub sink: Option<UnboundedSender<LogLine>>,
    pub every: Duration,
}

/// Options for a scheduled run (tick, catch-up, queue, or "run now").
pub fn sched_opts(spec: &Spec, trigger: &str, dedupe: Option<String>) -> RunOpts {
    RunOpts {
        inputs: spec.inputs.clone(),
        trigger: trigger.into(),
        dedupe,
        max_runtime: spec.max_runtime,
        ..Default::default()
    }
}

impl Scheduler {
    fn note(&self, workflow: &str, line: String) {
        if let Some(tx) = &self.sink {
            let _ = tx.send(LogLine {
                run_id: String::new(),
                workflow: workflow.into(),
                step: None,
                line,
                ts: crate::engine::now_unix(),
            });
        }
    }

    fn launch_with(&self, eng: Arc<Engine>, l: Loaded, o: RunOpts) {
        let sink = self.sink.clone();
        tokio::spawn(neil_core::task::boxed(async move {
            let name = l.wf.name.clone();
            let r = eng
                .run(
                    &l,
                    RunOpts {
                        sink: sink.clone(),
                        ..o
                    },
                )
                .await;
            if let (Err(e), Some(tx)) = (r, sink) {
                let _ = tx.send(LogLine {
                    run_id: String::new(),
                    workflow: name,
                    step: None,
                    line: format!("not started: {e}"),
                    ts: crate::engine::now_unix(),
                });
            }
        }));
    }

    fn launch(&self, l: Loaded, o: RunOpts) {
        self.launch_with(self.engine.clone(), l, o);
    }

    /// Due schedules at `now` (Unix seconds, wall clock). State lives in sqlite, so a
    /// restart, a second process or a long sleep sees the same next run.
    pub fn tick_schedules(&self, ls: &[Loaded], now: i64) {
        for l in ls {
            let Some(def) = &l.wf.schedule else { continue };
            let Ok(spec) = Spec::compile(def) else {
                continue; // validation already made the workflow not runnable
            };
            let name = &l.wf.name;
            let Ok(mut st) = self.history.sched_state(name) else {
                continue;
            };
            let running = self.history.running(name, now).unwrap_or(true);
            let plan = schedule::decide(&spec, name, &mut st, now, running);
            // Instances of one profile share the slot: the leader claims it, the others
            // count it as done, or keep it due (state not saved) until one of them has.
            // The engine first: a run that cannot start never claims (and so is not lost
            // for the other instances).
            let eng = plan.run.as_ref().map(|_| (self.engine_for)(&spec.profile));
            let gate = match (plan.run.as_ref(), eng.as_ref()) {
                (Some((slot, _)), Some(Ok(_))) => {
                    let due = spec.fire_at(name, *slot) * 1000;
                    Some(neil_core::instance::slot(
                        &spec.profile,
                        &format!("wf:{name}:{slot}"),
                        due,
                    ))
                }
                _ => None,
            };
            if gate == Some(neil_core::instance::Slot::Wait) {
                continue;
            }
            if let Err(e) = self.history.save_sched(name, &st) {
                self.note(name, format!("schedule state not saved: {e}"));
                continue; // fail closed: never run without a persisted next slot
            }
            for n in plan.notes {
                self.note(name, n);
            }
            let Some((slot, why)) = plan.run else {
                continue;
            };
            let eng = match eng {
                Some(Ok(eng)) if gate == Some(neil_core::instance::Slot::Run) => eng,
                Some(Err(e)) => {
                    self.note(
                        name,
                        format!("not started: profile {:?}: {e}", spec.profile),
                    );
                    continue;
                }
                _ => continue,
            };
            let (trigger, dedupe) = match why {
                Why::Due => ("schedule", format!("sched:{slot}")),
                Why::CatchUp => ("schedule:missed", format!("sched:{slot}")),
                Why::Queued => ("schedule:queued", format!("sched:{slot}")),
            };
            self.launch_with(eng, l.clone(), sched_opts(&spec, trigger, Some(dedupe)));
        }
    }

    /// One pass: schedules at `now`, then events after `last_event`.
    pub fn tick(&self, now: i64, last_event: &mut i64) {
        let ls: Vec<Loaded> = (self.load)().into_iter().filter(Loaded::runnable).collect();
        self.tick_schedules(&ls, now);
        let kinds = event_kinds(&ls);
        let Ok(evs) = self.history.events_after(*last_event, &kinds) else {
            return;
        };
        for (id, sid, kind, data) in evs {
            *last_event = (*last_event).max(id);
            let ev = event_value(id, &sid, &kind, &data);
            for l in &ls {
                match event_inputs(l, &ev) {
                    None => {}
                    Some(Ok(inputs)) => self.launch(
                        l.clone(),
                        RunOpts {
                            inputs,
                            event: Some(ev.clone()),
                            trigger: format!("event:{kind}"),
                            dedupe: Some(format!("event:{id}")),
                            ..Default::default()
                        },
                    ),
                    Some(Err(e)) => {
                        if let Some(tx) = &self.sink {
                            let _ = tx.send(LogLine {
                                run_id: String::new(),
                                workflow: l.wf.name.clone(),
                                step: None,
                                line: format!("trigger skipped: {e}"),
                                ts: crate::engine::now_unix(),
                            });
                        }
                    }
                }
            }
        }
    }

    /// Runs until `shutdown`. Only events after start fire; schedules resume from sqlite.
    pub async fn serve(self, shutdown: impl Future<Output = ()>) {
        let mut last_event = self.history.last_event_id();
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                _ = &mut shutdown => break,
                _ = tokio::time::sleep(self.every) => {}
            }
            // Wall clock every tick: after sleep / wake (monotonic timers may pause) the
            // next tick sees the real time and the `missed` policy applies.
            self.tick(crate::engine::now_unix(), &mut last_event);
        }
    }
}
