//! Review loop rows (`review_loop`, `loop_step`; migration 0033; rules H23 to H29): one row per
//! PR under the loop, and the once-only record of every outward step. Written by the leader.
use crate::{Db, Result};
use neil_core::review_loop::{Finding, FindingSource, LoopState, Step};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

/// Findings kept per row.
pub const MAX_FINDINGS: usize = 50;
/// Characters kept per finding text.
pub const MAX_FINDING_CHARS: usize = 1000;

/// One PR under a loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopRow {
    pub id: i64,
    /// `owner/name`.
    pub repo: String,
    pub pr: u64,
    pub session_id: Option<String>,
    pub head_sha: String,
    pub state: LoopState,
    pub round: u32,
    pub slack_channel: Option<String>,
    pub slack_ts: Option<String>,
    pub findings: Vec<Finding>,
    pub last_error: String,
    pub updated_at: i64,
}

fn findings_to_json(f: &[Finding]) -> String {
    Value::Array(
        f.iter()
            .take(MAX_FINDINGS)
            .map(|f| {
                json!({
                    "source": f.source.as_str(),
                    "author": f.author,
                    "path": f.path,
                    "line": f.line,
                    "text": f.text.chars().take(MAX_FINDING_CHARS).collect::<String>(),
                })
            })
            .collect(),
    )
    .to_string()
}

