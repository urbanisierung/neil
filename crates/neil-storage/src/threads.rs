use crate::{Db, Result};
use neil_core::SessionId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadRow {
    pub session_id: SessionId,
    pub bridge: String,
    pub external_id: String,
    pub unread: u32,
    pub updated_at: i64,
}

impl Db {
    pub fn upsert_thread(&self, t: &ThreadRow) -> Result<()> {
        self.conn().execute(
            "INSERT INTO comm_threads(session_id,bridge,external_id,unread,updated_at) VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(bridge,external_id) DO UPDATE SET session_id=excluded.session_id, unread=excluded.unread, updated_at=excluded.updated_at",
            rusqlite::params![t.session_id.as_str(), t.bridge, t.external_id, t.unread, t.updated_at],
        )?;
        Ok(())
    }
    pub fn mark_read(&self, id: &SessionId) -> Result<()> {
        self.conn().execute(
            "UPDATE comm_threads SET unread=0 WHERE session_id=?1",
            [id.as_str()],
        )?;
        Ok(())
    }
    pub fn unread_count(&self, id: &SessionId) -> Result<u32> {
        Ok(self.rconn().query_row(
            "SELECT COALESCE(SUM(unread),0) FROM comm_threads WHERE session_id=?1",
            [id.as_str()],
            |r| r.get(0),
        )?)
    }
}
