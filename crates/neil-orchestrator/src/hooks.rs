//! Claude Code hooks as wake hints (improve PLAN phase 3). A local `claude` gets a
//! per-session settings file whose hooks run `neil hook-event <event>`; that helper sends
//! one datagram here. A datagram never sets a state and never answers anything: with the
//! session's nonce it asks for one read of that session's screen, nothing more.
use crate::{
    Orchestrator,
    orchestrator::lock,
    quiet::{Quiet, now_ms},
    watchdog::{Hint, assess_hint},
};
use neil_core::SessionId;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

/// The events the helper may name: the turn ended, a permission prompt is up, the person
/// sent a prompt.
pub const EVENTS: [&str; 3] = ["stop", "permission", "prompt"];
/// Longest datagram accepted.
pub const MAX_DATAGRAM: usize = 256;
const MAGIC: &str = "neil-hook1";

fn word(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The helper's one datagram: `neil-hook1 <session id> <nonce> <event>`. `None` when a
/// part is not a plain word or the event is not one of [`EVENTS`].
pub fn datagram(session_id: &str, nonce: &str, event: &str) -> Option<Vec<u8>> {
    (word(session_id) && word(nonce) && EVENTS.contains(&event))
        .then(|| format!("{MAGIC} {session_id} {nonce} {event}").into_bytes())
}

/// (session id, nonce, event) of a well-formed datagram.
pub fn parse(b: &[u8]) -> Option<(&str, &str, &'static str)> {
    if b.len() > MAX_DATAGRAM {
        return None;
    }
    let mut it = std::str::from_utf8(b).ok()?.split(' ');
    let (magic, id, nonce, ev) = (it.next()?, it.next()?, it.next()?, it.next()?);
    let ev = EVENTS.iter().find(|e| **e == ev)?;
    (magic == MAGIC && it.next().is_none() && word(id) && word(nonce)).then_some((id, nonce, ev))
}

/// Detection-health counters of this run ([`Orchestrator::detect_counters`]).
#[derive(Default)]
pub(crate) struct Counters {
    accepted: AtomicU64,
    dropped: AtomicU64,
    hook_reads: AtomicU64,
    agree: AtomicU64,
    hook_only: AtomicU64,
    stale: AtomicU64,
}

/// A copy of the counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// Datagrams with a live session's nonce.
    pub accepted: u64,
    /// Datagrams refused: malformed, unknown session or wrong nonce.
    pub dropped: u64,
    /// Screen reads a hook asked for.
    pub hook_reads: u64,
    /// Permission hints the screen confirmed (a prompt or blocking screen was read).
    pub agree: u64,
    /// Hook-vs-scrape disagreements: a permission hint, no readable prompt within
    /// [`crate::watchdog::HOOK_SCRAPE_WAIT`] (`detect.unknown_screen`).
    pub hook_only: u64,
    /// Permission hints dropped because a turn was running again.
    pub stale: u64,
}

impl Counters {
    pub(crate) fn hook_read(&self) {
        self.hook_reads.fetch_add(1, Relaxed);
    }
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            accepted: self.accepted.load(Relaxed),
            dropped: self.dropped.load(Relaxed),
            hook_reads: self.hook_reads.load(Relaxed),
            agree: self.agree.load(Relaxed),
            hook_only: self.hook_only.load(Relaxed),
            stale: self.stale.load(Relaxed),
        }
    }
}

/// Settles a session's pending permission hint against the screen just read (after
/// `Quiet::probed`): `asking` / `spinner` as in [`assess_hint`]. `true` when the session
/// is now an unknown screen (to report once); otherwise the hint is confirmed, dropped as
/// stale, or the screen is read again at the deadline.
pub(crate) fn settle_hint(q: &Quiet, asking: bool, spinner: bool, c: &Counters) -> bool {
    let Some(at) = q.hint() else { return false };
    let ms = Duration::from_millis;
    let (n, unknown) = match assess_hint(asking, spinner, ms(at), ms(now_ms())) {
        Hint::Wait(until) => {
            q.recheck_at(until.as_millis() as u64);
            return false;
        }
        Hint::Agree => (&c.agree, false),
        Hint::Stale => (&c.stale, false),
        Hint::Unknown => (&c.hook_only, true),
    };
    q.clear_hint(at);
    n.fetch_add(1, Relaxed);
    unknown
}

