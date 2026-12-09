//! PTY holder (improve PLAN 10.1, `global.keep_sessions`, default off; unix only).
//!
//! One small process per kept session. It owns the terminal and the session's program, so
//! a restart, update or crash of Neil does not end the session; the next Neil attaches again.
//!
//! Guard (docs/design/improve/holder-threat-check.md):
//! * its own session (`setsid`), no terminal, an empty environment of its own;
//! * a socket 0600 in a 0700 dir; a peer with another uid is dropped before a byte is read;
//! * a 128-bit nonce per session (stdin to the holder, a 0600 key file for the next Neil;
//!   never argv, never the program's environment); a wrong nonce gets no output, no input;
//! * a version byte: another version attaches read-only ("resume instead"); stop and info
//!   keep one fixed layout, so any version can stop any holder;
//! * output is kept in RAM only, the newest [`RING_MAX`] bytes; nothing on disk;
//! * it ends (and its program with it) when the program exits, when its socket path is
//!   gone, on a stop, or after `ttl` with nobody attached;
//! * the only input path is a read-write attach, which only Neil's backend makes: input
//!   still passes the orchestrator's gate first.
use crate::backend::{BackendError, HolderLayer, PtySize};
use crate::pty::{Input, Pending, READ_BUF, pack, unpack, with_utf8_locale};
use neil_core::ids::SessionId;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize as PP, native_pty_system};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// Protocol version of this build. Another version attaches read-only.
pub const VERSION: u8 = 1;
/// Output kept for the next attach: RAM only, newest bytes.
pub const RING_MAX: usize = 1 << 20;
/// Default time a holder lives with nobody attached.
pub const TTL: Duration = Duration::from_secs(12 * 3600);
/// The CLI word that turns the program into a holder.
pub const HOLDER_ARG: &str = "pty-holder";

pub const MAGIC: [u8; 5] = *b"NEILH";
/// Nonce length on the wire (hex of 16 random bytes).
pub const NONCE_LEN: usize = 32;
/// Hello: magic, version, op, nonce. This layout never changes.
pub const HELLO_LEN: usize = MAGIC.len() + 2 + NONCE_LEN;
/// Reply: version, status, pid (u32), rows, cols (u16), attached (u8). Never changes.
pub const REPLY_LEN: usize = 11;

pub const OP_ATTACH: u8 = 1;
pub const OP_STOP: u8 = 2;
pub const OP_INFO: u8 = 3;

pub const ST_OK: u8 = 0;
/// Attached, output only (the versions differ): resume the session instead.
pub const ST_READ_ONLY: u8 = 1;
pub const ST_REFUSED: u8 = 2;

/// Frames after an attach: type, length (u32 BE), payload. Unknown types are skipped.
pub const F_OUTPUT: u8 = b'O';
/// Payload: 1 when a code follows, then the code (i32 BE).
pub const F_EXIT: u8 = b'X';
pub const F_INPUT: u8 = b'I';
/// Payload: rows, cols (u16 BE each).
pub const F_RESIZE: u8 = b'R';
const MAX_FRAME: usize = 8 << 20;

/// Connect, hello and reply each take at most this long: a dead or stopped holder never
/// holds its caller longer.
pub const IO_TIMEOUT: Duration = Duration::from_secs(2);
/// A client that takes no output for this long is dropped (it attaches again).
const CLIENT_WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const START_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a holder whose program has already ended waits for its first attach.
const FIRST_ATTACH_WAIT: Duration = Duration::from_secs(5);

