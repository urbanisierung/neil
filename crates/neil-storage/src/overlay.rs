use crate::{Db, Result};
use neil_core::SessionId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayRow {
    pub session_id: SessionId,
    pub pinned: bool,
    pub muted: bool,
    pub note: Option<String>,
    pub snooze_until: Option<i64>,
}

impl Db {
    /// Defaults when no row exists.
    pub fn get_overlay(&self, id: &SessionId) -> Result<OverlayRow> {
        use rusqlite::OptionalExtension;
        let r = self
            .conn()
            .query_row(
                "SELECT pinned,muted,note,snooze_until FROM user_overlay WHERE session_id=?1",
                [id.as_str()],
                |r| {
                    Ok((
                        r.get::<_, bool>(0)?,
                        r.get::<_, bool>(1)?,
                        r.get(2)?,
                        r.get(3)?,
                    ))
                },
            )
            .optional()?;
        let (pinned, muted, note, snooze_until) = r.unwrap_or((false, false, None, None));
        Ok(OverlayRow {
            session_id: id.clone(),
            pinned,
            muted,
            note,
            snooze_until,
        })
    }
    pub fn set_overlay(&self, o: &OverlayRow) -> Result<()> {
        self.conn().execute(
            "INSERT INTO user_overlay(session_id,pinned,muted,note,snooze_until) VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(session_id) DO UPDATE SET pinned=excluded.pinned, muted=excluded.muted, note=excluded.note, snooze_until=excluded.snooze_until",
            rusqlite::params![o.session_id.as_str(), o.pinned, o.muted, o.note, o.snooze_until],
        )?;
        Ok(())
    }
}
