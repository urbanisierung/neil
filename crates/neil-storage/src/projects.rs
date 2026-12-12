//! Projects, activities and their events (`0025_projects.sql`; model in
//! `neil_core::project`). Local-only metadata. An activity with no project is Unsorted.
use crate::{Db, Result, StorageError};
use neil_core::project::{
    ActivityId, ActivityKind, MAX_DEPTH, MAX_NOTE, MAX_REPOS, NewActivity, ProjectId, Source,
    creates_cycle, subtree, valid_name, valid_repo_pattern,
};
use rusqlite::{OptionalExtension, Row, params};
use std::collections::HashMap;

/// Events kept per activity; the oldest go first.
pub const MAX_EVENTS: i64 = 500;
/// Log rows kept per activity ([`Db::activity_log_add`]) and the text of one.
pub const MAX_LOG: i64 = 1000;
pub const MAX_LOG_TEXT: usize = 4096;
/// Bytes kept of an event text.
pub const MAX_EVENT_TEXT: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectRow {
    pub id: ProjectId,
    pub name: String,
    pub note: String,
    /// Default account (profile) of the project's new activities.
    pub account: Option<String>,
    /// Parent project; `None` is top level.
    pub parent_id: Option<ProjectId>,
    pub ord: i64,
    pub archived_at: Option<i64>,
    pub created_at: i64,
    /// Repository patterns (`owner/name`, `owner/*`), lowercase, sorted.
    pub repos: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityRow {
    pub id: ActivityId,
    pub kind: ActivityKind,
    pub key: String,
    /// `None`: Unsorted.
    pub project_id: Option<ProjectId>,
    pub parent_id: Option<ActivityId>,
    pub title: String,
    pub repo: Option<String>,
    pub account: Option<String>,
    pub ord: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityEventRow {
    pub id: i64,
    pub activity_id: ActivityId,
    pub ts: i64,
    pub kind: String,
    pub text: String,
}

/// Which activities to list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityScope {
    All,
    Unsorted,
    Project(ProjectId),
}

/// What [`Db::activities_sync`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncStats {
    pub added: usize,
    pub updated: usize,
}

fn invalid(msg: impl Into<String>) -> StorageError {
    StorageError::Invalid(msg.into())
}

/// Every `(project, parent)` pair in list order.
fn pairs(c: &rusqlite::Connection) -> Result<Vec<(ProjectId, Option<ProjectId>)>> {
    let mut st = c.prepare_cached("SELECT id,parent_id FROM project ORDER BY ord,id")?;
    let v = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(v)
}

/// Nesting depth of `id` (top level is 0); bounded, so a bad loop cannot hang.
fn depth_of(pairs: &[(ProjectId, Option<ProjectId>)], id: ProjectId) -> usize {
    let mut d = 0;
    let mut cur = id;
    while d <= MAX_DEPTH + pairs.len() {
        match pairs.iter().find(|(i, _)| *i == cur).and_then(|(_, p)| *p) {
            Some(p) => {
                d += 1;
                cur = p;
            }
            None => break,
        }
    }
    d
}

