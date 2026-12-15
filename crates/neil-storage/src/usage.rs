//! `usage_day` / `usage_file`: the ledger's stored sums (docs/design/hub-plan-3.md §4.1).
use crate::{Db, Result};
use rusqlite::{Connection, OptionalExtension, params};

#[derive(Clone, Debug, PartialEq)]
pub struct UsageDayRow {
    /// `session` | `subscription` | `summariser` | `namer` | `organizer`.
    pub owner_kind: String,
    pub owner_id: String,
    /// Local date `YYYY-MM-DD`.
    pub day: String,
    /// Empty when unknown.
    pub model: String,
    pub sidechain: bool,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write_5m: u64,
    pub cache_write_1h: u64,
    pub messages: u64,
    pub usd_actual: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UsageFileRow {
    pub path: String,
    pub session_id: String,
    pub size: u64,
    pub mtime: i64,
    pub skipped: u64,
    pub cli_version: Option<String>,
    /// `full` | `partial`.
    pub coverage: String,
    pub parsed_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageGroup {
    Day,
    Owner,
    Model,
}

/// Sums for one (group key, model); grouped by model too so the caller can price each.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageAgg {
    pub key: String,
    pub model: String,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write_5m: u64,
    pub cache_write_1h: u64,
    pub messages: u64,
    /// Sum of recorded actual costs; `None` when no row has one.
    pub usd_actual: Option<f64>,
}

const INSERT: &str = "INSERT INTO usage_day(owner_kind,owner_id,day,model,sidechain,input,output,cache_read,cache_write_5m,cache_write_1h,messages,usd_actual) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)";

fn insert(c: &Connection, r: &UsageDayRow) -> rusqlite::Result<()> {
    c.execute(
        INSERT,
        params![
            r.owner_kind,
            r.owner_id,
            r.day,
            r.model,
            r.sidechain as i64,
            r.input as i64,
            r.output as i64,
            r.cache_read as i64,
            r.cache_write_5m as i64,
            r.cache_write_1h as i64,
            r.messages as i64,
            r.usd_actual
        ],
    )?;
    Ok(())
}

fn put_file(c: &Connection, f: &UsageFileRow) -> rusqlite::Result<()> {
    c.execute(
        "INSERT OR REPLACE INTO usage_file(path,session_id,size,mtime,skipped,cli_version,coverage,parsed_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![f.path, f.session_id, f.size as i64, f.mtime, f.skipped as i64, f.cli_version, f.coverage, f.parsed_at],
    )?;
    Ok(())
}

impl Db {
    /// Replace every row of one owner in one transaction (idempotent).
    pub fn replace_usage(
        &self,
        owner_kind: &str,
        owner_id: &str,
        rows: &[UsageDayRow],
    ) -> Result<()> {
        self.replace_usage_files(owner_kind, owner_id, rows, &[])
    }

