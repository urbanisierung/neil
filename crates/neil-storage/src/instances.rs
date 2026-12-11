//! The instance registry (`<data root>/instances.db`): one row per running Neil, and the
//! schedule slots one of them claimed. Shared by every instance on the machine, so it is
//! its own small file with its own connection, never the instance's database.
//!
//! Never waits (H16): every statement gives up after [`BUSY_MS`], and callers run it on a
//! job. Owner-only (0600, symlinks refused). Holds names, pids, profile names and session
//! ids: no token, no prompt, no path.

use crate::db::prepare_db_file;
use neil_core::instance::{BUSY_MS, DEAD_MS, Peer};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Claims older than this are pruned (a schedule slot is never claimed twice that late).
pub const CLAIM_KEEP_MS: i64 = 7 * 24 * 3600 * 1000;

/// The registry file under the data root.
pub fn registry_path(root: &Path) -> PathBuf {
    root.join("instances.db")
}

/// The data dir all instances share: `data_dir` without its `instances/<name>` tail.
pub fn data_root(data_dir: &Path, instance: Option<&str>) -> PathBuf {
    match instance {
        Some(n) => {
            let tail = Path::new("instances").join(n);
            if data_dir.ends_with(&tail) {
                data_dir
                    .parent()
                    .and_then(Path::parent)
                    .map_or_else(|| data_dir.to_path_buf(), Path::to_path_buf)
            } else {
                data_dir.to_path_buf()
            }
        }
        None => data_dir.to_path_buf(),
    }
}

#[derive(Debug)]
pub struct Registry {
    c: Connection,
    path: PathBuf,
    /// Device and inode at open (unix; `(0, 0)` elsewhere).
    id: Option<(u64, u64)>,
}

