use rusqlite::{Connection, OpenFlags, config::DbConfig};
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU8, AtomicU64, Ordering},
    },
    time::Duration,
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
    #[error("refusing to open {0}: {1}")]
    Unsafe(PathBuf, &'static str),
    /// A value the caller passed is not acceptable (the text says which and why).
    #[error("{0}")]
    Invalid(String),
}

/// Why a write did not reach the disk (improve 8.1). Logic errors (not found, conflict,
/// a failed constraint) are not faults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteFault {
    /// Another connection held the write lock longer than the busy timeout.
    Locked,
    /// The file or its directory cannot be written.
    ReadOnly,
    /// No space left (disk or quota).
    Full,
    /// The OS failed a read, write or open.
    Io,
    /// The file is damaged or not a database.
    Corrupt,
}

impl WriteFault {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Locked => "locked",
            Self::ReadOnly => "read_only",
            Self::Full => "full",
            Self::Io => "io",
            Self::Corrupt => "corrupt",
        }
    }
}

impl StorageError {
    /// The storage fault behind this error, if it is one.
    pub fn write_fault(&self) -> Option<WriteFault> {
        use rusqlite::ErrorCode as C;
        match self {
            Self::Sqlite(rusqlite::Error::SqliteFailure(f, _)) => match f.code {
                C::DatabaseBusy | C::DatabaseLocked => Some(WriteFault::Locked),
                C::ReadOnly | C::PermissionDenied => Some(WriteFault::ReadOnly),
                C::DiskFull => Some(WriteFault::Full),
                C::SystemIoFailure | C::CannotOpen => Some(WriteFault::Io),
                C::DatabaseCorrupt | C::NotADatabase => Some(WriteFault::Corrupt),
                _ => None,
            },
            Self::Migration { msg, .. } if is_corrupt_msg(msg) => Some(WriteFault::Corrupt),
            _ => None,
        }
    }
}

fn is_corrupt_msg(m: &str) -> bool {
    m.contains("malformed") || m.contains("not a database")
}

/// Write faults seen through [`Db::track`], shared by every clone.
#[derive(Default)]
struct Health {
    errors: AtomicU64,
    /// One bit per [`WriteFault`] already handed out by [`Db::take_new_fault`].
    told: AtomicU8,
    fresh: Mutex<Option<(WriteFault, String)>>,
}

#[derive(Clone)]
pub struct Db {
    /// The only writer. Never held across IO other than the statement itself.
    w: Arc<Mutex<Connection>>,
    /// Read-only connection (WAL): reads never queue behind a write. `None` for in-memory
    /// databases and read-only handles, which then read through `w`.
    r: Option<Arc<Mutex<Connection>>>,
    /// Database file (`None` in memory), for connections that live only for one job.
    pub(crate) path: Option<PathBuf>,
    #[allow(dead_code)]
    lock: Option<Arc<File>>,
    health: Arc<Health>,
}

/// A writer waits this long for another process's write lock. Writes are short.
const WRITE_BUSY: Duration = Duration::from_millis(3000);
/// A reader only waits in rare cases (WAL recovery, checkpoint restart).
const READ_BUSY: Duration = Duration::from_millis(1000);

/// The lock file guarding `db_path` against a concurrent restore: every opener holds it
/// shared for the life of its [`Db`]; [`crate::restore`] takes it exclusively.
pub fn use_lock_path(db_path: &Path) -> PathBuf {
    let base = db_path.file_name().unwrap_or_default().to_string_lossy();
    db_path.with_file_name(format!("{base}.use-lock"))
}

/// Create `d` (and missing parents) with mode 0700 on unix. An existing `d` that is
/// group/other accessible is tightened to 0700 when we may (we own it); a failed chmod is
/// not an error (the files inside are 0600 regardless). No-op beyond `create_dir_all`
/// elsewhere.
pub fn private_data_dir(d: &Path) -> io::Result<()> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(d)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let m = fs::metadata(d)?;
        if m.permissions().mode() & 0o077 != 0 {
            let _ = fs::set_permissions(d, fs::Permissions::from_mode(0o700));
        }
    }
    Ok(())
}

/// Open (creating with 0600 on unix) a lock/marker file Neil owns.
pub(crate) fn open_private(p: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(p)
}

pub(crate) fn open_lock_file(db_path: &Path) -> std::io::Result<File> {
    if let Some(dir) = db_path.parent().filter(|d| !d.as_os_str().is_empty()) {
        // New dirs are 0700; an existing one is left as the user set it up.
        if fs::symlink_metadata(dir).is_err() {
            private_data_dir(dir)?;
        }
    }
    open_private(&use_lock_path(db_path))
}

fn sidecar(p: &Path, sfx: &str) -> PathBuf {
    PathBuf::from(format!("{}{sfx}", p.display()))
}

