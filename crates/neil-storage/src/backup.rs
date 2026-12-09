//! Online backup, verification, restore and rotation of the sqlite database.
//! Fail closed: a backup that does not verify is never restored, and nothing is
//! ever deleted except rotated files Neil itself named.
use crate::Db;
use rusqlite::{Connection, OpenFlags};
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io: {0}")]
    Io(#[from] io::Error),
    #[error("{0}")]
    Invalid(String),
    #[error("{0} already exists")]
    Exists(PathBuf),
    #[error("the database is in use (Neil or a `neil` command is running) — quit it first")]
    InUse,
}

type Res<T> = std::result::Result<T, BackupError>;

/// Number of migrations this binary knows (the highest `user_version` it accepts).
pub fn schema_version() -> u32 {
    crate::migrate::MIGRATIONS.len() as u32
}

fn utc(ts: i64) -> time::OffsetDateTime {
    time::OffsetDateTime::from_unix_timestamp(ts).unwrap_or(time::OffsetDateTime::UNIX_EPOCH)
}

pub(crate) fn stamp(ts: i64) -> String {
    let d = utc(ts);
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        d.year(),
        u8::from(d.month()),
        d.day(),
        d.hour(),
        d.minute(),
        d.second()
    )
}

/// `neil-YYYYMMDDTHHMMSSZ.db` — the only names rotation will ever delete.
pub fn backup_name(unix_ts: i64) -> String {
    format!("neil-{}.db", stamp(unix_ts))
}

fn is_backup_name(n: &str) -> bool {
    let Some(mid) = n.strip_prefix("neil-").and_then(|r| r.strip_suffix(".db")) else {
        return false;
    };
    let b = mid.as_bytes();
    b.len() == 16
        && b[8] == b'T'
        && b[15] == b'Z'
        && b[..8].iter().all(u8::is_ascii_digit)
        && b[9..15].iter().all(u8::is_ascii_digit)
}

fn tmp_path(dest: &Path) -> PathBuf {
    let mut n = dest.file_name().unwrap_or_default().to_os_string();
    n.push(format!(".tmp{:016x}", rand_u64()));
    dest.with_file_name(n)
}

/// Unpredictable 64 bits: `RandomState` keys are seeded from the OS; the counter keeps
/// calls in one process distinct. Names are still opened with `create_new`.
fn rand_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(N.fetch_add(1, Ordering::Relaxed));
    h.write_u32(std::process::id());
    h.finish()
}

/// Unix: the backup directory must be ours and not group/world-writable, or another user
/// could swap files in it. Owner is compared with `/proc/self` where that exists.
#[cfg(unix)]
fn check_backup_dir(d: &Path) -> Res<()> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::metadata(d)?;
    if !m.is_dir() {
        return Err(BackupError::Invalid(format!(
            "{} is not a directory",
            d.display()
        )));
    }
    if m.mode() & 0o022 != 0 {
        return Err(BackupError::Invalid(format!(
            "backup directory {} is group- or world-writable; chmod go-w it",
            d.display()
        )));
    }
    if fs::metadata("/proc/self").is_ok_and(|me| me.uid() != m.uid()) {
        return Err(BackupError::Invalid(format!(
            "backup directory {} is not owned by you",
            d.display()
        )));
    }
    Ok(())
}
#[cfg(not(unix))]
fn check_backup_dir(_: &Path) -> Res<()> {
    Ok(())
}

fn private_file(p: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.write(true).create_new(true); // refuses an existing file or symlink (no follow)
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(p)
}

/// Create a directory (and parents) readable only by the owner.
fn private_dir(d: &Path) -> io::Result<()> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(d)
}

