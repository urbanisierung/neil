//! Snooze of activity rows that are not sessions (`row_overlay`, migration 0036). Tiny on
//! purpose: the remind lane owns the rest of the table. Job side only.
use crate::Db;
use crate::Result;
use neil_core::project::ActivityId;
use rusqlite::params;

impl Db {
    /// Hides row `a` until `until` (unix seconds); keeps any reminder already set.
    pub fn row_overlay_snooze(&self, a: ActivityId, until: i64) -> Result<()> {
        self.conn().execute(
            "INSERT INTO row_overlay(activity_id, snooze_until) VALUES (?1, ?2)
             ON CONFLICT(activity_id) DO UPDATE SET snooze_until = excluded.snooze_until",
            params![a, until],
        )?;
        Ok(())
    }

    /// When row `a` stops being hidden (`None`: it is not snoozed).
    pub fn row_overlay_snooze_until(&self, a: ActivityId) -> Result<Option<i64>> {
        use rusqlite::OptionalExtension;
        let v = self
            .rconn()
            .query_row(
                "SELECT snooze_until FROM row_overlay WHERE activity_id = ?1",
                [a],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()?;
        Ok(v.flatten())
    }
}
