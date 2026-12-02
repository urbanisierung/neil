//! The wasmtime host: one engine, one worker thread per plugin, bounded queues.
//!
//! Hot paths only ever call [`PluginHost::dispatch`] / [`PluginHost::run_command`],
//! which do a non-blocking `try_send` (a full queue drops the job and counts it).
//! Each call into a plugin runs with a fuel budget and an epoch (wall-clock)
//! deadline; a plugin that traps or overruns `max_failures` times in a row is
//! suspended until restart. Plugin output (notices, inbox items, write requests,
//! log lines) is redacted, cut and rate limited here, then handed to the app as
//! [`Effect`]s. Nothing in this module writes to a session.
use crate::{
    capability::{Capability, CapabilitySet},
    manifest::{CommandDecl, PluginManifest, StepDecl},
    registry::InstalledPlugin,
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    hash::{Hash, Hasher},
    path::Path,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc as tmpsc, oneshot};
use wasmtime::{
    Config, Engine, Store, StoreLimits, StoreLimitsBuilder,
    component::{Component, HasSelf, Linker, ResourceTable},
};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

mod bindings {
    wasmtime::component::bindgen!({ path: "wit", world: "plugin" });
}
use bindings::{
    Plugin,
    neil::plugin::{host as wit_host, types as wit},
};

/// One epoch tick; budgets are counted in these.
const TICK: Duration = Duration::from_millis(1);
const TITLE_MAX: usize = 140;
const BODY_MAX: usize = 1000;
const LOG_MAX: usize = 512;
/// A `run-step` answer (chars); it becomes workflow step outputs.
pub const STEP_MAX: usize = 64 * 1024;
/// Table slots per table (initial size included). Rust-built components use well
/// under a hundred; the cap stops one `table.grow` from committing gigabytes.
pub const TABLE_ELEMENTS: usize = 10_000;

pub type RedactFn = dyn Fn(&str) -> String + Send + Sync;

#[derive(Clone)]
pub struct HostConfig {
    /// Wall-clock budget of one `on-event` call.
    pub event_budget: Duration,
    /// Wall-clock budget of one `on-command` / `run-step` call.
    pub call_budget: Duration,
    /// Fuel (roughly: wasm instructions) of one `on-event` call.
    pub event_fuel: u64,
    /// Fuel of one `on-command` / `run-step` call.
    pub call_fuel: u64,
    /// Linear memory cap per plugin, bytes.
    pub memory_limit: usize,
    /// Jobs queued per plugin before new ones are dropped.
    pub queue: usize,
    /// Traps / overruns in a row before a plugin is suspended.
    pub max_failures: u32,
    /// Applied to every string a plugin hands back.
    pub redact: Arc<RedactFn>,
    /// Precompiled code cache (`.cwasm` next to the component). Off = compile each start.
    pub cache: bool,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            event_budget: Duration::from_millis(20),
            call_budget: Duration::from_secs(2),
            event_fuel: 50_000_000,
            call_fuel: 2_000_000_000,
            memory_limit: 64 << 20,
            queue: 256,
            max_failures: 3,
            redact: Arc::new(|s: &str| s.to_string()),
            cache: true,
        }
    }
}

/// An event as plugins see it (data already redacted by the orchestrator).
#[derive(Clone, Debug, PartialEq)]
pub struct PluginEvent {
    pub session_id: String,
    pub kind: String,
    pub data_json: String,
    pub ts_unix: i64,
}

/// One row of the fleet snapshot (capability `read-fleet`).
#[derive(Clone, Debug, PartialEq)]
pub struct FleetEntry {
    pub id: String,
    pub title: String,
    pub repo: Option<String>,
    pub status: String,
    pub state: String,
    pub light: String,
}

/// What a plugin asked the app to do. The app decides; nothing here is applied yet.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Notify {
        plugin: String,
        title: String,
        body: String,
    },
    Inbox {
        plugin: String,
        session: Option<String>,
        title: String,
        body: String,
    },
    /// Must go through the guarded write path (shape allowlist, gate, fresh guard).
    WriteRequest {
        plugin: String,
        shape: String,
        session: String,
        args_json: String,
    },
    Log {
        plugin: String,
        msg: String,
    },
    /// A call failed (trap, budget, or the plugin returned an error).
    Failed {
        plugin: String,
        call: String,
        error: String,
    },
    /// Too many failures in a row; the plugin gets no more calls until restart.
    Suspended {
        plugin: String,
    },
}

