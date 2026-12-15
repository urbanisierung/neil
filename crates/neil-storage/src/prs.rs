use crate::{Db, Result};
use neil_core::SessionId;

#[derive(Clone, Debug, PartialEq)]
pub struct PrTrackerRow {
    pub session_id: SessionId,
    pub repo: String,
    pub number: u64,
    pub stage: String,
    pub problems: serde_json::Value,
    pub snapshot: serde_json::Value,
    pub updated_at: i64,
}

/// `(repo, number, stage, session title, updated_at)` for search.
pub type PrSearchRow = (String, u64, String, String, i64);

impl Db {
    pub fn upsert_pr(&self, p: &PrTrackerRow) -> Result<()> {
        self.conn().execute(
            "INSERT INTO pr_trackers(session_id,repo,number,stage,problems,snapshot,updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(repo,number) DO UPDATE SET session_id=excluded.session_id, stage=excluded.stage,
               problems=excluded.problems, snapshot=excluded.snapshot, updated_at=excluded.updated_at",
            rusqlite::params![p.session_id.as_str(), p.repo, p.number as i64, p.stage,
                serde_json::to_string(&p.problems)?, serde_json::to_string(&p.snapshot)?, p.updated_at],
        )?;
        Ok(())
    }
    /// Every tracked PR as `(repo, number, stage, session title, updated_at)`, newest first
    /// (search; read connection, capped).
    pub fn pr_search_rows(&self, limit: usize) -> Result<Vec<PrSearchRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT p.repo,p.number,p.stage,COALESCE(s.title,''),p.updated_at FROM pr_trackers p
             LEFT JOIN sessions s ON s.id=p.session_id ORDER BY p.updated_at DESC LIMIT ?1",
        )?;
        let rows = st
            .query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |r| {
                Ok((
                    r.get(0)?,
                    r.get::<_, i64>(1)? as u64,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
    pub fn prs_for(&self, id: &SessionId) -> Result<Vec<PrTrackerRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached("SELECT session_id,repo,number,stage,problems,snapshot,updated_at FROM pr_trackers WHERE session_id=?1 ORDER BY id")?;
        let rows = st
            .query_map([id.as_str()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get(1)?,
                    r.get::<_, i64>(2)?,
                    r.get(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get(6)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(s, repo, n, stage, pr, sn, u)| {
                Ok(PrTrackerRow {
                    session_id: s.parse().expect("id"),
                    repo,
                    number: n as u64,
                    stage,
                    problems: serde_json::from_str(&pr)?,
                    snapshot: serde_json::from_str(&sn)?,
                    updated_at: u,
                })
            })
            .collect()
    }
}
