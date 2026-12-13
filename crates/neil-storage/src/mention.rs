//! Mention inbox (`mention`, migration 0035; docs/research/round-3-plan.md §2.4). One row per
//! Slack message that may mention the owner, keyed `(channel, ts)`. `verified` is set by the
//! caller's local literal check; an unverified row is stored but never notifies. Job side only
//! (the storage guard panics on the loop thread in debug builds).
//!
//! The excerpt is capped and stripped of control characters here. Redaction (`Redactor`) lives
//! in `neil-runner`, which storage does not depend on (same as diary.rs): the caller redacts
//! before it calls [`Db::mention_upsert`] (neil-subscribe's `poll` already does).
use crate::{Db, Result};
use rusqlite::params;

/// Longest stored excerpt, in characters.
pub const EXCERPT_CAP: usize = 300;
/// Most rows read for the thread view.
const THREAD_SCAN: i64 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MentionState {
    New,
    Seen,
    Done,
}

impl MentionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Seen => "seen",
            Self::Done => "done",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "new" => Some(Self::New),
            "seen" => Some(Self::Seen),
            "done" => Some(Self::Done),
            _ => None,
        }
    }
}

/// The notify decision: only a verified, first-seen mention notifies.
pub fn should_notify(verified: bool, is_new: bool) -> bool {
    verified && is_new
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionRow {
    pub channel: String,
    pub ts: String,
    pub thread_ts: Option<String>,
    pub author: String,
    pub excerpt: String,
    pub state: MentionState,
    pub verified: bool,
    pub seen_at: i64,
}

/// What to store for one found message (`excerpt` already redacted by the caller).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionIn {
    pub channel: String,
    pub ts: String,
    pub thread_ts: Option<String>,
    pub author: String,
    pub excerpt: String,
    pub verified: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MentionUpsert {
    /// A new row was inserted (false: `(channel, ts)` already existed, nothing changed).
    pub inserted: bool,
    /// `should_notify(verified, inserted)`.
    pub notify: bool,
}

/// One row per thread: the newest message and how many messages the thread has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionThread {
    /// `thread_ts`, or `ts` for a message outside a thread.
    pub thread: String,
    pub newest: MentionRow,
    pub count: usize,
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<MentionRow> {
    Ok(MentionRow {
        channel: r.get(0)?,
        ts: r.get(1)?,
        thread_ts: r.get(2)?,
        author: r.get(3)?,
        excerpt: r.get(4)?,
        state: MentionState::parse(&r.get::<_, String>(5)?).unwrap_or(MentionState::New),
        verified: r.get::<_, i64>(6)? != 0,
        seen_at: r.get(7)?,
    })
}

const COLS: &str = "channel, ts, thread_ts, author, excerpt, state, verified, seen_at";

impl Db {
    /// Inserts a mention; an existing `(channel, ts)` is left untouched (idempotent).
    pub fn mention_upsert(&self, m: &MentionIn, now: i64) -> Result<MentionUpsert> {
        let excerpt: String = m
            .excerpt
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .take(EXCERPT_CAP)
            .collect();
        let n = self.conn().execute(
            "INSERT INTO mention(channel, ts, thread_ts, author, excerpt, state, verified, seen_at)
             VALUES (?1,?2,?3,?4,?5,'new',?6,?7) ON CONFLICT(channel, ts) DO NOTHING",
            params![
                m.channel,
                m.ts,
                m.thread_ts,
                m.author,
                excerpt,
                i64::from(m.verified),
                now
            ],
        )?;
        let inserted = n > 0;
        Ok(MentionUpsert {
            inserted,
            notify: should_notify(m.verified, inserted),
        })
    }

    /// Newest first (by `ts`), at most `limit` rows.
    pub fn mentions_list(&self, limit: usize) -> Result<Vec<MentionRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(&format!(
            "SELECT {COLS} FROM mention ORDER BY ts DESC, channel LIMIT ?1"
        ))?;
        let v = st
            .query_map([limit as i64], row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Sets the state of one message; false when there is no such row.
    pub fn mention_set_state(&self, channel: &str, ts: &str, state: MentionState) -> Result<bool> {
        let n = self.conn().execute(
            "UPDATE mention SET state = ?3 WHERE channel = ?1 AND ts = ?2",
            params![channel, ts, state.as_str()],
        )?;
        Ok(n > 0)
    }

    /// One row per thread, newest thread first (scans the newest 1000 messages).
    pub fn mention_thread_rows(&self) -> Result<Vec<MentionThread>> {
        let rows: Vec<MentionRow> = {
            let c = self.rconn();
            let mut st = c.prepare_cached(&format!(
                "SELECT {COLS} FROM mention ORDER BY ts DESC, channel LIMIT ?1"
            ))?;
            st.query_map([THREAD_SCAN], row)?
                .collect::<rusqlite::Result<_>>()?
        };
        let mut out: Vec<MentionThread> = vec![];
        for r in rows {
            let key = r
                .thread_ts
                .clone()
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| r.ts.clone());
            match out
                .iter_mut()
                .find(|t| t.thread == key && t.newest.channel == r.channel)
            {
                Some(t) => t.count += 1,
                None => out.push(MentionThread {
                    thread: key,
                    newest: r,
                    count: 1,
                }),
            }
        }
        Ok(out)
    }
}