#[derive(Debug, Default)]
pub struct Stats {
    pub calls: AtomicU64,
    pub dropped: AtomicU64,
    pub failures: AtomicU64,
    pub busy_ns: AtomicU64,
    pub suspended: AtomicBool,
}

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("plugin {0:?}: component changed since it was granted")]
    Tampered(String),
    #[error("plugin {0:?}: {1}")]
    Load(String, String),
    #[error("no plugin {0:?} with that command")]
    NoCommand(String),
    #[error("plugin {0:?} is busy (queue full) or suspended")]
    Busy(String),
}

type StepReply = oneshot::Sender<Result<String, String>>;

enum Job {
    Event(Arc<PluginEvent>),
    Command {
        command: String,
        session: Option<String>,
    },
    Step {
        kind: String,
        input: String,
        reply: StepReply,
    },
}

type Fleet = Arc<RwLock<Arc<Vec<FleetEntry>>>>;

struct Handle {
    manifest: PluginManifest,
    granted: CapabilitySet,
    tx: Option<SyncSender<Job>>,
    stats: Arc<Stats>,
    thread: Option<JoinHandle<()>>,
}

impl Handle {
    fn has(&self, c: Capability) -> bool {
        self.granted.contains(&c)
    }
    fn send(&self, job: Job) -> bool {
        if self.stats.suspended.load(Ordering::Relaxed) {
            return false;
        }
        let Some(tx) = &self.tx else { return false };
        match tx.try_send(job) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                self.stats.dropped.fetch_add(1, Ordering::Relaxed);
                false
            }
        }
    }
}

pub struct PluginHost {
    plugins: Vec<Handle>,
    fleet: Fleet,
    stop: Arc<AtomicBool>,
    ticker: Option<JoinHandle<()>>,
}

/// Builds the engine every plugin shares: fuel and epoch interruption on.
pub fn engine() -> wasmtime::Result<Engine> {
    let mut c = Config::new();
    c.wasm_component_model(true)
        .consume_fuel(true)
        .epoch_interruption(true);
    Engine::new(&c)
}

fn engine_hash(e: &Engine) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    e.precompile_compatibility_hash().hash(&mut h);
    h.finish()
}

/// Owner / permission checks for the compiled-code cache. Deserializing a `.cwasm`
/// runs native code, so a cache file is only trusted when nobody but the current user
/// can have written it: the directory and the file are owned by the user and not
/// group/world-writable, and the file is not a symlink.
#[cfg(unix)]
mod cache_fs {
    use std::{
        fs,
        io::{Read, Write},
        os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
        path::Path,
    };

    fn euid() -> u32 {
        // SAFETY: `geteuid` has no preconditions and cannot fail.
        #[allow(unsafe_code)]
        unsafe {
            libc::geteuid()
        }
    }

    fn private(m: &fs::Metadata) -> bool {
        m.uid() == euid() && m.mode() & 0o022 == 0
    }

    /// The directory is ours (tightened to 0700 if it is ours but looser).
    pub fn dir_ok(dir: &Path) -> bool {
        let Ok(m) = fs::symlink_metadata(dir) else {
            return false;
        };
        if !m.is_dir() || m.uid() != euid() {
            return false;
        }
        if m.mode() & 0o077 != 0 {
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        }
        fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && private(&m))
    }

    /// Reads a cache file only if it is a regular file (never through a symlink),
    /// owned by the user and not group/world-writable.
    pub fn read(p: &Path) -> Option<Vec<u8>> {
        let mut f = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(p)
            .ok()?;
        let m = f.metadata().ok()?;
        if !m.is_file() || !private(&m) {
            return None;
        }
        let mut v = Vec::with_capacity(m.len() as usize);
        f.read_to_end(&mut v).ok()?;
        Some(v)
    }

    /// Creates `p` afresh, mode 0600.
    pub fn write(p: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let _ = fs::remove_file(p);
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(p)?
            .write_all(bytes)
    }
}

