//! Subscription state (`subscriptions`) and the hidden session their events belong to.
use crate::{Db, Result, SessionRow, SessionStatus};
use neil_core::{Light, SessionId};
use rusqlite::{OptionalExtension, params};

/// Location of the archived session that holds subscription events (never shown).
pub const SUB_HOST_LOCATION: &str = "subscription";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubRow {
    pub id: String,
    pub paused: bool,
    /// JSON owned by the subscription kind.
    pub cursor: String,
    /// UTC day (`YYYY-MM-DD`) `runs_today` counts.
    pub day: String,
    pub runs_today: u32,
    pub last_run: Option<i64>,
    pub last_error: String,
    pub events_total: u64,
}

const COLS: &str = "id,paused,cursor,day,runs_today,last_run,last_error,events_total";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<SubRow> {
    Ok(SubRow {
        id: r.get(0)?,
        paused: r.get::<_, i64>(1)? != 0,
        cursor: r.get(2)?,
        day: r.get(3)?,
        runs_today: r.get(4)?,
        last_run: r.get(5)?,
        last_error: r.get(6)?,
        events_total: r.get::<_, i64>(7)? as u64,
    })
}

impl Db {
    /// The stored row, or a fresh default one (not written).
    pub fn sub(&self, id: &str) -> Result<SubRow> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {COLS} FROM subscriptions WHERE id=?1"),
                [id],
                row,
            )
            .optional()?
            .unwrap_or_else(|| SubRow {
                id: id.into(),
                cursor: "{}".into(),
                ..SubRow::default()
            }))
    }
    pub fn subs(&self) -> Result<Vec<SubRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(&format!("SELECT {COLS} FROM subscriptions ORDER BY id"))?;
        let v = st
            .query_map([], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }
    /// Stores the poll state. `paused` is only written for a new row: pausing goes through
    /// [`Db::set_sub_paused`], so a poll that read the row earlier cannot undo it.
    pub fn put_sub(&self, s: &SubRow) -> Result<()> {
        self.conn().execute(
            &format!(
                "INSERT INTO subscriptions({COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
                 ON CONFLICT(id) DO UPDATE SET cursor=excluded.cursor,
                 day=excluded.day, runs_today=excluded.runs_today, last_run=excluded.last_run,
                 last_error=excluded.last_error, events_total=excluded.events_total"
            ),
            params![
                s.id,
                s.paused as i64,
                s.cursor,
                s.day,
                s.runs_today,
                s.last_run,
                s.last_error,
                s.events_total as i64
            ],
        )?;
        Ok(())
    }
    /// Pause or resume; only this flag changes (the cursor is kept).
    pub fn set_sub_paused(&self, id: &str, paused: bool) -> Result<()> {
        self.conn().execute(
            "INSERT INTO subscriptions(id,paused) VALUES (?1,?2)
             ON CONFLICT(id) DO UPDATE SET paused=excluded.paused",
            params![id, paused as i64],
        )?;
        Ok(())
    }
    pub fn sub_paused(&self, id: &str) -> Result<bool> {
        Ok(self.sub(id)?.paused)
    }
    /// The archived session subscription events are recorded under, created once.
    pub fn sub_host(&self, now: i64) -> Result<SessionId> {
        let found: Option<String> = self
            .conn()
            .query_row(
                "SELECT id FROM sessions WHERE location=?1 ORDER BY created_at LIMIT 1",
                [SUB_HOST_LOCATION],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = found.and_then(|s| s.parse().ok()) {
            return Ok(id);
        }
        let id = SessionId::new();
        self.insert_session(&SessionRow {
            id: id.clone(),
            parent_id: None,
            env_id: String::new(),
            repo: None,
            title: "Subscriptions".into(),
            status: SessionStatus::Archived,
            state: String::new(),
            light: Light::Grey,
            pid: None,
            cloud_session_id: None,
            prompt_sha: String::new(),
            created_at: now,
            updated_at: now,
            archived_at: Some(now),
            profile: String::new(),
            location: SUB_HOST_LOCATION.into(),
            work_dir: None,
            agent: String::new(),
        })?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sub_rows_round_trip_and_pause_keeps_cursor() {
        let db = Db::open_in_memory().unwrap();
        assert_eq!(db.sub("a").unwrap().cursor, "{}");
        let mut r = db.sub("a").unwrap();
        r.cursor = r#"{"etag":"x"}"#.into();
        r.runs_today = 3;
        db.put_sub(&r).unwrap();
        db.set_sub_paused("a", true).unwrap();
        db.put_sub(&r).unwrap(); // a poll that read the row before the pause
        let got = db.sub("a").unwrap();
        assert!(got.paused);
        assert_eq!(
            (got.cursor.as_str(), got.runs_today),
            (r#"{"etag":"x"}"#, 3)
        );
        assert_eq!(db.subs().unwrap().len(), 1);
    }

    #[test]
    fn host_session_is_created_once_and_archived() {
        let db = Db::open_in_memory().unwrap();
        let a = db.sub_host(1).unwrap();
        assert_eq!(db.sub_host(2).unwrap(), a);
        let s = db.get_session(&a).unwrap();
        assert_eq!(s.status, SessionStatus::Archived);
        assert!(s.archived_at.is_some());
        let all = db
            .list_sessions(crate::SessionFilter {
                include_archived: true,
                parent: None,
            })
            .unwrap();
        assert!(all.is_empty(), "never listed");
    }
}