fn findings_of(t: &str) -> Vec<Finding> {
    serde_json::from_str::<Vec<Value>>(t)
        .unwrap_or_default()
        .iter()
        .take(MAX_FINDINGS)
        .map(|v| Finding {
            source: if v["source"].as_str() == Some("slack") {
                FindingSource::Slack
            } else {
                FindingSource::Copilot
            },
            author: v["author"].as_str().unwrap_or_default().into(),
            path: v["path"].as_str().unwrap_or_default().into(),
            line: v["line"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32,
            text: v["text"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(MAX_FINDING_CHARS)
                .collect(),
        })
        .collect()
}

const COLS: &str = "id,repo,pr,session_id,head_sha,state,round,slack_channel,slack_ts,findings,\
                    last_error,updated_at";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<LoopRow> {
    Ok(LoopRow {
        id: r.get(0)?,
        repo: r.get(1)?,
        pr: r.get::<_, i64>(2)?.max(0) as u64,
        session_id: r.get(3)?,
        head_sha: r.get(4)?,
        // an unknown name (a newer build wrote it) shows as `unknown`
        state: LoopState::parse(&r.get::<_, String>(5)?).unwrap_or(LoopState::Unknown),
        round: r.get::<_, i64>(6)?.max(0) as u32,
        slack_channel: r.get(7)?,
        slack_ts: r.get(8)?,
        findings: findings_of(&r.get::<_, String>(9)?),
        last_error: r.get(10)?,
        updated_at: r.get(11)?,
    })
}

impl Db {
    /// Starts a loop in `copilot_wait`. `false`: the PR already has one (nothing changed).
    pub fn loop_start(
        &self,
        repo: &str,
        pr: u64,
        session_id: Option<&str>,
        now: i64,
    ) -> Result<bool> {
        Ok(self.conn().execute(
            "INSERT OR IGNORE INTO review_loop(repo,pr,session_id,state,updated_at) \
             VALUES (?1,?2,?3,?4,?5)",
            params![
                repo,
                pr as i64,
                session_id,
                LoopState::CopilotWait.as_str(),
                now
            ],
        )? > 0)
    }
    /// Every loop, oldest first.
    pub fn loops(&self) -> Result<Vec<LoopRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(&format!("SELECT {COLS} FROM review_loop ORDER BY id"))?;
        Ok(st
            .query_map([], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }
    pub fn loop_get(&self, repo: &str, pr: u64) -> Result<Option<LoopRow>> {
        Ok(self
            .rconn()
            .query_row(
                &format!("SELECT {COLS} FROM review_loop WHERE repo=?1 AND pr=?2"),
                params![repo, pr as i64],
                row,
            )
            .optional()?)
    }
    /// Compare-and-set: writes `row` only while the stored state is still `expect`.
    /// `false`: someone moved it first (nothing written).
    pub fn loop_save(&self, row: &LoopRow, expect: LoopState, now: i64) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE review_loop SET session_id=?3,head_sha=?4,state=?5,round=?6,slack_channel=?7,\
             slack_ts=?8,findings=?9,last_error=?10,updated_at=?11 \
             WHERE repo=?1 AND pr=?2 AND state=?12",
            params![
                row.repo,
                row.pr as i64,
                row.session_id,
                row.head_sha,
                row.state.as_str(),
                row.round as i64,
                row.slack_channel,
                row.slack_ts,
                findings_to_json(&row.findings),
                row.last_error,
                now,
                expect.as_str()
            ],
        )? > 0)
    }
    /// Deletes the loop; the `loop_step` records stay (a restart cannot repeat a step).
    pub fn loop_stop(&self, repo: &str, pr: u64) -> Result<bool> {
        Ok(self.conn().execute(
            "DELETE FROM review_loop WHERE repo=?1 AND pr=?2",
            params![repo, pr as i64],
        )? > 0)
    }
    /// Takes a step once per `(repo, pr, head)` (H24). `true`: this caller took it and may run it.
    pub fn loop_step_take(
        &self,
        repo: &str,
        pr: u64,
        head: &str,
        step: Step,
        now: i64,
    ) -> Result<bool> {
        Ok(self.conn().execute(
            "INSERT OR IGNORE INTO loop_step(repo,pr,head_sha,step,at) VALUES (?1,?2,?3,?4,?5)",
            params![repo, pr as i64, head, step.as_str(), now],
        )? > 0)
    }
    /// Whether the step was taken already.
    pub fn loop_step_taken(&self, repo: &str, pr: u64, head: &str, step: Step) -> Result<bool> {
        Ok(self
            .rconn()
            .query_row(
                "SELECT 1 FROM loop_step WHERE repo=?1 AND pr=?2 AND head_sha=?3 AND step=?4",
                params![repo, pr as i64, head, step.as_str()],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(i: usize) -> Finding {
        Finding {
            source: FindingSource::Copilot,
            author: "review-bot".into(),
            path: "src/gear.rs".into(),
            line: i as u32,
            text: format!("finding {i}"),
        }
    }

    #[test]
    fn start_get_list_stop() {
        let db = Db::open_in_memory().unwrap();
        assert!(db.loop_start("acme/widgets", 7, Some("s1"), 10).unwrap());
        assert!(!db.loop_start("acme/widgets", 7, None, 11).unwrap());
        assert!(db.loop_start("acme/widgets", 8, None, 12).unwrap());
        let r = db.loop_get("acme/widgets", 7).unwrap().unwrap();
        assert_eq!(r.state, LoopState::CopilotWait);
        assert_eq!(r.session_id.as_deref(), Some("s1"));
        assert_eq!((r.round, r.updated_at), (0, 10));
        assert_eq!(db.loops().unwrap().len(), 2);
        assert!(db.loop_get("acme/widgets", 9).unwrap().is_none());
        assert!(db.loop_stop("acme/widgets", 7).unwrap());
        assert!(!db.loop_stop("acme/widgets", 7).unwrap());
        assert_eq!(db.loops().unwrap().len(), 1);
    }

    #[test]
    fn save_is_compare_and_set() {
        let db = Db::open_in_memory().unwrap();
        db.loop_start("acme/widgets", 7, None, 1).unwrap();
        let mut r = db.loop_get("acme/widgets", 7).unwrap().unwrap();
        r.state = LoopState::CopilotFindings;
        r.round = 2;
        r.head_sha = "abc".into();
        r.slack_channel = Some("#reviews".into());
        r.findings = vec![finding(3)];
        assert!(db.loop_save(&r, LoopState::CopilotWait, 5).unwrap());
        // stale expectation: refused, nothing written
        let mut r2 = r.clone();
        r2.state = LoopState::Done;
        assert!(!db.loop_save(&r2, LoopState::CopilotWait, 6).unwrap());
        let got = db.loop_get("acme/widgets", 7).unwrap().unwrap();
        assert_eq!(got.state, LoopState::CopilotFindings);
        assert_eq!(got.findings, vec![finding(3)]);
        assert_eq!(got.updated_at, 5);
        assert_eq!(got.slack_channel.as_deref(), Some("#reviews"));
        assert!(db.loop_save(&r2, LoopState::CopilotFindings, 7).unwrap());
        // a missing row is never created by save
        r2.pr = 99;
        assert!(!db.loop_save(&r2, LoopState::Done, 8).unwrap());
    }

    #[test]
    fn findings_are_capped() {
        let db = Db::open_in_memory().unwrap();
        db.loop_start("acme/widgets", 7, None, 1).unwrap();
        let mut r = db.loop_get("acme/widgets", 7).unwrap().unwrap();
        r.findings = (0..60).map(finding).collect();
        r.findings[0].text = "é".repeat(1500);
        assert!(db.loop_save(&r, LoopState::CopilotWait, 2).unwrap());
        let got = db.loop_get("acme/widgets", 7).unwrap().unwrap();
        assert_eq!(got.findings.len(), MAX_FINDINGS);
        assert_eq!(got.findings[0].text.chars().count(), MAX_FINDING_CHARS);
        let mut s = r.clone();
        s.findings = vec![Finding {
            source: FindingSource::Slack,
            ..finding(1)
        }];
        assert!(db.loop_save(&s, LoopState::CopilotWait, 3).unwrap());
        let got = db.loop_get("acme/widgets", 7).unwrap().unwrap();
        assert_eq!(got.findings[0].source, FindingSource::Slack);
    }

    #[test]
    fn steps_are_taken_once_and_survive_stop() {
        let db = Db::open_in_memory().unwrap();
        let (r, p) = ("acme/widgets", 7);
        assert!(!db.loop_step_taken(r, p, "h1", Step::Brief).unwrap());
        assert!(db.loop_step_take(r, p, "h1", Step::Brief, 1).unwrap());
        assert!(!db.loop_step_take(r, p, "h1", Step::Brief, 2).unwrap());
        assert!(db.loop_step_taken(r, p, "h1", Step::Brief).unwrap());
        // other head or other step is a separate key
        assert!(db.loop_step_take(r, p, "h2", Step::Brief, 3).unwrap());
        assert!(
            db.loop_step_take(r, p, "h1", Step::CopilotRequest, 3)
                .unwrap()
        );
        db.loop_start(r, p, None, 4).unwrap();
        db.loop_stop(r, p).unwrap();
        assert!(db.loop_step_taken(r, p, "h1", Step::Brief).unwrap());
    }
}