#[cfg(not(unix))]
mod cache_fs {
    use std::{fs, path::Path};
    pub fn dir_ok(dir: &Path) -> bool {
        fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir())
    }
    pub fn read(p: &Path) -> Option<Vec<u8>> {
        let m = fs::symlink_metadata(p).ok()?;
        if !m.is_file() {
            return None;
        }
        fs::read(p).ok()
    }
    pub fn write(p: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let _ = fs::remove_file(p);
        fs::write(p, bytes)
    }
}

/// Loads a component, using `<dir>/plugin.cwasm` when its key matches (component
/// sha256, engine hash, cwasm sha256), else compiling and refreshing the cache.
/// `expect_sha` is the granted sha256: anything else fails closed. The cache is
/// used (read or written) only when the directory and the cache files are private
/// to the current user (see `cache_fs`); otherwise the component is compiled.
pub fn load_component(
    engine: &Engine,
    dir: &Path,
    expect_sha: &str,
    cache: bool,
) -> Result<Component, String> {
    let wasm = fs::read(dir.join("plugin.wasm")).map_err(|e| e.to_string())?;
    let sha = hex::encode(Sha256::digest(&wasm));
    if sha != expect_sha {
        return Err("tampered".into());
    }
    let cache = cache && cache_fs::dir_ok(dir);
    let (cwasm_p, key_p) = (dir.join("plugin.cwasm"), dir.join("plugin.cwasm.key"));
    let key_prefix = format!("{sha}:{:016x}:", engine_hash(engine));
    if cache
        && let (Some(key), Some(bytes)) = (cache_fs::read(&key_p), cache_fs::read(&cwasm_p))
        && key == format!("{key_prefix}{}", hex::encode(Sha256::digest(&bytes))).as_bytes()
    {
        // SAFETY: the bytes are exactly what `precompile_component` wrote for this
        // engine configuration and this granted component: the key binds the
        // component sha256, the engine's compatibility hash and the cwasm's own
        // sha256, and both files (and their directory) are owned by the current user,
        // not group/world-writable and not symlinks, so no other user can have
        // planted them.
        #[allow(unsafe_code)]
        if let Ok(c) = unsafe { Component::deserialize(engine, &bytes) } {
            return Ok(c);
        }
    }
    if !cache {
        return Component::new(engine, &wasm).map_err(|e| e.to_string());
    }
    let bytes = engine
        .precompile_component(&wasm)
        .map_err(|e| e.to_string())?;
    let key = format!("{key_prefix}{}", hex::encode(Sha256::digest(&bytes)));
    let tmp = dir.join("plugin.cwasm.tmp");
    let _ = fs::remove_file(&key_p);
    if cache_fs::write(&tmp, &bytes).is_ok() && fs::rename(&tmp, &cwasm_p).is_ok() {
        let _ = cache_fs::write(&key_p, key.as_bytes());
    }
    Component::new(engine, &wasm).map_err(|e| e.to_string())
}

/// The store limits every plugin instance runs under: one linear memory of at most
/// `memory_limit` bytes, a few tables of at most [`TABLE_ELEMENTS`] slots, a few
/// core instances; a refused grow traps (instead of returning -1 to the guest).
pub fn store_limits(memory_limit: usize) -> StoreLimits {
    StoreLimitsBuilder::new()
        .memory_size(memory_limit)
        .memories(1)
        .table_elements(TABLE_ELEMENTS)
        .tables(4)
        .instances(4)
        .trap_on_grow_failure(true)
        .build()
}

struct Rate {
    window: Instant,
    counts: HashMap<&'static str, u32>,
}

impl Rate {
    fn allow(&mut self, what: &'static str, per_min: u32) -> bool {
        if self.window.elapsed() >= Duration::from_secs(60) {
            self.window = Instant::now();
            self.counts.clear();
        }
        let n = self.counts.entry(what).or_default();
        *n += 1;
        *n <= per_min
    }
}