/// Where the hook layer lives, once [`Orchestrator::enable_hooks`] ran.
pub(crate) struct Cfg {
    dir: PathBuf,
    exe: PathBuf,
    sock: PathBuf,
}

#[derive(Default)]
pub(crate) struct HookState {
    cfg: OnceLock<Cfg>,
    pub(crate) counters: Counters,
    /// The version probe is on ([`Orchestrator::enable_version_probe`]).
    version_probe: AtomicBool,
    /// Local claude sessions started since the last tick: (session, its `claude_bin`).
    version_pending: Mutex<Vec<(SessionId, String)>>,
    /// Untested versions already reported in this run.
    version_noted: Mutex<HashSet<String>>,
}

/// Longest socket path every supported system takes (`sun_path`: 104 bytes on macOS).
const MAX_SOCK_PATH: usize = 100;

impl Orchestrator {
    /// Switches the hook layer on: local `claude` sessions started from now on get a
    /// settings file under `<data_dir>/hooks` whose hooks run `<exe> hook-event …`, and
    /// [`Orchestrator::run`] listens on `<data_dir>/hooks/sock`. Call once, before the
    /// first spawn: it makes that directory (0700) and deletes settings files a crashed run
    /// left there (a few file operations). Does nothing where there are no Unix sockets or
    /// the socket path would be too long.
    pub fn enable_hooks(&self, data_dir: &Path, exe: PathBuf) {
        let dir = data_dir.join("hooks");
        let sock = dir.join("sock");
        if !cfg!(unix) || !dir.is_absolute() || sock.as_os_str().len() > MAX_SOCK_PATH {
            return;
        }
        if let Err(e) = neil_backend::prepare_hooks_dir(&dir) {
            tracing::debug!("no hook layer: {e}");
            return;
        }
        let _ = self.hooks.cfg.set(Cfg { dir, exe, sock });
    }

    /// The hook layer of a new local `claude` session (a fresh nonce), when hooks are on.
    pub(crate) fn hook_layer(&self) -> Option<neil_backend::HookLayer> {
        let c = self.hooks.cfg.get()?;
        let nonce = neil_backend::new_nonce();
        (!nonce.is_empty()).then(|| neil_backend::HookLayer {
            dir: c.dir.clone(),
            exe: c.exe.clone(),
            sock: c.sock.clone(),
            nonce: nonce.into(),
        })
    }

    /// Deletes the settings file of a session that ended, off the async thread.
    pub(crate) fn drop_hook_settings(&self, id: &SessionId) {
        if let Some(c) = self.hooks.cfg.get() {
            let (dir, id) = (c.dir.clone(), id.clone());
            let rm = move || neil_backend::remove_hook_settings(&dir, &id);
            match tokio::runtime::Handle::try_current() {
                Ok(h) => drop(h.spawn_blocking(rm)),
                Err(_) => rm(),
            }
        }
    }

    /// Switches the version probe on: a local `claude` whose `--version` is not in
    /// `neil_core::local::tested_claude_versions` is reported as `detect.untested_version`
    /// (once per version and run), on the session that first ran it.
    pub fn enable_version_probe(&self) {
        self.hooks.version_probe.store(true, Relaxed);
    }

    /// A local claude session started with program `bin`: its version is looked at on the
    /// next tick.
    pub(crate) fn queue_version_check(&self, id: &SessionId, bin: &str) {
        if self.hooks.version_probe.load(Relaxed) {
            lock(&self.hooks.version_pending).push((id.clone(), bin.to_string()));
        }
    }