    /// Like [`Db::replace_usage`], and stores the parsed files' state in the same transaction.
    pub fn replace_usage_files(
        &self,
        owner_kind: &str,
        owner_id: &str,
        rows: &[UsageDayRow],
        files: &[UsageFileRow],
    ) -> Result<()> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        tx.execute(
            "DELETE FROM usage_day WHERE owner_kind=?1 AND owner_id=?2",
            params![owner_kind, owner_id],
        )?;
        for r in rows {
            insert(&tx, r)?;
        }
        for f in files {
            put_file(&tx, f)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Add one run to its (owner, day, model, sidechain) row (subscription runs accumulate).
    pub fn add_usage(&self, r: &UsageDayRow) -> Result<()> {
        self.conn().execute(
            "INSERT INTO usage_day(owner_kind,owner_id,day,model,sidechain,input,output,cache_read,cache_write_5m,cache_write_1h,messages,usd_actual) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
             ON CONFLICT(owner_kind,owner_id,day,model,sidechain) DO UPDATE SET
               input=input+excluded.input, output=output+excluded.output,
               cache_read=cache_read+excluded.cache_read,
               cache_write_5m=cache_write_5m+excluded.cache_write_5m,
               cache_write_1h=cache_write_1h+excluded.cache_write_1h,
               messages=messages+excluded.messages,
               usd_actual=CASE WHEN usd_actual IS NULL THEN excluded.usd_actual
                               WHEN excluded.usd_actual IS NULL THEN usd_actual
                               ELSE usd_actual+excluded.usd_actual END",
            params![
                r.owner_kind, r.owner_id, r.day, r.model, r.sidechain as i64,
                r.input as i64, r.output as i64, r.cache_read as i64,
                r.cache_write_5m as i64, r.cache_write_1h as i64, r.messages as i64, r.usd_actual
            ],
        )?;
        Ok(())
    }

    pub fn usage_file(&self, path: &str) -> Result<Option<UsageFileRow>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT path,session_id,size,mtime,skipped,cli_version,coverage,parsed_at FROM usage_file WHERE path=?1",
                [path],
                |r| {
                    Ok(UsageFileRow {
                        path: r.get(0)?,
                        session_id: r.get(1)?,
                        size: r.get::<_, i64>(2)? as u64,
                        mtime: r.get(3)?,
                        skipped: r.get::<_, i64>(4)? as u64,
                        cli_version: r.get(5)?,
                        coverage: r.get(6)?,
                        parsed_at: r.get(7)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn put_usage_file(&self, f: &UsageFileRow) -> Result<()> {
        put_file(&self.conn(), f)?;
        Ok(())
    }

    /// Sums per (group key, model) for days `from..=to` (`YYYY-MM-DD`), ordered by key, model.
    pub fn usage_agg(&self, group: UsageGroup, from: &str, to: &str) -> Result<Vec<UsageAgg>> {
        let key = match group {
            UsageGroup::Day => "day",
            UsageGroup::Owner => "owner_id",
            UsageGroup::Model => "model",
        };
        let sql = format!(
            "SELECT {key},model,SUM(input),SUM(output),SUM(cache_read),SUM(cache_write_5m),SUM(cache_write_1h),SUM(messages),SUM(usd_actual)
             FROM usage_day WHERE day>=?1 AND day<=?2 GROUP BY 1,2 ORDER BY 1,2"
        );
        let c = self.rconn();
        let mut st = c.prepare_cached(&sql)?;
        let rows = st
            .query_map(params![from, to], |r| {
                Ok(UsageAgg {
                    key: r.get(0)?,
                    model: r.get(1)?,
                    input: r.get::<_, i64>(2)? as u64,
                    output: r.get::<_, i64>(3)? as u64,
                    cache_read: r.get::<_, i64>(4)? as u64,
                    cache_write_5m: r.get::<_, i64>(5)? as u64,
                    cache_write_1h: r.get::<_, i64>(6)? as u64,
                    messages: r.get::<_, i64>(7)? as u64,
                    usd_actual: r.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

impl Db {
    /// Input and output tokens of the sessions `ids` (Neil session ids), all days.
    pub fn session_tokens(&self, ids: &[String]) -> Result<u64> {
        if ids.is_empty() {
            return Ok(0);
        }
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT COALESCE(SUM(input + output), 0) FROM usage_day
             WHERE owner_kind = 'session' AND owner_id = ?1",
        )?;
        let mut n = 0u64;
        for id in ids {
            n += st.query_row([id], |r| r.get::<_, i64>(0))?.max(0) as u64;
        }
        Ok(n)
    }

    /// Every stored `usage_day` row for days `from..=to` (`YYYY-MM-DD`), in a stable order.
    /// The ledger view and `neil ledger` group and price them themselves.
    pub fn usage_rows(&self, from: &str, to: &str) -> Result<Vec<UsageDayRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT owner_kind,owner_id,day,model,sidechain,input,output,cache_read,cache_write_5m,cache_write_1h,messages,usd_actual
             FROM usage_day WHERE day>=?1 AND day<=?2 ORDER BY day,owner_kind,owner_id,model,sidechain",
        )?;
        let rows = st
            .query_map(params![from, to], |r| {
                Ok(UsageDayRow {
                    owner_kind: r.get(0)?,
                    owner_id: r.get(1)?,
                    day: r.get(2)?,
                    model: r.get(3)?,
                    sidechain: r.get::<_, i64>(4)? != 0,
                    input: r.get::<_, i64>(5)? as u64,
                    output: r.get::<_, i64>(6)? as u64,
                    cache_read: r.get::<_, i64>(7)? as u64,
                    cache_write_5m: r.get::<_, i64>(8)? as u64,
                    cache_write_1h: r.get::<_, i64>(9)? as u64,
                    messages: r.get::<_, i64>(10)? as u64,
                    usd_actual: r.get(11)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Every `usage_file` row (coverage and skipped-line counts per transcript file).
    pub fn usage_files(&self) -> Result<Vec<UsageFileRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT path,session_id,size,mtime,skipped,cli_version,coverage,parsed_at FROM usage_file ORDER BY path",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok(UsageFileRow {
                    path: r.get(0)?,
                    session_id: r.get(1)?,
                    size: r.get::<_, i64>(2)? as u64,
                    mtime: r.get(3)?,
                    skipped: r.get::<_, i64>(4)? as u64,
                    cli_version: r.get(5)?,
                    coverage: r.get(6)?,
                    parsed_at: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}
