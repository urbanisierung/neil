use crate::backend::*;
use bytes::Bytes;
use neil_core::ids::SessionId;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize as PP, native_pty_system};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

/// A program's request to switch bracketed paste on (DECSET 2004).
const BRACKETED_ON: &[u8] = b"\x1b[?2004h";

/// Input bytes queued for one session and not yet taken by its program. Beyond this, more
/// input is refused (the program is not reading) instead of piling up without bound.
const MAX_QUEUED: usize = 4 << 20;

/// A session's input: a queue drained by the session's own writer thread, so a program that
/// stops reading blocks only its own writes, never the caller or another session. One
/// thread per session keeps the bytes in order.
#[derive(Clone)]
struct Input {
    tx: std::sync::mpsc::Sender<Vec<u8>>,
    queued: Arc<AtomicUsize>,
}

impl Input {
    fn start(mut w: Box<dyn Write + Send>) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        let queued = Arc::new(AtomicUsize::new(0));
        let q = queued.clone();
        std::thread::spawn(move || {
            // Ends once every sender is gone (the session was removed) or a write fails.
            for chunk in rx {
                let r = w.write_all(&chunk).and_then(|_| w.flush());
                q.fetch_sub(chunk.len(), Ordering::AcqRel);
                if let Err(e) = r {
                    tracing::debug!("pty input closed: {e}");
                    break;
                }
            }
        });
        Self { tx, queued }
    }

    /// Queues `bytes`; never blocks. One write larger than the bound is taken while the
    /// queue is empty (a big paste), anything beyond it is refused.
    fn send(&self, bytes: &[u8]) -> Result<(), BackendError> {
        if bytes.is_empty() {
            return Ok(());
        }
        let n = bytes.len();
        let before = self.queued.fetch_add(n, Ordering::AcqRel);
        if before > 0 && before + n > MAX_QUEUED {
            self.queued.fetch_sub(n, Ordering::AcqRel);
            return Err(BackendError::Io(format!(
                "input not taken: {before} bytes are still waiting for the program to read them"
            )));
        }
        self.tx.send(bytes.to_vec()).map_err(|_| {
            self.queued.fetch_sub(n, Ordering::AcqRel);
            BackendError::Closed
        })
    }
}

struct Entry {
    pid: u32,
    master: Box<dyn MasterPty + Send>,
    input: Input,
    /// Current size (`rows << 16 | cols`), read by the output thread's query responder.
    size: Arc<AtomicU32>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

/// portable-pty wrapper. One entry per live session.
#[derive(Clone, Default)]
pub struct PtyHost {
    map: Arc<Mutex<HashMap<SessionId, Entry>>>,
}

fn pack(rows: u16, cols: u16) -> u32 {
    u32::from(rows) << 16 | u32::from(cols)
}
fn unpack(v: u32) -> (u16, u16) {
    ((v >> 16) as u16, v as u16)
}

fn io<E: std::fmt::Display>(e: E) -> BackendError {
    BackendError::Io(e.to_string())
}

/// A UTF-8 `LANG` for the child when neither `LANG` nor `LC_ALL` is set (started from
/// Finder or a desktop launcher). `TERM` / `COLORTERM` come from
/// [`neil_core::config::process_env`] (`SESSION_TERM_ENV`), not from here.
fn with_utf8_locale(mut cmd: CommandBuilder) -> CommandBuilder {
    if cmd.get_env("LANG").is_none() && cmd.get_env("LC_ALL").is_none() {
        let lang = if cfg!(target_os = "macos") {
            "en_US.UTF-8"
        } else {
            "C.UTF-8"
        };
        cmd.env("LANG", lang);
    }
    cmd
}

impl PtyHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spawn_command(
        &self,
        id: &SessionId,
        cmd: CommandBuilder,
        size: PtySize,
    ) -> Result<SpawnedSession, BackendError> {
        self.spawn_command_paste(id, cmd, size, None)
    }

