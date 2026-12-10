use crate::backend::*;
use bytes::Bytes;
use neil_core::ids::SessionId;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize as PP, native_pty_system};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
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
pub(crate) struct Input {
    tx: std::sync::mpsc::Sender<Vec<u8>>,
    queued: Arc<AtomicUsize>,
}

impl Input {
    pub(crate) fn start(mut w: Box<dyn Write + Send>) -> Self {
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
    pub(crate) fn send(&self, bytes: &[u8]) -> Result<(), BackendError> {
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

/// Output read from a program and not yet taken by the session's consumer. Beyond this the
/// oldest bytes are dropped: the reader never waits, so the program never blocks on its
/// own output because Neil is slow (blocking audit B1). The screen keeps the newest output.
const MAX_PENDING: usize = 16 << 20;
/// Largest chunk handed to the consumer at once (pending output is coalesced up to this).
const MAX_CHUNK: usize = 256 << 10;
/// One `read` from the terminal.
pub(crate) const READ_BUF: usize = 16 << 10;

#[derive(Default)]
struct PendingState {
    chunks: VecDeque<Bytes>,
    bytes: usize,
    /// The program's output has ended (the reader stopped).
    closed: bool,
    /// The consumer is gone: output is read and thrown away.
    gone: bool,
    dropped: u64,
}

/// Between a session's reader thread (never blocks) and its forwarder thread (waits for the
/// bounded output channel).
#[derive(Default)]
pub(crate) struct Pending {
    st: Mutex<PendingState>,
    ready: Condvar,
}

impl Pending {
    fn lock(&self) -> std::sync::MutexGuard<'_, PendingState> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Reader side: queue `b`; drop the oldest output beyond [`MAX_PENDING`]. Never waits
    /// for the consumer.
    pub(crate) fn push(&self, b: &[u8]) {
        let mut g = self.lock();
        if g.gone {
            return;
        }
        g.bytes += b.len();
        g.chunks.push_back(Bytes::copy_from_slice(b));
        let mut first_drop = false;
        while g.bytes > MAX_PENDING
            && let Some(old) = g.chunks.pop_front()
        {
            g.bytes -= old.len();
            first_drop |= g.dropped == 0;
            g.dropped += old.len() as u64;
        }
        drop(g);
        if first_drop {
            tracing::warn!("session output not taken in time: oldest output dropped");
        }
        self.ready.notify_one();
    }

    pub(crate) fn close(&self) {
        self.lock().closed = true;
        self.ready.notify_one();
    }

    /// Forwarder side: the next coalesced chunk (at most [`MAX_CHUNK`] unless one read was
    /// larger); `None` once the output has ended and everything was taken.
    pub(crate) fn take(&self) -> Option<Bytes> {
        let mut g = self.lock();
        loop {
            if let Some(first) = g.chunks.pop_front() {
                g.bytes -= first.len();
                if g.chunks
                    .front()
                    .is_none_or(|n| first.len() + n.len() > MAX_CHUNK)
                {
                    return Some(first);
                }
                let mut out = Vec::with_capacity(MAX_CHUNK.min(g.bytes + first.len()));
                out.extend_from_slice(&first);
                while let Some(n) = g.chunks.front()
                    && out.len() + n.len() <= MAX_CHUNK
                {
                    out.extend_from_slice(n);
                    let n = g.chunks.pop_front().map_or(0, |n| n.len());
                    g.bytes -= n;
                }
                return Some(Bytes::from(out));
            }
            if g.closed {
                return None;
            }
            g = self.ready.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }

    pub(crate) fn consumer_gone(&self) {
        let mut g = self.lock();
        g.gone = true;
        g.chunks.clear();
        g.bytes = 0;
    }
}

struct Entry {
    pid: u32,
    /// The terminal and the program's killer; `None` when a holder process owns them
    /// (`crate::holder`): input and resize are then frames on `input`.
    own: Option<(
        Box<dyn MasterPty + Send>,
        Box<dyn ChildKiller + Send + Sync>,
    )>,
    input: Input,
    /// Current size (`rows << 16 | cols`), read by the output thread's query responder.
    size: Arc<AtomicU32>,
}

/// portable-pty wrapper. One entry per live session.
#[derive(Clone, Default)]
pub struct PtyHost {
    map: Arc<Mutex<HashMap<SessionId, Entry>>>,
    /// Data folder whose `term-history/` keeps each terminal's raw output
    /// ([`crate::term_history`]); `None`: nothing is written.
    history: Option<Arc<std::path::PathBuf>>,
}

pub(crate) fn pack(rows: u16, cols: u16) -> u32 {
    u32::from(rows) << 16 | u32::from(cols)
}
pub(crate) fn unpack(v: u32) -> (u16, u16) {
    ((v >> 16) as u16, v as u16)
}

fn io<E: std::fmt::Display>(e: E) -> BackendError {
    BackendError::Io(e.to_string())
}

/// A UTF-8 `LANG` for the child when neither `LANG` nor `LC_ALL` is set (started from
/// Finder or a desktop launcher). `TERM` / `COLORTERM` come from
/// [`neil_core::config::process_env`] (`SESSION_TERM_ENV`), not from here.
pub(crate) fn with_utf8_locale(mut cmd: CommandBuilder) -> CommandBuilder {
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

    /// Keep each terminal's output on disk under `data_dir/term-history/` (0600, capped per
    /// terminal), so its tail can be shown again when it is reopened. Raw bytes stay local.
    pub fn with_history(mut self, data_dir: std::path::PathBuf) -> Self {
        self.history = Some(Arc::new(data_dir));
        self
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
        self.spawn_command_keep(id, cmd, size, paste, None)
    }

    /// Like [`Self::spawn_command_paste`]; with `keep` (unix, no `paste`) the program runs
    /// under a holder process and outlives this one ([`Self::attach`] finds it again).
    /// A holder that cannot start is logged and the program is started the plain way.
    pub fn spawn_command_keep(
        &self,
        id: &SessionId,
        cmd: CommandBuilder,
        size: PtySize,
        paste: Option<Vec<u8>>,
        keep: Option<&HolderLayer>,
    ) -> Result<SpawnedSession, BackendError> {
        #[cfg(unix)]
        if let (Some(keep), None) = (keep, &paste) {
            match self.spawn_held(id, &cmd, size, keep) {
                Ok(s) => return Ok(s),
                // The program already ran under the holder: never start it twice.
                Err((e, true)) => return Err(e),
                Err((e, false)) => tracing::warn!(%id, "session not kept across restarts: {e}"),
            }
        }
        #[cfg(not(unix))]
        let _ = keep;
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
                own: Some((pair.master, killer)),
                input: Input::start(writer),
                size: shared_size.clone(),
            },
        );
        let (otx, orx) = mpsc::channel(256);
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let pending = Arc::new(Pending::default());
        // Forwarder: the only thread that waits for the consumer (the bounded channel).
        let fwd = pending.clone();
        std::thread::spawn(move || {
            let _done = done_tx; // dropped when the last output was handed over
            while let Some(b) = fwd.take() {
                if otx.blocking_send(b).is_err() {
                    fwd.consumer_gone();
                    break;
                }
                neil_core::activity::output_pending();
            }
        });
        let (pmap, psid) = (self.map.clone(), id.clone());
        let history = self.history.clone();
        std::thread::spawn(move || {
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
            let mut buf = vec![0u8; READ_BUF];
            let mut history = history.and_then(|d| {
                let key = crate::term_history::key(psid.as_str(), 0)?;
                crate::term_history::TermHistory::open(&d, &key, crate::term_history::DEFAULT_CAP)
                    .map_err(|e| tracing::warn!(id = %psid, "terminal history off: {}", e.kind()))
                    .ok()
            });
            // Never waits for anything but the program: replies and pasted input are queued
            // (see [`Input`]), output goes to `pending` (see [`Pending::push`]).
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
                if !replies.is_empty()
                    && let Some(input) = input()
                {
                    let _ = input.send(&replies);
                }
                if let Some(h) = &mut history
                    && h.append(&buf[..n]).is_err()
                {
                    history = None;
                }
                pending.push(&buf[..n]);
            }
            pending.close();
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
        let (input, held) = self.with(id, |e| Ok((e.input.clone(), e.own.is_none())))?;
        #[cfg(unix)]
        if held {
            if bytes.len() > MAX_QUEUED {
                return Err(BackendError::Io("input too large for one write".into()));
            }
            return input.send(&crate::holder::frame(crate::holder::F_INPUT, bytes));
        }
        let _ = held;
        input.send(bytes)
    }

    pub fn resize(&self, id: &SessionId, rows: u16, cols: u16) -> Result<(), BackendError> {
        self.with(id, |e| {
            e.size.store(pack(rows, cols), Ordering::Release);
            match &e.own {
                Some((master, _)) => master
                    .resize(PP {
                        rows,
                        cols,
                        pixel_width: 0,
                        pixel_height: 0,
                    })
                    .map_err(io),
                None => e.resize_held(rows, cols),
            }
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
            own,
            input,
            size: _,
        } = e;
        let tree = crate::tree::descendants(pid);
        drop(input);
        // A held session's holder ends with its program (same user: signalled from here).
        let (master, mut killer) = own.unzip();
        drop(master);
        crate::tree::signal_tree(pid, &tree, false);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            crate::tree::signal_tree(pid, &tree, true);
            if let Some(k) = &mut killer {
                let _ = k.kill();
            }
        });
        Ok(())
    }
}

impl Entry {
    #[cfg(unix)]
    fn resize_held(&self, rows: u16, cols: u16) -> Result<(), BackendError> {
        let mut p = rows.to_be_bytes().to_vec();
        p.extend(cols.to_be_bytes());
        self.input
            .send(&crate::holder::frame(crate::holder::F_RESIZE, &p))
    }
    #[cfg(not(unix))]
    fn resize_held(&self, _: u16, _: u16) -> Result<(), BackendError> {
        Err(BackendError::NotSupported("held sessions"))
    }
}

#[cfg(unix)]
impl PtyHost {
    fn spawn_held(
        &self,
        id: &SessionId,
        cmd: &CommandBuilder,
        size: PtySize,
        keep: &HolderLayer,
    ) -> Result<SpawnedSession, (BackendError, bool)> {
        use crate::holder::{HolderSpec, launch, new_nonce, remove_stale};
        let spec = HolderSpec::of(id, cmd, size, keep, new_nonce()).ok_or((
            BackendError::Spawn("the command line is not UTF-8".into()),
            false,
        ))?;
        launch(keep, &spec).map_err(|e| (e, false))?;
        // From here the program runs. No attach: its holder loses its socket path and
        // stops it; the error says the program had started.
        self.attach_as(id, &keep.dir, &spec.nonce, false)
            .map_err(|e| {
                remove_stale(&keep.dir, id);
                (e, true)
            })
    }

    /// Attaches to the holder of session `id` in `dir` (a session kept by an earlier Neil):
    /// its newest output (at most `holder::RING_MAX`) first, then live. Bounded
    /// (`holder::IO_TIMEOUT` twice) whatever the holder does; blocking, call it off the
    /// async threads. A holder of another version is refused: resume the session instead.
    pub fn attach(
        &self,
        id: &SessionId,
        dir: &std::path::Path,
    ) -> Result<SpawnedSession, BackendError> {
        let nonce = crate::holder::read_key(dir, id).map_err(io)?;
        self.attach_as(id, dir, &nonce, true)
    }

    fn attach_as(
        &self,
        id: &SessionId,
        dir: &std::path::Path,
        nonce: &str,
        redraw: bool,
    ) -> Result<SpawnedSession, BackendError> {
        use crate::holder::{F_EXIT, F_OUTPUT, OP_ATTACH, ST_OK, ST_READ_ONLY, VERSION};
        let (mut sock, hi) =
            crate::holder::connect(dir, id, OP_ATTACH, VERSION, nonce).map_err(io)?;
        match hi.status {
            ST_OK => {}
            ST_READ_ONLY => {
                return Err(BackendError::NotSupported(
                    "it is held by another Neil version: stop it with `neil sessions holders --stop`, then resume it",
                ));
            }
            _ => return Err(BackendError::Io("the holder refused the attach".into())),
        }
        let writer = sock.try_clone().map_err(io)?;
        let size = Arc::new(AtomicU32::new(pack(hi.size.rows, hi.size.cols)));
        let entry = Entry {
            pid: hi.pid,
            own: None,
            input: Input::start(Box::new(writer)),
            size: size.clone(),
        };
        if redraw && hi.size.rows > 1 {
            // A full-screen program repaints on a size change: the replayed ring may start
            // in the middle of a frame.
            let _ = entry.resize_held(hi.size.rows - 1, hi.size.cols);
            let _ = entry.resize_held(hi.size.rows, hi.size.cols);
        }
        self.map
            .lock()
            .map_err(|_| BackendError::Closed)?
            .insert(id.clone(), entry);
        let (otx, orx) = mpsc::channel(256);
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let pending = Arc::new(Pending::default());
        let fwd = pending.clone();
        std::thread::spawn(move || {
            let _done = done_tx;
            while let Some(b) = fwd.take() {
                if otx.blocking_send(b).is_err() {
                    fwd.consumer_gone();
                    break;
                }
                neil_core::activity::output_pending();
            }
        });
        let (etx, erx) = oneshot::channel();
        let (map, sid) = (self.map.clone(), id.clone());
        std::thread::spawn(move || {
            // Ends with the program (exit frame) or with the connection (holder gone).
            let mut code = None;
            while let Some((kind, p)) = crate::holder::read_frame(&mut sock) {
                match kind {
                    F_OUTPUT => pending.push(&p),
                    F_EXIT if p.len() == 5 => {
                        code = (p[0] == 1).then(|| i32::from_be_bytes([p[1], p[2], p[3], p[4]]));
                        break;
                    }
                    _ => {}
                }
            }
            pending.close();
            let _ = done_rx.recv_timeout(Duration::from_millis(500));
            if let Ok(mut m) = map.lock()
                && m.get(&sid).is_some_and(|e| Arc::ptr_eq(&e.size, &size))
            {
                m.remove(&sid);
            }
            let _ = etx.send(ExitStatus { code });
        });
        Ok(SpawnedSession {
            pid: hi.pid,
            output: orx,
            exit: erx,
        })
    }
}