fn clip(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn check_repos(repos: &[String]) -> Result<Vec<String>> {
    if repos.len() > MAX_REPOS {
        return Err(invalid(format!(
            "at most {MAX_REPOS} repositories per project"
        )));
    }
    let mut out: Vec<String> = Vec::with_capacity(repos.len());
    for r in repos {
        let r = r.trim().to_ascii_lowercase();
        if !valid_repo_pattern(&r) {
            return Err(invalid(format!(
                "not a repository (owner/name or owner/*): {r:?}"
            )));
        }
        out.push(r);
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// Archived activities are in no list ([`Db::activity_archive`]).
const NOT_ARCHIVED: &str = "id NOT IN (SELECT activity_id FROM activity_archive)";

const ACOLS: &str = "id,kind,key,project_id,parent_id,title,repo,account,ord,created_at,updated_at";

fn activity(r: &Row) -> rusqlite::Result<ActivityRow> {
    let kind: String = r.get(1)?;
    Ok(ActivityRow {
        id: r.get(0)?,
        // Unknown kinds are filtered out by the queries (a newer binary's rows).
        kind: ActivityKind::parse(&kind).unwrap_or(ActivityKind::Local),
        key: r.get(2)?,
        project_id: r.get(3)?,
        parent_id: r.get(4)?,
        title: r.get(5)?,
        repo: r.get(6)?,
        account: r.get(7)?,
        ord: r.get(8)?,
        created_at: r.get(9)?,
        updated_at: r.get(10)?,
    })
}

fn known_kinds_sql() -> String {
    let v: Vec<String> = ActivityKind::ALL
        .iter()
        .map(|k| format!("'{}'", k.as_str()))
        .collect();
    format!("kind IN ({})", v.join(","))
}

impl Db {
    /// A new project at the bottom of the list.
    pub fn project_create(
        &self,
        name: &str,
        note: &str,
        account: Option<&str>,
        repos: &[String],
        now: i64,
    ) -> Result<ProjectId> {
        let name = name.trim();
        if !valid_name(name) {
            return Err(invalid(
                "a project name is 1-80 characters without control characters",
            ));
        }
        let repos = check_repos(repos)?;
        let mut c = self.conn();
        let tx = c.transaction()?;
        let ord: i64 = tx.query_row("SELECT COALESCE(MAX(ord)+1,0) FROM project", [], |r| {
            r.get(0)
        })?;
        tx.execute(
            "INSERT INTO project(name,note,account,ord,created_at) VALUES (?1,?2,?3,?4,?5)",
            params![name, clip(note, MAX_NOTE), account, ord, now],
        )?;
        let id = tx.last_insert_rowid();
        for r in &repos {
            tx.execute(
                "INSERT INTO project_repo(project_id,pattern) VALUES (?1,?2)",
                params![id, r],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Every project (archived ones too) in list order, repositories included.
    pub fn projects_all(&self) -> Result<Vec<ProjectRow>> {
        let c = self.rconn();
        let mut repos: HashMap<ProjectId, Vec<String>> = HashMap::new();
        let mut st = c.prepare_cached(
            "SELECT project_id,pattern FROM project_repo ORDER BY project_id,pattern",
        )?;
        for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
            let (id, p) = r?;
            repos.entry(id).or_default().push(p);
        }
        let mut st = c.prepare_cached(
            "SELECT id,name,note,account,ord,archived_at,created_at,parent_id FROM project ORDER BY ord,id",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok(ProjectRow {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    note: r.get(2)?,
                    account: r.get(3)?,
                    ord: r.get(4)?,
                    archived_at: r.get(5)?,
                    created_at: r.get(6)?,
                    parent_id: r.get(7)?,
                    repos: vec![],
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .map(|mut p| {
                p.repos = repos.remove(&p.id).unwrap_or_default();
                p
            })
            .collect())
    }

    pub fn project_get(&self, id: ProjectId) -> Result<Option<ProjectRow>> {
        Ok(self.projects_all()?.into_iter().find(|p| p.id == id))
    }

    /// The project named `name` (case-insensitive), or the one with that numeric id.
    pub fn project_find(&self, name_or_id: &str) -> Result<Option<ProjectRow>> {
        let all = self.projects_all()?;
        let t = name_or_id.trim();
        if let Some(p) = all.iter().find(|p| p.name.eq_ignore_ascii_case(t)) {
            return Ok(Some(p.clone()));
        }
        Ok(t.parse::<i64>()
            .ok()
            .and_then(|id| all.into_iter().find(|p| p.id == id)))
    }

    pub fn project_rename(&self, id: ProjectId, name: &str) -> Result<bool> {
        let name = name.trim();
        if !valid_name(name) {
            return Err(invalid(
                "a project name is 1-80 characters without control characters",
            ));
        }
        Ok(self
            .conn()
            .execute("UPDATE project SET name=?1 WHERE id=?2", params![name, id])?
            > 0)
    }

    pub fn project_set_note(&self, id: ProjectId, note: &str) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE project SET note=?1 WHERE id=?2",
            params![clip(note, MAX_NOTE), id],
        )? > 0)
    }

    pub fn project_set_account(&self, id: ProjectId, account: Option<&str>) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE project SET account=?1 WHERE id=?2",
            params![account, id],
        )? > 0)
    }

    /// Replace the project's repository patterns.
    pub fn project_set_repos(&self, id: ProjectId, repos: &[String]) -> Result<()> {
        let repos = check_repos(repos)?;
        let mut c = self.conn();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM project_repo WHERE project_id=?1", [id])?;
        for r in &repos {
            tx.execute(
                "INSERT INTO project_repo(project_id,pattern) VALUES (?1,?2)",
                params![id, r],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Archive (`Some(now)`) or restore (`None`) a project. Its activities stay filed.
    pub fn project_archive(&self, id: ProjectId, at: Option<i64>) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE project SET archived_at=?1 WHERE id=?2",
            params![at, id],
        )? > 0)
    }

    /// A new project at the bottom of the list, under `parent` (`None`: top level).
    pub fn project_create_under(
        &self,
        name: &str,
        parent: Option<ProjectId>,
        now: i64,
    ) -> Result<ProjectId> {
        let name = name.trim();
        if !valid_name(name) {
            return Err(invalid(
                "a project name is 1-80 characters without control characters",
            ));
        }
        let mut c = self.conn();
        let tx = c.transaction()?;
        if let Some(p) = parent {
            let pairs = pairs(&tx)?;
            if !pairs.iter().any(|(i, _)| *i == p) {
                return Err(invalid("no such parent project"));
            }
            if depth_of(&pairs, p) + 1 > MAX_DEPTH {
                return Err(invalid(format!("projects nest at most {MAX_DEPTH} deep")));
            }
        }
        let ord: i64 = tx.query_row("SELECT COALESCE(MAX(ord)+1,0) FROM project", [], |r| {
            r.get(0)
        })?;
        tx.execute(
            "INSERT INTO project(name,note,ord,created_at,parent_id) VALUES (?1,'',?2,?3,?4)",
            params![name, ord, now, parent],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(id)
    }

    /// Move a project (with its sub-projects) under `parent`, or to the top level.
    /// Refuses a loop, a missing parent and nesting deeper than [`MAX_DEPTH`].
    /// `false` when the project does not exist.
    pub fn project_set_parent(&self, id: ProjectId, parent: Option<ProjectId>) -> Result<bool> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        let pairs = pairs(&tx)?;
        if !pairs.iter().any(|(i, _)| *i == id) {
            return Ok(false);
        }
        if let Some(p) = parent {
            if !pairs.iter().any(|(i, _)| *i == p) {
                return Err(invalid("no such parent project"));
            }
            if creates_cycle(&pairs, id, parent) {
                return Err(invalid("a project cannot move under itself"));
            }
            let below = subtree(&pairs, id)
                .into_iter()
                .map(|n| depth_of(&pairs, n) - depth_of(&pairs, id))
                .max()
                .unwrap_or(0);
            if depth_of(&pairs, p) + 1 + below > MAX_DEPTH {
                return Err(invalid(format!("projects nest at most {MAX_DEPTH} deep")));
            }
        }
        tx.execute(
            "UPDATE project SET parent_id=?1 WHERE id=?2",
            params![parent, id],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Delete a project and all its sub-projects; their activities go back to Unsorted.
    pub fn project_delete(&self, id: ProjectId) -> Result<bool> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        let all = subtree(&pairs(&tx)?, id);
        let mut gone = false;
        // Deepest first, so no row is ever deleted before its children.
        for n in all.iter().rev() {
            tx.execute(
                "UPDATE activity SET project_id=NULL WHERE project_id=?1",
                [n],
            )?;
            gone |= tx.execute("DELETE FROM project WHERE id=?1", [n])? > 0 && *n == id;
        }
        tx.commit()?;
        Ok(gone)
    }

    /// Insert new activities and refresh the title/repo of known ones. A new activity is
    /// filed where its parent is (Unsorted when the parent is). A user-set account is kept.
    pub fn activities_sync(&self, items: &[NewActivity], now: i64) -> Result<SyncStats> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        let mut stats = SyncStats::default();
        // Parents first, so a child in the same batch finds its parent's row.
        let mut order: Vec<&NewActivity> = items.iter().collect();
        neil_core::sort::by_key(&mut order, |a| a.parent.is_some());
        for a in order {
            let found: Option<(i64, String, Option<String>)> = tx
                .query_row(
                    "SELECT id,title,repo FROM activity WHERE kind=?1 AND key=?2",
                    params![a.kind.as_str(), a.key],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let parent: Option<(i64, Option<i64>)> = match &a.parent {
                Some((k, key)) => tx
                    .query_row(
                        "SELECT id,project_id FROM activity WHERE kind=?1 AND key=?2",
                        params![k.as_str(), key],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?,
                None => None,
            };
            match found {
                Some((id, title, repo)) => {
                    if title != a.title || repo != a.repo {
                        tx.execute(
                            "UPDATE activity SET title=?1, repo=?2, updated_at=?3,
                               account=COALESCE(account, ?4) WHERE id=?5",
                            params![a.title, a.repo, now, a.account, id],
                        )?;
                        stats.updated += 1;
                    }
                }
                None => {
                    let account = match &a.account {
                        Some(x) => Some(x.clone()),
                        None => match &a.repo {
                            Some(r) => tx
                                .query_row(
                                    "SELECT account FROM repo_account WHERE repo=?1",
                                    [r],
                                    |r| r.get(0),
                                )
                                .optional()?,
                            None => None,
                        },
                    };
                    tx.execute(
                        "INSERT INTO activity(kind,key,project_id,parent_id,title,repo,account,ord,created_at,updated_at)
                         VALUES (?1,?2,?3,?4,?5,?6,?7,0,?8,?8)",
                        params![
                            a.kind.as_str(),
                            a.key,
                            parent.and_then(|p| p.1),
                            parent.map(|p| p.0),
                            a.title,
                            a.repo,
                            account,
                            now
                        ],
                    )?;
                    stats.added += 1;
                }
            }
        }
        tx.commit()?;
        Ok(stats)
    }

    /// Activities in `scope`, newest first.
    pub fn activities(&self, scope: ActivityScope) -> Result<Vec<ActivityRow>> {
        let c = self.rconn();
        let (cond, arg) = match scope {
            ActivityScope::All => ("1=1", None),
            ActivityScope::Unsorted => ("project_id IS NULL", None),
            ActivityScope::Project(id) => ("project_id=?1", Some(id)),
        };
        let sql = format!(
            "SELECT {ACOLS} FROM activity WHERE {cond} AND {} AND {NOT_ARCHIVED} ORDER BY ord, updated_at DESC, id DESC",
            known_kinds_sql()
        );
        let mut st = c.prepare_cached(&sql)?;
        let rows: rusqlite::Result<Vec<_>> = match arg {
            Some(id) => st.query_map([id], activity)?.collect(),
            None => st.query_map([], activity)?.collect(),
        };
        Ok(rows?)
    }

    /// `id` and everything below it that is not archived (what [`Self::activity_archive`]
    /// would archive), parents first. Read only.
    pub fn activity_subtree(&self, id: ActivityId) -> Result<Vec<ActivityRow>> {
        let c = self.rconn();
        let mut out: Vec<ActivityRow> = Vec::new();
        let mut todo = vec![id];
        while let Some(i) = todo.pop() {
            let Some(row) = c
                .query_row(
                    &format!("SELECT {ACOLS} FROM activity WHERE id=?1 AND {NOT_ARCHIVED}"),
                    [i],
                    activity,
                )
                .optional()?
            else {
                continue;
            };
            let mut st = c.prepare_cached("SELECT id FROM activity WHERE parent_id=?1")?;
            let kids = st
                .query_map([i], |r| r.get::<_, i64>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            todo.extend(kids);
            out.push(row);
        }
        Ok(out)
    }

    /// Archives an activity and everything below it (children, deeper too); they leave every
    /// list but stay stored, so a derived activity is not made again. Returns the rows it
    /// archived (the caller stops what runs behind them), none when `id` is unknown or
    /// already archived.
    pub fn activity_archive(&self, id: ActivityId, now: i64) -> Result<Vec<ActivityRow>> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        let mut out: Vec<ActivityRow> = Vec::new();
        let mut todo = vec![id];
        while let Some(i) = todo.pop() {
            let row = tx
                .query_row(
                    &format!("SELECT {ACOLS} FROM activity WHERE id=?1 AND {NOT_ARCHIVED}"),
                    [i],
                    activity,
                )
                .optional()?;
            let Some(row) = row else { continue };
            tx.execute(
                "INSERT OR IGNORE INTO activity_archive(activity_id,archived_at) VALUES (?1,?2)",
                params![i, now],
            )?;
            let mut st = tx.prepare("SELECT id FROM activity WHERE parent_id=?1")?;
            let kids = st
                .query_map([i], |r| r.get::<_, i64>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            drop(st);
            todo.extend(kids);
            out.push(row);
        }
        tx.commit()?;
        Ok(out)
    }

    /// Undo [`Self::activity_archive`] for this activity only.
    pub fn activity_unarchive(&self, id: ActivityId) -> Result<bool> {
        Ok(self
            .conn()
            .execute("DELETE FROM activity_archive WHERE activity_id=?1", [id])?
            > 0)
    }

    pub fn activity_get(&self, id: ActivityId) -> Result<Option<ActivityRow>> {
        Ok(self
            .rconn()
            .query_row(
                &format!("SELECT {ACOLS} FROM activity WHERE id=?1"),
                [id],
                activity,
            )
            .optional()?)
    }

    pub fn activity_by_key(&self, kind: ActivityKind, key: &str) -> Result<Option<ActivityRow>> {
        Ok(self
            .rconn()
            .query_row(
                &format!("SELECT {ACOLS} FROM activity WHERE kind=?1 AND key=?2"),
                params![kind.as_str(), key],
                activity,
            )
            .optional()?)
    }

    /// Unsorted activities, each with the project suggested for it
    /// ([`neil_core::project::suggest`] over non-archived projects).
    pub fn unsorted_with_suggestions(&self) -> Result<Vec<(ActivityRow, Option<ProjectId>)>> {
        let projects: Vec<(ProjectId, Vec<String>)> = self
            .projects_all()?
            .into_iter()
            .filter(|p| p.archived_at.is_none())
            .map(|p| (p.id, p.repos))
            .collect();
        Ok(self
            .activities(ActivityScope::Unsorted)?
            .into_iter()
            .map(|a| {
                let s = neil_core::project::suggest(a.repo.as_deref(), &projects);
                (a, s)
            })
            .collect())
    }

    /// File an activity into a project (`None`: back to Unsorted). Its children that were
    /// where it was move with it.
    pub fn activity_file(
        &self,
        id: ActivityId,
        project: Option<ProjectId>,
        now: i64,
    ) -> Result<bool> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        let old: Option<Option<i64>> = tx
            .query_row("SELECT project_id FROM activity WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(old) = old else {
            return Ok(false);
        };
        if let Some(p) = project {
            let ok: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM project WHERE id=?1)",
                [p],
                |r| r.get(0),
            )?;
            if !ok {
                return Err(invalid(format!("no project {p}")));
            }
        }
        tx.execute(
            "UPDATE activity SET project_id=?1, updated_at=?2 WHERE id=?3",
            params![project, now, id],
        )?;
        tx.execute(
            "UPDATE activity SET project_id=?1, updated_at=?2
             WHERE parent_id=?3 AND project_id IS ?4",
            params![project, now, id, old],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// The account an activity runs under (`None`: the default).
    pub fn activity_set_account(&self, id: ActivityId, account: Option<&str>) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE activity SET account=?1 WHERE id=?2",
            params![account, id],
        )? > 0)
    }

    /// Record an event of an activity; keeps the newest [`MAX_EVENTS`].
    pub fn activity_event_add(
        &self,
        id: ActivityId,
        ts: i64,
        kind: &str,
        text: &str,
    ) -> Result<()> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        tx.execute(
            "INSERT INTO activity_event(activity_id,ts,kind,text) VALUES (?1,?2,?3,?4)",
            params![id, ts, kind, clip(text, MAX_EVENT_TEXT)],
        )?;
        tx.execute(
            "DELETE FROM activity_event WHERE activity_id=?1 AND id NOT IN
               (SELECT id FROM activity_event WHERE activity_id=?1 ORDER BY id DESC LIMIT ?2)",
            params![id, MAX_EVENTS],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Appends a line of an activity's live log (a command watch: kinds `start`, `out`,
    /// `err`, `exit`); keeps the newest [`MAX_LOG`] rows. Own table, so a chatty run can
    /// never push the watch's spec out of its events.
    pub fn activity_log_add(&self, id: ActivityId, ts: i64, kind: &str, text: &str) -> Result<()> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        tx.execute(
            "INSERT INTO activity_log(activity_id,ts,kind,text) VALUES (?1,?2,?3,?4)",
            params![id, ts, kind, clip(text, MAX_LOG_TEXT)],
        )?;
        tx.execute(
            "DELETE FROM activity_log WHERE activity_id=?1 AND id NOT IN
               (SELECT id FROM activity_log WHERE activity_id=?1 ORDER BY id DESC LIMIT ?2)",
            params![id, MAX_LOG],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The newest `limit` log rows of an activity, oldest first.
    pub fn activity_log(&self, id: ActivityId, limit: usize) -> Result<Vec<ActivityEventRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT id,activity_id,ts,kind,text FROM
               (SELECT * FROM activity_log WHERE activity_id=?1 ORDER BY id DESC LIMIT ?2)
             ORDER BY id",
        )?;
        let rows = st
            .query_map(params![id, limit as i64], |r| {
                Ok(ActivityEventRow {
                    id: r.get(0)?,
                    activity_id: r.get(1)?,
                    ts: r.get(2)?,
                    kind: r.get(3)?,
                    text: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The newest `limit` events of an activity, oldest first.
    pub fn activity_events(&self, id: ActivityId, limit: usize) -> Result<Vec<ActivityEventRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT id,activity_id,ts,kind,text FROM
               (SELECT * FROM activity_event WHERE activity_id=?1 ORDER BY id DESC LIMIT ?2)
             ORDER BY id",
        )?;
        let rows = st
            .query_map(params![id, limit as i64], |r| {
                Ok(ActivityEventRow {
                    id: r.get(0)?,
                    activity_id: r.get(1)?,
                    ts: r.get(2)?,
                    kind: r.get(3)?,
                    text: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The account new activities on `repo` default to (`None` clears it).
    pub fn repo_account_set(&self, repo: &str, account: Option<&str>) -> Result<()> {
        let repo = repo.trim().to_ascii_lowercase();
        if !valid_repo_pattern(&repo) || repo.ends_with("/*") {
            return Err(invalid(format!("not a repository (owner/name): {repo:?}")));
        }
        let c = self.conn();
        match account {
            Some(a) => c.execute(
                "INSERT INTO repo_account(repo,account) VALUES (?1,?2)
                 ON CONFLICT(repo) DO UPDATE SET account=excluded.account",
                params![repo, a],
            )?,
            None => c.execute("DELETE FROM repo_account WHERE repo=?1", [repo])?,
        };
        Ok(())
    }

    pub fn repo_accounts(&self) -> Result<Vec<(String, String)>> {
        let c = self.rconn();
        let mut st = c.prepare_cached("SELECT repo,account FROM repo_account ORDER BY repo")?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// What activities are derived from: non-archived sessions, their terminals (from the
    /// shell history), PRs and threads, and watched PRs.
    pub fn activity_sources(&self) -> Result<Vec<Source>> {
        let c = self.rconn();
        let mut out = Vec::new();
        let mut st = c.prepare_cached(
            "SELECT id,location,repo,title,profile FROM sessions WHERE archived_at IS NULL ORDER BY created_at,id",
        )?;
        for r in st.query_map([], |r| {
            Ok(Source::Session {
                id: r.get(0)?,
                cloud: r.get::<_, String>(1)? == "cloud",
                repo: r.get(2)?,
                title: r.get(3)?,
                profile: r.get(4)?,
            })
        })? {
            out.push(r?);
        }
        let mut st = c.prepare_cached(
            "SELECT DISTINCT session_id,term FROM shell_commands ORDER BY session_id,term",
        )?;
        for r in st.query_map([], |r| {
            Ok(Source::Shell {
                session: r.get(0)?,
                term: r.get(1)?,
            })
        })? {
            out.push(r?);
        }
        let mut st =
            c.prepare_cached("SELECT session_id,repo,number FROM pr_trackers ORDER BY id")?;
        for r in st.query_map([], |r| {
            Ok(Source::Pr {
                session: r.get(0)?,
                repo: r.get(1)?,
                number: r.get::<_, i64>(2)? as u64,
            })
        })? {
            out.push(r?);
        }
        let mut st =
            c.prepare_cached("SELECT session_id,bridge,external_id FROM comm_threads ORDER BY id")?;
        for r in st.query_map([], |r| {
            Ok(Source::Slack {
                session: r.get(0)?,
                bridge: r.get(1)?,
                external_id: r.get(2)?,
            })
        })? {
            out.push(r?);
        }
        let mut st =
            c.prepare_cached("SELECT repo,number,title FROM watch_prs ORDER BY repo,number")?;
        for r in st.query_map([], |r| {
            Ok(Source::WatchPr {
                repo: r.get(0)?,
                number: r.get::<_, i64>(1)? as u64,
                title: r.get(2)?,
            })
        })? {
            out.push(r?);
        }
        Ok(out)
    }

    /// Derive activities from what is stored and sync them ([`Self::activities_sync`]).
    pub fn activities_refresh(&self, extra: &[Source], now: i64) -> Result<SyncStats> {
        let mut src = self.activity_sources()?;
        src.extend_from_slice(extra);
        self.activities_sync(&neil_core::project::derive(&src), now)
    }
}