fn file_id(p: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(p).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some((m.dev(), m.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = m;
        Some((0, 0))
    }
}

type R<T> = Result<T, String>;

fn e(x: rusqlite::Error) -> String {
    x.to_string()
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS peers(
  nonce TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  profile TEXT NOT NULL,
  pid INTEGER NOT NULL,
  started_ms INTEGER NOT NULL,
  beat_ms INTEGER NOT NULL,
  sessions TEXT NOT NULL DEFAULT '[]'
);
CREATE TABLE IF NOT EXISTS claims(
  key TEXT PRIMARY KEY,
  nonce TEXT NOT NULL,
  at_ms INTEGER NOT NULL
);";

impl Registry {
    /// Opens (creating, 0600) the registry at `path`. A file that is not a database is
    /// moved aside to `instances.db.corrupt` once and a new one is made; any other failure
    /// (locked, no permission, slow disk past [`BUSY_MS`]) is an error the caller shows as
    /// `instances: unknown` and retries on its next heartbeat.
    pub fn open(path: &Path) -> R<Self> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty())
            && std::fs::symlink_metadata(dir).is_err()
        {
            crate::private_data_dir(dir).map_err(|x| x.to_string())?;
        }
        match Self::open_once(path) {
            Err(x) if x.contains("not a database") || x.contains("malformed") => {
                let aside = path.with_extension("db.corrupt");
                std::fs::rename(path, &aside).map_err(|x| x.to_string())?;
                for sfx in ["-wal", "-shm"] {
                    let mut s = path.as_os_str().to_owned();
                    s.push(sfx);
                    let _ = std::fs::remove_file(PathBuf::from(s));
                }
                Self::open_once(path)
            }
            r => r,
        }
    }

    fn open_once(path: &Path) -> R<Self> {
        prepare_db_file(path).map_err(|x| x.to_string())?;
        let c = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(e)?;
        c.busy_timeout(Duration::from_millis(BUSY_MS)).map_err(e)?;
        c.pragma_update(None, "journal_mode", "WAL").map_err(e)?;
        c.pragma_update(None, "synchronous", "NORMAL").map_err(e)?;
        c.execute_batch(SCHEMA).map_err(e)?;
        Ok(Self {
            c,
            path: path.to_path_buf(),
            id: file_id(path),
        })
    }

    /// Opens an existing registry read only, for `neil instances`: no schema, no repair,
    /// no permission change.
    pub fn open_read_only(path: &Path) -> R<Self> {
        let c = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(e)?;
        c.busy_timeout(Duration::from_millis(BUSY_MS)).map_err(e)?;
        Ok(Self {
            c,
            path: path.to_path_buf(),
            id: file_id(path),
        })
    }

    /// The file at the path is still the one this connection opened (not deleted, not
    /// moved aside and made again by another instance).
    pub fn same_file(&self) -> bool {
        file_id(&self.path).is_some_and(|id| Some(id) == self.id)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The heartbeat: writes `me` (its `beat_ms` is now), drops rows dead for longer than
    /// [`DEAD_MS`] and old claims, and returns every live row, `me` included.
    pub fn beat(&mut self, me: &Peer) -> R<Vec<Peer>> {
        let now = me.beat_ms;
        let sessions = serde_json::to_string(&me.sessions).map_err(|x| x.to_string())?;
        let t = self.c.transaction().map_err(e)?;
        t.execute(
            "INSERT INTO peers(nonce,name,profile,pid,started_ms,beat_ms,sessions)
             VALUES(?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(nonce) DO UPDATE SET name=?2,profile=?3,beat_ms=?6,sessions=?7",
            params![
                me.nonce,
                me.name,
                me.profile,
                me.pid,
                me.started_ms,
                now,
                sessions
            ],
        )
        .map_err(e)?;
        t.execute(
            "DELETE FROM peers WHERE beat_ms < ?1",
            params![now - DEAD_MS],
        )
        .map_err(e)?;
        t.execute(
            "DELETE FROM claims WHERE at_ms < ?1",
            params![now - CLAIM_KEEP_MS],
        )
        .map_err(e)?;
        t.commit().map_err(e)?;
        self.peers(now)
    }

    /// The live rows at `now_ms`, oldest first (read only).
    pub fn peers(&self, now_ms: i64) -> R<Vec<Peer>> {
        let mut st = self
            .c
            .prepare(
                "SELECT nonce,name,profile,pid,started_ms,beat_ms,sessions FROM peers
                 WHERE beat_ms >= ?1 ORDER BY started_ms, nonce",
            )
            .map_err(e)?;
        let rows = st
            .query_map(params![now_ms - DEAD_MS], |r| {
                let s: String = r.get(6)?;
                Ok(Peer {
                    nonce: r.get(0)?,
                    name: r.get(1)?,
                    profile: r.get(2)?,
                    pid: r.get(3)?,
                    started_ms: r.get(4)?,
                    beat_ms: r.get(5)?,
                    sessions: serde_json::from_str(&s).unwrap_or_default(),
                })
            })
            .map_err(e)?;
        // A row that does not read (hand-edited, another version) is skipped, not fatal.
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Claims schedule slot `key` for `nonce`: `true` when this call took it, `false` when
    /// another instance (or an earlier call) has it. Atomic across processes.
    pub fn claim(&self, key: &str, nonce: &str, now_ms: i64) -> R<bool> {
        let n = self
            .c
            .execute(
                "INSERT OR IGNORE INTO claims(key,nonce,at_ms) VALUES(?1,?2,?3)",
                params![key, nonce, now_ms],
            )
            .map_err(e)?;
        Ok(n == 1)
    }

    /// Who claimed `key`, if anyone (read only).
    pub fn claimed(&self, key: &str) -> R<Option<String>> {
        self.c
            .query_row("SELECT nonce FROM claims WHERE key=?1", params![key], |r| {
                r.get(0)
            })
            .optional()
            .map_err(e)
    }

    /// Removes this instance's row (a clean exit: the next leader need not wait).
    pub fn leave(&self, nonce: &str) -> R<()> {
        self.c
            .execute("DELETE FROM peers WHERE nonce=?1", params![nonce])
            .map(|_| ())
            .map_err(e)
    }
}

/// What a scheduler does with a due slot (see [`neil_core::instance::Slot`]), for an open
/// registry and this instance's last snapshot. A follower never claims: it waits until the
/// leader has (then the slot is done) or until it leads itself (then it claims); after
/// `FOLLOW_MS` an unclaimed slot is one the live leader skipped by its policy. The claim
/// is one atomic insert, so two leaders for a moment still start the slot once. Only when
/// the registry has been unreadable for [`DEAD_MS`] does an instance run alone, as Neil did
/// before instances knew each other.
pub fn slot(
    reg: &Registry,
    snap: &neil_core::instance::Snapshot,
    profile: &str,
    key: &str,
    due_ms: i64,
    now_ms: i64,
) -> neil_core::instance::Slot {
    use neil_core::instance::{FOLLOW_MS, Slot};
    if snap.known(now_ms) && !snap.is_leader(profile, now_ms) {
        return match reg.claimed(key) {
            Ok(Some(_)) => Slot::Done,
            _ if now_ms - due_ms > FOLLOW_MS => Slot::Done,
            _ => Slot::Wait,
        };
    }
    match reg.claim(key, &snap.me, now_ms) {
        Ok(true) => Slot::Run,
        Ok(false) => Slot::Done,
        Err(_) if !snap.known(now_ms) => Slot::Run,
        Err(_) => Slot::Wait,
    }
}
