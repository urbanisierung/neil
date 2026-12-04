//! User groups of sessions (left rail): an epic or a feature holding several sessions.
//!
//! A session is in at most one group. Groups and members carry an explicit `ord`, so the
//! rail keeps the order the user dragged them into. See `docs/design/sidebar.md`.
use crate::{Db, Result};
use neil_core::SessionId;
use rusqlite::{OptionalExtension, params};
use std::collections::HashMap;

/// Group id (SQLite rowid).
pub type GroupId = i64;

/// Who made a group: by hand, or automatic grouping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GroupSource {
    #[default]
    User,
    Auto,
}

impl GroupSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Auto => "auto",
        }
    }
    fn parse(s: &str) -> Self {
        if s == "auto" { Self::Auto } else { Self::User }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupRow {
    pub id: GroupId,
    pub title: String,
    /// Position in the rail (0 = top).
    pub ord: i64,
    pub collapsed: bool,
    pub source: GroupSource,
    pub created_at: i64,
    /// Member sessions in rail order.
    pub members: Vec<SessionId>,
}

fn renumber(tx: &rusqlite::Transaction, ids: &[i64], table: &str, key: &str) -> Result<()> {
    for (i, id) in ids.iter().enumerate() {
        tx.execute(
            &format!("UPDATE {table} SET ord=?1 WHERE {key}=?2"),
            params![i as i64, id],
        )?;
    }
    Ok(())
}

impl Db {
    /// Every group in rail order, members included (one query per table).
    pub fn groups_all(&self) -> Result<Vec<GroupRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT id,title,ord,collapsed,source,created_at FROM session_group ORDER BY ord,id",
        )?;
        let mut out: Vec<GroupRow> = st
            .query_map([], |r| {
                Ok(GroupRow {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    ord: r.get(2)?,
                    collapsed: r.get(3)?,
                    source: GroupSource::parse(&r.get::<_, String>(4)?),
                    created_at: r.get(5)?,
                    members: vec![],
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut st = c.prepare_cached(
            "SELECT session_id,group_id FROM session_group_member ORDER BY group_id,ord,session_id",
        )?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let at: HashMap<i64, usize> = out.iter().enumerate().map(|(i, g)| (g.id, i)).collect();
        for (s, g) in rows {
            if let (Ok(id), Some(&i)) = (s.parse::<SessionId>(), at.get(&g)) {
                out[i].members.push(id);
            }
        }
        Ok(out)
    }

    /// New group at the end of the rail.
    pub fn create_group(&self, title: &str, source: GroupSource, now: i64) -> Result<GroupId> {
        let c = self.conn();
        c.execute(
            "INSERT INTO session_group(title,ord,collapsed,source,created_at)
             VALUES (?1,(SELECT COALESCE(MAX(ord),-1)+1 FROM session_group),0,?2,?3)",
            params![title, source.as_str(), now],
        )?;
        Ok(c.last_insert_rowid())
    }

    /// Rename; `false` when the group does not exist.
    pub fn rename_group(&self, id: GroupId, title: &str) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE session_group SET title=?1 WHERE id=?2",
            params![title, id],
        )? > 0)
    }

    pub fn set_group_collapsed(&self, id: GroupId, collapsed: bool) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE session_group SET collapsed=?1 WHERE id=?2",
            params![collapsed, id],
        )? > 0)
    }

    /// Move a group to position `to` (clamped) among the groups.
    pub fn move_group(&self, id: GroupId, to: usize) -> Result<bool> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        let mut ids: Vec<i64> = tx
            .prepare_cached("SELECT id FROM session_group ORDER BY ord,id")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let Some(from) = ids.iter().position(|g| *g == id) else {
            return Ok(false);
        };
        ids.remove(from);
        ids.insert(to.min(ids.len()), id);
        renumber(&tx, &ids, "session_group", "id")?;
        tx.commit()?;
        Ok(true)
    }

    /// Delete a group; its sessions become ungrouped (the sessions themselves stay).
    pub fn delete_group(&self, id: GroupId) -> Result<bool> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        tx.execute(
            "DELETE FROM session_group_member WHERE group_id=?1",
            params![id],
        )?;
        let n = tx.execute("DELETE FROM session_group WHERE id=?1", params![id])?;
        tx.commit()?;
        Ok(n > 0)
    }

    /// Put `sessions` (in this order) into `group` at position `at` (clamped; `None` = end),
    /// taking them out of any other group. `group = None` ungroups them. `false` when the
    /// group does not exist (nothing written).
    pub fn assign_sessions(
        &self,
        sessions: &[SessionId],
        group: Option<GroupId>,
        at: Option<usize>,
    ) -> Result<bool> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        for s in sessions {
            tx.execute(
                "DELETE FROM session_group_member WHERE session_id=?1",
                params![s.as_str()],
            )?;
        }
        let Some(g) = group else {
            tx.commit()?;
            return Ok(true);
        };
        let exists: Option<i64> = tx
            .query_row(
                "SELECT id FROM session_group WHERE id=?1",
                params![g],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Ok(false); // rollback on drop
        }
        let mut cur: Vec<String> = tx
            .prepare_cached(
                "SELECT session_id FROM session_group_member WHERE group_id=?1 ORDER BY ord,session_id",
            )?
            .query_map(params![g], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let at = at.unwrap_or(cur.len()).min(cur.len());
        let mut seen = std::collections::HashSet::new();
        let add: Vec<String> = sessions
            .iter()
            .filter(|s| seen.insert(s.as_str()))
            .map(|s| s.as_str().to_string())
            .collect();
        cur.splice(at..at, add);
        for (i, s) in cur.iter().enumerate() {
            tx.execute(
                "INSERT INTO session_group_member(session_id,group_id,ord) VALUES (?1,?2,?3)
                 ON CONFLICT(session_id) DO UPDATE SET group_id=excluded.group_id, ord=excluded.ord",
                params![s, g, i as i64],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Tokens (input + output + cache writes; cache reads left out) per session and hour
    /// since `from` (unix seconds), oldest hour first. One query for the whole fleet.
    pub fn session_tokens_since(&self, from: i64) -> Result<HashMap<SessionId, Vec<(i64, u64)>>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT session_id,hour,SUM(input+output+cache_write_5m+cache_write_1h)
             FROM usage_hour_session WHERE hour>=?1 GROUP BY session_id,hour ORDER BY session_id,hour",
        )?;
        let rows = st
            .query_map(params![from], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out: HashMap<SessionId, Vec<(i64, u64)>> = HashMap::new();
        for (s, h, n) in rows {
            if let Ok(id) = s.parse() {
                out.entry(id).or_default().push((h, n.max(0) as u64));
            }
        }
        Ok(out)
    }
}
