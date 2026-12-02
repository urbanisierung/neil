use rusqlite::Connection;
use std::{
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("migration {from}->{to}: {msg}")]
    Migration { from: u32, to: u32, msg: String },
    #[error("not found")]
    NotFound,
    #[error("conflict")]
    Conflict,
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the database is being restored — try again when `neil restore` has finished")]
    Restoring,
}

#[derive(Clone)]
pub struct Db(
    Arc<Mutex<Connection>>,
    #[allow(dead_code)] Option<Arc<File>>,
);

/// The lock file guarding `db_path` against a concurrent restore: every opener holds it
/// shared for the life of its [`Db`]; [`crate::restore`] takes it exclusively.
pub fn use_lock_path(db_path: &Path) -> PathBuf {
    let base = db_path.file_name().unwrap_or_default().to_string_lossy();
    db_path.with_file_name(format!("{base}.use-lock"))
}

pub(crate) fn open_lock_file(db_path: &Path) -> std::io::Result<File> {
    if let Some(dir) = db_path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(use_lock_path(db_path))
}

impl Db {
    /// Open (and migrate) the database. Fails closed with [`StorageError::Restoring`] while a
    /// restore holds the use lock, so no CLI path (spawn, explain, wf, slack) can open the
    /// file mid-swap; the shared lock is held until the last clone is dropped.
    pub fn open(path: &Path) -> crate::Result<Self> {
        let lock = open_lock_file(path).map_err(|_| StorageError::Restoring)?;
        lock.try_lock_shared()
            .map_err(|_| StorageError::Restoring)?;
        let mut db = Self::init(Connection::open(path)?)?;
        db.1 = Some(Arc::new(lock));
        Ok(db)
    }
    pub fn open_in_memory() -> crate::Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }
    fn init(mut c: Connection) -> crate::Result<Self> {
        c.busy_timeout(std::time::Duration::from_millis(5000))?;
        c.pragma_update(None, "journal_mode", "WAL")?;
        c.pragma_update(None, "synchronous", "NORMAL")?;
        c.pragma_update(None, "foreign_keys", "ON")?;
        crate::migrate(&mut c)?;
        Ok(Self(Arc::new(Mutex::new(c)), None))
    }
    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
    /// Run raw access (tests/diagnostics).
    pub fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> T) -> T {
        f(&self.conn())
    }
}

pub(crate) fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}