/// Schema objects Neil never creates and that run or hide SQL beyond plain tables and
/// column indexes: virtual tables, generated columns, expression or partial indexes.
fn exotic_schema(c: &Connection) -> Res<Option<String>> {
    let objs: Vec<(String, String, String)> = {
        let mut st = c.prepare("SELECT type, name, IFNULL(sql, '') FROM sqlite_master")?;
        let r = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        r.collect::<std::result::Result<_, _>>()?
    };
    for (ty, name, sql) in &objs {
        if ty == "table"
            && sql
                .trim_start()
                .to_ascii_uppercase()
                .starts_with("CREATE VIRTUAL")
        {
            return Ok(Some(format!("virtual table {name}")));
        }
        if ty == "table" {
            // hidden: 2 = generated virtual, 3 = generated stored
            let mut st = c.prepare("SELECT hidden FROM pragma_table_xinfo(?1)")?;
            let gen_cols = st
                .query_map([name], |r| r.get::<_, i64>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            if gen_cols.iter().any(|h| *h == 2 || *h == 3) {
                return Ok(Some(format!("generated column in {name}")));
            }
        }
        if ty == "index" {
            // cid -2 = expression; key columns only
            let mut st = c.prepare("SELECT cid FROM pragma_index_xinfo(?1) WHERE key = 1")?;
            let cids = st
                .query_map([name], |r| r.get::<_, i64>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            if cids.contains(&-2) {
                return Ok(Some(format!("expression index {name}")));
            }
            let partial: i64 = c.query_row(
                "SELECT COUNT(*) FROM sqlite_master m, pragma_index_list(m.tbl_name) l \
                 WHERE m.name = ?1 AND l.name = ?1 AND l.partial = 1",
                [name],
                |r| r.get(0),
            )?;
            if partial > 0 {
                return Ok(Some(format!("partial index {name}")));
            }
        }
    }
    Ok(None)
}

fn sync_dir(d: &Path) {
    if let Ok(f) = File::open(d) {
        let _ = f.sync_all();
    }
}

fn parent(p: &Path) -> &Path {
    match p.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    }
}

fn run_backup(src: &Connection, dest: &Path) -> Res<()> {
    if fs::symlink_metadata(dest).is_ok() {
        return Err(BackupError::Exists(dest.to_path_buf()));
    }
    let dir = parent(dest);
    private_dir(dir)?;
    check_backup_dir(dir)?;
    let tmp = tmp_path(dest);
    drop(private_file(&tmp)?); // reserve with 0600 before sqlite writes into it
    let res = (|| -> Res<()> {
        {
            // One read transaction: no restart when another connection writes (B15).
            src.execute("VACUUM INTO ?1", [tmp.to_string_lossy().as_ref()])?;
            // Leave a self-contained single file (no -wal/-shm beside the backup).
            let dst = Connection::open(&tmp)?;
            dst.pragma_update(None, "journal_mode", "DELETE")?;
        }
        File::open(&tmp)?.sync_all()?;
        // hard_link fails if dest exists: never overwrites, no check-then-rename gap.
        fs::hard_link(&tmp, dest).map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => BackupError::Exists(dest.to_path_buf()),
            _ => e.into(),
        })?;
        sync_dir(dir);
        Ok(())
    })();
    let _ = fs::remove_file(&tmp);
    res
}

impl Db {
    /// Consistent online backup (works while the app writes; WAL-safe). Refuses to overwrite.
    pub fn backup_to(&self, dest: &Path) -> Res<()> {
        // A backup never holds the writer or the UI's read connection, and `VACUUM INTO` is
        // one read snapshot, so concurrent writes cannot restart it (B15).
        match &self.path {
            Some(p) => backup_file(p, dest),
            None => run_backup(&self.conn(), dest),
        }
    }
}

/// Backup of a db file via a read-only connection (the app may be running).
pub fn backup_file(src_db: &Path, dest: &Path) -> Res<()> {
    let src = Connection::open_with_flags(src_db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    crate::db::harden(&src)?;
    src.busy_timeout(Duration::from_millis(5000))?;
    run_backup(&src, dest)
}

/// Integrity check + schema version check, read-only.
pub fn verify(path: &Path) -> Res<()> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    crate::db::harden(&c)?;
    let rows: Vec<String> = {
        let mut st = c.prepare("PRAGMA integrity_check")?;
        let r = st.query_map([], |r| r.get::<_, String>(0))?;
        r.collect::<std::result::Result<_, _>>()?
    };
    if rows != ["ok"] {
        return Err(BackupError::Invalid(format!(
            "integrity check failed: {}",
            rows.join("; ")
        )));
    }
    // Neil's schema has no triggers or views; a file that does is not a Neil backup (and
    // would run its own SQL on every write).
    let foreign: i64 = c.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type IN ('trigger','view')",
        [],
        |r| r.get(0),
    )?;
    if foreign > 0 {
        return Err(BackupError::Invalid(
            "contains triggers or views; not a Neil database".into(),
        ));
    }
    if let Some(what) = exotic_schema(&c)? {
        return Err(BackupError::Invalid(format!(
            "contains a {what}; not a Neil database"
        )));
    }
    let has_sessions: i64 = c.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='sessions'",
        [],
        |r| r.get(0),
    )?;
    if has_sessions == 0 {
        return Err(BackupError::Invalid(
            "not a Neil database (no sessions table)".into(),
        ));
    }
    let v: u32 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if v > schema_version() {
        return Err(BackupError::Invalid(format!(
            "schema version {v} is newer than this binary supports ({})",
            schema_version()
        )));
    }
    Ok(())
}

