//! Snooze and remind-at of activity rows that are no session (`row_overlay`, migration 0036;
//! docs/research/round-3-plan.md §2.6). Sessions keep `user_overlay`. Job only: the storage
//! guard panics on the loop thread in debug builds.
use crate::{Db, Result};
use neil_core::project::ActivityId;
use rusqlite::{OptionalExtension, params};

/// Longest stored reminder text, in chars.
pub const MAX_REMIND_TEXT: usize = 200;

/// What the person set on one activity row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowOverlay {
    pub snooze_until: Option<i64>,
    pub remind_at: Option<i64>,
    pub remind_text: String,
}

/// A reminder that is due.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueReminder {
    pub activity_id: ActivityId,
    pub remind_at: i64,
    pub text: String,
    /// Title of the row, for the notification.
    pub title: String,
    pub repo: Option<String>,
}

/// Counts the digest is made of (`neil_core::digest::Facts` takes them).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DigestFacts {
    pub needs_me: u32,
    pub loops: Vec<(String, u32)>,
    pub new_mentions: u32,
    pub failed_sessions: u32,
}

fn clip(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_REMIND_TEXT)
        .collect()
}

impl Db {
    /// The overlay of row `a`; defaults when none is stored.
    pub fn row_overlay(&self, a: ActivityId) -> Result<RowOverlay> {
        let c = self.rconn();
        let r = c
            .query_row(
                "SELECT snooze_until, remind_at, remind_text FROM row_overlay WHERE activity_id=?1",
                [a],
                |r| {
                    Ok(RowOverlay {
                        snooze_until: r.get(0)?,
                        remind_at: r.get(1)?,
                        remind_text: r.get(2)?,
                    })
                },
            )
            .optional()?;
        Ok(r.unwrap_or_default())
    }

    /// Hides row `a` until `until` (unix s); `None` takes the snooze off. Idempotent: the
    /// same call leaves the same row. An unknown activity is an error (foreign key).
    pub fn row_snooze(&self, a: ActivityId, until: Option<i64>) -> Result<()> {
        let c = self.conn();
        c.execute(
            "INSERT INTO row_overlay(activity_id, snooze_until) VALUES (?1, ?2)
             ON CONFLICT(activity_id) DO UPDATE SET snooze_until=excluded.snooze_until",
            params![a, until],
        )?;
        Self::row_gc(&c, a)
    }

    /// Sets a reminder on row `a` (replaces the earlier one); `None` takes it off.
    pub fn row_remind(&self, a: ActivityId, at: Option<i64>, text: &str) -> Result<()> {
        let c = self.conn();
        let text = if at.is_some() {
            clip(text)
        } else {
            String::new()
        };
        c.execute(
            "INSERT INTO row_overlay(activity_id, remind_at, remind_text) VALUES (?1, ?2, ?3)
             ON CONFLICT(activity_id) DO UPDATE SET remind_at=excluded.remind_at,
               remind_text=excluded.remind_text",
            params![a, at, text],
        )?;
        Self::row_gc(&c, a)
    }

    /// Drops a row with nothing set.
    fn row_gc(c: &rusqlite::Connection, a: ActivityId) -> Result<()> {
        c.execute(
            "DELETE FROM row_overlay WHERE activity_id=?1 AND snooze_until IS NULL AND remind_at IS NULL",
            [a],
        )?;
        Ok(())
    }

