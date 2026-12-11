//! Session grants (`session_grant`, migration 0031; `docs/GRANTS.md`): the live grants of
//! local sessions, so a restart of Neil still lists them and can revoke them. The engine is
//! `neil_orchestrator::grants`; this is only the table.
use crate::{Db, Result};
use rusqlite::params;

/// One stored grant. `pins` is the JSON array of `{pointer, value}`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GrantRow {
    pub id: String,
    pub session_id: String,
    pub tool: String,
    pub pins: String,
    pub created_ms: i64,
    pub expires_ms: i64,
    pub max_uses: Option<i64>,
    pub uses: i64,
}

const COLS: &str = "id, session_id, tool, pins, created_ms, expires_ms, max_uses, uses";

fn row(r: &rusqlite::Row) -> rusqlite::Result<GrantRow> {
    Ok(GrantRow {
        id: r.get(0)?,
        session_id: r.get(1)?,
        tool: r.get(2)?,
        pins: r.get(3)?,
        created_ms: r.get(4)?,
        expires_ms: r.get(5)?,
        max_uses: r.get(6)?,
        uses: r.get(7)?,
    })
}

impl Db {
    /// Every stored grant, oldest first.
    pub fn grants(&self) -> Result<Vec<GrantRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(&format!(
            "SELECT {COLS} FROM session_grant ORDER BY created_ms, id"
        ))?;
        let v = st.query_map([], row)?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Stores a new grant (an existing id is replaced).
    pub fn grant_put(&self, g: &GrantRow) -> Result<()> {
        self.conn().execute(
            &format!(
                "INSERT OR REPLACE INTO session_grant ({COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)"
            ),
            params![
                g.id,
                g.session_id,
                g.tool,
                g.pins,
                g.created_ms,
                g.expires_ms,
                g.max_uses,
                g.uses
            ],
        )?;
        Ok(())
    }

    /// Records the use count of a grant.
    pub fn grant_used(&self, id: &str, uses: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE session_grant SET uses = ?2 WHERE id = ?1",
            params![id, uses],
        )?;
        Ok(())
    }

    /// Deletes one grant; `true` when it existed.
    pub fn grant_remove(&self, id: &str) -> Result<bool> {
        Ok(self
            .conn()
            .execute("DELETE FROM session_grant WHERE id = ?1", [id])?
            > 0)
    }

    /// Deletes every grant of `session_id`; how many.
    pub fn grants_remove_session(&self, session_id: &str) -> Result<usize> {
        Ok(self.conn().execute(
            "DELETE FROM session_grant WHERE session_id = ?1",
            [session_id],
        )?)
    }

    /// Deletes grants expired at `now_ms`, used up, or whose session is not live (not in a
    /// live status, archived, or unknown); how many.
    pub fn grants_prune(&self, now_ms: i64) -> Result<usize> {
        Ok(self.conn().execute(
            "DELETE FROM session_grant WHERE expires_ms <= ?1
               OR (max_uses IS NOT NULL AND uses >= max_uses)
               OR session_id NOT IN (SELECT id FROM sessions
                   WHERE status IN ('queued','spawning','running') AND archived_at IS NULL)",
            [now_ms],
        )?)
    }

    /// Deletes every grant; how many.
    pub fn grants_clear(&self) -> Result<usize> {
        Ok(self.conn().execute("DELETE FROM session_grant", [])?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(id: &str, session: &str, expires: i64) -> GrantRow {
        GrantRow {
            id: id.into(),
            session_id: session.into(),
            tool: "mcp__slack__post_message".into(),
            pins: r#"[{"pointer":"/channel","value":"C123"}]"#.into(),
            created_ms: 1,
            expires_ms: expires,
            max_uses: None,
            uses: 0,
        }
    }

    #[test]
    fn put_use_remove_prune() {
        let db = Db::open_in_memory().unwrap();
        db.grant_put(&g("a", "s1", 100)).unwrap();
        db.grant_put(&g("b", "s2", 100)).unwrap();
        db.grant_used("a", 3).unwrap();
        let all = db.grants().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].uses, 3);
        assert!(db.grant_remove("b").unwrap());
        assert!(!db.grant_remove("b").unwrap());
        assert_eq!(db.grants_remove_session("s1").unwrap(), 1);
        db.grant_put(&g("c", "nope", 1000)).unwrap();
        // Unknown session: pruned whatever the expiry.
        assert_eq!(db.grants_prune(10).unwrap(), 1);
        assert!(db.grants().unwrap().is_empty());
        db.grant_put(&g("d", "x", 5)).unwrap();
        assert_eq!(db.grants_clear().unwrap(), 1);
    }
}
