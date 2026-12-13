use neil_storage::{Db, ThreadWatchRow};

#[test]
fn add_is_idempotent_and_state_round_trips() {
    let db = Db::open_in_memory().unwrap();
    let key = "acme/widgets#7#abc1234";
    let mut w = ThreadWatchRow::new("C0DEMO", "1700000000.000001", key, 1000);
    assert!(db.thread_watch_add(&w).unwrap());
    assert!(!db.thread_watch_add(&w).unwrap());
    w.cursor = "1700000009.000002".into();
    w.attempt = 2;
    w.looks_today = 3;
    w.state = "capped".into();
    db.thread_watch_save(&w).unwrap();
    let got = db
        .thread_watch_get("C0DEMO", "1700000000.000001")
        .unwrap()
        .unwrap();
    assert_eq!(got, w);
    assert_eq!(db.thread_watch_by_key(key).unwrap().unwrap(), w);
    assert!(db.thread_watch_by_key("other").unwrap().is_none());
}

#[test]
fn due_lists_only_watching_rows_in_time() {
    let db = Db::open_in_memory().unwrap();
    let a = ThreadWatchRow::new("C0DEMO", "1.1", "k1", 1000); // next 1300
    let mut b = ThreadWatchRow::new("C0DEMO", "2.2", "k2", 1000);
    b.state = "capped".into();
    db.thread_watch_add(&a).unwrap();
    db.thread_watch_add(&b).unwrap();
    assert!(db.thread_watch_due(1299).unwrap().is_empty());
    assert_eq!(db.thread_watch_due(1300).unwrap().len(), 1);
}

#[test]
fn a_step_is_taken_once_and_can_be_released() {
    let db = Db::open_in_memory().unwrap();
    assert!(
        db.thread_claim_step("acme/widgets", 7, "abc", "slack_root", 1)
            .unwrap()
    );
    assert!(
        !db.thread_claim_step("acme/widgets", 7, "abc", "slack_root", 2)
            .unwrap()
    );
    assert!(
        db.thread_claim_step("acme/widgets", 7, "def", "slack_root", 2)
            .unwrap()
    );
    db.thread_release_step("acme/widgets", 7, "abc", "slack_root")
        .unwrap();
    assert!(
        db.thread_claim_step("acme/widgets", 7, "abc", "slack_root", 3)
            .unwrap()
    );
}
