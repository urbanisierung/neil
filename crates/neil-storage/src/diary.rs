//! Topics, session topic/summary and learnings (docs/design/hub-plan-3.md §4.1).
//! Callers pass text through `Redactor` before storing (storage does not depend on it).
use crate::{Db, Result, StorageError};
use rusqlite::{OptionalExtension, params};

#[derive(Clone, Debug, PartialEq)]
pub struct TopicRow {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub title: String,
    pub created_at: i64,
    pub archived_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionSummaryRow {
    pub session_id: String,
    pub text: String,
    /// `user` | `proposed` | `accepted`.
    pub origin: String,
    pub model: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LearningRow {
    pub id: i64,
    pub session_id: Option<String>,
    pub topic_id: Option<i64>,
    pub kind: String,
    pub text: String,
    pub status: String,
    pub origin: String,
    pub created_at: i64,
    pub decided_at: Option<i64>,
}

impl Db {
    /// New topic. Depth is 2: a topic that has a parent cannot be a parent
    /// ([`StorageError::Conflict`]); an unknown parent is [`StorageError::NotFound`].
    pub fn create_topic(&self, parent: Option<i64>, title: &str, now: i64) -> Result<i64> {
        let c = self.conn();
        if let Some(p) = parent {
            let grand: Option<Option<i64>> = c
                .query_row("SELECT parent_id FROM topics WHERE id=?1", [p], |r| {
                    r.get(0)
                })
                .optional()?;
            match grand {
                None => return Err(StorageError::NotFound),
                Some(Some(_)) => return Err(StorageError::Conflict),
                Some(None) => {}
            }
        }
        c.execute(
            "INSERT INTO topics(parent_id,title,created_at) VALUES (?1,?2,?3)",
            params![parent, title, now],
        )?;
        Ok(c.last_insert_rowid())
    }

    pub fn list_topics(&self) -> Result<Vec<TopicRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT id,parent_id,title,created_at,archived_at FROM topics ORDER BY COALESCE(parent_id,id), parent_id IS NOT NULL, id",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok(TopicRow {
                    id: r.get(0)?,
                    parent_id: r.get(1)?,
                    title: r.get(2)?,
                    created_at: r.get(3)?,
                    archived_at: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn rename_topic(&self, id: i64, title: &str) -> Result<()> {
        let n = self
            .conn()
            .execute("UPDATE topics SET title=?2 WHERE id=?1", params![id, title])?;
        if n == 0 {
            Err(StorageError::NotFound)
        } else {
            Ok(())
        }
    }

    pub fn archive_topic(&self, id: i64, now: i64) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE topics SET archived_at=?2 WHERE id=?1",
            params![id, now],
        )?;
        if n == 0 {
            Err(StorageError::NotFound)
        } else {
            Ok(())
        }
    }

    /// Set a session's topic. A `user` row is never overwritten by `inherited`/`proposed`
    /// (returns `false`, nothing changed); otherwise returns `true`.
    pub fn set_session_topic(&self, session_id: &str, topic_id: i64, origin: &str) -> Result<bool> {
        let n = self.conn().execute(
            "INSERT INTO session_topic(session_id,topic_id,origin) VALUES (?1,?2,?3)
             ON CONFLICT(session_id) DO UPDATE SET topic_id=excluded.topic_id, origin=excluded.origin
             WHERE excluded.origin='user' OR session_topic.origin!='user'",
            params![session_id, topic_id, origin],
        )?;
        Ok(n > 0)
    }