fn id_ok(id: &SessionId) -> bool {
    let s = id.as_str();
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub fn sock_path(dir: &Path, id: &SessionId) -> PathBuf {
    dir.join(format!("{id}.sock"))
}

pub fn key_path(dir: &Path, id: &SessionId) -> PathBuf {
    dir.join(format!("{id}.key"))
}

/// What a holder is started with. Sent on its stdin (never argv): `env` may hold secrets.
pub struct HolderSpec {
    pub id: SessionId,
    pub dir: PathBuf,
    pub nonce: Zeroizing<String>,
    pub argv: Vec<String>,
    pub env: Vec<(String, Zeroizing<String>)>,
    pub cwd: Option<String>,
    pub size: PtySize,
    pub ttl: Duration,
}

impl HolderSpec {
    pub fn to_json(&self) -> Zeroizing<String> {
        let env: Vec<Value> = self
            .env
            .iter()
            .map(|(k, v)| json!([k, v.as_str()]))
            .collect();
        Zeroizing::new(
            json!({
                "id": self.id.as_str(), "dir": self.dir, "nonce": self.nonce.as_str(),
                "argv": self.argv, "env": env, "cwd": self.cwd,
                "rows": self.size.rows, "cols": self.size.cols, "ttl_secs": self.ttl.as_secs(),
            })
            .to_string(),
        )
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(s).map_err(|_| "bad holder spec".to_string())?;
        let text = |k: &str| v[k].as_str().map(String::from).ok_or(format!("no {k}"));
        let num = |k: &str| v[k].as_u64().ok_or(format!("no {k}"));
        let id: SessionId = text("id")?.parse().map_err(|_| "bad id".to_string())?;
        let argv: Vec<String> = v["argv"]
            .as_array()
            .ok_or("no argv")?
            .iter()
            .filter_map(|a| a.as_str().map(String::from))
            .collect();
        let env = v["env"]
            .as_array()
            .ok_or("no env")?
            .iter()
            .filter_map(|p| {
                Some((
                    p[0].as_str()?.to_string(),
                    p[1].as_str()?.to_string().into(),
                ))
            })
            .collect();
        let nonce = Zeroizing::new(text("nonce")?);
        if !id_ok(&id) || argv.is_empty() || nonce.len() != NONCE_LEN {
            return Err("bad holder spec".into());
        }
        Ok(Self {
            id,
            dir: text("dir")?.into(),
            nonce,
            argv,
            env,
            cwd: v["cwd"].as_str().map(String::from),
            size: PtySize {
                rows: num("rows")? as u16,
                cols: num("cols")? as u16,
            },
            ttl: Duration::from_secs(num("ttl_secs")?),
        })
    }

    /// The spec of `cmd` (as the local backends build it: environment cleared, then set).
    /// `None` when a value is not UTF-8.
    pub fn of(
        id: &SessionId,
        cmd: &CommandBuilder,
        size: PtySize,
        keep: &HolderLayer,
        nonce: Zeroizing<String>,
    ) -> Option<Self> {
        Some(Self {
            id: id.clone(),
            dir: keep.dir.clone(),
            nonce,
            argv: cmd
                .get_argv()
                .iter()
                .map(|a| a.to_str().map(String::from))
                .collect::<Option<_>>()?,
            env: cmd
                .iter_full_env_as_str()
                .map(|(k, v)| (k.to_string(), v.to_string().into()))
                .collect(),
            cwd: match cmd.get_cwd() {
                Some(d) => Some(d.to_str()?.to_string()),
                None => None,
            },
            size,
            ttl: keep.ttl,
        })
    }
}

/// Why a holder ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The program exited by itself.
    ChildExit(Option<i32>),
    /// A stop was asked (`neil sessions holders --stop`).
    Stopped,
    /// Its socket path was removed (data dir deleted, uninstall).
    SocketGone,
    /// Nobody was attached for `ttl`.
    Unattached,
    /// It never started (socket or program).
    Failed,
}

/// Test seams of [`serve`]; [`Default`] is what the real holder runs with.
#[derive(Clone, Copy, Debug)]
pub struct ServeOpts {
    /// The only uid that may connect (this process's own).
    pub uid: u32,
    pub version: u8,
    /// How often the socket path and the unattached time are checked.
    pub poll: Duration,
}

impl Default for ServeOpts {
    fn default() -> Self {
        Self {
            uid: nix::unistd::geteuid().as_raw(),
            version: VERSION,
            poll: Duration::from_secs(2),
        }
    }
}

struct Client {
    generation: u64,
    out: Arc<Pending>,
    sock: UnixStream,
    done: mpsc::Receiver<()>,
}

struct State {
    ring: VecDeque<u8>,
    client: Option<Client>,
    generation: u64,
    /// Somebody attached at least once (the Neil that started it).
    ever_attached: bool,
    idle_since: Instant,
    /// Set once the program has exited.
    exit: Option<Option<i32>>,
    why: Option<Ended>,
}

