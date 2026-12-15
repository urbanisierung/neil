//! Bounded history (plan 5.6). One batched pass; the caller runs it off the tick
//! (`spawn_blocking`, every few minutes) and repeats while it returns work.
//!
//! Never touched: events of a live (not archived) session, ask events, any event that is not
//! terminal noise (`vt.*`), the newest `archived_events_keep` events of a session, undecided
//! (`proposed`) learnings, summaries the user wrote, summaries of live sessions.
use crate::{Db, Result};
use rusqlite::params;

/// Terminal events that mean "a prompt is (or was) waiting for you".
const ASK_KINDS: &str = "'vt.decision','vt.decision_cleared','vt.blocked'";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetentionLimits {
    /// Newest events kept per archived session (any kind).
    pub archived_events_keep: u32,
    /// Decided learnings kept; the oldest go first.
    pub learnings_max: u32,
    /// Machine-written summaries of archived sessions kept; the oldest go first.
    pub summaries_max: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RetentionStats {
    pub events: usize,
    pub learnings: usize,
    pub summaries: usize,
}

impl Db {
    /// Delete at most `batch` rows of each kind. Returns what went; `0` everywhere = done.
    pub fn retention_pass(&self, lim: &RetentionLimits, batch: usize) -> Result<RetentionStats> {
        let batch = batch.max(1) as i64;
        let keep = i64::from(lim.archived_events_keep.max(1));
        let c = self.conn();
        let tx = c.unchecked_transaction()?;
        let mut st = RetentionStats::default();
        // Per archived session: everything older than its newest `keep` events that is noise.
        let ids: Vec<String> = {
            let mut q = tx.prepare("SELECT id FROM sessions WHERE archived_at IS NOT NULL")?;
            q.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        let mut left = batch;
        for id in &ids {
            if left <= 0 {
                break;
            }
            let cut: Option<i64> = tx
                .query_row(
                    "SELECT id FROM session_events WHERE session_id=?1 ORDER BY id DESC LIMIT 1 OFFSET ?2",
                    params![id, keep - 1],
                    |r| r.get(0),
                )
                .ok();
            let Some(cut) = cut else { continue };
            let n = tx.execute(
                &format!(
                    "DELETE FROM session_events WHERE id IN (
                       SELECT id FROM session_events
                       WHERE session_id=?1 AND id<?2 AND kind LIKE 'vt.%' AND kind NOT IN ({ASK_KINDS})
                       LIMIT ?3)"
                ),
                params![id, cut, left],
            )?;
            st.events += n;
            left -= n as i64;
        }
        st.learnings = tx.execute(
            "DELETE FROM learnings WHERE id IN (
               SELECT id FROM learnings WHERE status<>'proposed'
               ORDER BY created_at, id
               LIMIT MIN(?2, MAX(0, (SELECT COUNT(*) FROM learnings WHERE status<>'proposed') - ?1)))",
            params![i64::from(lim.learnings_max), batch],
        )?;
        st.summaries = tx.execute(
            "DELETE FROM session_summary WHERE session_id IN (
               SELECT m.session_id FROM session_summary m JOIN sessions s ON s.id=m.session_id
               WHERE m.origin<>'user' AND s.archived_at IS NOT NULL
               ORDER BY m.created_at, m.session_id
               LIMIT MIN(?2, MAX(0, (SELECT COUNT(*) FROM session_summary m2 JOIN sessions s2 ON s2.id=m2.session_id
                                     WHERE m2.origin<>'user' AND s2.archived_at IS NOT NULL) - ?1)))",
            params![i64::from(lim.summaries_max), batch],
        )?;
        tx.commit()?;
        Ok(st)
    }
}
