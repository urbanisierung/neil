//! Fault injection (improve 8.1): a failed write is classified, counted and reported once.
use neil_storage::{Db, WriteFault};
use std::time::Duration;

fn file_db() -> (tempfile::TempDir, Db) {
    let d = tempfile::tempdir().unwrap();
    let db = Db::open(&d.path().join("n.db")).unwrap();
    (d, db)
}

#[test]
fn locked_by_another_connection_is_locked() {
    let (d, db) = file_db();
    let other = rusqlite::Connection::open(d.path().join("n.db")).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    db.with_conn(|c| c.busy_timeout(Duration::from_millis(20)).unwrap());
    let r = db.track(db.ui_kv_set("k", "v"));
    assert_eq!(r.unwrap_err().write_fault(), Some(WriteFault::Locked));
    assert_eq!(db.write_errors(), 1);
    let (f, msg) = db.take_new_fault().expect("reported");
    assert_eq!(f, WriteFault::Locked);
    assert!(msg.contains("locked"), "{msg}");
    // Same reason again: counted, not reported twice.
    let _ = db.track(db.ui_kv_set("k", "v"));
    assert_eq!(db.write_errors(), 2);
    assert_eq!(db.take_new_fault(), None);
    other.execute_batch("ROLLBACK").unwrap();
    assert!(db.track(db.ui_kv_set("k", "v")).is_ok());
    assert_eq!(db.write_errors(), 2);
}

#[test]
fn read_only_is_read_only() {
    let (_d, db) = file_db();
    db.with_conn(|c| c.pragma_update(None, "query_only", "ON").unwrap());
    let e = db.track(db.ui_kv_set("k", "v")).unwrap_err();
    assert_eq!(e.write_fault(), Some(WriteFault::ReadOnly));
    assert_eq!(db.take_new_fault().map(|f| f.0), Some(WriteFault::ReadOnly));
}

#[test]
fn full_disk_is_full() {
    let (_d, db) = file_db();
    // No page may be added: the next growing write is SQLITE_FULL, like a full disk.
    db.with_conn(|c| {
        let n: i64 = c
            .pragma_query_value(None, "page_count", |r| r.get(0))
            .unwrap();
        let _: i64 = c
            .query_row(&format!("PRAGMA max_page_count={n}"), [], |r| r.get(0))
            .unwrap();
    });
    let big = "x".repeat(1 << 20);
    let e = db.track(db.ui_kv_set("k", &big)).unwrap_err();
    assert_eq!(e.write_fault(), Some(WriteFault::Full));
    assert_eq!(db.take_new_fault().map(|f| f.0), Some(WriteFault::Full));
    assert_eq!(db.write_errors(), 1);
}

#[test]
fn logic_errors_are_not_faults() {
    let db = Db::open_in_memory().unwrap();
    let e = db
        .track(db.get_session(&neil_core::SessionId::new()))
        .unwrap_err();
    assert_eq!(e.write_fault(), None);
    assert_eq!(db.write_errors(), 0);
    assert_eq!(db.take_new_fault(), None);
}

/// Improve 8.2: a damaged file is moved aside (never deleted) and a fresh one opened.
#[test]
fn corrupt_file_is_moved_aside_never_deleted() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("n.db");
    let junk = b"this is not a sqlite file, it is forty-odd bytes of junk".repeat(40);
    std::fs::write(&p, &junk).unwrap();
    let e = Db::open(&p).err().expect("a damaged file does not open");
    assert_eq!(e.write_fault(), Some(WriteFault::Corrupt));
    assert_eq!(
        std::fs::read(&p).unwrap(),
        junk,
        "a plain open changes nothing"
    );
    std::fs::write(d.path().join("n.db-wal"), b"side").unwrap();

    let (db, moved) = Db::open_or_quarantine(&p, 1_796_803_200).unwrap();
    let moved = moved.expect("moved aside");
    assert_eq!(
        moved.file_name().unwrap().to_str().unwrap(),
        "n.db.corrupt-20261209T080000Z"
    );
    assert_eq!(std::fs::read(&moved).unwrap(), junk);
    assert_eq!(
        std::fs::read(d.path().join("n.db.corrupt-20261209T080000Z-wal")).unwrap(),
        b"side"
    );
    db.ui_kv_set("k", "v").unwrap();
    drop(db);
    // A healthy file is left alone; a second damaged one in the same second gets its own name.
    let (_db, moved) = Db::open_or_quarantine(&p, 1_796_803_200).unwrap();
    assert_eq!(moved, None);
    drop(_db);
    std::fs::write(&p, &junk).unwrap();
    let _ = std::fs::remove_file(d.path().join("n.db-wal"));
    let _ = std::fs::remove_file(d.path().join("n.db-shm"));
    let (_db, again) = Db::open_or_quarantine(&p, 1_796_803_200).unwrap();
    let again = again.unwrap();
    assert_ne!(again, d.path().join("n.db.corrupt-20261209T080000Z"));
    assert_eq!(std::fs::read(&again).unwrap(), junk);
    assert_eq!(
        std::fs::read(d.path().join("n.db.corrupt-20261209T080000Z")).unwrap(),
        junk
    );
}
