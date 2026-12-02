//! Owner-only permissions on the database and its sidecars (unix).
#![cfg(unix)]
use neil_storage::{Db, StorageError, private_data_dir};
use std::{fs, os::unix::fs::PermissionsExt, path::Path};

fn mode(p: &Path) -> u32 {
    fs::metadata(p).unwrap().permissions().mode() & 0o777
}

fn write_something(db: &Db) {
    db.with_conn(|c| {
        c.execute_batch("CREATE TABLE IF NOT EXISTS t(v TEXT); INSERT INTO t VALUES ('x');")
            .unwrap()
    });
}

#[test]
fn new_db_wal_and_shm_are_0600_and_new_dir_0700() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("data");
    let p = dir.join("neil.db");
    let db = Db::open(&p).unwrap();
    write_something(&db);
    assert_eq!(mode(&dir), 0o700);
    for sfx in ["", "-wal", "-shm", ".use-lock"] {
        let f = t.path().join(format!("data/neil.db{sfx}"));
        assert!(f.exists(), "{sfx} missing");
        assert_eq!(mode(&f), 0o600, "{sfx}");
    }
}

#[test]
fn existing_loose_db_and_sidecars_are_tightened() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("neil.db");
    {
        let db = Db::open(&p).unwrap();
        write_something(&db);
        // keep -wal/-shm around: they exist while a connection is open
        for sfx in ["", "-wal", "-shm"] {
            let f = t.path().join(format!("neil.db{sfx}"));
            fs::set_permissions(&f, fs::Permissions::from_mode(0o644)).unwrap();
        }
        let db2 = Db::open(&p).unwrap();
        write_something(&db2);
        for sfx in ["", "-wal", "-shm"] {
            assert_eq!(
                mode(&t.path().join(format!("neil.db{sfx}"))),
                0o600,
                "{sfx}"
            );
        }
    }
    fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
    let _db = Db::open(&p).unwrap();
    assert_eq!(mode(&p), 0o600);
}

#[test]
fn symlinked_db_or_sidecar_is_refused() {
    let t = tempfile::tempdir().unwrap();
    let real = t.path().join("elsewhere.db");
    drop(Db::open(&real).unwrap());
    let link = t.path().join("neil.db");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(matches!(Db::open(&link), Err(StorageError::Unsafe(..))));
    // a dangling symlink is not followed to create a file either
    let dangling = t.path().join("d.db");
    std::os::unix::fs::symlink(t.path().join("nowhere.db"), &dangling).unwrap();
    assert!(Db::open(&dangling).is_err());
    assert!(!t.path().join("nowhere.db").exists());
    // a planted -wal symlink
    let p = t.path().join("w.db");
    std::os::unix::fs::symlink(&real, t.path().join("w.db-wal")).unwrap();
    assert!(matches!(Db::open(&p), Err(StorageError::Unsafe(..))));
}

#[test]
fn private_data_dir_tightens_existing_dir() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path().join("d");
    fs::create_dir(&d).unwrap();
    fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
    private_data_dir(&d).unwrap();
    assert_eq!(mode(&d), 0o700);
}

#[test]
fn connections_run_with_untrusted_schema() {
    let t = tempfile::tempdir().unwrap();
    let db = Db::open(&t.path().join("neil.db")).unwrap();
    let ts: i64 = db.with_conn(|c| {
        c.query_row("PRAGMA trusted_schema", [], |r| r.get(0))
            .unwrap()
    });
    assert_eq!(ts, 0);
    // defensive mode: writable_schema edits are refused
    let r = db.with_conn(|c| {
        c.execute_batch("PRAGMA writable_schema=ON; UPDATE sqlite_master SET sql = sql;")
    });
    assert!(r.is_err());
}