struct Shared {
    st: Mutex<State>,
    input: Input,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    size: AtomicU32,
    pid: u32,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    /// Reader side: keep the newest output, hand it to the attached client. Never waits.
    fn output(&self, b: &[u8]) {
        let mut g = lock(&self.st);
        g.ring.extend(b);
        let over = g.ring.len().saturating_sub(RING_MAX);
        g.ring.drain(..over);
        if let Some(c) = &g.client {
            c.out.push(b);
        }
    }

    fn drop_client(g: &mut State) {
        if let Some(c) = g.client.take() {
            c.out.close();
            let _ = c.sock.shutdown(std::net::Shutdown::Both);
        }
        g.idle_since = Instant::now();
    }

    /// Ends the program's whole process tree (as `PtyHost::terminate`); the holder then
    /// ends through the program's exit. The first reason given is the one reported.
    fn stop(self: &Arc<Self>, why: Ended) {
        {
            let mut g = lock(&self.st);
            if g.why.is_some() || g.exit.is_some() {
                return;
            }
            g.why = Some(why);
        }
        let pid = self.pid;
        let tree = crate::tree::descendants(pid);
        drop(lock(&self.master).take());
        crate::tree::signal_tree(pid, &tree, false);
        let me = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            crate::tree::signal_tree(pid, &tree, true);
            let _ = lock(&me.killer).kill();
        });
    }

    fn resize(&self, rows: u16, cols: u16) {
        if rows == 0 || cols == 0 {
            return;
        }
        self.size.store(pack(rows, cols), Ordering::Release);
        if let Some(m) = lock(&self.master).as_ref() {
            let _ = m.resize(PP {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
    }
}

/// The uid of the process at the other end of `s`; `None` when it cannot be read.
fn peer_uid(s: &UnixStream) -> Option<u32> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
        getsockopt(s, PeerCredentials).ok().map(|c| c.uid())
    }
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    {
        nix::unistd::getpeereid(s).ok().map(|(u, _)| u.as_raw())
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )))]
    {
        let _ = s;
        None
    }
}

/// Equal, in time that depends on the length only.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

pub fn write_frame(w: &mut impl Write, kind: u8, payload: &[u8]) -> std::io::Result<()> {
    let mut head = [kind, 0, 0, 0, 0];
    head[1..].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    w.write_all(&head)?;
    w.write_all(payload)?;
    w.flush()
}

/// One frame as bytes (for a queue that writes whole chunks).
pub fn frame(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(payload.len() + 5);
    let _ = write_frame(&mut v, kind, payload);
    v
}

/// The next frame; `None` at the end of the stream, on an error or an oversized frame.
pub fn read_frame(r: &mut impl Read) -> Option<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head).ok()?;
    let n = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if n > MAX_FRAME {
        return None;
    }
    let mut p = vec![0u8; n];
    r.read_exact(&mut p).ok()?;
    Some((head[0], p))
}

fn bind(dir: &Path, sock: &Path) -> std::io::Result<(UnixListener, u64)> {
    crate::claude_hooks::private_dir(dir)?;
    let _ = std::fs::remove_file(sock);
    let l = UnixListener::bind(sock)?;
    std::fs::set_permissions(sock, std::fs::Permissions::from_mode(0o600))?;
    let ino = std::fs::symlink_metadata(sock)?.ino();
    Ok((l, ino))
}

