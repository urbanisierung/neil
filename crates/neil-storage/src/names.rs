//! `session_name`: manual and AI names of sessions. A manual name is never replaced by an AI one.
use crate::{Db, Result};
use neil_core::SessionId;
use rusqlite::{OptionalExtension, params};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct SessionNameRow {
    pub session_id: String,
    pub name: String,
    /// `manual` | `ai`.
    pub origin: String,
    pub model: String,
    /// Hash of the input an `ai` name came from.
    pub digest: String,
    pub created_at: i64,
}

impl Db {
    pub fn session_name(&self, session_id: &str) -> Result<Option<SessionNameRow>> {
        Ok(self
            .rconn()
            .query_row(
                "SELECT session_id,name,origin,model,digest,created_at FROM session_name WHERE session_id=?1",
                [session_id],
                |r| {
                    Ok(SessionNameRow {
                        session_id: r.get(0)?,
                        name: r.get(1)?,
                        origin: r.get(2)?,
                        model: r.get(3)?,
                        digest: r.get(4)?,
                        created_at: r.get(5)?,
                    })
                },
            )
            .optional()?)
    }

    /// The user's name; always replaces whatever is there.
    pub fn set_session_name_manual(&self, session_id: &str, name: &str, now: i64) -> Result<()> {
        self.conn().execute(
            "INSERT INTO session_name(session_id,name,origin,model,digest,created_at) VALUES (?1,?2,'manual','','',?3)
             ON CONFLICT(session_id) DO UPDATE SET name=excluded.name, origin='manual',
               model='', digest='', created_at=excluded.created_at",
            params![session_id, name, now],
        )?;
        Ok(())
    }

    /// An AI name; written only when there is no row or the row is `ai`. `true` when written.
    pub fn put_session_name_ai(
        &self,
        session_id: &str,
        name: &str,
        model: &str,
        digest: &str,
        now: i64,
    ) -> Result<bool> {
        let n = self.conn().execute(
            "INSERT INTO session_name(session_id,name,origin,model,digest,created_at) VALUES (?1,?2,'ai',?3,?4,?5)
             ON CONFLICT(session_id) DO UPDATE SET name=excluded.name, model=excluded.model,
               digest=excluded.digest, created_at=excluded.created_at
             WHERE session_name.origin='ai'",
            params![session_id, name, model, digest, now],
        )?;
        Ok(n > 0)
    }

    /// Session id to name, for every named session.
    pub fn session_names(&self) -> Result<HashMap<String, String>> {
        let c = self.rconn();
        let mut st = c.prepare_cached("SELECT session_id,name FROM session_name")?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(rows)
    }

    /// The name shown for a session: its manual or AI name, else `fallback` (its title).
    pub fn display_title(&self, id: &SessionId, fallback: &str) -> String {
        self.session_name(id.as_str())
            .ok()
            .flatten()
            .map_or_else(|| fallback.to_string(), |n| n.name)
    }
}

impl Db {
    /// The stored first-prompt snippet of a session.
    pub fn session_prompt(&self, session_id: &str) -> Result<Option<String>> {
        Ok(self
            .rconn()
            .query_row(
                "SELECT snippet FROM session_prompt WHERE session_id=?1",
                [session_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Session id to snippet, for every session that has one.
    pub fn session_prompts(&self) -> Result<HashMap<String, String>> {
        let c = self.rconn();
        let mut st = c.prepare_cached("SELECT session_id,snippet FROM session_prompt")?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(rows)
    }

    /// Keep the first snippet only (a later one never replaces it). `true` when written.
    pub fn put_session_prompt(&self, session_id: &str, snippet: &str, now: i64) -> Result<bool> {
        let n = self.conn().execute(
            "INSERT OR IGNORE INTO session_prompt(session_id,snippet,created_at) VALUES (?1,?2,?3)",
            params![session_id, snippet, now],
        )?;
        Ok(n > 0)
    }
}

#[cfg(test)]
mod tests {
    use crate::Db;

    #[test]
    fn prompt_snippet_first_one_wins() {
        let db = Db::open_in_memory().unwrap();
        assert_eq!(db.session_prompt("s").unwrap(), None);
        assert!(db.put_session_prompt("s", "fix the login bug", 1).unwrap());
        assert!(!db.put_session_prompt("s", "other", 2).unwrap());
        assert_eq!(
            db.session_prompt("s").unwrap().as_deref(),
            Some("fix the login bug")
        );
        assert_eq!(db.session_prompts().unwrap().len(), 1);
    }
}
