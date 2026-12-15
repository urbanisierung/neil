//! Whole-table reads for the board: one query per table instead of one per session (the
//! GUI's `views()` was N+1). All on the read connection.
use crate::{Db, OverlayRow, PrTrackerRow, Result};
use neil_core::SessionId;
use std::collections::HashMap;

impl Db {
    /// Every stored overlay, by session (sessions without a row are absent: defaults).
    pub fn overlays_all(&self) -> Result<HashMap<SessionId, OverlayRow>> {
        let c = self.rconn();
        let mut st =
            c.prepare_cached("SELECT session_id,pinned,muted,note,snooze_until FROM user_overlay")?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, bool>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get(3)?,
                    r.get(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(s, pinned, muted, note, snooze_until)| {
                let session_id: SessionId = s.parse().ok()?;
                Some((
                    session_id.clone(),
                    OverlayRow {
                        session_id,
                        pinned,
                        muted,
                        note,
                        snooze_until,
                    },
                ))
            })
            .collect())
    }

    /// Time of the newest event of every session with events (UI "last change", round 3 D5).
    /// One grouped read over the `(session_id, id)` index: the newest row per session.
    pub fn last_change_all(&self) -> Result<HashMap<SessionId, i64>> {
        let c = self.rconn();
        // One `session_events_sid` seek per session (3 ms at 2000 sessions / 300k events),
        // not a grouped scan of the whole event index (15 ms, O(events)); read every second.
        let mut st = c.prepare_cached(
            "SELECT s.id,(SELECT ts FROM session_events WHERE session_id=s.id \
             ORDER BY id DESC LIMIT 1) FROM sessions s",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(s, t)| Some((s.parse().ok()?, t?)))
            .collect())
    }

    /// The data of the newest event of `kind` of every session that has one: one read over
    /// `session_events_kind_id` instead of one [`Db::latest_event`] per session (that one
    /// walks every event of the kind, so N calls were O(N x events of the kind)).
    pub fn latest_event_data_all(
        &self,
        kind: &str,
    ) -> Result<HashMap<SessionId, serde_json::Value>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT session_id,data FROM session_events WHERE id IN \
             (SELECT MAX(id) FROM session_events WHERE kind=?1 GROUP BY session_id)",
        )?;
        let rows = st
            .query_map([kind], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(s, d)| {
                Some((
                    s.parse().ok()?,
                    serde_json::from_str(&d).unwrap_or(serde_json::Value::Null),
                ))
            })
            .collect())
    }

    /// When the user last looked at each session (sessions never seen are absent).
    pub fn last_seen_all(&self) -> Result<HashMap<SessionId, i64>> {
        let c = self.rconn();
        let mut st =
            c.prepare_cached("SELECT id,last_seen FROM sessions WHERE last_seen IS NOT NULL")?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(s, t)| Some((s.parse().ok()?, t)))
            .collect())
    }

    /// Store "seen" times in one transaction (the GUI flushes them with the board sync).
    /// A time never moves back.
    pub fn set_last_seen(&self, seen: &[(SessionId, i64)]) -> Result<()> {
        if seen.is_empty() {
            return Ok(());
        }
        let mut c = self.conn();
        let tx = c.transaction()?;
        {
            let mut st = tx.prepare_cached(
                "UPDATE sessions SET last_seen=MAX(COALESCE(last_seen,0),?1) WHERE id=?2",
            )?;
            for (id, t) in seen {
                st.execute(rusqlite::params![t, id.as_str()])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Unread message count of every session with threads.
    pub fn unread_counts(&self) -> Result<HashMap<SessionId, u32>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT session_id,COALESCE(SUM(unread),0) FROM comm_threads GROUP BY session_id",
        )?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(s, n)| Some((s.parse().ok()?, n)))
            .collect())
    }

    /// Every tracked PR, by session, in insertion order (as [`Db::prs_for`]).
    pub fn prs_all(&self) -> Result<HashMap<SessionId, Vec<PrTrackerRow>>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT session_id,repo,number,stage,problems,snapshot,updated_at FROM pr_trackers ORDER BY id",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, i64>(6)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out: HashMap<SessionId, Vec<PrTrackerRow>> = HashMap::new();
        for (s, repo, n, stage, pr, sn, u) in rows {
            let Ok(session_id) = s.parse::<SessionId>() else {
                continue;
            };
            out.entry(session_id.clone())
                .or_default()
                .push(PrTrackerRow {
                    session_id,
                    repo,
                    number: n as u64,
                    stage,
                    problems: serde_json::from_str(&pr)?,
                    snapshot: serde_json::from_str(&sn)?,
                    updated_at: u,
                });
        }
        Ok(out)
    }
}