    /// Reads the version of every queued session's claude (blocking pool; once per path
    /// and modification time) and reports an untested one.
    pub(crate) async fn note_versions(&self) {
        let pending = std::mem::take(&mut *lock(&self.hooks.version_pending));
        for (id, bin) in pending {
            let version = tokio::task::spawn_blocking(move || {
                let path = std::env::var_os("PATH");
                let program = neil_core::local::locate_program(&bin, path.as_deref()).ok()?;
                neil_core::local::agent_version(&program)
            })
            .await
            .ok()
            .flatten();
            let Some(v) = version.filter(|v| !neil_core::local::claude_version_tested(v)) else {
                continue;
            };
            if !lock(&self.hooks.version_noted).insert(v.clone()) {
                continue;
            }
            let tested = neil_core::local::tested_claude_versions();
            let message = format!(
                "claude {v} is not a version Neil's screen reading was tested with (tested: \
                 {}); a prompt may be missed, check the terminal when a session looks stuck",
                tested.join(", ")
            );
            self.emit(
                &id,
                "detect.untested_version",
                serde_json::json!({"version": v, "tested": tested, "message": message}),
            )
            .await;
        }
    }

    pub fn detect_counters(&self) -> Snapshot {
        self.hooks.counters.snapshot()
    }

    /// One datagram from the socket. With a live session's nonce it asks for one read of
    /// that session's screen (rate limited by [`crate::quiet::MIN_GAP`]); anything else is
    /// dropped. It never sets a state, records an event or touches another session.
    pub(crate) fn hook_datagram(&self, b: &[u8]) {
        let c = &self.hooks.counters;
        let hit = parse(b).and_then(|(id, nonce, ev)| {
            let id: SessionId = id.parse().ok()?;
            let g = lock(&self.live);
            let l = g.get(&id)?;
            (l.hook_nonce.as_ref()?.as_str() == nonce).then(|| l.quiet.hook_wake(now_ms(), ev))
        });
        match hit {
            Some(()) => {
                c.accepted.fetch_add(1, Relaxed);
                self.out_seen.notify_one();
            }
            None => {
                c.dropped.fetch_add(1, Relaxed);
            }
        }
    }

    /// Listens for hook datagrams until `stop` (socket 0600 in the 0700 hooks dir).
    #[cfg(unix)]
    pub(crate) async fn hook_loop(&self, stop: &CancellationToken) {
        use std::os::unix::fs::PermissionsExt;
        let Some(sock) = self.hooks.cfg.get().map(|c| c.sock.clone()) else {
            return;
        };
        let path = sock.clone();
        let bound = tokio::task::spawn_blocking(move || {
            // A socket file of an earlier run (this data dir is locked to one Neil).
            let _ = std::fs::remove_file(&path);
            let s = std::os::unix::net::UnixDatagram::bind(&path)?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            s.set_nonblocking(true)?;
            Ok::<_, std::io::Error>(s)
        })
        .await;
        let s = match bound.map(|r| r.and_then(tokio::net::UnixDatagram::from_std)) {
            Ok(Ok(s)) => s,
            e => {
                tracing::debug!("hook socket: {:?}", e.map(|r| r.err()));
                return;
            }
        };
        // One byte more than the longest datagram taken: a longer one is cut and refused.
        let mut buf = [0u8; MAX_DATAGRAM + 1];
        loop {
            tokio::select! {
                _ = stop.cancelled() => break,
                r = s.recv(&mut buf) => match r {
                    Ok(n) => self.hook_datagram(&buf[..n]),
                    Err(_) => tokio::time::sleep(std::time::Duration::from_millis(100)).await,
                },
            }
        }
        drop(s);
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(sock)).await;
    }

    #[cfg(not(unix))]
    pub(crate) async fn hook_loop(&self, _: &CancellationToken) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datagram_round_trips_and_refuses_anything_else() {
        let d = datagram("0190-ab", "00ff", "stop").unwrap();
        assert_eq!(parse(&d), Some(("0190-ab", "00ff", "stop")));
        assert_eq!(datagram("a b", "00ff", "stop"), None);
        assert_eq!(datagram("a", "", "stop"), None);
        assert_eq!(datagram("a", "b", "idle"), None);
        for bad in [
            &b"neil-hook1 a b stop extra"[..],
            b"neil-hook0 a b stop",
            b"neil-hook1 a b nope",
            b"neil-hook1 a  stop",
            b"neil-hook1 a b stop\n",
            b"\xff\xfe",
            &[b'a'; 300],
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }
}
