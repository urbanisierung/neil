//! PR subscriptions (`pr_subs`, migration 0029): which open PRs of a repository to follow,
//! filed into a project, and the cached result of the last poll. Read-only towards GitHub.
use crate::{Db, Result};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

/// Drafts: `any`, `exclude` (default) or `only`.
pub const DRAFT_MODES: [&str; 3] = ["exclude", "any", "only"];
/// `ready`: approved, required checks green, mergeable, not a draft. `open`: every match.
/// `review`: PRs whose review is requested from me. `assigned`: open issues assigned to me.
pub const CONDITIONS: [&str; 4] = ["ready", "open", "review", "assigned"];
/// Shortest and default poll interval.
pub const PR_SUB_MIN_SECS: u64 = 60;
pub const PR_SUB_DEFAULT_SECS: u64 = 300;

/// One PR the last poll found (kept minimal: number, title, verdict).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrMatch {
    pub number: u64,
    pub title: String,
    /// Passes the condition (for `ready`: ready to merge).
    pub ready: bool,
    /// Why it is not ready (`; `-joined), empty when ready.
    pub reasons: String,
}

impl PrMatch {
    fn to_json(&self) -> Value {
        json!({"number": self.number, "title": self.title, "ready": self.ready, "reasons": self.reasons})
    }
    fn of(v: &Value) -> Option<Self> {
        Some(Self {
            number: v["number"].as_u64().filter(|n| *n > 0)?,
            title: v["title"].as_str().unwrap_or_default().into(),
            ready: v["ready"].as_bool().unwrap_or(false),
            reasons: v["reasons"].as_str().unwrap_or_default().into(),
        })
    }
}

/// Matches as stored (JSON array).
pub fn matches_to_json(m: &[PrMatch]) -> String {
    Value::Array(m.iter().map(PrMatch::to_json).collect()).to_string()
}

fn matches_of(t: &str) -> Vec<PrMatch> {
    serde_json::from_str::<Vec<Value>>(t)
        .unwrap_or_default()
        .iter()
        .filter_map(PrMatch::of)
        .collect()
}

fn numbers_of(t: &str) -> Vec<u64> {
    serde_json::from_str(t).unwrap_or_default()
}

/// One PR subscription. `id == 0`: not stored yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrSubRow {
    pub id: i64,
    pub project_id: i64,
    /// `owner/name`.
    pub repo: String,
    /// Only PRs carrying this label; empty = any.
    pub label: String,
    /// Only PRs by this login; empty = anyone.
    pub author: String,
    /// One of [`DRAFT_MODES`].
    pub draft: String,
    /// Only PRs into this base branch; empty = any.
    pub base: String,
    /// One of [`CONDITIONS`].
    pub condition: String,
    pub every_secs: u64,
    pub notify: bool,
    pub paused: bool,
    pub created_at: i64,
    pub last_run: Option<i64>,
    pub last_error: String,
    pub matches: Vec<PrMatch>,
    /// PRs already announced (once per PR).
    pub notified: Vec<u64>,
}

impl Default for PrSubRow {
    fn default() -> Self {
        Self {
            id: 0,
            project_id: 0,
            repo: String::new(),
            label: String::new(),
            author: String::new(),
            draft: DRAFT_MODES[0].into(),
            base: String::new(),
            condition: CONDITIONS[0].into(),
            every_secs: PR_SUB_DEFAULT_SECS,
            notify: true,
            paused: false,
            created_at: 0,
            last_run: None,
            last_error: String::new(),
            matches: vec![],
            notified: vec![],
        }
    }
}

