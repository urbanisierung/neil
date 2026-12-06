//! `limits` / `limits_snapshot` / `usage_hour`: plan-limit state and the hourly token
//! estimate (docs/design/roadmap-next.md §5.2). Typed columns for what Neil shows, raw JSON
//! for whatever the source said.
use crate::{Db, Result};
use rusqlite::params;

#[derive(Clone, Debug, PartialEq)]
pub struct LimitRow {
    pub profile: String,
    /// `five_hour`, `seven_day`, `seven_day_opus`, ...
    pub window: String,
    pub used_pct: Option<f64>,
    /// `allowed` | `allowed_warning` | `rejected` | `unknown`.
    pub status: String,
    /// Unix seconds.
    pub resets_at: Option<i64>,
    /// `get_usage` | `statusline` | `rate_limit_event` | `estimate`.
    pub source: String,
    pub seen_at: i64,
    /// The source's JSON for this window (`{}` when none).
    pub raw: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LimitSnapshot {
    pub profile: String,
    pub source: String,
    pub seen_at: i64,
    pub raw: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UsageHourRow {
    pub profile: String,
    /// Unix seconds at the start of the hour (UTC).
    pub hour: i64,
    pub model: String,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write_5m: u64,
    pub cache_write_1h: u64,
    pub messages: u64,
}

const HOUR_COLS: &str =
    "profile,hour,model,input,output,cache_read,cache_write_5m,cache_write_1h,messages";

fn to_i(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn hour_row(r: &rusqlite::Row) -> rusqlite::Result<UsageHourRow> {
    let u = |i| r.get::<_, i64>(i).map(|v| v.max(0) as u64);
    Ok(UsageHourRow {
        profile: r.get(0)?,
        hour: r.get(1)?,
        model: r.get(2)?,
        input: u(3)?,
        output: u(4)?,
        cache_read: u(5)?,
        cache_write_5m: u(6)?,
        cache_write_1h: u(7)?,
        messages: u(8)?,
    })
}

impl Db {
    /// Insert or replace the row of (profile, window).
    pub fn put_limit(&self, l: &LimitRow) -> Result<()> {
        self.conn().execute(
            "INSERT INTO limits(profile,window,used_pct,status,resets_at,source,seen_at,raw) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(profile,window) DO UPDATE SET used_pct=?3,status=?4,resets_at=?5,source=?6,seen_at=?7,raw=?8",
            params![l.profile, l.window, l.used_pct, l.status, l.resets_at, l.source, l.seen_at, l.raw],
        )?;
        Ok(())
    }
    /// All windows of one profile, or of every profile; ordered by profile, window.
    pub fn limits(&self, profile: Option<&str>) -> Result<Vec<LimitRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT profile,window,used_pct,status,resets_at,source,seen_at,raw FROM limits
             WHERE (?1 IS NULL OR profile=?1) ORDER BY profile,window",
        )?;
        Ok(st
            .query_map(params![profile], |r| {
                Ok(LimitRow {
                    profile: r.get(0)?,
                    window: r.get(1)?,
                    used_pct: r.get(2)?,
                    status: r.get(3)?,
                    resets_at: r.get(4)?,
                    source: r.get(5)?,
                    seen_at: r.get(6)?,
                    raw: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
    /// Remove all windows of a profile (a new answer replaces the set); returns rows removed.
    pub fn clear_limits(&self, profile: &str) -> Result<usize> {
        Ok(self
            .conn()
            .execute("DELETE FROM limits WHERE profile=?1", params![profile])?)
    }
    /// Replace every window of `profile` with `rows` in one transaction.
    pub fn replace_limits(&self, profile: &str, rows: &[LimitRow]) -> Result<()> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM limits WHERE profile=?1", params![profile])?;
        for l in rows {
            tx.execute(
                "INSERT OR REPLACE INTO limits(profile,window,used_pct,status,resets_at,source,seen_at,raw) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![profile, l.window, l.used_pct, l.status, l.resets_at, l.source, l.seen_at, l.raw],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn put_limit_snapshot(&self, s: &LimitSnapshot) -> Result<()> {
        self.conn().execute(
            "INSERT INTO limits_snapshot(profile,source,seen_at,raw) VALUES (?1,?2,?3,?4)
             ON CONFLICT(profile,source) DO UPDATE SET seen_at=?3,raw=?4",
            params![s.profile, s.source, s.seen_at, s.raw],
        )?;
        Ok(())
    }
    pub fn limit_snapshot(&self, profile: &str, source: &str) -> Result<Option<LimitSnapshot>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT profile,source,seen_at,raw FROM limits_snapshot WHERE profile=?1 AND source=?2",
        )?;
        let mut rows = st.query_map(params![profile, source], |r| {
            Ok(LimitSnapshot {
                profile: r.get(0)?,
                source: r.get(1)?,
                seen_at: r.get(2)?,
                raw: r.get(3)?,
            })
        })?;
        Ok(rows.next().transpose()?)
    }
    /// Add to the hour's sums (rows of the same profile, hour and model accumulate).
    pub fn add_usage_hour(&self, r: &UsageHourRow) -> Result<()> {
        self.conn().execute(
            &format!(
                "INSERT INTO usage_hour({HOUR_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
                 ON CONFLICT(profile,hour,model) DO UPDATE SET input=input+?4,output=output+?5,
                 cache_read=cache_read+?6,cache_write_5m=cache_write_5m+?7,cache_write_1h=cache_write_1h+?8,messages=messages+?9"
            ),
            params![r.profile, r.hour, r.model, to_i(r.input), to_i(r.output), to_i(r.cache_read),
                to_i(r.cache_write_5m), to_i(r.cache_write_1h), to_i(r.messages)],
        )?;
        Ok(())
    }
    /// Replace the profile's rows with `from <= hour < to` by `rows`, in one transaction
    /// (a re-scan of the transcripts recomputes the window).
    pub fn replace_usage_hours(
        &self,
        profile: &str,
        from: i64,
        to: i64,
        rows: &[UsageHourRow],
    ) -> Result<()> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        tx.execute(
            "DELETE FROM usage_hour WHERE profile=?1 AND hour>=?2 AND hour<?3",
            params![profile, from, to],
        )?;
        for r in rows {
            tx.execute(
                &format!("INSERT OR REPLACE INTO usage_hour({HOUR_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)"),
                params![profile, r.hour, r.model, to_i(r.input), to_i(r.output), to_i(r.cache_read),
                    to_i(r.cache_write_5m), to_i(r.cache_write_1h), to_i(r.messages)],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    /// Rows with `from <= hour < to`, optionally of one profile; ordered by hour.
    pub fn usage_hours(
        &self,
        profile: Option<&str>,
        from: i64,
        to: i64,
    ) -> Result<Vec<UsageHourRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(&format!(
            "SELECT {HOUR_COLS} FROM usage_hour WHERE hour>=?2 AND hour<?3 AND (?1 IS NULL OR profile=?1)
             ORDER BY hour,profile,model"
        ))?;
        Ok(st
            .query_map(params![profile, from, to], hour_row)?
            .collect::<rusqlite::Result<_>>()?)
    }
    /// One session's tokens per hour for `from <= hour < to`: `(hour, input + output +
    /// cache writes)`, ordered by hour. Cache reads are left out: they re-read an earlier
    /// prefix and would dwarf the new work.
    pub fn session_token_hours(
        &self,
        session_id: &str,
        from: i64,
        to: i64,
    ) -> Result<Vec<(i64, u64)>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT hour, SUM(input+output+cache_write_5m+cache_write_1h) FROM usage_hour_session
             WHERE session_id=?1 AND hour>=?2 AND hour<?3 GROUP BY hour ORDER BY hour",
        )?;
        Ok(st
            .query_map(params![session_id, from, to], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?.max(0) as u64))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
    /// Replace one session's hourly rows, then rebuild the profile's token rows of
    /// `usage_hour` (all but `spend:` rows) from every session of that profile.
    pub fn replace_session_hours(
        &self,
        session_id: &str,
        profile: &str,
        rows: &[UsageHourRow],
    ) -> Result<()> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        tx.execute(
            "DELETE FROM usage_hour_session WHERE session_id=?1",
            params![session_id],
        )?;
        for r in rows {
            tx.execute(
                "INSERT OR REPLACE INTO usage_hour_session(session_id,profile,hour,model,input,output,cache_read,cache_write_5m,cache_write_1h,messages) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![session_id, profile, r.hour, r.model, to_i(r.input), to_i(r.output),
                    to_i(r.cache_read), to_i(r.cache_write_5m), to_i(r.cache_write_1h), to_i(r.messages)],
            )?;
        }
        tx.execute(
            "DELETE FROM usage_hour WHERE profile=?1 AND model NOT LIKE 'spend:%'",
            params![profile],
        )?;
        tx.execute(
            "INSERT INTO usage_hour(profile,hour,model,input,output,cache_read,cache_write_5m,cache_write_1h,messages)
             SELECT profile,hour,model,SUM(input),SUM(output),SUM(cache_read),SUM(cache_write_5m),SUM(cache_write_1h),SUM(messages)
             FROM usage_hour_session WHERE profile=?1 GROUP BY hour,model",
            params![profile],
        )?;
        tx.commit()?;
        Ok(())
    }
    /// Delete hours older than `before`; returns rows removed.
    pub fn prune_usage_hours(&self, before: i64) -> Result<usize> {
        let c = self.conn();
        let n = c.execute("DELETE FROM usage_hour WHERE hour<?1", params![before])?;
        c.execute(
            "DELETE FROM usage_hour_session WHERE hour<?1",
            params![before],
        )?;
        Ok(n)
    }
}
