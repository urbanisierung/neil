//! Spawn requests: `neil spawn --local --detach` leaves one in `<data dir>/spawn-requests`,
//! and the running instance that owns the data dir starts it (`apps/neil-desktop` consumer).
//! Mirrors the deep-link inbox (`crate::deeplink`): a file per request, written as a tmp file
//! then renamed, taken oldest first and deleted on read. A request only ever reaches the
//! instance whose data dir it was left in; the consumer checks the working directory again
//! (the profile's `work_dirs` rule), exactly as `neil spawn` does.
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// A request older than this is dropped unread.
pub const MAX_AGE_SECS: u64 = 300;
/// Largest request file accepted.
pub const MAX_BYTES: u64 = 64 * 1024;
/// Most requests one [`take`] returns.
pub const MAX_TAKE: usize = 16;

/// One local session to start, filed into `project`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// Format version (1).
    pub v: u32,
    pub project: i64,
    pub dir: PathBuf,
    pub task: String,
    /// The profile asked for (`--profile`); `None`: the project's account, else the default.
    #[serde(default)]
    pub profile: Option<String>,
    /// Unix seconds.
    pub created: u64,
}

impl Request {
    pub fn new(
        project: i64,
        dir: PathBuf,
        task: String,
        profile: Option<String>,
        now: u64,
    ) -> Self {
        Self {
            v: 1,
            project,
            dir,
            task,
            profile,
            created: now,
        }
    }
}

/// Where requests for the instance whose data dir is `data_dir` wait.
pub fn inbox_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("spawn-requests")
}

fn nonce() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Relaxed)
}

/// Leave `req` for the instance that owns `data_dir` (mode 0600, tmp file then rename).
/// Returns the request id (`<now>-<pid>-<n>`, the file stem).
pub fn post(data_dir: &Path, req: &Request, now: u64) -> io::Result<String> {
    let dir = inbox_dir(data_dir);
    fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    let body = serde_json::to_vec(req).map_err(io::Error::other)?;
    if body.len() as u64 > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the request is over 64 KiB (task too long)",
        ));
    }
    let id = format!("{now}-{}-{}", std::process::id(), nonce());
    let (tmp, done) = (
        dir.join(format!("{id}.tmp")),
        dir.join(format!("{id}.json")),
    );
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    {
        use std::io::Write;
        let mut f = o.open(&tmp)?;
        f.write_all(&body)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, &done)?;
    Ok(id)
}

/// Owner-only file, owned like the inbox itself, regular (no symlink).
fn trusted(meta: &fs::Metadata, _inbox: &fs::Metadata) -> bool {
    if !meta.file_type().is_file() || meta.len() > MAX_BYTES {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.mode() & 0o777 != 0o600 || meta.uid() != _inbox.uid() {
            return false;
        }
    }
    true
}

/// Take the waiting requests, oldest first (each file is deleted whatever it held). Dropped:
/// older than [`MAX_AGE_SECS`], larger than [`MAX_BYTES`], not mode 0600, owned by another
/// user than the inbox, not a regular file, unparsable, another version, an empty task. At
/// most [`MAX_TAKE`] are returned per call; the rest wait. A missing inbox is no requests.
pub fn take(data_dir: &Path, now: u64) -> Vec<Request> {
    let dir = inbox_dir(data_dir);
    let (Ok(inbox), Ok(rd)) = (fs::symlink_metadata(&dir), fs::read_dir(&dir)) else {
        return vec![];
    };
    if !inbox.is_dir() {
        return vec![];
    }
    let mut files: Vec<((u64, u64, u64), PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let mut n = name
                .trim_end_matches(".json")
                .split('-')
                .map(|p| p.parse::<u64>().unwrap_or(u64::MAX));
            let key = (
                n.next().unwrap_or(u64::MAX),
                n.next().unwrap_or(u64::MAX),
                n.next().unwrap_or(u64::MAX),
            );
            (key, e.path())
        })
        .collect();
    files.sort();
    let mut out = vec![];
    for ((posted, ..), path) in files {
        if out.len() >= MAX_TAKE {
            break;
        }
        let fresh = posted != u64::MAX && now.saturating_sub(posted) <= MAX_AGE_SECS;
        let ok = fresh && fs::symlink_metadata(&path).is_ok_and(|m| trusted(&m, &inbox));
        let text = ok.then(|| fs::read(&path).ok()).flatten();
        let _ = fs::remove_file(&path);
        let req = text
            .and_then(|t| serde_json::from_slice::<Request>(&t).ok())
            .filter(|r| {
                r.v == 1
                    && !r.task.trim().is_empty()
                    && now.saturating_sub(r.created) <= MAX_AGE_SECS
            });
        out.extend(req);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(task: &str, now: u64) -> Request {
        Request::new(3, "/src/api".into(), task.into(), None, now)
    }

    #[test]
    fn delivers_in_order_once() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (req("a", 1000), req("b", 1001));
        let ia = post(d.path(), &a, 1000).unwrap();
        post(d.path(), &b, 1001).unwrap();
        assert!(ia.starts_with("1000-"));
        assert_eq!(take(d.path(), 1100), vec![a, b]);
        assert!(take(d.path(), 1100).is_empty(), "taken once");
        assert!(take(&d.path().join("none"), 1100).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn files_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let id = post(d.path(), &req("a", 5), 5).unwrap();
        let p = inbox_dir(d.path()).join(format!("{id}.json"));
        assert_eq!(
            fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let dm = fs::metadata(inbox_dir(d.path()))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(dm & 0o777, 0o700);
    }

    #[test]
    fn drops_old_bad_and_loose_files() {
        let d = tempfile::tempdir().unwrap();
        let good = req("ok", 1000);
        post(d.path(), &req("stale", 10), 10).unwrap();
        post(d.path(), &good, 1000).unwrap();
        post(d.path(), &req("  ", 1000), 1000).unwrap();
        let inbox = inbox_dir(d.path());
        let write = |name: &str, body: &[u8], mode: u32| {
            let p = inbox.join(name);
            fs::write(&p, body).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&p, fs::Permissions::from_mode(mode)).unwrap();
            }
            #[cfg(not(unix))]
            let _ = mode;
        };
        let body = serde_json::to_vec(&req("loose", 1000)).unwrap();
        write("1001-1-0.json", &body, 0o644);
        write("1002-1-0.json", b"{not json", 0o600);
        write("1003-1-0.json", &vec![b' '; MAX_BYTES as usize + 1], 0o600);
        let mut v2 = req("v2", 1000);
        v2.v = 2;
        write("1004-1-0.json", &serde_json::to_vec(&v2).unwrap(), 0o600);
        write("junk.json", &body, 0o600);
        #[cfg_attr(unix, allow(unused_mut))]
        let mut got = take(d.path(), 1100);
        #[cfg(not(unix))]
        got.retain(|r| r.task != "loose");
        assert_eq!(got, vec![good]);
        assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0, "all deleted");
    }

    #[test]
    fn at_most_max_take_per_call() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..(MAX_TAKE + 2) {
            post(d.path(), &req(&format!("t{i}"), 1000), 1000).unwrap();
        }
        let first = take(d.path(), 1000);
        assert_eq!(first.len(), MAX_TAKE);
        assert_eq!(first[0].task, "t0");
        assert_eq!(take(d.path(), 1000).len(), 2);
    }
}
