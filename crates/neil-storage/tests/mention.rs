//! Mention inbox storage: idempotent upsert, notify decision, states, thread rows.
use neil_storage::{Db, MentionIn, MentionState, should_notify};

fn m(ts: &str, thread: Option<&str>, verified: bool) -> MentionIn {
    MentionIn {
        channel: "C0DEMO1".into(),
        ts: ts.into(),
        thread_ts: thread.map(String::from),
        author: "kim".into(),
        excerpt: "please review acme/widgets#7 in #reviews".into(),
        verified,
    }
}

#[test]
fn notify_decision() {
    assert!(should_notify(true, true));
    assert!(!should_notify(true, false));
    assert!(!should_notify(false, true));
    assert!(!should_notify(false, false));
}

#[test]
fn unverified_never_notifies_and_duplicate_is_one_row() {
    let db = Db::open_in_memory().unwrap();
    let a = db.mention_upsert(&m("1.000001", None, false), 10).unwrap();
    assert!(a.inserted && !a.notify);
    let b = db.mention_upsert(&m("1.000002", None, true), 11).unwrap();
    assert!(b.inserted && b.notify);
    // same (channel, ts) again, even claiming verified: nothing changes, no notify
    let c = db.mention_upsert(&m("1.000001", None, true), 12).unwrap();
    assert!(!c.inserted && !c.notify);
    let rows = db.mentions_list(10).unwrap();
    assert_eq!(rows.len(), 2);
    let first = rows.iter().find(|r| r.ts == "1.000001").unwrap();
    assert!(!first.verified && first.seen_at == 10 && first.state == MentionState::New);
}

#[test]
fn excerpt_is_capped_and_cleaned() {
    let db = Db::open_in_memory().unwrap();
    let mut x = m("2.000001", None, true);
    x.excerpt = format!("a\u{0}\x1b{}", "y".repeat(1000));
    db.mention_upsert(&x, 1).unwrap();
    let r = &db.mentions_list(1).unwrap()[0];
    assert_eq!(r.excerpt.chars().count(), 300);
    assert!(r.excerpt.starts_with("ay"));
}

#[test]
fn state_and_threads() {
    let db = Db::open_in_memory().unwrap();
    db.mention_upsert(&m("1.000001", None, true), 1).unwrap();
    db.mention_upsert(&m("1.000002", Some("1.000001"), true), 2)
        .unwrap();
    db.mention_upsert(&m("1.000003", Some("1.000001"), false), 3)
        .unwrap();
    db.mention_upsert(&m("2.000001", None, true), 4).unwrap();
    assert!(
        db.mention_set_state("C0DEMO1", "2.000001", MentionState::Done)
            .unwrap()
    );
    assert!(
        !db.mention_set_state("C0DEMO1", "9.9", MentionState::Seen)
            .unwrap()
    );
    let t = db.mention_thread_rows().unwrap();
    assert_eq!(t.len(), 2);
    assert_eq!(t[0].thread, "2.000001");
    assert_eq!(t[0].newest.state, MentionState::Done);
    assert_eq!((t[1].thread.as_str(), t[1].count), ("1.000001", 3));
    assert_eq!(t[1].newest.ts, "1.000003");
    assert_eq!(MentionState::parse("seen"), Some(MentionState::Seen));
    assert_eq!(MentionState::parse("x"), None);
    assert_eq!(MentionState::Done.as_str(), "done");
}