/// Replace `db_path` with `backup`. Returns where the previous db was moved (never deleted).
/// The caller must hold the [`AppLock`]; this also takes the database's use lock
/// exclusively, so it refuses while any [`Db`] (app or CLI) has the file open, and every
/// `Db::open` fails closed until the swap is done.
pub fn restore(backup: &Path, db_path: &Path) -> Res<PathBuf> {
    let dir = parent(db_path);
    crate::db::private_data_dir(dir)?;
    let use_lock = crate::db::open_lock_file(db_path)?;
    use_lock.try_lock().map_err(|_| BackupError::InUse)?;
    let tmp = tmp_path(db_path);
    let copied = (|| -> Res<()> {
        let mut out = private_file(&tmp)?;
        io::copy(&mut File::open(backup)?, &mut out)?;
        out.sync_all()?;
        Ok(())
    })();
    // Verify the bytes that will actually be restored (not the source, which may change or
    // carry a -wal beside it), before anything is moved.
    if let Err(e) = copied.and_then(|_| verify(&tmp)) {
        for sfx in ["", "-wal", "-shm", "-journal"] {
            let _ = fs::remove_file(format!("{}{sfx}", tmp.display()));
        }
        return Err(e);
    }
    let base = db_path.file_name().unwrap_or_default().to_string_lossy();
    let aside = db_path.with_file_name(format!(
        "{base}.pre-restore-{}",
        stamp(time::OffsetDateTime::now_utc().unix_timestamp())
    ));
    if fs::symlink_metadata(&aside).is_ok() {
        let _ = fs::remove_file(&tmp);
        return Err(BackupError::Exists(aside));
    }
    let moved = (|| -> Res<()> {
        for sfx in ["", "-wal", "-shm"] {
            let (from, to) = (
                PathBuf::from(format!("{}{sfx}", db_path.display())),
                PathBuf::from(format!("{}{sfx}", aside.display())),
            );
            if fs::symlink_metadata(&from).is_ok() {
                fs::rename(&from, &to)?;
            }
        }
        fs::rename(&tmp, db_path)?;
        sync_dir(dir);
        Ok(())
    })();
    if let Err(e) = moved {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(aside)
}

/// Delete the oldest `neil-<ts>.db` files in `dir`, keeping the `keep` (≥1) newest.
/// Only regular files with exactly Neil's naming are touched.
pub fn rotate(dir: &Path, keep: usize) -> Res<Vec<PathBuf>> {
    let keep = keep.max(1);
    let mut files: Vec<(String, PathBuf)> = vec![];
    for e in fs::read_dir(dir)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        if is_backup_name(&name) && e.file_type()?.is_file() {
            files.push((name, e.path()));
        }
    }
    files.sort();
    let drop_n = files.len().saturating_sub(keep);
    let mut removed = vec![];
    for (_, p) in files.into_iter().take(drop_n) {
        fs::remove_file(&p)?;
        removed.push(p);
    }
    Ok(removed)
}

/// Another process (the running app) holds the data-dir lock.
#[derive(Debug)]
pub struct Busy;
impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Neil is running — quit it first")
    }
}
impl std::error::Error for Busy {}

/// Exclusive advisory lock on `<dir>/neil.lock`, released on drop (or process exit).
#[derive(Debug)]
pub struct AppLock(#[allow(dead_code)] File);

impl AppLock {
    pub fn acquire(dir: &Path) -> std::result::Result<AppLock, Busy> {
        crate::db::private_data_dir(dir).map_err(|_| Busy)?;
        let f = crate::db::open_private(&dir.join("neil.lock")).map_err(|_| Busy)?;
        f.try_lock().map_err(|_| Busy)?;
        Ok(AppLock(f))
    }
}

#[cfg(all(test, unix))]
mod sa28_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn temp_names_random_and_symlink_not_followed() {
        let d = tempfile::tempdir().unwrap();
        let dest = d.path().join("neil-20260101T000000Z.db");
        assert_ne!(tmp_path(&dest), tmp_path(&dest));
        let victim = d.path().join("victim");
        fs::write(&victim, b"keep").unwrap();
        let t = d.path().join("t");
        std::os::unix::fs::symlink(&victim, &t).unwrap();
        assert!(private_file(&t).is_err());
        assert_eq!(fs::read(&victim).unwrap(), b"keep");
    }

    #[test]
    fn world_writable_backup_dir_refused() {
        let d = tempfile::tempdir().unwrap();
        let bd = d.path().join("bk");
        fs::create_dir(&bd).unwrap();
        fs::set_permissions(&bd, fs::Permissions::from_mode(0o777)).unwrap();
        let db = crate::Db::open_in_memory().unwrap();
        let r = db.backup_to(&bd.join("neil-20260101T000000Z.db"));
        assert!(matches!(r, Err(BackupError::Invalid(_))), "{r:?}");
        fs::set_permissions(&bd, fs::Permissions::from_mode(0o700)).unwrap();
        db.backup_to(&bd.join("neil-20260101T000000Z.db")).unwrap();
    }
}
