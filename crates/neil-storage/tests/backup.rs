use neil_storage::{
    AppLock, Db, backup_file, backup_name, restore, rotate, schema_version, verify,
};
use rusqlite::Connection;
use std::path::Path;

fn dump(p: &Path) -> Vec<(String, Vec<Vec<String>>)> {
    let c = Connection::open_with_flags(p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let tables: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    tables
        .into_iter()
        .map(|t| {
            let mut st = c
                .prepare(&format!("SELECT * FROM \"{t}\" ORDER BY rowid"))
                .unwrap();
            let n = st.column_count();
            let rows = st
                .query_map([], |r| {
                    (0..n)
                        .map(|i| Ok(format!("{:?}", r.get_ref(i)?)))
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            (t, rows)
        })
        .collect()
}

fn populated(dir: &Path) -> Db {
    let db = Db::open(&dir.join("neil.db")).unwrap();
    db.with_conn(|c| {
        c.execute_batch("CREATE TABLE IF NOT EXISTS t_extra(id INTEGER PRIMARY KEY, v TEXT)")
            .unwrap();
        for i in 0..200 {
            c.execute("INSERT INTO t_extra(v) VALUES (?1)", [format!("row{i}")])
                .unwrap();
        }
    });
    db
}

#[test]
fn live_wal_backup_matches_source() {
    let d = tempfile::tempdir().unwrap();
    let db = populated(d.path());
    let wal = d.path().join("neil.db-wal");
    assert!(std::fs::metadata(&wal).unwrap().len() > 0);
    let out = d.path().join("b").join(backup_name(1_700_000_000));
    db.backup_to(&out).unwrap();
    assert!(db.backup_to(&out).is_err(), "refuses to overwrite");
    verify(&out).unwrap();
    assert_eq!(dump(&out), dump(&d.path().join("neil.db")));
    assert!(
        !d.path()
            .join("b")
            .join(format!("{}-wal", backup_name(1_700_000_000)))
            .exists()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&out).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let out2 = d.path().join("b2.db");
    backup_file(&d.path().join("neil.db"), &out2).unwrap();
    assert_eq!(dump(&out2), dump(&out));
}

#[test]
fn backup_restore_round_trip_keeps_previous() {
    let d = tempfile::tempdir().unwrap();
    let dbp = d.path().join("neil.db");
    let db = populated(d.path());
    let b = d.path().join("good.db");
    db.backup_to(&b).unwrap();
    let want = dump(&b);
    db.with_conn(|c| c.execute("DELETE FROM t_extra", []).unwrap());
    drop(db);
    let aside = restore(&b, &dbp).unwrap();
    assert!(aside.exists());
    assert!(
        aside
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("neil.db.pre-restore-")
    );
    assert_eq!(dump(&dbp), want);
    assert!(
        dump(&aside)
            .iter()
            .any(|(t, r)| t == "t_extra" && r.is_empty())
    );
    Db::open(&dbp).unwrap(); // opens normally afterwards
}

#[test]
fn verify_rejects_corrupt_and_newer_and_restore_fails_closed() {
    let d = tempfile::tempdir().unwrap();
    let dbp = d.path().join("neil.db");
    let db = populated(d.path());
    let good = d.path().join("good.db");
    db.backup_to(&good).unwrap();
    drop(db);

    let mut bytes = std::fs::read(&good).unwrap();
    let mid = bytes.len() / 2;
    for b in &mut bytes[mid..mid + 4096] {
        *b = 0xA5;
    }
    let bad = d.path().join("bad.db");
    std::fs::write(&bad, bytes).unwrap();
    assert!(verify(&bad).is_err());

    let newer = d.path().join("newer.db");
    std::fs::copy(&good, &newer).unwrap();
    Connection::open(&newer)
        .unwrap()
        .pragma_update(None, "user_version", schema_version() + 1)
        .unwrap();
    assert!(verify(&newer).is_err());

    let before = dump(&dbp);
    assert!(restore(&bad, &dbp).is_err());
    assert!(restore(&newer, &dbp).is_err());
    assert_eq!(dump(&dbp), before);
    assert!(!std::fs::read_dir(d.path()).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .contains("pre-restore")
    }));
}

#[test]
fn rotate_keeps_newest_and_ignores_others() {
    let d = tempfile::tempdir().unwrap();
    let names: Vec<String> = (0..5)
        .map(|i| backup_name(1_700_000_000 + i * 100))
        .collect();
    for n in &names {
        std::fs::write(d.path().join(n), b"x").unwrap();
    }
    for other in [
        "notes.db",
        "neil-latest.db",
        "neil-20240101T000000Z.db.bak",
        "neil-2024.db",
    ] {
        std::fs::write(d.path().join(other), b"x").unwrap();
    }
    let removed = rotate(d.path(), 2).unwrap();
    assert_eq!(removed.len(), 3);
    for n in &names[..3] {
        assert!(!d.path().join(n).exists());
    }
    for n in &names[3..] {
        assert!(d.path().join(n).exists());
    }
    for other in [
        "notes.db",
        "neil-latest.db",
        "neil-20240101T000000Z.db.bak",
        "neil-2024.db",
    ] {
        assert!(d.path().join(other).exists());
    }
    assert!(
        rotate(d.path(), 0).unwrap().len() == 1,
        "keep is at least 1"
    );
}

#[test]
fn app_lock_is_exclusive() {
    let d = tempfile::tempdir().unwrap();
    let a = AppLock::acquire(d.path()).unwrap();
    assert!(AppLock::acquire(d.path()).is_err());
    drop(a);
    AppLock::acquire(d.path()).unwrap();
}

#[test]
fn restore_rejects_foreign_databases_and_backup_never_overwrites() {
    let d = tempfile::tempdir().unwrap();
    let db = populated(d.path());
    let live = d.path().join("neil.db");
    // a Neil backup with an attacker-added trigger
    let evil = d.path().join("evil.db");
    db.backup_to(&evil).unwrap();
    Connection::open(&evil)
        .unwrap()
        .execute_batch("CREATE TRIGGER t AFTER INSERT ON sessions BEGIN DELETE FROM sessions; END;")
        .unwrap();
    assert!(neil_storage::restore(&evil, &live).is_err());
    // any sqlite file that is not a Neil database
    let other = d.path().join("other.db");
    Connection::open(&other)
        .unwrap()
        .execute_batch("CREATE TABLE x(a);")
        .unwrap();
    assert!(neil_storage::restore(&other, &live).is_err());
    assert!(live.exists(), "current database untouched");
    // backup refuses to overwrite an existing file
    let dest = d.path().join("b.db");
    std::fs::write(&dest, b"keep me").unwrap();
    assert!(db.backup_to(&dest).is_err());
    assert_eq!(std::fs::read(&dest).unwrap(), b"keep me");
}

#[test]
fn restore_refuses_while_db_open_and_open_fails_during_restore() {
    let d = tempfile::tempdir().unwrap();
    let dbp = d.path().join("neil.db");
    let db = populated(d.path());
    let b = d.path().join("good.db");
    db.backup_to(&b).unwrap();
    // A live opener (e.g. `neil spawn`) blocks restore.
    let e = restore(&b, &dbp).unwrap_err();
    assert!(matches!(e, neil_storage::BackupError::InUse), "{e}");
    drop(db);
    // A restore in progress (exclusive use lock) makes every open fail closed.
    let held = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(neil_storage::use_lock_path(&dbp))
        .unwrap();
    held.try_lock().unwrap();
    assert!(matches!(
        neil_storage::Db::open(&dbp),
        Err(neil_storage::StorageError::Restoring)
    ));
    drop(held);
    restore(&b, &dbp).unwrap();
    neil_storage::Db::open(&dbp).unwrap();
}

#[test]
fn restore_rejects_virtual_tables_generated_columns_and_expression_indexes() {
    let d = tempfile::tempdir().unwrap();
    let db = populated(d.path());
    let live = d.path().join("neil.db");
    let before = dump(&live);
    for (i, sql) in [
        // The bundled SQLite has no FTS (LIBSQLITE3_FLAGS, .cargo/config.toml): write the
        // virtual table row straight into the schema, as another SQLite build could.
        "PRAGMA writable_schema = ON; INSERT INTO sqlite_schema VALUES ('table', 'vt', 'vt', 0, 'CREATE VIRTUAL TABLE vt USING fts5(a)'); PRAGMA writable_schema = OFF;",
        "CREATE TABLE g(a INTEGER, b INTEGER GENERATED ALWAYS AS (a * 2) VIRTUAL);",
        "CREATE TABLE g(a INTEGER, b INTEGER GENERATED ALWAYS AS (a * 2) STORED);",
        "CREATE INDEX ex ON t_extra(lower(v));",
        "CREATE INDEX px ON t_extra(v) WHERE id > 3;",
    ]
    .into_iter()
    .enumerate()
    {
        let evil = d.path().join(format!("evil{i}.db"));
        db.backup_to(&evil).unwrap();
        Connection::open(&evil).unwrap().execute_batch(sql).unwrap();
        let e = verify(&evil).expect_err(sql).to_string();
        assert!(e.contains("not a Neil database"), "{sql}: {e}");
        assert!(neil_storage::restore(&evil, &live).is_err(), "{sql}");
    }
    // plain tables and column indexes are still fine
    let ok = d.path().join("ok.db");
    db.backup_to(&ok).unwrap();
    Connection::open(&ok)
        .unwrap()
        .execute_batch("CREATE INDEX cx ON t_extra(v);")
        .unwrap();
    verify(&ok).unwrap();
    assert_eq!(dump(&live), before, "current database untouched");
}
