//! `ext_prs` (PRs the user authored or must review, outside Neil sessions), `watch_prs`
//! (labelled PRs of watched repositories) and `ui_kv`.
use crate::{Db, Result};
use rusqlite::{OptionalExtension, params};

#[derive(Clone, Debug, PartialEq)]
pub struct ExtPrRow {
    pub repo: String,
    pub number: u64,
    /// `author` | `review`.
    pub role: String,
    pub title: String,
    pub url: String,
    pub author: String,
    pub state: String,
    pub draft: bool,
    pub updated_at: i64,
    pub fetched_at: i64,
}

/// One watched PR (`watch_prs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchPrRow {
    pub repo: String,
    pub number: u64,
    /// Id of the `pr_watch` source that found it.
    pub source: String,
    pub title: String,
    pub url: String,
    pub author: String,
    /// Authored by the signed-in user, or the user is an assignee.
    pub mine: bool,
    pub draft: bool,
    pub head_sha: String,
    pub ready: bool,
    /// Why not ready: fixed wording joined by `"; "`; empty when ready.
    pub reasons: String,
    pub updated_at: i64,
    pub fetched_at: i64,
}

impl Db {
    pub fn upsert_watch_pr(&self, p: &WatchPrRow) -> Result<()> {
        self.conn().execute(
            "INSERT INTO watch_prs(repo,number,source,title,url,author,mine,draft,head_sha,ready,reasons,updated_at,fetched_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(repo,number) DO UPDATE SET source=excluded.source,title=excluded.title,url=excluded.url,
               author=excluded.author,mine=excluded.mine,draft=excluded.draft,head_sha=excluded.head_sha,
               ready=excluded.ready,reasons=excluded.reasons,updated_at=excluded.updated_at,fetched_at=excluded.fetched_at",
            params![
                p.repo, p.number as i64, p.source, p.title, p.url, p.author, p.mine as i64,
                p.draft as i64, p.head_sha, p.ready as i64, p.reasons, p.updated_at, p.fetched_at
            ],
        )?;
        Ok(())
    }

    /// Every watched PR: ready first, then newest `updated_at`.
    pub fn list_watch_prs(&self) -> Result<Vec<WatchPrRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT repo,number,source,title,url,author,mine,draft,head_sha,ready,reasons,updated_at,fetched_at
             FROM watch_prs ORDER BY ready DESC, updated_at DESC, repo, number",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok(WatchPrRow {
                    repo: r.get(0)?,
                    number: r.get::<_, i64>(1)? as u64,
                    source: r.get(2)?,
                    title: r.get(3)?,
                    url: r.get(4)?,
                    author: r.get(5)?,
                    mine: r.get::<_, i64>(6)? != 0,
                    draft: r.get::<_, i64>(7)? != 0,
                    head_sha: r.get(8)?,
                    ready: r.get::<_, i64>(9)? != 0,
                    reasons: r.get(10)?,
                    updated_at: r.get(11)?,
                    fetched_at: r.get(12)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Drop rows of `repo` not seen since `fetched_before` (closed, unlabelled); returns how many.
    pub fn prune_watch_prs(&self, repo: &str, fetched_before: i64) -> Result<usize> {
        Ok(self.conn().execute(
            "DELETE FROM watch_prs WHERE repo=?1 AND fetched_at<?2",
            params![repo, fetched_before],
        )?)
    }

    /// Drop the row of one watched PR (archiving its activity); true when there was one.
    pub fn watch_pr_remove(&self, repo: &str, number: u64) -> Result<bool> {
        Ok(self.conn().execute(
            "DELETE FROM watch_prs WHERE repo=?1 AND number=?2",
            params![repo, number as i64],
        )? > 0)
    }

    /// Drop rows of repositories no longer watched.
    pub fn retain_watch_repos(&self, repos: &[String]) -> Result<usize> {
        let all = self.list_watch_prs()?;
        let mut n = 0;
        for r in all.iter().filter(|r| !repos.contains(&r.repo)) {
            n += self.conn().execute(
                "DELETE FROM watch_prs WHERE repo=?1 AND number=?2",
                params![r.repo, r.number as i64],
            )?;
        }
        Ok(n)
    }

    pub fn upsert_ext_pr(&self, p: &ExtPrRow) -> Result<()> {
        self.conn().execute(
            "INSERT INTO ext_prs(repo,number,role,title,url,author,state,draft,updated_at,fetched_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
             ON CONFLICT(repo,number,role) DO UPDATE SET title=excluded.title,url=excluded.url,author=excluded.author,
               state=excluded.state,draft=excluded.draft,updated_at=excluded.updated_at,fetched_at=excluded.fetched_at",
            params![p.repo, p.number as i64, p.role, p.title, p.url, p.author, p.state, p.draft as i64, p.updated_at, p.fetched_at],
        )?;
        Ok(())
    }

    /// All rows, or one role; newest `updated_at` first.
    pub fn list_ext_prs(&self, role: Option<&str>) -> Result<Vec<ExtPrRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT repo,number,role,title,url,author,state,draft,updated_at,fetched_at FROM ext_prs
             WHERE (?1 IS NULL OR role=?1) ORDER BY updated_at DESC, repo, number",
        )?;
        let rows = st
            .query_map([role], |r| {
                Ok(ExtPrRow {
                    repo: r.get(0)?,
                    number: r.get::<_, i64>(1)? as u64,
                    role: r.get(2)?,
                    title: r.get(3)?,
                    url: r.get(4)?,
                    author: r.get(5)?,
                    state: r.get(6)?,
                    draft: r.get::<_, i64>(7)? != 0,
                    updated_at: r.get(8)?,
                    fetched_at: r.get(9)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Delete rows of `role` last fetched before `fetched_before`; returns how many.
    pub fn prune_ext_prs(&self, role: &str, fetched_before: i64) -> Result<usize> {
        Ok(self.conn().execute(
            "DELETE FROM ext_prs WHERE role=?1 AND fetched_at<?2",
            params![role, fetched_before],
        )?)
    }

    pub fn ui_kv_get(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .rconn()
            .query_row("SELECT value FROM ui_kv WHERE key=?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn ui_kv_set(&self, key: &str, value: &str) -> Result<()> {
        // A write: the writer connection (the reader is `query_only`).
        self.conn().execute(
            "INSERT INTO ui_kv(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Rows whose key starts with `prefix`, oldest key first.
    pub fn ui_kv_list(&self, prefix: &str) -> Result<Vec<(String, String)>> {
        let c = self.rconn();
        let mut st = c.prepare(
            "SELECT key, value FROM ui_kv WHERE substr(key,1,length(?1))=?1 ORDER BY key",
        )?;
        let rows = st.query_map([prefix], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn ui_kv_delete(&self, key: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM ui_kv WHERE key=?1", [key])?;
        Ok(())
    }
}