    pub fn session_topic(&self, session_id: &str) -> Result<Option<(i64, String)>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT topic_id,origin FROM session_topic WHERE session_id=?1",
                [session_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// Store a summary. A `user` summary is never replaced by a non-`user` one.
    pub fn put_session_summary(&self, s: &SessionSummaryRow) -> Result<bool> {
        let n = self.conn().execute(
            "INSERT INTO session_summary(session_id,text,origin,model,created_at) VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(session_id) DO UPDATE SET text=excluded.text, origin=excluded.origin,
               model=excluded.model, created_at=excluded.created_at
             WHERE excluded.origin='user' OR session_summary.origin!='user'",
            params![s.session_id, s.text, s.origin, s.model, s.created_at],
        )?;
        Ok(n > 0)
    }

    pub fn session_summary(&self, session_id: &str) -> Result<Option<SessionSummaryRow>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT session_id,text,origin,model,created_at FROM session_summary WHERE session_id=?1",
                [session_id],
                |r| {
                    Ok(SessionSummaryRow {
                        session_id: r.get(0)?,
                        text: r.get(1)?,
                        origin: r.get(2)?,
                        model: r.get(3)?,
                        created_at: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_learning(
        &self,
        session_id: Option<&str>,
        topic_id: Option<i64>,
        kind: &str,
        text: &str,
        status: &str,
        origin: &str,
        now: i64,
    ) -> Result<i64> {
        let c = self.conn();
        c.execute(
            "INSERT INTO learnings(session_id,topic_id,kind,text,status,origin,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![session_id, topic_id, kind, text, status, origin, now],
        )?;
        Ok(c.last_insert_rowid())
    }

    pub fn set_learning_status(&self, id: i64, status: &str, now: i64) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE learnings SET status=?2, decided_at=?3 WHERE id=?1",
            params![id, status, now],
        )?;
        if n == 0 {
            Err(StorageError::NotFound)
        } else {
            Ok(())
        }
    }

    /// All learnings, or one status; newest first.
    pub fn list_learnings(&self, status: Option<&str>) -> Result<Vec<LearningRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT id,session_id,topic_id,kind,text,status,origin,created_at,decided_at FROM learnings
             WHERE (?1 IS NULL OR status=?1) ORDER BY created_at DESC, id DESC",
        )?;
        let rows = st
            .query_map([status], |r| {
                Ok(LearningRow {
                    id: r.get(0)?,
                    session_id: r.get(1)?,
                    topic_id: r.get(2)?,
                    kind: r.get(3)?,
                    text: r.get(4)?,
                    status: r.get(5)?,
                    origin: r.get(6)?,
                    created_at: r.get(7)?,
                    decided_at: r.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn delete_learning(&self, id: i64) -> Result<()> {
        self.conn()
            .execute("DELETE FROM learnings WHERE id=?1", [id])?;
        Ok(())
    }

    /// Edit a learning's text in place (the caller redacted it).
    pub fn set_learning_text(&self, id: i64, text: &str) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE learnings SET text=?2 WHERE id=?1",
            params![id, text],
        )?;
        if n == 0 {
            Err(StorageError::NotFound)
        } else {
            Ok(())
        }
    }

    /// Remove a session's topic row (rejecting a proposed or inherited one). `true` when a
    /// row was removed.
    pub fn clear_session_topic(&self, session_id: &str) -> Result<bool> {
        let n = self.conn().execute(
            "DELETE FROM session_topic WHERE session_id=?1",
            [session_id],
        )?;
        Ok(n > 0)
    }

    /// Remove a session's summary (rejecting a proposed one). `true` when a row was removed.
    pub fn delete_session_summary(&self, session_id: &str) -> Result<bool> {
        let n = self.conn().execute(
            "DELETE FROM session_summary WHERE session_id=?1",
            [session_id],
        )?;
        Ok(n > 0)
    }

    /// Every session's topic row: `(session_id, topic_id, origin)`.
    pub fn list_session_topics(&self) -> Result<Vec<(String, i64, String)>> {
        let c = self.rconn();
        let mut st = c.prepare_cached("SELECT session_id,topic_id,origin FROM session_topic")?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Every session summary.
    pub fn list_session_summaries(&self) -> Result<Vec<SessionSummaryRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT session_id,text,origin,model,created_at FROM session_summary",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok(SessionSummaryRow {
                    session_id: r.get(0)?,
                    text: r.get(1)?,
                    origin: r.get(2)?,
                    model: r.get(3)?,
                    created_at: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}
