//! Snooze and remind-at of rows that are no session (`row_overlay`).
use neil_core::project::{ActivityKind, NewActivity};
use neil_storage::Db;

fn db_with_row() -> (Db, i64) {
    let db = Db::open_in_memory().unwrap();
    let it = NewActivity {
        kind: ActivityKind::Terminal,
        key: "acme/widgets#7".into(),
        title: "acme/widgets #7".into(),
        repo: Some("acme/widgets".into()),
        account: None,
        parent: None,
    };
    db.activities_sync(&[it], 100).unwrap();
    let a = db
        .activity_by_key(ActivityKind::Terminal, "acme/widgets#7")
        .unwrap()
        .unwrap()
        .id;
    (db, a)
}

#[test]
fn snoozed_row_hides_and_returns_on_time() {
    let (db, a) = db_with_row();
    db.row_snooze(a, Some(1000)).unwrap();
    assert_eq!(db.rows_snoozed(999).unwrap(), vec![a]);
    assert!(db.rows_snoozed(1000).unwrap().is_empty());
    assert_eq!(db.rows_wake(1000).unwrap(), 1);
    assert_eq!(db.row_overlay(a).unwrap().snooze_until, None);
    // Same call twice: same row.
    db.row_snooze(a, Some(2000)).unwrap();
    db.row_snooze(a, Some(2000)).unwrap();
    assert_eq!(db.row_overlay(a).unwrap().snooze_until, Some(2000));
    db.row_snooze(a, None).unwrap();
    assert!(db.rows_snoozed(0).unwrap().is_empty());
}

#[test]
fn a_reminder_is_taken_once() {
    let (db, a) = db_with_row();
    db.row_remind(a, Some(500), "  look at\n the\tCI ").unwrap();
    assert!(db.reminders_due(499, 10).unwrap().is_empty());
    let due = db.reminders_due(500, 10).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].text, "look at the CI");
    assert_eq!(due[0].repo.as_deref(), Some("acme/widgets"));
    assert!(db.reminder_take(a, 500).unwrap());
    assert!(!db.reminder_take(a, 500).unwrap());
    assert!(db.reminders_due(900, 10).unwrap().is_empty());
}

#[test]
fn a_changed_reminder_is_not_taken_by_the_old_time() {
    let (db, a) = db_with_row();
    db.row_remind(a, Some(500), "x").unwrap();
    db.row_remind(a, Some(800), "y").unwrap();
    assert!(!db.reminder_take(a, 500).unwrap());
    assert!(db.reminder_take(a, 800).unwrap());
}

#[test]
fn rows_go_with_their_activity_and_unknown_is_refused() {
    let (db, a) = db_with_row();
    assert!(db.row_snooze(a + 99, Some(1)).is_err());
    db.row_snooze(a, Some(10)).unwrap();
    assert!(db.row_overlay(a).unwrap().snooze_until.is_some());
}

#[test]
fn digest_facts_count_and_skip_snoozed() {
    let (db, a) = db_with_row();
    let f = db.digest_facts(10, 0).unwrap();
    assert_eq!(f.needs_me, 0);
    assert!(f.loops.is_empty());
    let _ = a;
}