/// Runs a holder for `spec` until its program is gone; `ready` gets the program's pid (or
/// why nothing started) once the socket listens and the program runs. Blocking.
pub fn serve(spec: HolderSpec, opts: ServeOpts, ready: impl FnOnce(Result<u32, String>)) -> Ended {
    let sock = sock_path(&spec.dir, &spec.id);
    let key = key_path(&spec.dir, &spec.id);
    let fail = |ready: Box<dyn FnOnce(Result<u32, String>) + '_>, why: String| {
        let _ = std::fs::remove_file(&sock);
        let _ = std::fs::remove_file(&key);
        ready(Err(why));
        Ended::Failed
    };
    let (listener, ino) = match bind(&spec.dir, &sock) {
        Ok(x) => x,
        Err(e) => return fail(Box::new(ready), format!("holder socket: {e}")),
    };
    let size = spec.size;
    let pair = match native_pty_system().openpty(PP {
        rows: size.rows,
        cols: size.cols,
        pixel_width: 0,
        pixel_height: 0,
    }) {
        Ok(p) => p,
        Err(e) => return fail(Box::new(ready), format!("could not open a terminal: {e:#}")),
    };
    let mut cmd = CommandBuilder::from_argv(spec.argv.iter().map(Into::into).collect());
    cmd.env_clear();
    for (k, v) in &spec.env {
        cmd.env(k, v.as_str());
    }
    if let Some(d) = &spec.cwd {
        cmd.cwd(d);
    }
    let mut child = match pair.slave.spawn_command(with_utf8_locale(cmd)) {
        Ok(c) => c,
        Err(e) => return fail(Box::new(ready), format!("{e:#}")),
    };
    drop(pair.slave);
    let pid = child.process_id().unwrap_or(0);
    let (mut reader, writer) = match (pair.master.try_clone_reader(), pair.master.take_writer()) {
        (Ok(r), Ok(w)) => (r, w),
        _ => {
            let _ = child.kill();
            return fail(Box::new(ready), "could not use the terminal".into());
        }
    };
    let sh = Arc::new(Shared {
        st: Mutex::new(State {
            ring: VecDeque::new(),
            client: None,
            generation: 0,
            ever_attached: false,
            idle_since: Instant::now(),
            exit: None,
            why: None,
        }),
        input: Input::start(writer),
        master: Mutex::new(Some(pair.master)),
        killer: Mutex::new(child.clone_killer()),
        size: AtomicU32::new(pack(size.rows, size.cols)),
        pid,
    });
    ready(Ok(pid));

    // The program's output: terminal queries answered here (attached or not), then the
    // ring and the client. Never waits for a client.
    let (read_done_tx, read_done) = mpsc::channel::<()>();
    let rs = sh.clone();
    std::thread::spawn(move || {
        let _done = read_done_tx;
        let mut responder = neil_vt::Responder::new(neil_vt::Size {
            rows: size.rows,
            cols: size.cols,
        });
        let mut known = pack(size.rows, size.cols);
        let mut buf = vec![0u8; READ_BUF];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let now = rs.size.load(Ordering::Acquire);
            if now != known {
                known = now;
                let (rows, cols) = unpack(now);
                responder.resize(neil_vt::Size { rows, cols });
            }
            let replies = responder.feed(&buf[..n]);
            if !replies.is_empty() {
                let _ = rs.input.send(&replies);
            }
            rs.output(&buf[..n]);
        }
    });

    let nonce = spec.nonce.clone();
    let acc = sh.clone();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            hello(&acc, s, &nonce, opts);
        }
    });

    // Orphan guard: the socket path is how Neil finds this holder; without it, or with
    // nobody attached for `ttl`, the session ends.
    let (ws, wsock, ttl) = (sh.clone(), sock.clone(), spec.ttl);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(opts.poll);
            let idle = {
                let g = lock(&ws.st);
                if g.exit.is_some() {
                    return;
                }
                g.client.is_none() && g.idle_since.elapsed() >= ttl
            };
            if std::fs::symlink_metadata(&wsock).map(|m| m.ino()).ok() != Some(ino) {
                ws.stop(Ended::SocketGone);
            } else if idle {
                ws.stop(Ended::Unattached);
            }
        }
    });

    let code = child.wait().ok().map(|s| s.exit_code() as i32);
    // The last output first (bounded: a grandchild may keep the terminal open).
    let _ = read_done.recv_timeout(Duration::from_millis(500));
    let take = |first: bool| {
        let mut g = lock(&sh.st);
        if first {
            g.exit = Some(code);
        }
        if let Some(c) = &g.client {
            c.out.close();
        }
        (g.client.take(), g.why, g.ever_attached)
    };
    let (mut client, why, mut attached_once) = take(true);
    // A program that ended before its Neil attached: wait (bounded) for that first attach,
    // so the output and the exit code are not lost.
    let end = Instant::now() + FIRST_ATTACH_WAIT;
    while client.is_none() && !attached_once && why.is_none() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
        (client, _, attached_once) = take(false);
    }
    // The attached client gets the rest of the output and the exit code.
    if let Some(c) = client {
        let _ = c.done.recv_timeout(Duration::from_secs(1));
    }
    // Only this holder's own socket (a newer one may own the path by now).
    if std::fs::symlink_metadata(&sock).map(|m| m.ino()).ok() == Some(ino) {
        let _ = std::fs::remove_file(&sock);
        let _ = std::fs::remove_file(&key);
    }
    why.unwrap_or(Ended::ChildExit(code))
}