impl PrSubRow {
    /// The poll interval, never below [`PR_SUB_MIN_SECS`].
    pub fn interval_secs(&self) -> u64 {
        self.every_secs.max(PR_SUB_MIN_SECS)
    }
    /// Refuses what the poller could not use.
    pub fn validate(&self) -> std::result::Result<(), String> {
        let ok_slug = self.repo.split_once('/').is_some_and(|(o, n)| {
            !o.is_empty()
                && !n.is_empty()
                && !n.contains('/')
                && self
                    .repo
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c))
        });
        if !ok_slug {
            return Err(format!("{:?} is not an owner/name repository", self.repo));
        }
        if !DRAFT_MODES.contains(&self.draft.as_str()) {
            return Err(format!("draft must be one of {}", DRAFT_MODES.join(", ")));
        }
        if !CONDITIONS.contains(&self.condition.as_str()) {
            return Err(format!(
                "condition must be one of {}",
                CONDITIONS.join(", ")
            ));
        }
        if [&self.label, &self.author, &self.base]
            .iter()
            .any(|t| t.chars().any(|c| c.is_control()) || t.len() > 100)
        {
            return Err("label, author and base must be short, plain text".into());
        }
        Ok(())
    }
}

const COLS: &str = "id,project_id,repo,label,author,draft,base,condition,every_secs,notify,\
                    paused,created_at,last_run,last_error,matches,notified";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<PrSubRow> {
    Ok(PrSubRow {
        id: r.get(0)?,
        project_id: r.get(1)?,
        repo: r.get(2)?,
        label: r.get(3)?,
        author: r.get(4)?,
        draft: r.get(5)?,
        base: r.get(6)?,
        condition: r.get(7)?,
        every_secs: r.get::<_, i64>(8)?.max(0) as u64,
        notify: r.get::<_, i64>(9)? != 0,
        paused: r.get::<_, i64>(10)? != 0,
        created_at: r.get(11)?,
        last_run: r.get(12)?,
        last_error: r.get(13)?,
        matches: matches_of(&r.get::<_, String>(14)?),
        notified: numbers_of(&r.get::<_, String>(15)?),
    })
}