struct State {
    plugin: String,
    granted: CapabilitySet,
    wasi: WasiCtx,
    table: ResourceTable,
    limits: StoreLimits,
    effects: tmpsc::Sender<Effect>,
    fleet: Fleet,
    redact: Arc<RedactFn>,
    rate: Rate,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// Drops control characters (terminal escapes, NUL, …) but keeps `\n` and `\t`.
fn strip_controls(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect()
}

/// What every string a plugin hands back goes through: control characters dropped
/// (first, so they cannot split a secret past the redactor), redacted, cut.
pub fn clean_text(redact: &RedactFn, s: &str, max: usize) -> String {
    cut(&redact(&strip_controls(s)), max)
}

fn cut(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

impl State {
    fn gate(
        &mut self,
        cap: Capability,
        what: &'static str,
        per_min: u32,
    ) -> Result<(), wit::HostError> {
        if !self.granted.contains(&cap) {
            return Err(wit::HostError::Denied);
        }
        if !self.rate.allow(what, per_min) {
            return Err(wit::HostError::RateLimited);
        }
        Ok(())
    }
    fn clean(&self, s: &str, max: usize) -> String {
        clean_text(&*self.redact, s, max)
    }
    fn emit(&self, e: Effect) {
        let _ = self.effects.try_send(e);
    }
}

impl wit::Host for State {}

impl wit_host::Host for State {
    fn fleet(&mut self) -> Result<Vec<wit::SessionSummary>, wit::HostError> {
        self.gate(Capability::ReadFleet, "fleet", 600)?;
        let snap = self.fleet.read().map(|g| g.clone()).unwrap_or_default();
        Ok(snap
            .iter()
            .map(|f| wit::SessionSummary {
                id: f.id.clone(),
                title: f.title.clone(),
                repo: f.repo.clone(),
                status: f.status.clone(),
                state: f.state.clone(),
                light: f.light.clone(),
            })
            .collect())
    }

    fn notify(&mut self, title: String, body: String) -> Result<(), wit::HostError> {
        if title.trim().is_empty() {
            return Err(wit::HostError::Invalid);
        }
        self.gate(Capability::Notify, "notify", 10)?;
        self.emit(Effect::Notify {
            plugin: self.plugin.clone(),
            title: self.clean(&title, TITLE_MAX),
            body: self.clean(&body, BODY_MAX),
        });
        Ok(())
    }

    fn add_inbox_item(
        &mut self,
        session_id: Option<String>,
        title: String,
        body: String,
    ) -> Result<(), wit::HostError> {
        if title.trim().is_empty() || session_id.as_ref().is_some_and(|s| s.len() > 64) {
            return Err(wit::HostError::Invalid);
        }
        self.gate(Capability::Inbox, "inbox", 30)?;
        self.emit(Effect::Inbox {
            plugin: self.plugin.clone(),
            session: session_id,
            title: self.clean(&title, TITLE_MAX),
            body: self.clean(&body, BODY_MAX),
        });
        Ok(())
    }

    fn request_write(
        &mut self,
        shape: String,
        session_id: String,
        args_json: String,
    ) -> Result<(), wit::HostError> {
        let ok_ident = |s: &str| crate::manifest::valid_ident(s);
        if !ok_ident(&shape)
            || session_id.is_empty()
            || session_id.len() > 64
            || args_json.len() > 4096
            || serde_json::from_str::<serde_json::Value>(&args_json).is_err()
        {
            return Err(wit::HostError::Invalid);
        }
        self.gate(Capability::RequestWrite, "write", 5)?;
        self.emit(Effect::WriteRequest {
            plugin: self.plugin.clone(),
            shape,
            session: session_id,
            args_json: (self.redact)(&args_json),
        });
        Ok(())
    }

    fn log(&mut self, msg: String) {
        if self.rate.allow("log", 60) {
            self.emit(Effect::Log {
                plugin: self.plugin.clone(),
                msg: self.clean(&msg, LOG_MAX),
            });
        }
    }
}

struct Worker {
    engine: Engine,
    component: Component,
    linker: Linker<State>,
    cfg: HostConfig,
    plugin: String,
    granted: CapabilitySet,
    effects: tmpsc::Sender<Effect>,
    fleet: Fleet,
    stats: Arc<Stats>,
    live: Option<(Store<State>, Plugin)>,
}

impl Worker {
    fn instantiate(&self) -> wasmtime::Result<(Store<State>, Plugin)> {
        let wasi = WasiCtx::builder()
            .allow_tcp(false)
            .allow_udp(false)
            .allow_ip_name_lookup(false)
            .build();
        let state = State {
            plugin: self.plugin.clone(),
            granted: self.granted.clone(),
            wasi,
            table: ResourceTable::new(),
            limits: store_limits(self.cfg.memory_limit),
            effects: self.effects.clone(),
            fleet: self.fleet.clone(),
            redact: self.cfg.redact.clone(),
            rate: Rate {
                window: Instant::now(),
                counts: HashMap::new(),
            },
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|s| &mut s.limits);
        store.set_fuel(self.cfg.call_fuel)?;
        store.set_epoch_deadline(ticks(self.cfg.call_budget));
        let p = Plugin::instantiate(&mut store, &self.component, &self.linker)?;
        Ok((store, p))
    }

    /// Runs one job; returns false once the plugin is suspended.
    fn run(&mut self, job: Job) -> bool {
        if self.live.is_none() {
            match self.instantiate() {
                Ok(l) => self.live = Some(l),
                Err(e) => return self.failed("instantiate", e.to_string()),
            }
        }
        let Some((store, p)) = self.live.as_mut() else {
            return false;
        };
        let (fuel, budget) = match job {
            Job::Event(_) => (self.cfg.event_fuel, self.cfg.event_budget),
            _ => (self.cfg.call_fuel, self.cfg.call_budget),
        };
        if store.set_fuel(fuel).is_err() {
            return self.failed("fuel", "cannot set fuel".into());
        }
        store.set_epoch_deadline(ticks(budget));
        let t = Instant::now();
        let (call, r): (&str, wasmtime::Result<Result<(), String>>) = match job {
            Job::Event(ev) => {
                let e = wit::Event {
                    session_id: ev.session_id.clone(),
                    kind: ev.kind.clone(),
                    data_json: ev.data_json.clone(),
                    ts_unix: ev.ts_unix,
                };
                ("on-event", p.call_on_event(&mut *store, &e))
            }
            Job::Command { command, session } => {
                let ctx = wit::CommandContext {
                    command,
                    session_id: session,
                };
                ("on-command", p.call_on_command(&mut *store, &ctx))
            }
            Job::Step { kind, input, reply } => {
                let r = p.call_run_step(&mut *store, &kind, &input);
                let (out, res) = match r {
                    Ok(Ok(s)) => (Ok(clean_text(&*self.cfg.redact, &s, STEP_MAX)), Ok(Ok(()))),
                    Ok(Err(e)) => (Err(clean_text(&*self.cfg.redact, &e, LOG_MAX)), Ok(Err(e))),
                    Err(e) => (Err("plugin failed".into()), Err(e)),
                };
                let _ = reply.send(out);
                ("run-step", res)
            }
        };
        self.stats
            .busy_ns
            .fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        self.stats.calls.fetch_add(1, Ordering::Relaxed);
        match r {
            Ok(Ok(())) => {
                self.stats.failures.store(0, Ordering::Relaxed);
                true
            }
            Ok(Err(msg)) => {
                let _ = self.effects.try_send(Effect::Failed {
                    plugin: self.plugin.clone(),
                    call: call.into(),
                    error: clean_text(&*self.cfg.redact, &msg, LOG_MAX),
                });
                true
            }
            Err(e) => {
                // A trap leaves the instance in an unknown state: start fresh next time.
                self.live = None;
                self.failed(call, format!("{e:#}"))
            }
        }
    }

    fn failed(&mut self, call: &str, error: String) -> bool {
        let n = self.stats.failures.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.effects.try_send(Effect::Failed {
            plugin: self.plugin.clone(),
            call: call.into(),
            error: clean_text(&*self.cfg.redact, &error, LOG_MAX),
        });
        if n >= u64::from(self.cfg.max_failures) {
            self.stats.suspended.store(true, Ordering::Relaxed);
            let _ = self.effects.try_send(Effect::Suspended {
                plugin: self.plugin.clone(),
            });
            return false;
        }
        true
    }
}

fn ticks(d: Duration) -> u64 {
    (d.as_millis() as u64 / TICK.as_millis() as u64).max(1)
}

impl PluginHost {
    /// Loads every plugin (compile or cache hit) and starts one worker thread each.
    /// Returns the host, the effect stream and the plugins that failed to load.
    pub fn start(
        plugins: Vec<InstalledPlugin>,
        cfg: HostConfig,
    ) -> (Self, tmpsc::Receiver<Effect>, Vec<HostError>) {
        let (etx, erx) = tmpsc::channel(1024);
        let fleet: Fleet = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let mut errs = vec![];
        let mut handles = vec![];
        let engine = match engine() {
            Ok(e) => e,
            Err(e) => {
                let errs = plugins
                    .iter()
                    .map(|p| HostError::Load(p.manifest.name.clone(), e.to_string()))
                    .collect();
                return (
                    Self {
                        plugins: vec![],
                        fleet,
                        stop,
                        ticker: None,
                    },
                    erx,
                    errs,
                );
            }
        };
        // The epoch ticker runs before any plugin code does (instantiation can run a
        // component's start function), so every call into a plugin has a wall-clock
        // deadline. It is stopped again below if no plugin loads.
        let ticker = (!plugins.is_empty()).then(|| {
            let (engine, stop) = (engine.clone(), stop.clone());
            std::thread::Builder::new()
                .name("plugin-epoch".into())
                .spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(TICK);
                        engine.increment_epoch();
                    }
                })
                .ok()
        });
        let mut ticker = ticker.flatten();
        let mut linker = Linker::<State>::new(&engine);
        let linked = wasmtime_wasi::p2::add_to_linker_sync(&mut linker)
            .and_then(|_| Plugin::add_to_linker::<State, HasSelf<State>>(&mut linker, |s| s));
        if let Err(e) = linked {
            errs.extend(
                plugins
                    .iter()
                    .map(|p| HostError::Load(p.manifest.name.clone(), e.to_string())),
            );
        } else {
            for p in plugins {
                let name = p.manifest.name.clone();
                let component = match load_component(&engine, &p.dir, &p.sha256, cfg.cache) {
                    Ok(c) => c,
                    Err(e) if e == "tampered" => {
                        errs.push(HostError::Tampered(name));
                        continue;
                    }
                    Err(e) => {
                        errs.push(HostError::Load(name, e));
                        continue;
                    }
                };
                let stats = Arc::new(Stats::default());
                let (tx, rx) = mpsc::sync_channel::<Job>(cfg.queue.max(1));
                let mut w = Worker {
                    engine: engine.clone(),
                    component,
                    linker: linker.clone(),
                    cfg: cfg.clone(),
                    plugin: name.clone(),
                    granted: p.granted.clone(),
                    effects: etx.clone(),
                    fleet: fleet.clone(),
                    stats: stats.clone(),
                    live: None,
                };
                let thread = std::thread::Builder::new()
                    .name(format!("plugin-{name}"))
                    .spawn(move || {
                        // Instantiate up front so the first event does not pay for it;
                        // on the plugin's own thread (under fuel and the epoch
                        // deadline), never on the caller's.
                        if let Ok(l) = w.instantiate() {
                            w.live = Some(l);
                        }
                        while let Ok(job) = rx.recv() {
                            if !w.run(job) {
                                break;
                            }
                        }
                    });
                match thread {
                    Ok(t) => handles.push(Handle {
                        manifest: p.manifest,
                        granted: p.granted,
                        tx: Some(tx),
                        stats,
                        thread: Some(t),
                    }),
                    Err(e) => errs.push(HostError::Load(name, e.to_string())),
                }
            }
        }
        if handles.is_empty() {
            stop.store(true, Ordering::Relaxed);
            if let Some(t) = ticker.take() {
                let _ = t.join();
            }
        }
        (
            Self {
                plugins: handles,
                fleet,
                stop,
                ticker,
            },
            erx,
            errs,
        )
    }

    /// Whether any plugin would receive an event of this kind (cheap; call it before
    /// building a [`PluginEvent`]).
    pub fn wants(&self, kind: &str) -> bool {
        self.plugins
            .iter()
            .any(|h| h.has(Capability::Events) && h.manifest.wants_event(kind))
    }

    /// Whether any plugin may read the fleet (so the app keeps a snapshot fresh).
    pub fn wants_fleet(&self) -> bool {
        self.plugins.iter().any(|h| h.has(Capability::ReadFleet))
    }

    /// Queues an event for every plugin that asked for its kind. Never blocks.
    pub fn dispatch(&self, ev: Arc<PluginEvent>) {
        for h in &self.plugins {
            if h.has(Capability::Events) && h.manifest.wants_event(&ev.kind) {
                h.send(Job::Event(ev.clone()));
            }
        }
    }

    /// Queues a palette command. Never blocks.
    pub fn run_command(
        &self,
        plugin: &str,
        command: &str,
        session: Option<String>,
    ) -> Result<(), HostError> {
        let h = self
            .plugins
            .iter()
            .find(|h| {
                h.manifest.name == plugin
                    && h.has(Capability::Palette)
                    && h.manifest.commands.iter().any(|c| c.id == command)
            })
            .ok_or_else(|| HostError::NoCommand(format!("{plugin}/{command}")))?;
        if h.send(Job::Command {
            command: command.into(),
            session,
        }) {
            Ok(())
        } else {
            Err(HostError::Busy(plugin.into()))
        }
    }

    /// Runs a workflow step on the first plugin that provides `kind`. The answer
    /// arrives on the returned channel (redacted); never blocks the caller.
    pub fn run_step(
        &self,
        kind: &str,
        input: &str,
    ) -> Result<oneshot::Receiver<Result<String, String>>, HostError> {
        let h = self
            .plugins
            .iter()
            .find(|h| {
                h.has(Capability::WorkflowSteps) && h.manifest.steps.iter().any(|s| s.kind == kind)
            })
            .ok_or_else(|| HostError::NoCommand(kind.into()))?;
        let (tx, rx) = oneshot::channel();
        if h.send(Job::Step {
            kind: kind.into(),
            input: input.into(),
            reply: tx,
        }) {
            Ok(rx)
        } else {
            Err(HostError::Busy(h.manifest.name.clone()))
        }
    }

    /// Palette commands of plugins granted `palette`: (plugin, command).
    pub fn commands(&self) -> Vec<(String, CommandDecl)> {
        self.plugins
            .iter()
            .filter(|h| h.has(Capability::Palette))
            .flat_map(|h| {
                h.manifest
                    .commands
                    .iter()
                    .map(|c| (h.manifest.name.clone(), c.clone()))
            })
            .collect()
    }

    /// Workflow step kinds of plugins granted `workflow-steps`: (plugin, step).
    pub fn step_kinds(&self) -> Vec<(String, StepDecl)> {
        self.plugins
            .iter()
            .filter(|h| h.has(Capability::WorkflowSteps))
            .flat_map(|h| {
                h.manifest
                    .steps
                    .iter()
                    .map(|s| (h.manifest.name.clone(), s.clone()))
            })
            .collect()
    }

    /// Replaces the fleet snapshot plugins read (a pointer swap).
    pub fn set_fleet(&self, fleet: Vec<FleetEntry>) {
        if let Ok(mut g) = self.fleet.write() {
            *g = Arc::new(fleet);
        }
    }

    /// Names of the running plugins with their counters.
    pub fn stats(&self) -> Vec<(String, Arc<Stats>)> {
        self.plugins
            .iter()
            .map(|h| (h.manifest.name.clone(), h.stats.clone()))
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }
}

impl Drop for PluginHost {
    fn drop(&mut self) {
        // Closing the queues ends each worker after its current job; the epoch ticker
        // keeps running until then so a stuck call still hits its deadline.
        for h in &mut self.plugins {
            h.tx.take();
        }
        for h in &mut self.plugins {
            if let Some(t) = h.thread.take() {
                let _ = t.join();
            }
        }
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.ticker.take() {
            let _ = t.join();
        }
    }
}