fn reply(sh: &Shared, version: u8, status: u8, attached: bool) -> [u8; REPLY_LEN] {
    let (rows, cols) = unpack(sh.size.load(Ordering::Acquire));
    let mut r = [0u8; REPLY_LEN];
    r[0] = version;
    r[1] = status;
    r[2..6].copy_from_slice(&sh.pid.to_be_bytes());
    r[6..8].copy_from_slice(&rows.to_be_bytes());
    r[8..10].copy_from_slice(&cols.to_be_bytes());
    r[10] = u8::from(attached);
    r
}

/// One connection's first exchange. Everything before the nonce check answers nothing.
fn hello(sh: &Arc<Shared>, mut s: UnixStream, nonce: &str, opts: ServeOpts) {
    if peer_uid(&s) != Some(opts.uid) {
        return;
    }
    let _ = s.set_read_timeout(Some(IO_TIMEOUT));
    let _ = s.set_write_timeout(Some(CLIENT_WRITE_TIMEOUT));
    let mut h = [0u8; HELLO_LEN];
    if s.read_exact(&mut h).is_err() || h[..MAGIC.len()] != MAGIC {
        return;
    }
    let (version, op) = (h[MAGIC.len()], h[MAGIC.len() + 1]);
    if !same(&h[MAGIC.len() + 2..], nonce.as_bytes()) {
        let mut r = [0u8; REPLY_LEN];
        (r[0], r[1]) = (opts.version, ST_REFUSED);
        let _ = s.write_all(&r);
        return;
    }
    let attached = lock(&sh.st).client.is_some();
    match op {
        OP_STOP => {
            let _ = s.write_all(&reply(sh, opts.version, ST_OK, attached));
            sh.stop(Ended::Stopped);
        }
        OP_ATTACH => attach(sh, s, version == opts.version, opts),
        // OP_INFO and anything unknown: facts only.
        _ => {
            let _ = s.write_all(&reply(sh, opts.version, ST_OK, attached));
        }
    }
}

fn attach(sh: &Arc<Shared>, mut s: UnixStream, read_write: bool, opts: ServeOpts) {
    let status = if read_write { ST_OK } else { ST_READ_ONLY };
    let (Ok(mut w), Ok(keep)) = (s.try_clone(), s.try_clone()) else {
        return;
    };
    if s.write_all(&reply(sh, opts.version, status, true)).is_err() {
        return;
    }
    let _ = s.set_read_timeout(None);
    let out = Arc::new(Pending::default());
    let (done_tx, done) = mpsc::channel::<()>();
    // The ring, then everything after it: registered under the output lock, so nothing is
    // missed and nothing comes twice. One client: a new one replaces the old.
    let generation = {
        let mut g = lock(&sh.st);
        Shared::drop_client(&mut g);
        g.generation += 1;
        g.ever_attached = true;
        let (a, b) = g.ring.as_slices();
        out.push(a);
        out.push(b);
        g.client = Some(Client {
            generation: g.generation,
            out: out.clone(),
            sock: keep,
            done,
        });
        if g.exit.is_some() {
            out.close(); // the program is gone: the ring, the exit code, the end
        }
        g.generation
    };
    let ws = sh.clone();
    std::thread::spawn(move || {
        let _done = done_tx;
        while let Some(b) = out.take() {
            if write_frame(&mut w, F_OUTPUT, &b).is_err() {
                out.consumer_gone();
                let _ = w.shutdown(std::net::Shutdown::Both);
                return;
            }
        }
        if let Some(code) = lock(&ws.st).exit {
            let mut p = vec![u8::from(code.is_some())];
            p.extend(code.unwrap_or(0).to_be_bytes());
            let _ = write_frame(&mut w, F_EXIT, &p);
        }
        let _ = w.shutdown(std::net::Shutdown::Both);
    });
    let rs = sh.clone();
    std::thread::spawn(move || {
        while let Some((kind, p)) = read_frame(&mut s) {
            // A read-only client's frames are read and dropped.
            match (read_write, kind) {
                (true, F_INPUT) => {
                    let _ = rs.input.send(&p);
                }
                (true, F_RESIZE) if p.len() == 4 => rs.resize(
                    u16::from_be_bytes([p[0], p[1]]),
                    u16::from_be_bytes([p[2], p[3]]),
                ),
                _ => {}
            }
        }
        let mut g = lock(&rs.st);
        if g.client
            .as_ref()
            .is_some_and(|c| c.generation == generation)
        {
            Shared::drop_client(&mut g);
        }
    });
}

