use neil_storage::{Db, SlackThreadUpdate, StorageError};

fn db() -> Db {
    Db::open_in_memory().unwrap()
}

#[test]
fn subscribe_is_idempotent() {
    let d = db();
    let a = d
        .subscribe_slack_thread("default", "C1", "1.000001", "https://x", "hi", "link")
        .unwrap();
    let b = d
        .subscribe_slack_thread("default", "C1", "1.000001", "https://y", "other", "auto")
        .unwrap();
    assert_eq!(a.id, b.id);
    assert_eq!(b.link, "https://x");
    assert_eq!(d.slack_threads(None).unwrap().len(), 1);
}

#[test]
fn profiles_are_separate() {
    let d = db();
    d.subscribe_slack_thread("work", "C1", "1.1", "l", "", "link")
        .unwrap();
    d.subscribe_slack_thread("home", "C1", "1.1", "l", "", "link")
        .unwrap();
    assert_eq!(d.slack_threads(Some("work")).unwrap().len(), 1);
    assert_eq!(d.slack_threads(None).unwrap().len(), 2);
}

#[test]
fn unread_accumulates_and_mark_read_clears() {
    let d = db();
    let t = d
        .subscribe_slack_thread("default", "C1", "1.1", "l", "", "link")
        .unwrap();
    let u = SlackThreadUpdate {
        latest_ts: "2.0".into(),
        new_unread: 2,
        reply_count: 2,
        claude_active: true,
        title: Some("root".into()),
        ..Default::default()
    };
    d.record_slack_poll(t.id, &u).unwrap();
    d.record_slack_poll(
        t.id,
        &SlackThreadUpdate {
            latest_ts: "3.0".into(),
            new_unread: 1,
            reply_count: 3,
            ..u.clone()
        },
    )
    .unwrap();
    let r = d.slack_thread(t.id).unwrap();
    assert_eq!((r.unread, r.reply_count, r.title.as_str()), (3, 3, "root"));
    assert_eq!(d.slack_unread_total().unwrap(), 3);
    d.mark_slack_read(t.id).unwrap();
    let r = d.slack_thread(t.id).unwrap();
    assert_eq!((r.unread, r.read_ts.as_str()), (0, "3.0"));
}

#[test]
fn dismissed_stays_gone_for_auto_but_link_revives() {
    let d = db();
    let t = d
        .subscribe_slack_thread("default", "C1", "1.1", "l", "", "auto")
        .unwrap();
    d.dismiss_slack_thread(t.id).unwrap();
    d.subscribe_slack_thread("default", "C1", "1.1", "l", "", "auto")
        .unwrap();
    assert!(d.slack_threads(None).unwrap().is_empty());
    d.subscribe_slack_thread("default", "C1", "1.1", "l", "", "link")
        .unwrap();
    assert_eq!(d.slack_threads(None).unwrap().len(), 1);
}

#[test]
fn unknown_id_is_not_found() {
    let d = db();
    assert!(matches!(d.mark_slack_read(9), Err(StorageError::NotFound)));
    assert!(matches!(d.slack_thread(9), Err(StorageError::NotFound)));
}
