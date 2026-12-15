//! Watched Slack threads (`thread_watch`) and the compare-and-set of outward steps
//! (`loop_step`, H24) used by the Slack half of the review loop. Leader instance only.
use crate::{Db, Result};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

/// One watched thread. The poll state is JSON in `thread_watch.cursor`:
/// `{"c": read cursor, "n": attempt, "t0": start, "k": key}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadWatchRow {
    pub channel: String,
    pub ts: String,
    /// `ts` of the last message already read; empty: from the root.
    pub cursor: String,
    /// Looks since the last finding.
    pub attempt: u32,
    pub started: i64,
    /// `repo#pr#head_sha`: which loop step posted the root. Empty when unknown.
    pub key: String,
    pub next_look: i64,
    pub looks_today: u32,
    pub day: i64,
    /// `watching`, `capped`, `expired`, or `stopped`.
    pub state: String,
    pub last_error: String,
}

impl ThreadWatchRow {
    pub fn new(channel: &str, ts: &str, key: &str, now: i64) -> Self {
        Self {
            channel: channel.into(),
            ts: ts.into(),
            cursor: String::new(),
            attempt: 0,
            started: now,
            key: key.into(),
            next_look: now + 300,
            looks_today: 0,
            day: now.div_euclid(86_400),
            state: "watching".into(),
            last_error: String::new(),
        }
    }
    fn cursor_json(&self) -> String {
        json!({"c": self.cursor, "n": self.attempt, "t0": self.started, "k": self.key}).to_string()
    }
}

pub fn step_key(repo: &str, pr: i64, head_sha: &str) -> String {
    format!("{repo}#{pr}#{head_sha}")
}

const COLS: &str = "channel,ts,cursor,next_look,looks_today,day,state,last_error";

fn row_of(r: &rusqlite::Row<'_>) -> rusqlite::Result<ThreadWatchRow> {
    let cur: String = r.get(2)?;
    let v: Value = serde_json::from_str(&cur).unwrap_or(Value::Null);
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    Ok(ThreadWatchRow {
        channel: r.get(0)?,
        ts: r.get(1)?,
        cursor: s("c"),
        attempt: v.get("n").and_then(Value::as_u64).unwrap_or(0) as u32,
        started: v.get("t0").and_then(Value::as_i64).unwrap_or(0),
        key: s("k"),
        next_look: r.get(3)?,
        looks_today: r.get::<_, i64>(4)?.max(0) as u32,
        day: r.get(5)?,
        state: r.get(6)?,
        last_error: r.get(7)?,
    })
}

impl Db {
    /// Starts watching a thread. A second call for the same thread changes nothing.
    pub fn thread_watch_add(&self, w: &ThreadWatchRow) -> Result<bool> {
        let n = self.conn().execute(
            "INSERT OR IGNORE INTO thread_watch(channel,ts,cursor,next_look,looks_today,day,state,last_error)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![w.channel, w.ts, w.cursor_json(), w.next_look, w.looks_today, w.day, w.state, w.last_error],
        )?;
        Ok(n == 1)
    }

    /// Writes back the poll state of a thread (everything but its identity).
    pub fn thread_watch_save(&self, w: &ThreadWatchRow) -> Result<()> {
        self.conn().execute(
            "UPDATE thread_watch SET cursor=?3,next_look=?4,looks_today=?5,day=?6,state=?7,last_error=?8
             WHERE channel=?1 AND ts=?2",
            params![w.channel, w.ts, w.cursor_json(), w.next_look, w.looks_today, w.day, w.state, w.last_error],
        )?;
        Ok(())
    }

    pub fn thread_watch_get(&self, channel: &str, ts: &str) -> Result<Option<ThreadWatchRow>> {
        Ok(self
            .rconn()
            .query_row(
                &format!("SELECT {COLS} FROM thread_watch WHERE channel=?1 AND ts=?2"),
                [channel, ts],
                row_of,
            )
            .optional()?)
    }

    /// The thread whose root a step posted (see [`step_key`]).
    pub fn thread_watch_by_key(&self, key: &str) -> Result<Option<ThreadWatchRow>> {
        Ok(self
            .rconn()
            .query_row(
                &format!(
                    "SELECT {COLS} FROM thread_watch WHERE json_extract(cursor,'$.k')=?1 LIMIT 1"
                ),
                [key],
                row_of,
            )
            .optional()?)
    }

    /// Threads in state `watching` whose next look time has come.
    pub fn thread_watch_due(&self, now: i64) -> Result<Vec<ThreadWatchRow>> {
        let c = self.rconn();
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM thread_watch WHERE state='watching' AND next_look<=?1 ORDER BY next_look"
        ))?;
        let rows = st
            .query_map([now], row_of)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Compare-and-set of an outward step (H24): true when this call took it, false when
    /// it was already taken. Call it before the write.
    pub fn thread_claim_step(
        &self,
        repo: &str,
        pr: i64,
        sha: &str,
        step: &str,
        now: i64,
    ) -> Result<bool> {
        let n = self.conn().execute(
            "INSERT OR IGNORE INTO loop_step(repo,pr,head_sha,step,at) VALUES (?1,?2,?3,?4,?5)",
            params![repo, pr, sha, step, now],
        )?;
        Ok(n == 1)
    }

    /// Gives a step back after a write that certainly did not happen, so a retry may take it.
    pub fn thread_release_step(&self, repo: &str, pr: i64, sha: &str, step: &str) -> Result<()> {
        self.conn().execute(
            "DELETE FROM loop_step WHERE repo=?1 AND pr=?2 AND head_sha=?3 AND step=?4",
            params![repo, pr, sha, step],
        )?;
        Ok(())
    }
}
