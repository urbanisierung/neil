use crate::{Db, Result};
use neil_core::{Event, NewEvent, SessionId};
use time::OffsetDateTime;

fn ev(r: &rusqlite::Row) -> rusqlite::Result<Event> {
    let data: String = r.get(4)?;
    Ok(Event {
        id: r.get(0)?,
        session_id: r.get::<_, String>(1)?.parse().expect("id"),
        ts: OffsetDateTime::from_unix_timestamp(r.get(2)?).unwrap_or(OffsetDateTime::UNIX_EPOCH),
        kind: r.get(3)?,
        data: serde_json::from_str(&data).unwrap_or(serde_json::Value::Null),
    })
}

impl Db {
    pub fn append_event(&self, e: &NewEvent, now: i64) -> Result<Event> {
        let c = self.conn();
        c.execute(
            "INSERT INTO session_events(session_id,ts,kind,data) VALUES (?1,?2,?3,?4)",
            rusqlite::params![
                e.session_id.as_str(),
                now,
                e.kind,
                serde_json::to_string(&e.data)?
            ],
        )?;
        Ok(Event {
            id: c.last_insert_rowid(),
            session_id: e.session_id.clone(),
            ts: OffsetDateTime::from_unix_timestamp(now).unwrap_or(OffsetDateTime::UNIX_EPOCH),
            kind: e.kind.clone(),
            data: e.data.clone(),
        })
    }
    pub fn events_since(&self, id: &SessionId, after: i64) -> Result<Vec<Event>> {
        let c = self.rconn();
        let mut st = c.prepare_cached("SELECT id,session_id,ts,kind,data FROM session_events WHERE session_id=?1 AND id>?2 ORDER BY id")?;
        Ok(st
            .query_map(rusqlite::params![id.as_str(), after], ev)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }
    /// The newest event of one kind of a session.
    pub fn latest_event(&self, id: &SessionId, kind: &str) -> Result<Option<Event>> {
        let c = self.rconn();
        let mut st = c.prepare_cached("SELECT id,session_id,ts,kind,data FROM session_events WHERE session_id=?1 AND kind=?2 ORDER BY id DESC LIMIT 1")?;
        Ok(st
            .query_map(rusqlite::params![id.as_str(), kind], ev)?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .pop())
    }
    /// The newest `n` events of a session, oldest first (uses `session_events_sid`).
    pub fn last_events(&self, id: &SessionId, n: usize) -> Result<Vec<Event>> {
        let n = i64::try_from(n).unwrap_or(i64::MAX);
        let c = self.rconn();
        let mut st = c.prepare_cached("SELECT id,session_id,ts,kind,data FROM session_events WHERE session_id=?1 ORDER BY id DESC LIMIT ?2")?;
        let mut v = st
            .query_map(rusqlite::params![id.as_str(), n], ev)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        v.reverse();
        Ok(v)
    }
    /// The newest event of a kind across all sessions (uses `session_events_kind_id`).
    pub fn last_event_of_kind(&self, kind: &str) -> Result<Option<Event>> {
        let c = self.rconn();
        let mut st = c.prepare_cached("SELECT id,session_id,ts,kind,data FROM session_events WHERE kind=?1 ORDER BY id DESC LIMIT 1")?;
        Ok(st
            .query_map([kind], ev)?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .pop())
    }
    /// Newest first, across all sessions, only the given kinds (none given → nothing).
    pub fn recent_events(&self, kinds: &[&str], limit: usize) -> Result<Vec<Event>> {
        if kinds.is_empty() || limit == 0 {
            return Ok(vec![]);
        }
        let marks = (2..kinds.len() + 2)
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let c = self.rconn();
        let mut st = c.prepare_cached(&format!(
            "SELECT id,session_id,ts,kind,data FROM session_events WHERE kind IN ({marks}) ORDER BY id DESC LIMIT ?1"
        ))?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut p: Vec<&dyn rusqlite::ToSql> = vec![&limit];
        p.extend(kinds.iter().map(|k| k as &dyn rusqlite::ToSql));
        Ok(st
            .query_map(p.as_slice(), ev)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }
}
