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
        let mut st = c.prepare_cached(
            "SELECT e.session_id,e.ts FROM session_events e \
             JOIN (SELECT MAX(id) m FROM session_events GROUP BY session_id) x ON e.id=x.m",
        )?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(s, t)| Some((s.parse().ok()?, t)))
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
