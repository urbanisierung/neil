//! Run history, step attempts, log lines and trust pins in neil's sqlite database.
//! Own `CREATE TABLE IF NOT EXISTS` set (prefix `wf_`), independent of core migrations.
use neil_storage::Db;
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS wf_runs(
  id TEXT PRIMARY KEY, workflow TEXT NOT NULL, sha256 TEXT NOT NULL, trigger TEXT NOT NULL,
  dedupe TEXT, inputs TEXT NOT NULL, status TEXT NOT NULL, dry_run INTEGER NOT NULL,
  started INTEGER NOT NULL, ended INTEGER, heartbeat INTEGER NOT NULL, error TEXT);
CREATE UNIQUE INDEX IF NOT EXISTS wf_runs_dedupe ON wf_runs(workflow, dedupe) WHERE dedupe IS NOT NULL;
CREATE INDEX IF NOT EXISTS wf_runs_wf ON wf_runs(workflow, started);
CREATE TABLE IF NOT EXISTS wf_steps(
  run_id TEXT NOT NULL, step_id TEXT NOT NULL, attempt INTEGER NOT NULL, status TEXT NOT NULL,
  started INTEGER NOT NULL, ended INTEGER, outputs TEXT, error TEXT,
  PRIMARY KEY(run_id, step_id, attempt));
CREATE TABLE IF NOT EXISTS wf_log(
  run_id TEXT NOT NULL, seq INTEGER NOT NULL, ts INTEGER NOT NULL, step_id TEXT, line TEXT NOT NULL,
  PRIMARY KEY(run_id, seq));
