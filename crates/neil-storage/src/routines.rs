//! `cloud_routine_runs` / `cloud_routine_fetch`: the local cache of the runs of the claude
//! login's scheduled tasks (docs/design/cloud-routines.md). Retention is applied on write.
use crate::{Db, Result};
use neil_core::cloud_routines::{RETAIN_SECS, RUNS_PER_PROFILE, RUNS_PER_ROUTINE, Run};
use rusqlite::params;

impl Db {
    /// Upserts the runs of one answer for `profile`, records the fetch and applies retention
    /// (older than [`RETAIN_SECS`], beyond [`RUNS_PER_ROUTINE`] per routine and
    /// [`RUNS_PER_PROFILE`] per profile). One transaction.
    pub fn put_routine_runs(&self, profile: &str, runs: &[Run], now: i64) -> Result<()> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        for r in runs.iter().filter(|r| r.profile == profile) {
            tx.execute(
                "INSERT INTO cloud_routine_runs(profile,session_id,trigger_id,title,verdict,started,ended)
                 VALUES (?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(profile,session_id) DO UPDATE SET trigger_id=?3,title=?4,verdict=?5,started=?6,ended=?7",
                params![profile, r.session_id, r.trigger_id, r.title, r.verdict, r.started, r.ended],
            )?;
        }
        tx.execute(
            "INSERT INTO cloud_routine_fetch(profile,fetched_at,status) VALUES (?1,?2,'ok')
             ON CONFLICT(profile) DO UPDATE SET fetched_at=?2,status='ok'",
            params![profile, now],
        )?;
        tx.execute(
            "DELETE FROM cloud_routine_runs WHERE profile=?1 AND COALESCE(ended,started) < ?2",
            params![profile, now - RETAIN_SECS],
        )?;
        tx.execute(
            "DELETE FROM cloud_routine_runs WHERE profile=?1 AND session_id IN (
               SELECT session_id FROM (
                 SELECT session_id, ROW_NUMBER() OVER (PARTITION BY trigger_id ORDER BY started DESC, session_id DESC) AS n
                 FROM cloud_routine_runs WHERE profile=?1) WHERE n > ?2)",
            params![profile, RUNS_PER_ROUTINE as i64],
        )?;
        tx.execute(
            "DELETE FROM cloud_routine_runs WHERE profile=?1 AND session_id NOT IN (
               SELECT session_id FROM cloud_routine_runs WHERE profile=?1
               ORDER BY started DESC, session_id DESC LIMIT ?2)",
            params![profile, RUNS_PER_PROFILE as i64],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Records that the CLI of `profile` could not list runs (`unsupported`, `not_signed_in`,
    /// …). Cached runs stay.
    pub fn put_routine_fetch_status(&self, profile: &str, status: &str, now: i64) -> Result<()> {
        self.conn().execute(
            "INSERT INTO cloud_routine_fetch(profile,fetched_at,status) VALUES (?1,?2,?3)
             ON CONFLICT(profile) DO UPDATE SET fetched_at=?2,status=?3",
            params![profile, now, status],
        )?;
        Ok(())
    }

    /// Cached runs of `profile` (or of every profile), newest first, at most `limit`.
    pub fn routine_runs(&self, profile: Option<&str>, limit: usize) -> Result<Vec<Run>> {
        let c = self.rconn();
        let mut st = c.prepare(
            "SELECT profile,session_id,trigger_id,title,verdict,started,ended FROM cloud_routine_runs
             WHERE ?1 IS NULL OR profile=?1 ORDER BY COALESCE(ended,started) DESC, session_id DESC LIMIT ?2",
        )?;
        let rows = st.query_map(params![profile, limit as i64], |r| {
            Ok(Run {
                profile: r.get(0)?,
                session_id: r.get(1)?,
                trigger_id: r.get(2)?,
                title: r.get(3)?,
                verdict: r.get(4)?,
                started: r.get(5)?,
                ended: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `(profile, fetched_at, status)` of every profile that was asked.
    pub fn routine_fetches(&self) -> Result<Vec<(String, i64, String)>> {
        let c = self.rconn();
        let mut st = c.prepare(
            "SELECT profile,fetched_at,status FROM cloud_routine_fetch ORDER BY profile",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: usize, t: &str, at: i64) -> Run {
        Run {
            profile: "p".into(),
            session_id: format!("session_{s:04}"),
            trigger_id: t.into(),
            title: "t".into(),
            verdict: "ok".into(),
            started: at,
            ended: None,
        }
    }

    #[test]
    fn upsert_fetch_and_retention() {
        let db = Db::open_in_memory().unwrap();
        let now = 100 * 86_400;
        let mut runs: Vec<Run> = (0..30).map(|i| run(i, "trig_A", now - i as i64)).collect();
        runs.push(run(99, "trig_B", now - RETAIN_SECS - 1));
        let mut other = run(98, "trig_C", now);
        other.profile = "q".into();
        runs.push(other);
        db.put_routine_runs("p", &runs, now).unwrap();
        let got = db.routine_runs(Some("p"), 1000).unwrap();
        assert_eq!(got.len(), RUNS_PER_ROUTINE, "cap per routine, old row gone");
        assert_eq!(got[0].session_id, "session_0000");
        assert!(db.routine_runs(Some("q"), 10).unwrap().is_empty());
        // update in place
        let mut r = run(0, "trig_A", now);
        r.verdict = "failed".into();
        db.put_routine_runs("p", &[r], now + 1).unwrap();
        assert_eq!(db.routine_runs(Some("p"), 1).unwrap()[0].verdict, "failed");
        db.put_routine_fetch_status("q", "unsupported", now)
            .unwrap();
        assert_eq!(
            db.routine_fetches().unwrap(),
            vec![
                ("p".into(), now + 1, "ok".into()),
                ("q".into(), now, "unsupported".into())
            ]
        );
    }
}