impl Db {
    /// Every PR subscription, oldest first.
    pub fn pr_subs(&self) -> Result<Vec<PrSubRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(&format!("SELECT {COLS} FROM pr_subs ORDER BY id"))?;
        let v = st
            .query_map([], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }
    pub fn pr_sub(&self, id: i64) -> Result<Option<PrSubRow>> {
        Ok(self
            .rconn()
            .query_row(
                &format!("SELECT {COLS} FROM pr_subs WHERE id=?1"),
                [id],
                row,
            )
            .optional()?)
    }
    /// Stores what the user chose (a new row when `id == 0`; returns the id). The poll
    /// state stays; a changed repository or filter starts the cache afresh.
    pub fn pr_sub_put(&self, s: &PrSubRow, now: i64) -> Result<i64> {
        let c = self.conn();
        if s.id == 0 {
            c.execute(
                "INSERT INTO pr_subs(project_id,repo,label,author,draft,base,condition,\
                 every_secs,notify,paused,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                params![
                    s.project_id,
                    s.repo,
                    s.label,
                    s.author,
                    s.draft,
                    s.base,
                    s.condition,
                    s.every_secs as i64,
                    s.notify as i64,
                    s.paused as i64,
                    now
                ],
            )?;
            return Ok(c.last_insert_rowid());
        }
        c.execute(
            "UPDATE pr_subs SET project_id=?2,repo=?3,label=?4,author=?5,draft=?6,base=?7,\
             condition=?8,every_secs=?9,notify=?10,
             last_run=CASE WHEN repo=?3 AND label=?4 AND author=?5 AND draft=?6 AND base=?7
                 AND condition=?8 THEN last_run ELSE NULL END,
             matches=CASE WHEN repo=?3 AND label=?4 AND author=?5 AND draft=?6 AND base=?7
                 AND condition=?8 THEN matches ELSE '[]' END
             WHERE id=?1",
            params![
                s.id,
                s.project_id,
                s.repo,
                s.label,
                s.author,
                s.draft,
                s.base,
                s.condition,
                s.every_secs as i64,
                s.notify as i64
            ],
        )?;
        Ok(s.id)
    }
    pub fn pr_sub_remove(&self, id: i64) -> Result<bool> {
        Ok(self
            .conn()
            .execute("DELETE FROM pr_subs WHERE id=?1", [id])?
            > 0)
    }
    pub fn pr_sub_set_paused(&self, id: i64, paused: bool) -> Result<()> {
        self.conn().execute(
            "UPDATE pr_subs SET paused=?2 WHERE id=?1",
            params![id, paused as i64],
        )?;
        Ok(())
    }
    /// Stores one poll's result (only the state columns: an edit made meanwhile stays).
    pub fn pr_sub_polled(
        &self,
        id: i64,
        at: i64,
        error: &str,
        matches: &[PrMatch],
        notified: &[u64],
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE pr_subs SET last_run=?2,last_error=?3,matches=?4,notified=?5 WHERE id=?1",
            params![
                id,
                at,
                error,
                matches_to_json(matches),
                Value::from(notified.to_vec()).to_string()
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db_with_project() -> (Db, i64) {
        let db = Db::open_in_memory().unwrap();
        let p = db.project_create("Widgets", "", None, &[], 1).unwrap();
        (db, p)
    }

    fn sub(p: i64) -> PrSubRow {
        PrSubRow {
            project_id: p,
            repo: "acme/widgets".into(),
            label: "merge-ready".into(),
            ..Default::default()
        }
    }

    #[test]
    fn put_list_poll_edit_remove() {
        let (db, p) = db_with_project();
        let id = db.pr_sub_put(&sub(p), 10).unwrap();
        let m = vec![PrMatch {
            number: 7,
            title: "Fix the gears".into(),
            ready: true,
            reasons: String::new(),
        }];
        db.pr_sub_polled(id, 20, "", &m, &[7]).unwrap();
        let got = db.pr_sub(id).unwrap().unwrap();
        assert_eq!(
            (got.matches.clone(), got.notified.clone()),
            (m.clone(), vec![7])
        );
        assert_eq!(got.created_at, 10);
        // Same filters: the cache stays; another label: it starts afresh, notified stays.
        db.pr_sub_put(
            &PrSubRow {
                every_secs: 600,
                ..got.clone()
            },
            30,
        )
        .unwrap();
        assert_eq!(db.pr_sub(id).unwrap().unwrap().matches, m);
        db.pr_sub_put(
            &PrSubRow {
                label: "ship".into(),
                ..got
            },
            30,
        )
        .unwrap();
        let e = db.pr_sub(id).unwrap().unwrap();
        assert!(e.matches.is_empty() && e.last_run.is_none());
        assert_eq!(e.notified, vec![7]);
        db.pr_sub_set_paused(id, true).unwrap();
        assert!(db.pr_subs().unwrap()[0].paused);
        assert!(db.pr_sub_remove(id).unwrap());
        assert!(db.pr_subs().unwrap().is_empty());
    }

    #[test]
    fn project_delete_takes_its_subs() {
        let (db, p) = db_with_project();
        db.pr_sub_put(&sub(p), 1).unwrap();
        db.project_delete(p).unwrap();
        assert!(db.pr_subs().unwrap().is_empty());
    }

    #[test]
    fn validate() {
        assert!(sub(1).validate().is_ok());
        assert!(
            PrSubRow {
                repo: "widgets".into(),
                ..sub(1)
            }
            .validate()
            .is_err()
        );
        assert!(
            PrSubRow {
                draft: "maybe".into(),
                ..sub(1)
            }
            .validate()
            .is_err()
        );
        assert!(
            PrSubRow {
                label: "a\nb".into(),
                ..sub(1)
            }
            .validate()
            .is_err()
        );
        assert_eq!(
            PrSubRow {
                every_secs: 5,
                ..sub(1)
            }
            .interval_secs(),
            60
        );
    }
}
