//! `links`: Neil's own links of a local session to another session or a PR (enterprise PLAN
//! C1). Rows live in Neil's database only; no call leaves this machine.
use crate::{Db, Result};
use rusqlite::params;

/// The kinds a link row may have.
pub const LINK_KINDS: [&str; 5] = ["teleport", "from_pr", "manual", "alongside", "handoff"];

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