/// Whether `path` can be a database: missing, empty, unreadable (the open then says why)
/// or starting with SQLite's magic. A symlink is left to [`prepare_db_file`] to refuse.
fn has_sqlite_header(path: &Path) -> bool {
    use io::Read;
    let Ok(m) = fs::symlink_metadata(path) else {
        return true;
    };
    if !m.file_type().is_file() || m.len() == 0 {
        return true;
    }
    let mut b = [0u8; 16];
    match File::open(path).and_then(|mut f| f.read_exact(&mut b)) {
        Ok(()) => &b == b"SQLite format 3\0",
        Err(e) => e.kind() != io::ErrorKind::UnexpectedEof,
    }
}

/// Rename a damaged database and its sidecars to a name nothing else uses.
fn quarantine(path: &Path, now: i64) -> io::Result<PathBuf> {
    let stamp = crate::backup::stamp(now);
    let mut to = sidecar(path, &format!(".corrupt-{stamp}"));
    let mut n = 1;
    while ["", "-wal", "-shm", "-journal"]
        .iter()
        .any(|s| fs::symlink_metadata(sidecar(&to, s)).is_ok())
    {
        n += 1;
        to = sidecar(path, &format!(".corrupt-{stamp}.{n}"));
    }
    fs::rename(path, &to)?;
    for sfx in ["-wal", "-shm", "-journal"] {
        let from = sidecar(path, sfx);
        if fs::symlink_metadata(&from).is_ok() {
            fs::rename(from, sidecar(&to, sfx))?;
        }
    }
    Ok(to)
}

/// Before SQLite touches `path`: refuse symlinks (db and sidecars), pre-create the db
/// 0600 so SQLite's `-wal`/`-shm` inherit that mode, and tighten an existing looser db
/// and sidecars to 0600. Unix only; elsewhere a no-op.
pub(crate) fn prepare_db_file(path: &Path) -> crate::Result<()> {
    for sfx in ["", "-wal", "-shm", "-journal"] {
        let p = sidecar(path, sfx);
        if let Ok(m) = fs::symlink_metadata(&p)
            && m.file_type().is_symlink()
        {
            return Err(StorageError::Unsafe(p, "it is a symbolic link"));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let io_err = |p: &Path| {
            let p = p.to_path_buf();
            move |_| StorageError::Unsafe(p, "cannot set owner-only permissions")
        };
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
        {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io_err(path)(e)),
        }
        for sfx in ["", "-wal", "-shm", "-journal"] {
            let p = sidecar(path, sfx);
            let Ok(m) = fs::symlink_metadata(&p) else {
                continue;
            };
            if m.file_type().is_symlink() {
                return Err(StorageError::Unsafe(p, "it is a symbolic link"));
            }
            if m.permissions().mode() & 0o077 != 0 {
                fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).map_err(io_err(&p))?;
            }
        }
    }
    Ok(())
}

