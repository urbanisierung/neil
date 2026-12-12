//! `links`: Neil's own links of a local session to another session or a PR (enterprise PLAN
//! C1). Rows live in Neil's database only; no call leaves this machine.
use crate::{Db, Result};
use rusqlite::params;

/// The kinds a link row may have.
pub const LINK_KINDS: [&str; 6] = [
    "teleport",
    "from_pr",
    "manual",
    "alongside",
    "handoff",
    "project",
];

/// `other_id` prefix of a `project` link: `project:<name>` tags a row with a declared
/// `[[project]]` (docs/PROJECTS.md). A row has at most one.
pub const PROJECT_PREFIX: &str = "project:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkRow {
    pub local_session_id: String,
    /// A Neil session id, a claude.ai session id, or `pr:<number>`.
    pub other_id: String,
    pub kind: String,
    pub created_at: i64,
}

impl Db {
    /// Records a link; a second write of the same pair keeps the first row.
    pub fn add_link(&self, local: &str, other: &str, kind: &str, now: i64) -> Result<()> {
        if !LINK_KINDS.contains(&kind) || local.is_empty() || other.is_empty() || local == other {
            return Ok(());
        }
        self.conn().execute(
            "INSERT OR IGNORE INTO links(local_session_id,other_id,kind,created_at) VALUES (?1,?2,?3,?4)",
            params![local, other, kind, now],
        )?;
        Ok(())
    }

    /// Tags `local` with project `name`, replacing an earlier tag (a row has one project).
    /// An empty name removes the tag.
    pub fn set_project_tag(&self, local: &str, name: &str, now: i64) -> Result<()> {
        if local.is_empty() {
            return Ok(());
        }
        self.conn().execute(
            "DELETE FROM links WHERE local_session_id=?1 AND kind='project'",
            params![local],
        )?;
        if !name.is_empty() {
            self.add_link(local, &format!("{PROJECT_PREFIX}{name}"), "project", now)?;
        }
        Ok(())
    }

    /// The project tag of every tagged row (session id, project name), one read.
    pub fn project_tags(&self) -> Result<Vec<(String, String)>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT local_session_id,other_id FROM links WHERE kind='project' ORDER BY created_at, rowid",
        )?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(s, o)| Some((s, o.strip_prefix(PROJECT_PREFIX)?.to_string())))
            .collect())
    }

    /// Every link row, oldest first (one read for the board).
    pub fn links_all(&self) -> Result<Vec<LinkRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT local_session_id,other_id,kind,created_at FROM links ORDER BY created_at, rowid",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok(LinkRow {
                    local_session_id: r.get(0)?,
                    other_id: r.get(1)?,
                    kind: r.get(2)?,
                    created_at: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_0024_applies_and_round_trips() {
        let db = Db::open_in_memory().unwrap();
        db.add_link("a", "session_01x", "teleport", 5).unwrap();
        db.add_link("a", "session_01x", "manual", 9).unwrap();
        db.add_link("b", "pr:12", "from_pr", 7).unwrap();
        db.add_link("c", "c", "manual", 1).unwrap();
        db.add_link("c", "d", "nonsense", 1).unwrap();
        let all = db.links_all().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(
            all[0],
            LinkRow {
                local_session_id: "a".into(),
                other_id: "session_01x".into(),
                kind: "teleport".into(),
                created_at: 5,
            }
        );
        assert_eq!(all[1].other_id, "pr:12");
    }

    #[test]
    fn a_row_has_one_project_tag() {
        let db = Db::open_in_memory().unwrap();
        db.set_project_tag("a", "Widgets", 1).unwrap();
        db.set_project_tag("b", "Widgets", 2).unwrap();
        db.set_project_tag("a", "Gadgets", 3).unwrap();
        db.add_link("a", "b", "manual", 4).unwrap();
        assert_eq!(
            db.project_tags().unwrap(),
            [
                ("b".into(), "Widgets".into()),
                ("a".into(), "Gadgets".into())
            ]
        );
        db.set_project_tag("a", "", 5).unwrap();
        assert_eq!(db.project_tags().unwrap().len(), 1);
        assert_eq!(db.links_all().unwrap().len(), 2, "the manual link stays");
    }

    /// No link code reaches the network or a process: only SQL on Neil's own database.
    #[test]
    fn links_are_local_only() {
        let src = include_str!("links.rs");
        let body = src.split("#[cfg(test)]").next().unwrap();
        for bad in [
            "Command", "reqwest", "gh ", "http", "push", "label", "comment",
        ] {
            assert!(!body.contains(bad), "links.rs mentions {bad:?}");
        }
    }
}