CREATE TABLE IF NOT EXISTS wf_writes(op TEXT NOT NULL, key TEXT NOT NULL, state TEXT NOT NULL, reason TEXT, ts INTEGER NOT NULL, PRIMARY KEY(op, key));
CREATE TABLE IF NOT EXISTS wf_trust(path TEXT PRIMARY KEY, sha256 TEXT NOT NULL, ts INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS wf_schedule(
  workflow TEXT PRIMARY KEY, fingerprint TEXT NOT NULL DEFAULT '', next_due INTEGER,
  enabled INTEGER, queued INTEGER, last_run INTEGER);
";

/// A `running` run without a heartbeat for this long is considered dead.
pub const STALE_SECS: i64 = 180;

#[derive(Clone)]
pub struct History(Db);

#[derive(Clone, Debug, PartialEq)]
pub struct RunRow {
    pub id: String,
    pub workflow: String,
    pub trigger: String,
    pub status: String,
    pub dry_run: bool,
    pub started: i64,
    pub ended: Option<i64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StepRow {
    pub step_id: String,
    pub attempt: u32,
    pub status: String,
    pub started: i64,
    pub ended: Option<i64>,
    pub outputs: Option<Value>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogRow {
    pub seq: i64,
    pub ts: i64,
    pub step: Option<String>,
    pub line: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Start {
    Started,
    AlreadyRunning(String),
    Duplicate,
}

pub struct NewRun<'a> {
    pub id: &'a str,
    pub workflow: &'a str,
    pub sha256: &'a str,
    pub trigger: &'a str,
    pub dedupe: Option<&'a str>,
    pub inputs: &'a Value,
    pub dry_run: bool,
    pub now: i64,
}

type R<T> = Result<T, String>;
fn e(x: rusqlite::Error) -> String {
    x.to_string()
}

impl History {
    pub fn new(db: Db) -> R<Self> {
        db.with_conn(|c| c.execute_batch(SCHEMA)).map_err(e)?;
        Ok(Self(db))
    }
    pub fn db(&self) -> &Db {
        &self.0
    }

    /// Atomically: mark dead runs interrupted, refuse a second live run of the workflow
    /// and a repeated dedupe key, then insert. Dry runs skip both checks.
    pub fn start(&self, r: &NewRun) -> R<Start> {
        self.0.with_conn(|c| {
            let tx = c.unchecked_transaction().map_err(e)?;
            tx.execute(
                "UPDATE wf_runs SET status='interrupted', ended=?1, error='no heartbeat' WHERE status='running' AND heartbeat < ?2",
                params![r.now, r.now - STALE_SECS],
            )
            .map_err(e)?;
            if !r.dry_run {
                let live: Option<String> = tx
                    .query_row(
                        "SELECT id FROM wf_runs WHERE workflow=?1 AND status='running' AND dry_run=0",
                        params![r.workflow],
                        |x| x.get(0),
                    )
                    .optional()
                    .map_err(e)?;
                if let Some(id) = live {
                    return Ok(Start::AlreadyRunning(id));
                }
                if let Some(d) = r.dedupe {
                    let seen: Option<i64> = tx
                        .query_row(
                            "SELECT 1 FROM wf_runs WHERE workflow=?1 AND dedupe=?2",
                            params![r.workflow, d],
                            |x| x.get(0),
                        )
                        .optional()
                        .map_err(e)?;
                    if seen.is_some() {
                        return Ok(Start::Duplicate);
                    }
                }
            }
            tx.execute(
                "INSERT INTO wf_runs(id,workflow,sha256,trigger,dedupe,inputs,status,dry_run,started,heartbeat) VALUES(?1,?2,?3,?4,?5,?6,'running',?7,?8,?8)",
                params![
                    r.id,
                    r.workflow,
                    r.sha256,
                    r.trigger,
                    if r.dry_run { None } else { r.dedupe },
                    r.inputs.to_string(),
                    r.dry_run,
                    r.now
                ],
            )
            .map_err(e)?;
            tx.commit().map_err(e)?;
            Ok(Start::Started)
        })
    }

    pub fn heartbeat(&self, run: &str, now: i64) -> R<()> {
        self.0
            .with_conn(|c| {
                c.execute(
                    "UPDATE wf_runs SET heartbeat=?2 WHERE id=?1 AND status='running'",
                    params![run, now],
                )
            })
            .map(|_| ())
            .map_err(e)
    }

    pub fn finish(&self, run: &str, status: &str, error: Option<&str>, now: i64) -> R<()> {
        self.0
            .with_conn(|c| {
                c.execute(
                    "UPDATE wf_runs SET status=?2, error=?3, ended=?4 WHERE id=?1",
                    params![run, status, error, now],
                )
            })
            .map(|_| ())
            .map_err(e)
    }

    pub fn step(&self, run: &str, s: &StepRow) -> R<()> {
        self.0
            .with_conn(|c| {
                c.execute(
                    "INSERT OR REPLACE INTO wf_steps VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![
                        run,
                        s.step_id,
                        s.attempt,
                        s.status,
                        s.started,
                        s.ended,
                        s.outputs.as_ref().map(Value::to_string),
                        s.error
                    ],
                )
            })
            .map(|_| ())
            .map_err(e)
    }

    pub fn log(&self, run: &str, l: &LogRow) -> R<()> {
        self.0
            .with_conn(|c| {
                c.execute(
                    "INSERT INTO wf_log VALUES(?1,?2,?3,?4,?5)",
                    params![run, l.seq, l.ts, l.step, l.line],
                )
            })
            .map(|_| ())
            .map_err(e)
    }

    pub fn runs(&self, workflow: Option<&str>, limit: usize) -> R<Vec<RunRow>> {
        self.0.with_conn(|c| {
            let mut st = c
                .prepare(
                    "SELECT id,workflow,trigger,status,dry_run,started,ended,error FROM wf_runs
                     WHERE ?1 IS NULL OR workflow=?1 ORDER BY started DESC, rowid DESC LIMIT ?2",
                )
                .map_err(e)?;
            st.query_map(params![workflow, limit as i64], |x| {
                Ok(RunRow {
                    id: x.get(0)?,
                    workflow: x.get(1)?,
                    trigger: x.get(2)?,
                    status: x.get(3)?,
                    dry_run: x.get(4)?,
                    started: x.get(5)?,
                    ended: x.get(6)?,
                    error: x.get(7)?,
                })
            })
            .map_err(e)?
            .collect::<Result<_, _>>()
            .map_err(e)
        })
    }

    pub fn run(&self, id: &str) -> R<Option<RunRow>> {
        Ok(self
            .runs(None, usize::MAX >> 1)?
            .into_iter()
            .find(|r| r.id == id))
    }

    pub fn steps(&self, run: &str) -> R<Vec<StepRow>> {
        self.0.with_conn(|c| {
            let mut st = c
                .prepare("SELECT step_id,attempt,status,started,ended,outputs,error FROM wf_steps WHERE run_id=?1 ORDER BY started, attempt")
                .map_err(e)?;
            st.query_map(params![run], |x| {
                let o: Option<String> = x.get(5)?;
                Ok(StepRow {
                    step_id: x.get(0)?,
                    attempt: x.get(1)?,
                    status: x.get(2)?,
                    started: x.get(3)?,
                    ended: x.get(4)?,
                    outputs: o.and_then(|s| serde_json::from_str(&s).ok()),
                    error: x.get(6)?,
                })
            })
            .map_err(e)?
            .collect::<Result<_, _>>()
            .map_err(e)
        })
    }

    pub fn logs(&self, run: &str, after: i64) -> R<Vec<LogRow>> {
        self.0.with_conn(|c| {
            let mut st = c
                .prepare("SELECT seq,ts,step_id,line FROM wf_log WHERE run_id=?1 AND seq>?2 ORDER BY seq")
                .map_err(e)?;
            st.query_map(params![run, after], |x| {
                Ok(LogRow {
                    seq: x.get(0)?,
                    ts: x.get(1)?,
                    step: x.get(2)?,
                    line: x.get(3)?,
                })
            })
            .map_err(e)?
            .collect::<Result<_, _>>()
            .map_err(e)
        })
    }

    /// The output of one step for reading (stage lens, `Workflows`): the last `tail` log
    /// lines the step wrote in `run`, oldest first, and how many lines it wrote in all.
    /// Read-only and bounded: a step with a long log costs `tail` rows, not the log.
    pub fn step_output(&self, run: &str, step_id: &str, tail: usize) -> R<(Vec<String>, usize)> {
        self.0.with_conn(|c| {
            let total: i64 = c
                .query_row(
                    "SELECT COUNT(*) FROM wf_log WHERE run_id=?1 AND step_id=?2",
                    params![run, step_id],
                    |x| x.get(0),
                )
                .map_err(e)?;
            let mut st = c
                .prepare(
                    "SELECT line FROM (SELECT seq,line FROM wf_log WHERE run_id=?1 AND step_id=?2
                     ORDER BY seq DESC LIMIT ?3) ORDER BY seq",
                )
                .map_err(e)?;
            let lines = st
                .query_map(params![run, step_id, tail as i64], |x| x.get(0))
                .map_err(e)?
                .collect::<Result<_, _>>()
                .map_err(e)?;
            Ok((lines, total.max(0) as usize))
        })
    }

    pub fn pinned(&self, path: &str) -> Option<String> {
        self.0.with_conn(|c| {
            c.query_row(
                "SELECT sha256 FROM wf_trust WHERE path=?1",
                params![path],
                |x| x.get(0),
            )
            .optional()
            .ok()
            .flatten()
        })
    }
    pub fn pin(&self, path: &str, sha256: &str, now: i64) -> R<()> {
        self.0
            .with_conn(|c| {
                c.execute(
                    "INSERT OR REPLACE INTO wf_trust VALUES(?1,?2,?3)",
                    params![path, sha256, now],
                )
            })
            .map(|_| ())
            .map_err(e)
    }
    pub fn unpin(&self, path: &str) -> R<bool> {
        self.0
            .with_conn(|c| c.execute("DELETE FROM wf_trust WHERE path=?1", params![path]))
            .map(|n| n > 0)
            .map_err(e)
    }

    /// Schedule state of a workflow (default when never stored).
    pub fn sched_state(&self, workflow: &str) -> R<crate::schedule::State> {
        self.0.with_conn(|c| {
            c.query_row(
                "SELECT fingerprint,next_due,enabled,queued,last_run FROM wf_schedule WHERE workflow=?1",
                params![workflow],
                |x| {
                    Ok(crate::schedule::State {
                        fingerprint: x.get(0)?,
                        next_due: x.get(1)?,
                        enabled: x.get(2)?,
                        queued: x.get(3)?,
                        last_run: x.get(4)?,
                    })
                },
            )
            .optional()
            .map(Option::unwrap_or_default)
            .map_err(e)
        })
    }
    /// Stores the tick's result; the user toggle (`enabled`) is kept as it is in the
    /// database, so a toggle from another process is never overwritten.
    pub fn save_sched(&self, workflow: &str, s: &crate::schedule::State) -> R<()> {
        self.0
            .with_conn(|c| {
                c.execute(
                    "INSERT INTO wf_schedule(workflow,fingerprint,next_due,queued,last_run) VALUES(?1,?2,?3,?4,?5)
                     ON CONFLICT(workflow) DO UPDATE SET fingerprint=?2,next_due=?3,queued=?4,last_run=?5",
                    params![workflow, s.fingerprint, s.next_due, s.queued, s.last_run],
                )
            })
            .map(|_| ())
            .map_err(e)
    }
    /// User toggle (`None` = follow the file). Clears the next run and any queued run, so
    /// re-enabling never fires a slot from while it was off.
    pub fn set_sched_enabled(&self, workflow: &str, on: Option<bool>) -> R<()> {
        self.0
            .with_conn(|c| {
                c.execute(
                    "INSERT INTO wf_schedule(workflow,enabled) VALUES(?1,?2)
                     ON CONFLICT(workflow) DO UPDATE SET enabled=?2,next_due=NULL,queued=NULL",
                    params![workflow, on],
                )
            })
            .map(|_| ())
            .map_err(e)
    }
    /// A live (non-dry, heartbeat not stale) run of `workflow` exists.
    pub fn running(&self, workflow: &str, now: i64) -> R<bool> {
        self.0.with_conn(|c| {
            c.query_row(
                "SELECT 1 FROM wf_runs WHERE workflow=?1 AND status='running' AND dry_run=0 AND heartbeat >= ?2",
                params![workflow, now - STALE_SECS],
                |_| Ok(()),
            )
            .optional()
            .map(|o| o.is_some())
            .map_err(e)
        })
    }

    /// Session events after `after` (ascending), of the given kinds. For event triggers.
    pub fn events_after(
        &self,
        after: i64,
        kinds: &[String],
    ) -> R<Vec<(i64, String, String, Value)>> {
        if kinds.is_empty() {
            return Ok(vec![]);
        }
        self.0.with_conn(|c| {
            let marks = (0..kinds.len()).map(|i| format!("?{}", i + 2)).collect::<Vec<_>>().join(",");
            let mut st = c
                .prepare(&format!(
                    "SELECT id,session_id,kind,data FROM session_events WHERE id>?1 AND kind IN ({marks}) ORDER BY id LIMIT 200"
                ))
                .map_err(e)?;
            let mut p: Vec<&dyn rusqlite::ToSql> = vec![&after];
            p.extend(kinds.iter().map(|k| k as &dyn rusqlite::ToSql));
            st.query_map(p.as_slice(), |x| {
                let d: String = x.get(3)?;
                Ok((
                    x.get(0)?,
                    x.get(1)?,
                    x.get(2)?,
                    serde_json::from_str(&d).unwrap_or(Value::Null),
                ))
            })
            .map_err(e)?
            .collect::<Result<_, _>>()
            .map_err(e)
        })
    }

    pub fn last_event_id(&self) -> i64 {
        self.0.with_conn(|c| {
            c.query_row("SELECT COALESCE(MAX(id),0) FROM session_events", [], |x| {
                x.get(0)
            })
            .unwrap_or(0)
        })
    }
}

/// Persistent CAS write journal: an unsure write of a workflow step is never re-executed,
/// not even by a later run.
impl neil_runner::WriteJournal for History {
    fn record(&self, op: &str, key: &str, st: &neil_runner::WriteState) {
        use neil_runner::WriteState::*;
        let (s, r) = match st {
            Idle => ("idle", None),
            Writing => ("writing", None),
            Checking => ("checking", None),
            Verified => ("verified", None),
            Failed { reason } => ("failed", Some(reason.as_str())),
            Unknown => ("unknown", None),
        };
        let _ = self.0.with_conn(|c| {
            c.execute(
                "INSERT OR REPLACE INTO wf_writes VALUES(?1,?2,?3,?4,?5)",
                params![op, key, s, r, crate::engine::now_unix()],
            )
        });
    }
    fn last(&self, op: &str, key: &str) -> Option<neil_runner::WriteState> {
        use neil_runner::WriteState::*;
        let row: Option<(String, Option<String>)> = self.0.with_conn(|c| {
            c.query_row(
                "SELECT state, reason FROM wf_writes WHERE op=?1 AND key=?2",
                params![op, key],
                |x| Ok((x.get(0)?, x.get(1)?)),
            )
            .optional()
            .ok()
            .flatten()
        });
        Some(match row?.0.as_str() {
            "idle" => Idle,
            "writing" => Writing,
            "checking" => Checking,
            "verified" => Verified,
            "failed" => Failed {
                reason: row_reason(self, op, key),
            },
            // Anything unexpected is treated as unsure (never re-executed).
            _ => Unknown,
        })
    }
}
fn row_reason(h: &History, op: &str, key: &str) -> String {
    h.0.with_conn(|c| {
        c.query_row(
            "SELECT reason FROM wf_writes WHERE op=?1 AND key=?2",
            params![op, key],
            |x| x.get::<_, Option<String>>(0),
        )
        .ok()
        .flatten()
        .unwrap_or_default()
    })
}