impl Db {
    /// Open (and migrate) the database. Fails closed with [`StorageError::Restoring`] while a
    /// restore holds the use lock, so no CLI path (spawn, explain, wf, slack) can open the
    /// file mid-swap; the shared lock is held until the last clone is dropped.
    pub fn open(path: &Path) -> crate::Result<Self> {
        let lock = open_lock_file(path).map_err(|_| StorageError::Restoring)?;
        lock.try_lock_shared()
            .map_err(|_| StorageError::Restoring)?;
        prepare_db_file(path)?;
        let c = Connection::open_with_flags(
            path,
            OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        let mut db = Self::init(c, true)?;
        let r = Connection::open_with_flags(
            path,
            OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        harden(&r)?;
        r.busy_timeout(READ_BUSY)?;
        r.pragma_update(None, "query_only", "ON")?;
        db.r = Some(Arc::new(Mutex::new(r)));
        db.lock = Some(Arc::new(lock));
        db.path = Some(path.to_path_buf());
        Ok(db)
    }
    /// [`Db::open`] for the app's own start (it holds the data dir's lock): a file that is
    /// damaged or not a database is renamed `<name>.corrupt-<UTC time>` (sidecars too),
    /// never deleted, and a fresh database is opened. Returns where the old file went.
    pub fn open_or_quarantine(path: &Path, now: i64) -> crate::Result<(Self, Option<PathBuf>)> {
        let aside = |p: &Path| {
            quarantine(p, now).map_err(|_| {
                StorageError::Unsafe(p.into(), "it is damaged and cannot be moved aside")
            })
        };
        // Not SQLite at all: move it before SQLite sees (and may drop) its sidecars.
        if !has_sqlite_header(path) {
            // Not while a restore is swapping the file in.
            let lock = open_lock_file(path).map_err(|_| StorageError::Restoring)?;
            lock.try_lock_shared()
                .map_err(|_| StorageError::Restoring)?;
            let to = aside(path)?;
            return Ok((Self::open(path)?, Some(to)));
        }
        match Self::open(path) {
            Err(e) if e.write_fault() == Some(WriteFault::Corrupt) => {
                let to = aside(path)?;
                Ok((Self::open(path)?, Some(to)))
            }
            r => Ok((r?, None)),
        }
    }
    /// Open an existing database for reading only (diagnostics): never creates, migrates or
    /// writes anything, takes no lock. Queries fail when the schema is older than this build.
    pub fn open_read_only(path: &Path) -> crate::Result<Self> {
        let c = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        harden(&c)?;
        c.busy_timeout(READ_BUSY)?;
        Ok(Self {
            w: Arc::new(Mutex::new(c)),
            r: None,
            path: None,
            lock: None,
            health: Arc::default(),
        })
    }
    pub fn open_in_memory() -> crate::Result<Self> {
        Self::init(Connection::open_in_memory()?, false)
    }
    fn init(mut c: Connection, _file: bool) -> crate::Result<Self> {
        harden(&c)?;
        c.busy_timeout(WRITE_BUSY)?;
        // Several processes opening a fresh file at once: SQLite returns BUSY at once (no
        // busy handler) when a shared lock would have to upgrade past another writer while
        // the file is still in rollback mode. Retry the switch to WAL and the migration
        // within the same write budget instead of failing the open.
        let deadline = std::time::Instant::now() + WRITE_BUSY;
        loop {
            let r = c
                .pragma_update(None, "journal_mode", "WAL")
                .map_err(StorageError::from)
                .and_then(|_| crate::migrate(&mut c).map(|_| ()));
            match r {
                Err(e) if is_busy(&e) && std::time::Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                r => break r?,
            }
        }
        c.pragma_update(None, "synchronous", "NORMAL")?;
        c.pragma_update(None, "foreign_keys", "ON")?;
        Ok(Self {
            w: Arc::new(Mutex::new(c)),
            r: None,
            path: None,
            lock: None,
            health: Arc::default(),
        })
    }
    /// Pass a write's result through: a storage fault is counted and, the first time for
    /// its kind, kept for [`Db::take_new_fault`]. Use instead of `let _ =` on a write.
    pub fn track<T>(&self, r: crate::Result<T>) -> crate::Result<T> {
        if let Err(e) = &r
            && let Some(f) = e.write_fault()
        {
            self.health.errors.fetch_add(1, Ordering::Relaxed);
            let bit = 1u8 << f as u8;
            if self.health.told.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
                *self.health.fresh.lock().unwrap_or_else(|p| p.into_inner()) =
                    Some((f, e.to_string()));
            }
        }
        r
    }
    /// Storage faults counted by [`Db::track`] since this database was opened.
    pub fn write_errors(&self) -> u64 {
        self.health.errors.load(Ordering::Relaxed)
    }
    /// A fault kind not reported before, with the error text. `Some` once per kind.
    pub fn take_new_fault(&self) -> Option<(WriteFault, String)> {
        self.health
            .fresh
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
    }
    /// The writer connection (use for anything that writes).
    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        neil_core::ui_thread::assert_off("storage");
        self.w.lock().unwrap_or_else(|p| p.into_inner())
    }
    /// The read connection; the writer when there is none. Use for pure reads only.
    pub(crate) fn rconn(&self) -> MutexGuard<'_, Connection> {
        neil_core::ui_thread::assert_off("storage");
        self.r
            .as_ref()
            .unwrap_or(&self.w)
            .lock()
            .unwrap_or_else(|p| p.into_inner())
    }
    /// Run raw access that needs `&mut` (tests: statement tracing).
    #[doc(hidden)]
    pub fn with_conn_mut<T>(&self, f: impl FnOnce(&mut Connection) -> T) -> T {
        f(&mut self.conn())
    }
    /// Run raw access (tests/diagnostics).
    pub fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> T) -> T {
        f(&self.conn())
    }
}

/// Every connection Neil opens: schema SQL (views, triggers, defaults) may not call
/// application-defined or side-effecting functions, and defensive mode blocks writes that
/// could corrupt the file (writable_schema, raw shadow-table writes).
/// SQLite said the file is locked (plain or migration-wrapped BUSY).
fn is_busy(e: &StorageError) -> bool {
    match e {
        StorageError::Sqlite(rusqlite::Error::SqliteFailure(f, _)) => {
            f.code == rusqlite::ErrorCode::DatabaseBusy
        }
        StorageError::Migration { msg, .. } => msg.contains("database is locked"),
        _ => false,
    }
}

pub(crate) fn harden(c: &Connection) -> rusqlite::Result<()> {
    c.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    c.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    c.pragma_update(None, "trusted_schema", "OFF")?;
    Ok(())
}

pub(crate) fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}