    /// Ids of the rows hidden at `now` (snoozed until a later time).
    pub fn rows_snoozed(&self, now: i64) -> Result<Vec<ActivityId>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT activity_id FROM row_overlay WHERE snooze_until > ?1 ORDER BY activity_id",
        )?;
        let v = st
            .query_map([now], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Removes snoozes that ended at or before `now`; returns how many rows came back.
    pub fn rows_wake(&self, now: i64) -> Result<usize> {
        let c = self.conn();
        let n = c.execute(
            "UPDATE row_overlay SET snooze_until=NULL WHERE snooze_until IS NOT NULL AND snooze_until <= ?1",
            [now],
        )?;
        c.execute(
            "DELETE FROM row_overlay WHERE snooze_until IS NULL AND remind_at IS NULL",
            [],
        )?;
        Ok(n)
    }

    /// Reminders due at `now`, oldest first, at most `limit`.
    pub fn reminders_due(&self, now: i64, limit: u32) -> Result<Vec<DueReminder>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT o.activity_id, o.remind_at, o.remind_text, a.title, a.repo
               FROM row_overlay o JOIN activity a ON a.id=o.activity_id
              WHERE o.remind_at IS NOT NULL AND o.remind_at <= ?1
              ORDER BY o.remind_at, o.activity_id LIMIT ?2",
        )?;
        let v = st
            .query_map(params![now, limit], |r| {
                Ok(DueReminder {
                    activity_id: r.get(0)?,
                    remind_at: r.get(1)?,
                    text: r.get(2)?,
                    title: r.get(3)?,
                    repo: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Takes reminder `(a, at)`: compare and set. `true` for the one caller that cleared it,
    /// `false` when it was already taken or changed (H24: the write after it is keyed).
    pub fn reminder_take(&self, a: ActivityId, at: i64) -> Result<bool> {
        let c = self.conn();
        let n = c.execute(
            "UPDATE row_overlay SET remind_at=NULL, remind_text='' WHERE activity_id=?1 AND remind_at=?2",
            params![a, at],
        )?;
        Self::row_gc(&c, a)?;
        Ok(n == 1)
    }

    /// Facts for the digest at `now`: rows that need the person, loops by state, mentions
    /// seen since `since`, sessions that failed since `since` (unix s).
    pub fn digest_facts(&self, now: i64, since: i64) -> Result<DigestFacts> {
        let c = self.rconn();
        let one = |sql: &str, p: &[&dyn rusqlite::ToSql]| -> rusqlite::Result<u32> {
            c.query_row(sql, p, |r| r.get::<_, i64>(0))
                .map(|n| u32::try_from(n.max(0)).unwrap_or(u32::MAX))
        };
        // A snoozed row does not need the person now.
        let needs_me = one(
            "SELECT COUNT(*) FROM activity_state s
              WHERE s.needs=1 AND NOT EXISTS (SELECT 1 FROM row_overlay o
                WHERE o.activity_id=s.activity_id AND o.snooze_until > ?1)",
            &[&now],
        )?;
        let new_mentions = one(
            "SELECT COUNT(*) FROM mention WHERE state='new' AND verified=1 AND seen_at >= ?1",
            &[&since],
        )?;
        let failed_sessions = one(
            "SELECT COUNT(*) FROM sessions WHERE archived_at IS NULL AND updated_at >= ?1
               AND status='failed'",
            &[&since],
        )?;
        let mut st =
            c.prepare("SELECT state, COUNT(*) FROM review_loop GROUP BY state ORDER BY state")?;
        let loops = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    u32::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(DigestFacts {
            needs_me,
            loops,
            new_mentions,
            failed_sessions,
        })
//! Snooze of activity rows that are not sessions (`row_overlay`, migration 0036). Tiny on
//! purpose: the remind lane owns the rest of the table. Job side only.
use crate::Db;
use crate::Result;
use neil_core::project::ActivityId;
use rusqlite::params;

impl Db {
    /// Hides row `a` until `until` (unix seconds); keeps any reminder already set.
    pub fn row_overlay_snooze(&self, a: ActivityId, until: i64) -> Result<()> {
        self.conn().execute(
            "INSERT INTO row_overlay(activity_id, snooze_until) VALUES (?1, ?2)
             ON CONFLICT(activity_id) DO UPDATE SET snooze_until = excluded.snooze_until",
            params![a, until],
        )?;
        Ok(())
    }

    /// When row `a` stops being hidden (`None`: it is not snoozed).
    pub fn row_overlay_snooze_until(&self, a: ActivityId) -> Result<Option<i64>> {
        use rusqlite::OptionalExtension;
        let v = self
            .rconn()
            .query_row(
                "SELECT snooze_until FROM row_overlay WHERE activity_id = ?1",
                [a],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()?;
        Ok(v.flatten())
    }
}