    /// Like [`Self::spawn_command`]; `paste` (if any) is written once the program has switched
    /// bracketed paste on (`ESC [ ? 2004 h` in its output), i.e. once its input is ready.
    /// Never written if it does not.
    pub fn spawn_command_paste(
        &self,
        id: &SessionId,
        cmd: CommandBuilder,
        size: PtySize,
        paste: Option<Vec<u8>>,
    ) -> Result<SpawnedSession, BackendError> {
        let pair = native_pty_system()
            .openpty(PP {
                rows: size.rows,
                cols: size.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| BackendError::Spawn(format!("could not open a terminal: {e:#}")))?;
        let mut child = pair
            .slave
            .spawn_command(with_utf8_locale(cmd))
            // `{:#}`: the whole cause chain (e.g. "No such file or directory"), not just the top.
            .map_err(|e| BackendError::Spawn(format!("{e:#}")))?;
        drop(pair.slave);
        let pid = child.process_id().unwrap_or(0);
        let mut reader = pair.master.try_clone_reader().map_err(io)?;
        let writer = pair.master.take_writer().map_err(io)?;
        let killer = child.clone_killer();
        let shared_size = Arc::new(AtomicU32::new(pack(size.rows, size.cols)));
        // Registered before the threads start: a fast exit removes it, a ready program is
        // pasted into through it.
        self.map.lock().map_err(|_| BackendError::Closed)?.insert(
            id.clone(),
            Entry {
                pid,
                master: pair.master,
                input: Input::start(writer),
                size: shared_size.clone(),
                killer,
            },
        );
        let (otx, orx) = mpsc::channel(256);
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let (pmap, psid) = (self.map.clone(), id.clone());
        std::thread::spawn(move || {
            let _done = done_tx; // dropped when the output ends
            let input = || {
                pmap.lock()
                    .ok()
                    .and_then(|m| m.get(&psid).map(|e| e.input.clone()))
            };
            // Answers the program's terminal queries (DA1, cursor position, colours, ...)
            // here, in output order, so the cursor reported is where the program left it.
            let mut responder = neil_vt::Responder::new(neil_vt::Size {
                rows: size.rows,
                cols: size.cols,
            });
            let mut known_size = pack(size.rows, size.cols);
            let mut paste = paste;
            let mut seen = Vec::<u8>::new();
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if paste.is_some() {
                    // The tail of the previous read too: the sequence may be split.
                    seen.extend_from_slice(&buf[..n]);
                    if seen.windows(BRACKETED_ON.len()).any(|w| w == BRACKETED_ON) {
                        if let (Some(p), Some(input)) = (paste.take(), input()) {
                            let _ = input.send(&p);
                        }
                    } else {
                        let keep = seen.len().saturating_sub(BRACKETED_ON.len() - 1);
                        seen.drain(..keep);
                    }
                }
                let now = shared_size.load(Ordering::Acquire);
                if now != known_size {
                    known_size = now;
                    let (rows, cols) = unpack(now);
                    responder.resize(neil_vt::Size { rows, cols });
                }
                let replies = responder.feed(&buf[..n]);
                // Queued, never waited for: a program that is not reading its input must not
                // stop its output from being read.
                if !replies.is_empty()
                    && let Some(input) = input()
                {
                    let _ = input.send(&replies);
                }
                if otx
                    .blocking_send(Bytes::copy_from_slice(&buf[..n]))
                    .is_err()
                {
                    break;
                }
            }
        });
        let (etx, erx) = oneshot::channel();
        let map = self.map.clone();
        let sid = id.clone();
        std::thread::spawn(move || {
            let code = child.wait().ok().map(|s| s.exit_code() as i32);
            // Let the last output (often the reason it stopped) reach the channel before the
            // exit is reported. Bounded: a grandchild may keep the terminal open.
            let _ = done_rx.recv_timeout(Duration::from_millis(500));
            if let Ok(mut m) = map.lock() {
                m.remove(&sid);
            }
            let _ = etx.send(ExitStatus { code });
        });
        Ok(SpawnedSession {
            pid,
            output: orx,
            exit: erx,
        })
    }

    fn with<T>(
        &self,
        id: &SessionId,
        f: impl FnOnce(&mut Entry) -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        let mut m = self.map.lock().map_err(|_| BackendError::Closed)?;
        f(m.get_mut(id)
            .ok_or_else(|| BackendError::NotFound(id.clone()))?)
    }

    /// Queues `bytes` for the session's program, in order; never blocks (see [`Input`]).
    /// An error when the session is gone or its program has stopped taking input.
    pub fn write(&self, id: &SessionId, bytes: &[u8]) -> Result<(), BackendError> {
        self.with(id, |e| Ok(e.input.clone()))?.send(bytes)
    }

    pub fn resize(&self, id: &SessionId, rows: u16, cols: u16) -> Result<(), BackendError> {
        self.with(id, |e| {
            e.size.store(pack(rows, cols), Ordering::Release);
            e.master
                .resize(PP {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(io)
        })
    }

    pub fn pid(&self, id: &SessionId) -> Option<u32> {
        self.map.lock().ok()?.get(id).map(|e| e.pid)
    }

    /// Stops the whole process tree: the descendants are listed first (they would be
    /// re-parented once the leader exits), then hangup (drop master → SIGHUP) and SIGTERM to
    /// the session's process group and every descendant, then SIGKILL after 2s. On Windows
    /// `taskkill /T /F` ends the tree. A local session's agent may have started dev servers
    /// or other CLIs; none may outlive the session.
    pub fn terminate(&self, id: &SessionId) -> Result<(), BackendError> {
        let e = self
            .map
            .lock()
            .map_err(|_| BackendError::Closed)?
            .remove(id)
            .ok_or_else(|| BackendError::NotFound(id.clone()))?;
        let Entry {
            pid,
            master,
            input,
            size: _,
            mut killer,
        } = e;
        let tree = crate::tree::descendants(pid);
        drop(input);
        drop(master);
        crate::tree::signal_tree(pid, &tree, false);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            crate::tree::signal_tree(pid, &tree, true);
            let _ = killer.kill();
        });
        Ok(())
    }
}
