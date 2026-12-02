//! Cron and event triggers. Events are read from the shared sqlite event table, so a
//! scheduler in one process sees sessions hosted by another.
use crate::{
    cron::Cron,
    def::Trigger,
    discover::Loaded,
    engine::{Engine, LogLine, RunOpts},
    history::History,
    host::parse_pr,
    kinds::vars,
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

pub fn cron_due(l: &Loaded, t: time::OffsetDateTime) -> bool {
    l.wf.triggers.iter().any(|tr| match tr {
        Trigger::Cron { cron, utc_offset } => {
            let t = match utc_offset.as_deref().map(parse_offset) {
                None => t,
                Some(Ok(o)) => t.to_offset(o),
                Some(Err(_)) => return false,
            };
            Cron::parse(cron).is_ok_and(|c| c.matches_at(t))
        }
        _ => false,
    })
}

/// `+02:00` / `-05:30` / `Z`.
pub fn parse_offset(s: &str) -> Result<time::UtcOffset, String> {
    if s == "Z" {
        return Ok(time::UtcOffset::UTC);
    }
    let f = time::macros::format_description!("[offset_hour sign:mandatory]:[offset_minute]");
    time::UtcOffset::parse(s, &f).map_err(|e| format!("utc_offset {s:?}: {e}"))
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

pub struct Scheduler {
    pub engine: Arc<Engine>,
    pub history: History,
    /// Re-read every tick so edits and new trust pins apply without a restart.
    pub load: Box<dyn Fn() -> Vec<Loaded> + Send + Sync>,
    pub sink: Option<UnboundedSender<LogLine>>,
    pub every: Duration,
}

impl Scheduler {
    fn launch(&self, l: Loaded, o: RunOpts) {
        let (eng, sink) = (self.engine.clone(), self.sink.clone());
        tokio::spawn(async move {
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
        });
    }

    /// One pass: due cron triggers for `minute` (if new) and events after `last_event`.
    pub fn tick(&self, now: time::OffsetDateTime, last_minute: &mut i64, last_event: &mut i64) {
        let ls: Vec<Loaded> = (self.load)().into_iter().filter(Loaded::runnable).collect();
        let minute = now.unix_timestamp().div_euclid(60);
        if minute != *last_minute {
            *last_minute = minute;
            for l in ls.iter().filter(|l| cron_due(l, now)) {
                self.launch(
                    l.clone(),
                    RunOpts {
                        trigger: "cron".into(),
                        dedupe: Some(format!("cron:{minute}")),
                        ..Default::default()
                    },
                );
            }
        }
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

    /// Runs until `shutdown`. Only events after start fire.
    pub async fn serve(self, shutdown: impl Future<Output = ()>) {
        let mut last_event = self.history.last_event_id();
        let mut last_minute = time::OffsetDateTime::now_utc()
            .unix_timestamp()
            .div_euclid(60);
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                _ = &mut shutdown => break,
                _ = tokio::time::sleep(self.every) => {}
            }
            let now = time::OffsetDateTime::now_local()
                .unwrap_or_else(|_| time::OffsetDateTime::now_utc());
            self.tick(now, &mut last_minute, &mut last_event);
        }
    }
}
