//! `HubHooks::rows`: snooze and remind-at of the queue items that are activity rows
//! (`row_overlay`, docs/research/round-3-plan.md §2.6). A pull request item (`owner/name#12`)
//! is the watched or session PR activity of the same key; other items have no row. Every
//! call blocks on the store: the UI calls it off its thread only.
use neil_core::project::{ActivityId, ActivityKind};
use neil_storage::Db;
use neil_ui::handle::{RowHooks, RowOp};
use neil_ui::stage::queue::{ItemKey, ItemKind};
use std::sync::Arc;

/// The kinds of rows a pull request item stands for (watched first).
const PR_KINDS: [ActivityKind; 2] = [ActivityKind::WatchPr, ActivityKind::Pr];

/// The activity of item `key`, if it has one.
pub fn row_of(db: &Db, key: &ItemKey) -> Option<ActivityId> {
    if key.kind != ItemKind::Pr {
        return None;
    }
    let k = key.id.trim().to_ascii_lowercase();
    PR_KINDS
        .into_iter()
        .find_map(|kind| db.activity_by_key(kind, &k).ok().flatten())
        .map(|a| a.id)
}

/// Writes `op` on the row of `key`; `Ok(false)`: the item has no row.
pub fn set(db: &Db, key: &ItemKey, op: &RowOp) -> Result<bool, String> {
    let Some(a) = row_of(db, key) else {
        return Ok(false);
    };
    match op {
        RowOp::Snooze(until) => db.row_snooze(a, *until),
        RowOp::Remind(at, text) => db.row_remind(a, *at, text),
    }
    .map_err(|e| e.to_string())?;
    Ok(true)
}

/// The queue keys of the rows snoozed at `now` (ids lower case).
pub fn snoozed(db: &Db, now: i64) -> Vec<ItemKey> {
    (db.rows_snoozed(now).unwrap_or_default().into_iter())
        .filter_map(|a| db.activity_get(a).ok().flatten())
        .filter(|a| PR_KINDS.contains(&a.kind))
        .map(|a| ItemKey::new(ItemKind::Pr, a.key))
        .collect()
}

pub fn hooks(db: Db) -> RowHooks {
    let d = db.clone();
    RowHooks {
        set: Arc::new(move |k, op| set(&d, k, op)),
        snoozed: Arc::new(move |now| snoozed(&db, now)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::project::NewActivity;

    const NOW: i64 = 1_797_156_000;

    fn db() -> Db {
        let db = Db::open_in_memory().unwrap();
        let row = NewActivity {
            kind: ActivityKind::WatchPr,
            key: "acme/widgets#42".into(),
            title: "Review of acme/widgets#42".into(),
            repo: Some("acme/widgets".into()),
            account: None,
            parent: None,
        };
        db.activities_sync(&[row], NOW).unwrap();
        db
    }

    #[test]
    fn a_pr_item_maps_to_its_row_and_others_to_none() {
        let db = db();
        let pr = ItemKey::new(ItemKind::Pr, "Acme/Widgets#42");
        let a = row_of(&db, &pr).expect("the watched PR row");
        assert_eq!(
            row_of(&db, &ItemKey::new(ItemKind::Pr, "acme/widgets#7")),
            None
        );
        assert_eq!(
            row_of(&db, &ItemKey::new(ItemKind::Run, "acme/widgets#42")),
            None
        );
        let run = ItemKey::new(ItemKind::Run, "r1");
        assert_eq!(set(&db, &run, &RowOp::Snooze(Some(NOW + 60))), Ok(false));
        // Snooze: hidden until its time, the same op twice is the same row.
        for _ in 0..2 {
            assert_eq!(set(&db, &pr, &RowOp::Snooze(Some(NOW + 60))), Ok(true));
        }
        let want = vec![ItemKey::new(ItemKind::Pr, "acme/widgets#42")];
        assert_eq!(snoozed(&db, NOW), want);
        assert!(snoozed(&db, NOW + 60).is_empty(), "awake at its time");
        assert_eq!(set(&db, &pr, &RowOp::Snooze(None)), Ok(true));
        assert!(snoozed(&db, NOW).is_empty());
        // Remind: stored on the same row.
        let op = RowOp::Remind(Some(NOW + 300), "look at CI".into());
        assert_eq!(set(&db, &pr, &op), Ok(true));
        let o = db.row_overlay(a).unwrap();
        assert_eq!(
            (o.remind_at, o.remind_text.as_str()),
            (Some(NOW + 300), "look at CI")
        );
    }
}
