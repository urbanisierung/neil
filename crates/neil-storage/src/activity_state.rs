//! Item state and spec of activities (`activity_state`, `activity_spec`, migration 0032;
//! docs/design/tui/12-activities-r2.md §3.2). The last known state of a polled row and the
//! JSON a kind needs for its work. Read and written on a job only (the storage guard panics
//! on the loop thread in debug builds).
use crate::{Db, Result};
use neil_core::kind::{ItemState, State};
use neil_core::project::ActivityId;
use rusqlite::{OptionalExtension, params};

/// Longest stored spec, in bytes.
pub const MAX_SPEC: usize = neil_core::plan::MAX_ITEM_SPEC;

fn state_row(r: &rusqlite::Row) -> rusqlite::Result<(ActivityId, ItemState)> {
    let facts: String = r.get(5)?;
    Ok((
        r.get(0)?,
        ItemState {
            state: State::parse(&r.get::<_, String>(1)?),
            needs: r.get::<_, i64>(2)? != 0,
            text: r.get(3)?,
            url: r.get(4)?,
            facts: serde_json::from_str(&facts).unwrap_or_default(),
            read_at: r.get(6)?,
        },
    ))
}

const COLS: &str = "activity_id, state, needs, text, url, facts, read_at";

impl Db {
    /// The stored state of every activity that has one.
    pub fn activity_states(&self) -> Result<Vec<(ActivityId, ItemState)>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(&format!(
            "SELECT {COLS} FROM activity_state ORDER BY activity_id"
        ))?;
        let v = st
            .query_map([], state_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// The stored state of activity `a`.
    pub fn activity_state(&self, a: ActivityId) -> Result<Option<ItemState>> {
        let c = self.rconn();
        let v = c
            .query_row(
                &format!("SELECT {COLS} FROM activity_state WHERE activity_id = ?1"),
                [a],
                state_row,
            )
            .optional()?;
        Ok(v.map(|(_, s)| s))
    }

    /// Stores the state of activity `a` (cleaned: capped text, https URL only).
    pub fn activity_state_put(&self, a: ActivityId, s: &ItemState) -> Result<()> {
        let s = s.clone().clean();
        let facts = serde_json::to_string(&s.facts).unwrap_or_else(|_| "[]".into());
        self.conn().execute(
            &format!(
                "INSERT OR REPLACE INTO activity_state ({COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7)"
            ),
            params![
                a,
                s.state.as_str(),
                i64::from(s.needs),
                s.text,
                s.url,
                facts,
                s.read_at
            ],
        )?;
        Ok(())
    }

    /// The work spec of activity `a`.
    pub fn activity_spec(&self, a: ActivityId) -> Result<Option<String>> {
        let c = self.rconn();
        Ok(c.query_row(
            "SELECT spec FROM activity_spec WHERE activity_id = ?1",
            [a],
            |r| r.get(0),
        )
        .optional()?)
    }

    /// Stores the work spec of activity `a`; refuses one that is not a JSON object, is over
    /// [`MAX_SPEC`] bytes or holds a secret (`neil_core::plan::check_item_spec`).
    pub fn activity_spec_put(&self, a: ActivityId, spec: &str) -> Result<()> {
        let v: serde_json::Value = serde_json::from_str(spec).map_err(|_| {
            crate::StorageError::Invalid(format!(
                "an activity spec is JSON of at most {MAX_SPEC} bytes"
            ))
        })?;
        // The same check as the plan step: no secret, no environment, capped.
        neil_core::plan::check_item_spec(&v).map_err(crate::StorageError::Invalid)?;
        self.conn().execute(
            "INSERT OR REPLACE INTO activity_spec (activity_id, spec) VALUES (?1, ?2)",
            params![a, spec],
        )?;
        Ok(())
    }

    /// Files row `child` under row `parent`: the parent link and the parent's project. The
    /// caller checks the kinds (`parent_of_sessions`); a loop is refused here.
    pub fn activity_nest(&self, child: ActivityId, parent: ActivityId, now: i64) -> Result<()> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        // Walk up from `parent`: meeting `child` would make a loop.
        let mut at = Some(parent);
        let mut hops = 0;
        while let Some(a) = at {
            if a == child || hops > 64 {
                return Err(crate::StorageError::Invalid(
                    "a row cannot file under itself or its own child".into(),
                ));
            }
            at = tx
                .query_row("SELECT parent_id FROM activity WHERE id=?1", [a], |r| {
                    r.get::<_, Option<i64>>(0)
                })
                .optional()?
                .flatten();
            hops += 1;
        }
        let project: Option<i64> = tx
            .query_row(
                "SELECT project_id FROM activity WHERE id=?1",
                [parent],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(crate::StorageError::NotFound)?;
        let n = tx.execute(
            "UPDATE activity SET parent_id=?1, project_id=?2, updated_at=?3 WHERE id=?4",
            params![parent, project, now, child],
        )?;
        if n == 0 {
            return Err(crate::StorageError::NotFound);
        }
        tx.commit()?;
        Ok(())
    }
}
