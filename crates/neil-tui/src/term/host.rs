//! One terminal behind a trait: a session's agent PTY (through the orchestrator), a local
//! shell (a PTY of Neil's own), or an engine fed by a test. Only the feed thread calls a
//! [`Host`] (it may lock a terminal for a moment); the loop thread never does (H3).

use super::Frame;
use neil_core::SessionId;
use neil_vt::{Size, VtEngine};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub trait Host: Send + Sync {
    /// The view `back` lines into history. `None`: nothing to show (not running here).
    fn frame(&self, back: usize) -> Option<Frame>;
    /// Moves when the screen changed. `None` while output is being fed (read again soon)
    /// or when the terminal is gone.
    fn generation(&self) -> Option<u64>;
    /// The input modes the application set (they change without a screen change).
    fn modes(&self) -> neil_vt::InputModes;
    /// Keys, a paste or a mouse report the user made, in order.
    fn write(&self, bytes: Vec<u8>);
    fn resize(&self, rows: u16, cols: u16);
    /// Lines of history matching `query`, as `back` offsets, newest first.
    fn search(&self, query: &str) -> Vec<usize>;
    /// The last `n` lines of history then the screen (copying a selection that left the
    /// view).
    fn tail(&self, n: usize) -> String;
    /// Ends the terminal's program (a shell tab closed). Sessions are never ended here.
    fn stop(&self) {}
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A frame read straight from an engine (shells, tests).
fn frame_of(vt: &dyn VtEngine, back: usize, ended: bool) -> Frame {
    let max_back = vt.scrollback_len();
    let view = (back > 0).then(|| vt.scrollback_view(back)).flatten();
    let grid = match &view {
        Some((v, _)) => neil_vt::grid::grid_trimmed(&**v),
        None => neil_vt::grid::grid_trimmed(vt),
    };
    Frame {
        grid: Arc::new(grid),
        back: back.min(max_back),
        max_back,
        modes: vt.input_modes(),
        cursor_visible: back == 0 && vt.cursor_visible(),
        ended,
        fed_ns: 0,
    }
}

/// Where a terminal activity's shell keeps its scrollback and folder.
struct Keep {
    dir: std::path::PathBuf,
    osc7: Mutex<super::persist::Osc7>,
}

/// A session's agent terminal, hosted by the orchestrator.
pub struct Session {
    orch: Arc<neil_orchestrator::Orchestrator>,
    id: SessionId,
    keys: tokio::sync::mpsc::UnboundedSender<Input>,
}

/// What the writer task of a session takes, in order.
enum Input {
    Keys(Vec<u8>),
    Size(u16, u16),
}

impl Session {
    pub fn new(
        orch: Arc<neil_orchestrator::Orchestrator>,
        id: SessionId,
        rt: tokio::runtime::Handle,
    ) -> Arc<Self> {
        // One writer per terminal: keys reach the PTY in the order they were typed.
        let (keys, mut rx) = tokio::sync::mpsc::unbounded_channel::<Input>();
        let (o, i) = (orch.clone(), id.clone());
        rt.spawn(neil_core::task::boxed(async move {
            while let Some(x) = rx.recv().await {
                let _ = match x {
                    Input::Keys(b) => o.send_keys(&i, &b, neil_board::Surface::Local).await,
                    Input::Size(r, c) => o.resize(&i, r, c).await,
                };
            }
        }));
        Arc::new(Self { orch, id, keys })
    }
}

impl Host for Session {
    fn frame(&self, back: usize) -> Option<Frame> {
        let (grid, max_back) = self.orch.vt_grid_at(&self.id, back)?;
        Some(Frame {
            grid,
            back: back.min(max_back),
            max_back,
            modes: self.orch.input_modes(&self.id).unwrap_or_default(),
            cursor_visible: back == 0,
            ended: false,
            fed_ns: 0,
        })
    }
    fn generation(&self) -> Option<u64> {
        self.orch.screen_generation(&self.id)
    }
    fn modes(&self) -> neil_vt::InputModes {
        self.orch.input_modes(&self.id).unwrap_or_default()
    }
    fn write(&self, bytes: Vec<u8>) {
        let _ = self.keys.send(Input::Keys(bytes));
    }
    fn resize(&self, rows: u16, cols: u16) {
        let _ = self.keys.send(Input::Size(rows, cols));
    }
    fn search(&self, query: &str) -> Vec<usize> {
        self.orch.vt_search(&self.id, query)
    }
    fn tail(&self, n: usize) -> String {
        self.orch.vt_tail(&self.id, n).unwrap_or_default()
    }
}

/// An engine of Neil's own: a local shell's, or a test's.
pub struct Engine {
    vt: Mutex<Box<dyn VtEngine>>,
    ended: AtomicBool,
    pty: Option<(neil_backend::PtyHost, SessionId)>,
    /// A terminal activity's folder ([`super::persist`]): its scrollback and folder are kept.
    keep: Option<Keep>,
    /// Test engines: what was written and asked for.
    pub written: Mutex<Vec<u8>>,
    pub resizes: Mutex<Vec<(u16, u16)>>,
}

impl Engine {
    /// An engine no program writes to: [`Self::feed`] gives it output (tests, benches).
    pub fn test(rows: u16, cols: u16) -> Arc<Self> {
        Arc::new(Self {
            vt: Mutex::new(neil_vt::new_engine(Size { rows, cols })),
            ended: AtomicBool::new(false),
            pty: None,
            keep: None,
            written: Mutex::default(),
            resizes: Mutex::default(),
        })
    }

    /// Output for the terminal (wakes the feed thread like a PTY reader does).
    pub fn feed(&self, bytes: &[u8]) {
        lock(&self.vt).feed(bytes);
        neil_core::activity::output();
    }

    /// Starts the user's `$SHELL` in `dir` on a PTY of `rows` x `cols`. Blocking (the
    /// fork): call it off the loop. Output is read on a task of `rt`.
    pub fn shell(
        rt: &tokio::runtime::Handle,
        for_id: &SessionId,
        dir: &std::path::Path,
        rows: u16,
        cols: u16,
        paste: Option<Vec<u8>>,
    ) -> Result<Arc<Self>, String> {
        Self::shell_in(rt, for_id, dir, (rows, cols), paste, None)
    }

    /// A terminal activity's shell: its history file, scrollback and last folder live in
    /// `keep` (`<data_dir>/terminals/<id>`, [`super::persist`]). The saved scrollback is
    /// shown above the new shell, which starts in the last folder (else `home`). Blocking
    /// (fs, the fork): call it off the loop.
    pub fn activity_shell(
        rt: &tokio::runtime::Handle,
        for_id: &SessionId,
        keep: std::path::PathBuf,
        id: i64,
        home: &std::path::Path,
        size: (u16, u16),
    ) -> Result<Arc<Self>, String> {
        let saved = super::persist::load(&keep);
        let dir = saved.cwd.clone().unwrap_or_else(|| home.to_path_buf());
        // No folder (read-only data dir): a plain shell.
        let opts = super::persist::ensure(&keep)
            .ok()
            .map(|()| (keep, id, saved));
        Self::shell_in(rt, for_id, &dir, size, None, opts)
    }

    fn shell_in(
        rt: &tokio::runtime::Handle,
        for_id: &SessionId,
        dir: &std::path::Path,
        (rows, cols): (u16, u16),
        paste: Option<Vec<u8>>,
        keep: Option<(std::path::PathBuf, i64, super::persist::Saved)>,
    ) -> Result<Arc<Self>, String> {
        let sh = std::env::var("SHELL").ok();
        let mut ms = neil_backend::manual_shell(
            sh.as_deref(),
            std::env::vars(),
            None,
            &for_id.to_string(),
            "",
            false,
        )
        .map_err(|e| format!("the shell did not start: {e}"))?;
        if let Some((k, id, _)) = &keep {
            let names = super::persist::ENV_NAMES;
            ms.line.env.retain(|(n, _)| !names.contains(&n.as_str()));
            (ms.line.env).extend(super::persist::shell_env(&ms.line.program, k, *id));
        }
        let host = neil_backend::PtyHost::new();
        let pty = SessionId::new();
        let spawned = host
            .spawn_command_paste(
                &pty,
                neil_backend::shell_builder(&ms.line, dir),
                neil_backend::PtySize { rows, cols },
                paste,
            )
            .map_err(|e| format!("the shell did not start: {e}"))?;
        let keep = keep.map(|(k, _, saved)| {
            let pre = saved
                .scrollback
                .map(|(t, when)| super::persist::banner(&t, when));
            (k, dir.to_path_buf(), pre)
        });
        Ok(Self::run_kept(
            rt,
            host,
            pty,
            spawned,
            (rows, cols),
            Box::new(|| {}),
            keep,
        ))
    }

    /// Runs `argv` (no shell) with `env` added to Neil's own. No history or log sink is
    /// attached: the output only reaches the terminal grid. `on_exit` runs when the
    /// program's output ends. Blocking (the fork): call it off the loop.
    pub fn command(
        rt: &tokio::runtime::Handle,
        argv: &[String],
        env: &[(String, String)],
        size: (u16, u16),
        on_exit: Box<dyn FnOnce() + Send>,
    ) -> Result<Arc<Self>, String> {
        let prog = argv.first().ok_or("nothing to run")?;
        let cmd = neil_backend::argv_builder(argv, env).ok_or("nothing to run")?;
        let host = neil_backend::PtyHost::new();
        let pty = SessionId::new();
        let (rows, cols) = size;
        let spawned = host
            .spawn_command_paste(&pty, cmd, neil_backend::PtySize { rows, cols }, None)
            .map_err(|e| format!("{prog} did not start: {e}"))?;
        Ok(Self::run(rt, host, pty, spawned, size, on_exit))
    }

    fn run(
        rt: &tokio::runtime::Handle,
        host: neil_backend::PtyHost,
        pty: SessionId,
        spawned: neil_backend::SpawnedSession,
        size: (u16, u16),
        on_exit: Box<dyn FnOnce() + Send>,
    ) -> Arc<Self> {
        Self::run_kept(rt, host, pty, spawned, size, on_exit, None)
    }

    /// [`Self::run`] with a terminal activity's folder, the folder the shell started in and
    /// the restored scrollback to show first.
    fn run_kept(
        rt: &tokio::runtime::Handle,
        host: neil_backend::PtyHost,
        pty: SessionId,
        spawned: neil_backend::SpawnedSession,
        (rows, cols): (u16, u16),
        on_exit: Box<dyn FnOnce() + Send>,
        keep: Option<(std::path::PathBuf, std::path::PathBuf, Option<Vec<u8>>)>,
    ) -> Arc<Self> {
        let mut vt = neil_vt::new_engine(Size { rows, cols });
        let keep = keep.map(|(dir, cwd, pre)| {
            if let Some(b) = pre {
                vt.feed(&b);
            }
            Keep {
                dir,
                osc7: Mutex::new(super::persist::Osc7::at(cwd)),
            }
        });
        let me = Arc::new(Self {
            vt: Mutex::new(vt),
            ended: AtomicBool::new(false),
            pty: Some((host, pty)),
            keep,
            written: Mutex::default(),
            resizes: Mutex::default(),
        });
        let (w, mut out) = (Arc::downgrade(&me), spawned.output);
        rt.spawn(neil_core::task::boxed(async move {
            while let Some(b) = out.recv().await {
                let Some(me) = w.upgrade() else { return };
                if let Some(k) = &me.keep {
                    lock(&k.osc7).feed(&b);
                }
                me.feed(&b);
            }
            if let Some(me) = w.upgrade() {
                // Already ended: `stop` saved it (quit).
                let was = me.ended.swap(true, Ordering::AcqRel);
                neil_core::activity::output();
                if me.keep.is_some() && !was {
                    // Off the runtime's workers: file writes.
                    let _ = tokio::task::spawn_blocking(move || me.save()).await;
                }
            }
            on_exit();
        }));
        me
    }

    /// Writes a terminal activity's scrollback and folder ([`super::persist::save`]).
    /// Blocking: a job thread, or after the loop ended (quit).
    pub fn save(&self) {
        let Some(k) = &self.keep else { return };
        let text = neil_vt::search::tail_text(&**lock(&self.vt), super::persist::LINES);
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let cwd = lock(&k.osc7).cwd.clone();
        // Best effort: a full or read-only disk loses only this copy.
        let _ = super::persist::save(&k.dir, &lines, cwd.as_deref());
    }
}

impl Host for Engine {
    fn frame(&self, back: usize) -> Option<Frame> {
        Some(frame_of(
            &**lock(&self.vt),
            back,
            self.ended.load(Ordering::Acquire),
        ))
    }
    fn generation(&self) -> Option<u64> {
        // `ended` moves the generation too: the pane shows it.
        let g = lock(&self.vt).generation();
        Some(g * 2 + u64::from(self.ended.load(Ordering::Acquire)))
    }
    fn modes(&self) -> neil_vt::InputModes {
        lock(&self.vt).input_modes()
    }
    fn write(&self, bytes: Vec<u8>) {
        match &self.pty {
            Some((h, id)) => {
                let _ = h.write(id, &bytes);
            }
            None => lock(&self.written).extend_from_slice(&bytes),
        }
    }
    fn resize(&self, rows: u16, cols: u16) {
        neil_core::activity::pty_resized();
        lock(&self.vt).resize(Size { rows, cols });
        match &self.pty {
            Some((h, id)) => {
                let _ = h.resize(id, rows, cols);
            }
            None => lock(&self.resizes).push((rows, cols)),
        }
    }
    fn search(&self, query: &str) -> Vec<usize> {
        let (lines, rows) = {
            let vt = lock(&self.vt);
            (vt.history_lines(), usize::from(vt.size().rows))
        };
        neil_vt::search::search_lines(&lines, lines.len().saturating_sub(rows), query)
    }
    fn tail(&self, n: usize) -> String {
        neil_vt::search::tail_text(&**lock(&self.vt), n)
    }
    fn stop(&self) {
        // Quit: a shell that is still running keeps what it shows (an ended one saved it).
        if self.keep.is_some() && !self.ended.swap(true, Ordering::AcqRel) {
            self.save();
        }
        if let Some((h, id)) = &self.pty {
            let _ = h.terminate(id);
        }
    }
}

/// See [`screen_memo`].
pub type ScreenFn = dyn Fn(&SessionId) -> Option<String> + Send + Sync;

/// The live screen text of a session for the stage reducer, read again only when the
/// screen changed (its generation moved). The reducer asks for it while it builds every
/// view (stage, facts, action row): a fresh read each time copied the whole screen several
/// times per key on the loop thread.
pub fn screen_memo(orch: Arc<neil_orchestrator::Orchestrator>) -> Arc<ScreenFn> {
    type Memo = Mutex<Vec<(SessionId, u64, Option<String>)>>;
    let memo: Memo = Mutex::default();
    Arc::new(move |id| {
        let g = orch.screen_generation(id);
        if let Some(g) = g
            && let Some(e) = lock(&memo).iter().find(|e| &e.0 == id && e.1 == g)
        {
            return e.2.clone();
        }
        let text = orch.screen_text(id);
        if let Some(g) = g {
            let mut m = lock(&memo);
            m.retain(|e| &e.0 != id);
            // A handful of sessions are on the stage at once; keep the cache that small.
            if m.len() >= 8 {
                m.remove(0);
            }
            m.push((id.clone(), g, text.clone()));
        }
        text
    })
}