/// `neil pty-holder`: reads the spec from stdin, leaves Neil's session, prints one line
/// (`ok <pid>` or `err <why>`) and serves until the program is gone. Returns the exit code.
pub fn run_holder() -> i32 {
    let mut raw = Zeroizing::new(String::new());
    if std::io::stdin()
        .take(MAX_FRAME as u64)
        .read_to_string(&mut raw)
        .is_err()
    {
        return 2;
    }
    let spec = match HolderSpec::from_json(&raw) {
        Ok(s) => s,
        Err(e) => {
            let _ = writeln!(std::io::stdout(), "err {e}");
            return 2;
        }
    };
    drop(raw);
    // Own session: no terminal, not in Neil's process group (Ctrl-C there is not for us).
    let _ = nix::unistd::setsid();
    let ended = serve(spec, ServeOpts::default(), |r| {
        let mut out = std::io::stdout();
        let _ = match r {
            Ok(pid) => writeln!(out, "ok {pid}"),
            Err(e) => writeln!(out, "err {}", e.replace('\n', " ")),
        };
        let _ = out.flush();
    });
    i32::from(ended == Ended::Failed)
}

/// What a holder answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hello {
    pub version: u8,
    pub status: u8,
    pub pid: u32,
    pub size: PtySize,
    pub attached: bool,
}

/// The nonce of session `id`'s holder (the 0600 key file).
pub fn read_key(dir: &Path, id: &SessionId) -> std::io::Result<Zeroizing<String>> {
    let k = Zeroizing::new(std::fs::read_to_string(key_path(dir, id))?);
    Ok(Zeroizing::new(k.trim().to_string()))
}

/// Connects to session `id`'s holder and says hello as `version`. Bounded by
/// [`IO_TIMEOUT`] for the connect and again for the reply, whatever the holder does.
pub fn connect(
    dir: &Path,
    id: &SessionId,
    op: u8,
    version: u8,
    nonce: &str,
) -> std::io::Result<(UnixStream, Hello)> {
    use std::io::{Error, ErrorKind};
    if !id_ok(id) || nonce.len() != NONCE_LEN {
        return Err(Error::new(ErrorKind::InvalidInput, "bad holder id or key"));
    }
    let path = sock_path(dir, id);
    // A stopped holder with a full backlog would block `connect`: off this thread.
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(UnixStream::connect(path));
    });
    let mut s = rx
        .recv_timeout(IO_TIMEOUT)
        .map_err(|_| Error::new(ErrorKind::TimedOut, "holder does not answer"))??;
    s.set_read_timeout(Some(IO_TIMEOUT))?;
    s.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut h = Vec::with_capacity(HELLO_LEN);
    h.extend(MAGIC);
    h.extend([version, op]);
    h.extend(nonce.as_bytes());
    s.write_all(&h)?;
    let mut r = [0u8; REPLY_LEN];
    s.read_exact(&mut r)?;
    s.set_read_timeout(None)?;
    Ok((
        s,
        Hello {
            version: r[0],
            status: r[1],
            pid: u32::from_be_bytes([r[2], r[3], r[4], r[5]]),
            size: PtySize {
                rows: u16::from_be_bytes([r[6], r[7]]),
                cols: u16::from_be_bytes([r[8], r[9]]),
            },
            attached: r[10] != 0,
        },
    ))
}

/// The sessions with a holder socket in `dir` (alive or stale).
pub fn list(dir: &Path) -> Vec<SessionId> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut v: Vec<SessionId> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let id: SessionId = p.file_stem()?.to_str()?.parse().ok()?;
            (p.extension()? == "sock" && id_ok(&id)).then_some(id)
        })
        .collect();
    v.sort();
    v
}

/// Removes the socket and key of a holder that is gone (nothing listens there).
pub fn remove_stale(dir: &Path, id: &SessionId) {
    if id_ok(id) {
        let _ = std::fs::remove_file(sock_path(dir, id));
        let _ = std::fs::remove_file(key_path(dir, id));
    }
}

/// Starts a holder for `spec` and waits (bounded) until its program runs: the program's
/// pid. The key file is written first (0600, never through a link left there). Blocking.
pub fn launch(keep: &HolderLayer, spec: &HolderSpec) -> Result<u32, BackendError> {
    let err = |m: String| BackendError::Spawn(m);
    if !id_ok(&spec.id) || spec.nonce.len() != NONCE_LEN {
        return Err(err("no holder: bad id or no random source".into()));
    }
    let key = key_path(&keep.dir, &spec.id);
    let write_key = || -> std::io::Result<()> {
        crate::claude_hooks::private_dir(&keep.dir)?;
        let _ = std::fs::remove_file(&key);
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&key)?
            .write_all(spec.nonce.as_bytes())
    };
    write_key().map_err(|e| err(format!("holder key: {e}")))?;
    let started = || -> Result<u32, String> {
        use std::process::{Command, Stdio};
        let mut child = Command::new(&keep.exe)
            .arg(HOLDER_ARG)
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("holder: {e}"))?;
        let sent = child
            .stdin
            .take()
            .map(|mut i| i.write_all(spec.to_json().as_bytes()));
        let out = child.stdout.take();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            if let Some(o) = out {
                let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(o), &mut line);
            }
            let _ = tx.send(line);
        });
        let line = match sent {
            Some(Ok(())) => rx.recv_timeout(START_TIMEOUT).unwrap_or_default(),
            _ => String::new(),
        };
        let pid = line.strip_prefix("ok ").and_then(|p| p.trim().parse().ok());
        if pid.is_none() {
            let _ = child.kill();
        }
        // Reaped when it ends (no zombie while Neil runs).
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        pid.ok_or_else(|| match line.strip_prefix("err ") {
            Some(e) => e.trim().to_string(),
            None => "the holder did not start".to_string(),
        })
    };
    started().map_err(|e| {
        remove_stale(&keep.dir, &spec.id);
        err(e)
    })
}

/// A session's nonce for its holder.
pub fn new_nonce() -> Zeroizing<String> {
    Zeroizing::new(crate::shell_hooks::new_nonce())
}

/// One kept session, as `neil sessions holders` shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HolderInfo {
    pub id: SessionId,
    /// The session's program.
    pub pid: u32,
    pub version: u8,
    /// A Neil is attached to it now.
    pub attached: bool,
}

/// Asks one holder (`op`: [`OP_INFO`] or [`OP_STOP`]). `None` when it does not answer;
/// a socket nobody listens on is removed with its key. Bounded, blocking.
pub fn ask(dir: &Path, id: &SessionId, op: u8) -> Option<HolderInfo> {
    let r = read_key(dir, id).and_then(|k| connect(dir, id, op, VERSION, &k));
    match r {
        Ok((_, h)) if h.status == ST_OK => Some(HolderInfo {
            id: id.clone(),
            pid: h.pid,
            version: h.version,
            attached: h.attached,
        }),
        Ok(_) => None,
        Err(e) => {
            use std::io::ErrorKind::{ConnectionRefused, NotFound};
            if matches!(e.kind(), ConnectionRefused | NotFound) {
                remove_stale(dir, id);
            }
            None
        }
    }
}

/// The kept sessions in `dir` that answer. Bounded per holder, blocking.
pub fn status(dir: &Path) -> Vec<HolderInfo> {
    list(dir)
        .iter()
        .filter_map(|id| ask(dir, id, OP_INFO))
        .collect()
}

/// Stops every kept session in `dir` (its program's whole process tree) and waits up to
/// `wait` for the holders to go: (stopped, still there). A holder that does not answer
/// loses its socket path, which ends it too. Blocking.
pub fn stop_all(dir: &Path, wait: Duration) -> (usize, Vec<SessionId>) {
    let ids = list(dir);
    let asked: Vec<&SessionId> = ids
        .iter()
        .filter(|id| ask(dir, id, OP_STOP).is_some())
        .collect();
    let end = Instant::now() + wait;
    let left = loop {
        let left: Vec<SessionId> = asked
            .iter()
            .filter(|id| sock_path(dir, id).exists())
            .map(|id| (*id).clone())
            .collect();
        if left.is_empty() || Instant::now() >= end {
            break left;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    for id in list(dir) {
        remove_stale(dir, &id);
    }
    (asked.len() - left.len(), left)
}
