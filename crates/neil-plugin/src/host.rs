//! The wasmtime host: one engine, one worker thread per plugin, bounded queues.
//!
//! Hot paths only ever call [`PluginHost::dispatch`] / [`PluginHost::run_command`],
//! which do a non-blocking `try_send` (a full queue drops the job and counts it).
//! Each call into a plugin runs with a fuel budget and an epoch (wall-clock)
//! deadline; a plugin that traps or overruns `max_failures` times in a row is
//! suspended until restart. Plugin output (notices, inbox items, write requests,
//! log lines) is redacted, cut and rate limited here, then handed to the app as
//! [`Effect`]s. Nothing in this module writes to a session.
//!
//! Never block: every call into a plugin has fuel and an epoch deadline; the plugin's
//! HTTP goes through the [`Broker`] (time limits, bounded wait, helper thread); an
//! abandoned or hung plugin thread cannot hold up [`Drop`] for more than a few seconds.
use crate::{
    broker::{Broker, BrokerError, BrokerPolicy, CallBudget, HttpReq, SecretStore, Transport},
    capability::{Capability, CapabilitySet},
    kv::{KvError, KvStore},
    manifest::{ActionDecl, CommandDecl, EmitDecl, PluginManifest, StepDecl},
    registry::InstalledPlugin,
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    hash::{Hash, Hasher},
    path::Path,
    sync::{
        Arc, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread::{JoinHandle, Thread},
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

/// API v2 (`wit-v2/`): same exports plus `poll` / `on-action`, and the http, kv and
/// emit-event imports.
mod bindings2 {
    wasmtime::component::bindgen!({ path: "wit-v2", world: "plugin" });
}
use bindings2::{
    Plugin as PluginV2,
    neil::plugin::{host as wit2_host, types as wit2},
};

/// API v2 with capability `activities` (`wit-v2/`, world `plugin-activities`): the same
/// imports (shared with [`bindings2`]) plus the `list-items` export. A component built for
/// it is also a `plugin` component, so the other calls go through [`PluginV2`].
mod bindings3 {
    wasmtime::component::bindgen!({
        path: "wit-v2",
        world: "plugin-activities",
        with: {
            "neil:plugin/types": super::bindings2::neil::plugin::types,
            "neil:plugin/host": super::bindings2::neil::plugin::host,
        },
    });
}
use bindings3::PluginActivities;

/// Items one `list-items` keeps.
pub const LIST_MAX: usize = 50;
/// An item's id (chars).
const ITEM_ID_MAX: usize = 128;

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
    /// Wall-clock budget of one `poll` / `on-action` call (they may use `http`).
    pub poll_budget: Duration,
    /// Shortest time between two polls of one plugin (the scheduler's `every_secs` is
    /// the normal pace; this is the host's own floor).
    pub min_poll_interval: Duration,
    /// Where `[[secret]]` values come from (the keychain). `None`: secrets are unset.
    pub secrets: Option<Arc<dyn SecretStore>>,
    /// The HTTP transport. `None`: the real HTTPS transport (see `use_system_proxy`).
    pub transport: Option<Arc<dyn Transport>>,
    /// Honour the system proxy for plugin HTTP. Off by default: a proxy resolves names
    /// itself, which would bypass the private-address check.
    pub use_system_proxy: bool,
    /// Network limits (timeouts, sizes, request counts).
    pub broker: BrokerPolicy,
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
            poll_budget: Duration::from_secs(30),
            min_poll_interval: Duration::from_secs(60),
            secrets: None,
            transport: None,
            use_system_proxy: false,
            broker: BrokerPolicy::default(),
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
    #[error("plugin {0:?} was polled too soon")]
    TooSoon(String),
    #[error("plugin {0:?} has no such poll or action")]
    NotV2(String),
    #[error("plugin {0:?} lists no items of that kind (capability `activities`)")]
    NoItems(String),
    #[error(
        "plugin {0:?} is not granted `request-write`: this action writes (see `neil plugin show`)"
    )]
    NoWrite(String),
}

pub use crate::PollOut;

type StepReply = oneshot::Sender<Result<String, String>>;

type ListReply = oneshot::Sender<Result<Vec<crate::PluginItem>, String>>;

enum Job {
    List {
        kind: String,
        query: String,
        reply: ListReply,
    },
    Poll {
        cursor: Option<String>,
        reply: oneshot::Sender<Result<PollOut, String>>,
    },
    Action {
        action: String,
        args: String,
        reply: StepReply,
    },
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
    last_poll: std::sync::Mutex<Option<Instant>>,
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
    min_poll_interval: Duration,
    plugins: Vec<Handle>,
    fleet: Fleet,
    stop: Arc<AtomicBool>,
    /// Set first thing in `Drop`: pending HTTP waits give up, the ticker starts its
    /// grace period.
    shutdown: Arc<AtomicBool>,
    ticker: Option<JoinHandle<()>>,
    gate: Arc<EpochGate>,
}

/// Counts calls into plugins that are running now. The epoch ticker advances the epoch
/// only while one runs and parks otherwise, so a loaded but idle plugin costs no wakeups
/// (it ticked every [`TICK`], 1000 wakeups/s, before). A deadline is set at the start of
/// each call, relative to the epoch then, so a stopped epoch between calls changes no
/// budget.
#[derive(Default)]
struct EpochGate {
    busy: AtomicUsize,
    ticker: OnceLock<Thread>,
}

impl EpochGate {
    fn enter(self: &Arc<Self>) -> GateGuard {
        if self.busy.fetch_add(1, Ordering::SeqCst) == 0 {
            self.wake();
        }
        GateGuard(self.clone())
    }
    fn idle(&self) -> bool {
        self.busy.load(Ordering::SeqCst) == 0
    }
    fn wake(&self) {
        if let Some(t) = self.ticker.get() {
            t.unpark();
        }
    }
}

/// Leaves the gate on drop (also on a panic in the call).
struct GateGuard(Arc<EpochGate>);
impl Drop for GateGuard {
    fn drop(&mut self) {
        self.0.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

/// How long `Drop` waits for one plugin thread before it lets go of it.
const JOIN_GRACE: Duration = Duration::from_secs(3);

/// Builds the engine every plugin shares: fuel and epoch interruption on.
pub fn engine() -> wasmtime::Result<Engine> {
    let mut c = Config::new();
    c.wasm_component_model(true)
        .consume_fuel(true)
        .epoch_interruption(true);
    Engine::new(&c)
}

/// Identifies the compiled-code format this build can load. It must be computable
/// without a compiler (a runtime-only build has none), so it names the wasmtime major
/// version, OS and architecture; `Component::deserialize` itself rejects anything
/// compiled with other settings.
fn engine_hash(_e: &Engine) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ("wasmtime-51", std::env::consts::OS, std::env::consts::ARCH).hash(&mut h);
    h.finish()
}

/// Owner / permission checks for the compiled-code cache. Deserializing a `.cwasm`
/// runs native code, so a cache file is only trusted when nobody but the current user
/// can have written it: the directory and the file are owned by the user and not
/// group/world-writable, and the file is not a symlink.
#[cfg(unix)]
mod cache_fs {
    #[cfg(feature = "compile")]
    use std::io::Write;
    use std::{
        fs,
        io::Read,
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
    #[cfg(feature = "compile")]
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

/// Without Unix owner/mode checks no cache file can be shown to be the user's own, so
/// the cache is never read or written: the component is compiled from the verified wasm.
#[cfg(not(unix))]
mod cache_fs {
    use std::path::Path;
    pub fn dir_ok(_dir: &Path) -> bool {
        false
    }
    pub fn read(_p: &Path) -> Option<Vec<u8>> {
        None
    }
    #[cfg(feature = "compile")]
    pub fn write(_p: &Path, _bytes: &[u8]) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// Compiles a component (cranelift). Without the `compile` feature there is no
/// compiler in this binary: the component must have been precompiled by
/// `neil-plugin-compile`.
#[cfg(feature = "compile")]
fn compile_component(engine: &Engine, wasm: &[u8], _dir: &Path) -> Result<Component, String> {
    Component::new(engine, wasm).map_err(|e| e.to_string())
}

#[cfg(not(feature = "compile"))]
fn compile_component(_engine: &Engine, _wasm: &[u8], dir: &Path) -> Result<Component, String> {
    Err(raw_wasm_error(dir))
}

/// The error for a plugin that has only a raw `plugin.wasm` (no usable `plugin.cwasm`):
/// the runtime loads precompiled `.cwasm` only, so it names the helper and the command.
pub fn raw_wasm_error(dir: &Path) -> String {
    let name = dir
        .file_name()
        .map_or_else(|| "<name>".into(), |n| n.to_string_lossy().into_owned());
    let root = dir
        .parent()
        .map_or_else(|| "<plugins dir>".into(), |p| p.display().to_string());
    format!(
        "plugin.wasm in {} is a raw WebAssembly component; this neil loads only precompiled \
         `plugin.cwasm` (no compiler at run time). Run `neil-plugin-compile {root} {name}` \
         to produce plugin.cwasm, then restart neil",
        dir.display()
    )
}

/// The cache files of a plugin directory: (`plugin.cwasm`, `plugin.cwasm.key`).
fn cache_paths(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    (dir.join("plugin.cwasm"), dir.join("plugin.cwasm.key"))
}

/// Reads a trusted `.cwasm` (key matches, files private to the user) if there is one.
fn load_cached(engine: &Engine, dir: &Path, key_prefix: &str) -> Option<Component> {
    let (cwasm_p, key_p) = cache_paths(dir);
    let (key, bytes) = (cache_fs::read(&key_p)?, cache_fs::read(&cwasm_p)?);
    if key != format!("{key_prefix}{}", hex::encode(Sha256::digest(&bytes))).as_bytes() {
        return None;
    }
    // SAFETY: the bytes are exactly what `precompile_component` wrote for this
    // engine configuration and this granted component: the key binds the
    // component sha256, the engine's compatibility hash and the cwasm's own
    // sha256, and both files (and their directory) are owned by the current user,
    // not group/world-writable and not symlinks, so no other user can have
    // planted them.
    #[allow(unsafe_code)]
    unsafe { Component::deserialize(engine, &bytes) }.ok()
}

/// Loads a component, using `<dir>/plugin.cwasm` when its key matches (component
/// sha256, engine hash, cwasm sha256), else compiling (only with the `compile`
/// feature) and refreshing the cache. `expect_sha` is the granted sha256: anything else
/// fails closed. The cache is used (read or written) only when the directory and the
/// cache files are private to the current user (see `cache_fs`); otherwise the component
/// is compiled, or, in a build without a compiler, refused.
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
    let key_prefix = format!("{sha}:{:016x}:", engine_hash(engine));
    // A build without a compiler can only ever run cached code, so it always tries it.
    let use_cache = (cache || !cfg!(feature = "compile")) && cache_fs::dir_ok(dir);
    if use_cache && let Some(c) = load_cached(engine, dir, &key_prefix) {
        return Ok(c);
    }
    if !use_cache || !cfg!(feature = "compile") {
        return compile_component(engine, &wasm, dir);
    }
    #[cfg(feature = "compile")]
    {
        let (cwasm_p, key_p) = cache_paths(dir);
        let bytes = engine
            .precompile_component(&wasm)
            .map_err(|e| e.to_string())?;
        let key = format!("{key_prefix}{}", hex::encode(Sha256::digest(&bytes)));
        let tmp = dir.join("plugin.cwasm.tmp");
        let _ = fs::remove_file(&key_p);
        if cache_fs::write(&tmp, &bytes).is_ok() && fs::rename(&tmp, &cwasm_p).is_ok() {
            let _ = cache_fs::write(&key_p, key.as_bytes());
        }
        compile_component(engine, &wasm, dir)
    }
    #[cfg(not(feature = "compile"))]
    unreachable!()
}

/// Precompiles an installed plugin directory into `plugin.cwasm` (+ key) for a
/// runtime-only neil. Used by the `neil-plugin-compile` helper; `expect_sha` is the
/// plugin's recorded sha256 (a different component is refused).
#[cfg(feature = "compile")]
pub fn precompile_dir(dir: &Path, expect_sha: &str) -> Result<(), String> {
    let engine = engine().map_err(|e| e.to_string())?;
    let wasm = fs::read(dir.join("plugin.wasm")).map_err(|e| e.to_string())?;
    let sha = hex::encode(Sha256::digest(&wasm));
    if sha != expect_sha {
        return Err("tampered".into());
    }
    if !cache_fs::dir_ok(dir) {
        return Err("plugin directory is not private to this user".into());
    }
    let bytes = engine
        .precompile_component(&wasm)
        .map_err(|e| e.to_string())?;
    let key = format!(
        "{sha}:{:016x}:{}",
        engine_hash(&engine),
        hex::encode(Sha256::digest(&bytes))
    );
    let (cwasm_p, key_p) = cache_paths(dir);
    let tmp = dir.join("plugin.cwasm.tmp");
    let _ = fs::remove_file(&key_p);
    cache_fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &cwasm_p).map_err(|e| e.to_string())?;
    cache_fs::write(&key_p, key.as_bytes()).map_err(|e| e.to_string())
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
    /// API v2: `None` without the `http` capability and an `[http]` section.
    broker: Option<Arc<Broker>>,
    kv: Arc<Mutex<KvStore>>,
    /// What the current call has left to spend on HTTP (reset per job).
    call: CallBudget,
    /// Event kinds declared in `[[emits]]`, and with capability `activities` the
    /// `[[activity]]` kinds (item events).
    emit_kinds: Vec<String>,
    /// The `[[activity]]` kinds among `emit_kinds`.
    item_kinds: Vec<String>,
    /// Events emitted by the current `poll`; delivered only if it succeeds.
    emitted: Vec<(String, String)>,
    /// Whether the current call is a `poll` (the only call that may emit events).
    in_poll: bool,
    /// Set when a request found a declared secret with no keychain value; appended to
    /// the call's failure event.
    secret_hint: Option<String>,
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

fn conv(e: wit::HostError) -> wit2::HostError {
    match e {
        wit::HostError::Denied => wit2::HostError::Denied,
        wit::HostError::Invalid => wit2::HostError::Invalid,
        wit::HostError::RateLimited => wit2::HostError::RateLimited,
    }
}

fn conv_broker(e: BrokerError) -> wit2::HostError {
    match e {
        BrokerError::Invalid => wit2::HostError::Invalid,
        BrokerError::HostNotAllowed => wit2::HostError::HostNotAllowed,
        BrokerError::Timeout => wit2::HostError::Timeout,
        BrokerError::TooLarge => wit2::HostError::TooLarge,
        BrokerError::Network => wit2::HostError::Network,
        BrokerError::UnknownSecret | BrokerError::SecretNotSet => wit2::HostError::UnknownSecret,
        BrokerError::RateLimited => wit2::HostError::RateLimited,
    }
}

fn conv_kv(e: KvError) -> wit2::HostError {
    match e {
        KvError::Invalid => wit2::HostError::Invalid,
        KvError::Quota | KvError::Io => wit2::HostError::Quota,
    }
}

/// Most events one call may emit, and the size of one event's data.
const EMIT_PER_CALL: usize = 100;
const EMIT_DATA_MAX: usize = 16 * 1024;

impl wit2::Host for State {}

impl wit2_host::Host for State {
    fn fleet(&mut self) -> Result<Vec<wit2::SessionSummary>, wit2::HostError> {
        let v = wit_host::Host::fleet(self).map_err(conv)?;
        Ok(v.into_iter()
            .map(|f| wit2::SessionSummary {
                id: f.id,
                title: f.title,
                repo: f.repo,
                status: f.status,
                state: f.state,
                light: f.light,
            })
            .collect())
    }

    fn notify(&mut self, title: String, body: String) -> Result<(), wit2::HostError> {
        wit_host::Host::notify(self, title, body).map_err(conv)
    }

    fn add_inbox_item(
        &mut self,
        session_id: Option<String>,
        title: String,
        body: String,
    ) -> Result<(), wit2::HostError> {
        wit_host::Host::add_inbox_item(self, session_id, title, body).map_err(conv)
    }

    fn request_write(
        &mut self,
        shape: String,
        session_id: String,
        args_json: String,
    ) -> Result<(), wit2::HostError> {
        wit_host::Host::request_write(self, shape, session_id, args_json).map_err(conv)
    }

    fn log(&mut self, msg: String) {
        wit_host::Host::log(self, msg);
    }

    fn http_request(&mut self, req: wit2::HttpReq) -> Result<wit2::HttpResp, wit2::HostError> {
        if !self.granted.contains(&Capability::Http) {
            return Err(wit2::HostError::Denied);
        }
        let Some(broker) = self.broker.clone() else {
            return Err(wit2::HostError::Denied);
        };
        let secret = req.secret.clone();
        let r = broker
            .request(
                &mut self.call,
                HttpReq {
                    method: req.method,
                    url: req.url,
                    headers: req.headers.into_iter().map(|h| (h.name, h.value)).collect(),
                    body: req.body,
                    secret: req.secret,
                },
            )
            .map_err(|e| {
                if let (BrokerError::SecretNotSet, Some(s)) = (e, &secret) {
                    self.secret_hint = Some(crate::broker::secret_missing_hint(&self.plugin, s));
                }
                conv_broker(e)
            })?;
        Ok(wit2::HttpResp {
            status: r.status,
            headers: r
                .headers
                .into_iter()
                .map(|(name, value)| wit2::Header { name, value })
                .collect(),
            body: r.body,
        })
    }

    fn kv_get(&mut self, key: String) -> Result<Option<String>, wit2::HostError> {
        self.gate(Capability::Kv, "kv", 600).map_err(conv)?;
        self.kv
            .lock()
            .map_err(|_| wit2::HostError::Quota)?
            .get(&key)
            .map_err(conv_kv)
    }

    fn kv_set(&mut self, key: String, value: String) -> Result<(), wit2::HostError> {
        self.gate(Capability::Kv, "kv", 600).map_err(conv)?;
        self.kv
            .lock()
            .map_err(|_| wit2::HostError::Quota)?
            .set(&key, &value)
            .map_err(conv_kv)
    }

    fn kv_delete(&mut self, key: String) -> Result<(), wit2::HostError> {
        self.gate(Capability::Kv, "kv", 600).map_err(conv)?;
        self.kv
            .lock()
            .map_err(|_| wit2::HostError::Quota)?
            .delete(&key)
            .map_err(conv_kv)
    }

    fn emit_event(&mut self, kind: String, data_json: String) -> Result<(), wit2::HostError> {
        if !self.in_poll
            || !self.emit_kinds.contains(&kind)
            || data_json.len() > EMIT_DATA_MAX
            || serde_json::from_str::<serde_json::Value>(&data_json).is_err()
        {
            return Err(wit2::HostError::Invalid);
        }
        // An item event (an `[[activity]]` kind) needs `activities`, any other `emit-events`.
        let cap = if self.item_kinds.contains(&kind) {
            Capability::Activities
        } else {
            Capability::EmitEvents
        };
        self.gate(cap, "emit", 600).map_err(conv)?;
        if self.emitted.len() >= EMIT_PER_CALL {
            return Err(wit2::HostError::RateLimited);
        }
        // Redaction must not break the JSON; if it does, the event is refused.
        let data = (self.redact)(&data_json);
        if serde_json::from_str::<serde_json::Value>(&data).is_err() {
            return Err(wit2::HostError::Invalid);
        }
        self.emitted.push((kind, data));
        Ok(())
    }
}

enum Guest {
    V1(Plugin),
    /// The `list-items` export is there only for a plugin granted `activities` whose
    /// component has it.
    V2(PluginV2, Option<Box<PluginActivities>>),
}

struct Worker {
    engine: Engine,
    component: Component,
    linker: Linker<State>,
    cfg: HostConfig,
    manifest: PluginManifest,
    plugin: String,
    granted: CapabilitySet,
    effects: tmpsc::Sender<Effect>,
    fleet: Fleet,
    stats: Arc<Stats>,
    broker: Option<Arc<Broker>>,
    kv: Arc<Mutex<KvStore>>,
    live: Option<(Store<State>, Guest)>,
    gate: Arc<EpochGate>,
}

impl Worker {
    fn instantiate(&self) -> wasmtime::Result<(Store<State>, Guest)> {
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
            broker: self.broker.clone(),
            kv: self.kv.clone(),
            call: CallBudget::new(&self.cfg.broker, self.cfg.call_budget),
            emit_kinds: (self.manifest.emits.iter().map(|e| e.kind.clone()))
                .chain(
                    (self.manifest.activities.iter())
                        .filter(|_| self.granted.contains(&Capability::Activities))
                        .map(|a| a.kind.clone()),
                )
                .collect(),
            item_kinds: (self.manifest.activities.iter())
                .filter(|_| self.granted.contains(&Capability::Activities))
                .map(|a| a.kind.clone())
                .collect(),
            emitted: vec![],
            in_poll: false,
            secret_hint: None,
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|s| &mut s.limits);
        store.set_fuel(self.cfg.call_fuel)?;
        store.set_epoch_deadline(ticks(self.cfg.call_budget));
        let g = if self.manifest.api >= 2 {
            let inst = self.linker.instantiate(&mut store, &self.component)?;
            let p = PluginV2::new(&mut store, &inst)?;
            let items = (self.granted.contains(&Capability::Activities))
                .then(|| PluginActivities::new(&mut store, &inst).ok())
                .flatten()
                .map(Box::new);
            Guest::V2(p, items)
        } else {
            Guest::V1(Plugin::instantiate(
                &mut store,
                &self.component,
                &self.linker,
            )?)
        };
        Ok((store, g))
    }

    /// Runs one job; returns false once the plugin is suspended.
    fn run(&mut self, job: Job) -> bool {
        // The epoch advances only while a call runs (see `EpochGate`).
        let _busy = self.gate.enter();
        if self.live.is_none() {
            match self.instantiate() {
                Ok(l) => self.live = Some(l),
                Err(e) => return self.failed("instantiate", e.to_string()),
            }
        }
        let Some((store, g)) = self.live.as_mut() else {
            return false;
        };
        let (fuel, budget) = match job {
            Job::Event(_) => (self.cfg.event_fuel, self.cfg.event_budget),
            Job::Poll { .. } | Job::Action { .. } | Job::List { .. } => {
                (self.cfg.call_fuel, self.cfg.poll_budget)
            }
            _ => (self.cfg.call_fuel, self.cfg.call_budget),
        };
        if store.set_fuel(fuel).is_err() {
            return self.failed("fuel", "cannot set fuel".into());
        }
        store.set_epoch_deadline(ticks(budget));
        store.data_mut().call = CallBudget::new(&self.cfg.broker, budget);
        store.data_mut().emitted.clear();
        store.data_mut().in_poll = matches!(job, Job::Poll { .. });
        let redact = self.cfg.redact.clone();
        let t = Instant::now();
        let mut poll_reply = None;
        let (call, r): (&str, wasmtime::Result<Result<(), String>>) = match job {
            Job::Event(ev) => (
                "on-event",
                match g {
                    Guest::V1(p) => p.call_on_event(
                        &mut *store,
                        &wit::Event {
                            session_id: ev.session_id.clone(),
                            kind: ev.kind.clone(),
                            data_json: ev.data_json.clone(),
                            ts_unix: ev.ts_unix,
                        },
                    ),
                    Guest::V2(p, _) => p.call_on_event(
                        &mut *store,
                        &wit2::Event {
                            session_id: ev.session_id.clone(),
                            kind: ev.kind.clone(),
                            data_json: ev.data_json.clone(),
                            ts_unix: ev.ts_unix,
                        },
                    ),
                },
            ),
            Job::Command { command, session } => (
                "on-command",
                match g {
                    Guest::V1(p) => p.call_on_command(
                        &mut *store,
                        &wit::CommandContext {
                            command,
                            session_id: session,
                        },
                    ),
                    Guest::V2(p, _) => p.call_on_command(
                        &mut *store,
                        &wit2::CommandContext {
                            command,
                            session_id: session,
                        },
                    ),
                },
            ),
            Job::Step { kind, input, reply } => {
                let r = match g {
                    Guest::V1(p) => p.call_run_step(&mut *store, &kind, &input),
                    Guest::V2(p, _) => p.call_run_step(&mut *store, &kind, &input),
                };
                ("run-step", answer(&*redact, r, STEP_MAX, reply))
            }
            Job::Action {
                action,
                args,
                reply,
            } => {
                let r = match g {
                    Guest::V2(p, _) => p.call_on_action(
                        &mut *store,
                        &wit2::ActionContext {
                            action,
                            args_json: args,
                        },
                    ),
                    Guest::V1(_) => Ok(Err("not an api 2 plugin".into())),
                };
                ("on-action", answer(&*redact, r, STEP_MAX, reply))
            }
            Job::List { kind, query, reply } => {
                let r = match g {
                    Guest::V2(_, Some(p)) => p.call_list_items(&mut *store, &kind, &query),
                    _ => Ok(Err("this plugin lists no items".into())),
                };
                let r = match r {
                    Ok(Ok(v)) => {
                        let _ = reply.send(Ok(v
                            .into_iter()
                            .filter_map(|i| clean_item(&*redact, i))
                            .take(LIST_MAX)
                            .collect()));
                        Ok(Ok(()))
                    }
                    Ok(Err(e)) => {
                        let _ = reply.send(Err(clean_text(&*redact, &e, LOG_MAX)));
                        Ok(Err(e))
                    }
                    Err(e) => {
                        let _ = reply.send(Err("plugin failed".into()));
                        Err(e)
                    }
                };
                ("list-items", r)
            }
            Job::Poll { cursor, reply } => {
                let r = match g {
                    Guest::V2(p, _) => p.call_poll(&mut *store, cursor.as_deref()),
                    Guest::V1(_) => Ok(Err("not an api 2 plugin".into())),
                };
                // The reply waits for the events, so it is sent below.
                let (res, out) = match r {
                    Ok(Ok(c)) if c.as_ref().is_some_and(|c| c.len() > 4096) => (
                        Ok(Err("cursor too long".to_string())),
                        Err("cursor too long".to_string()),
                    ),
                    Ok(Ok(c)) => (Ok(Ok(())), Ok(c)),
                    Ok(Err(e)) => (Ok(Err(e.clone())), Err(clean_text(&*redact, &e, LOG_MAX))),
                    Err(e) => (Err(e), Err("plugin failed".to_string())),
                };
                poll_reply = Some((reply, out));
                ("poll", res)
            }
        };
        let emitted = std::mem::take(&mut store.data_mut().emitted);
        let hint = store.data_mut().secret_hint.take();
        let with_hint = |m: String| match &hint {
            Some(h) => format!("{m} ({h})"),
            None => m,
        };
        if let Some((reply, out)) = poll_reply {
            let _ = reply.send(out.map(|cursor| PollOut {
                cursor,
                events: if matches!(r, Ok(Ok(()))) {
                    emitted
                } else {
                    vec![]
                },
            }));
        }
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
                    error: clean_text(&*self.cfg.redact, &with_hint(msg), LOG_MAX),
                });
                true
            }
            Err(e) => {
                // A trap leaves the instance in an unknown state: start fresh next time.
                self.live = None;
                self.failed(call, with_hint(format!("{e:#}")))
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

/// An item as the app may keep it: every string cleaned (controls dropped, redacted, cut),
/// the text one line. The URL is checked later against the manifest's hosts. An item whose
/// id would change on the way (too long, control characters, redacted) is dropped: its row
/// key must match the item events of the same item.
fn clean_item(redact: &RedactFn, i: wit2::Item) -> Option<crate::PluginItem> {
    let line = |s: &str, max| clean_text(redact, &s.replace(['\n', '\t'], " "), max);
    let id = i.id.trim();
    if id.is_empty() || id.chars().count() > ITEM_ID_MAX || line(id, ITEM_ID_MAX) != id {
        return None;
    }
    Some(crate::PluginItem {
        id: id.to_string(),
        title: line(&i.title, TITLE_MAX),
        state: line(&i.state, 16),
        needs: i.needs,
        text: line(&i.text, 200),
        url: i.url.map(|u| line(&u, 2048)),
    })
}

/// Sends a text answer (step / action) back, cleaned, and returns the call's outcome.
fn answer(
    redact: &RedactFn,
    r: wasmtime::Result<Result<String, String>>,
    max: usize,
    reply: StepReply,
) -> wasmtime::Result<Result<(), String>> {
    let (out, res) = match r {
        Ok(Ok(s)) => (Ok(clean_text(redact, &s, max)), Ok(Ok(()))),
        Ok(Err(e)) => (Err(clean_text(redact, &e, LOG_MAX)), Ok(Err(e))),
        Err(e) => (Err("plugin failed".into()), Err(e)),
    };
    let _ = reply.send(out);
    res
}

/// Spawns the epoch ticker: `(engine, stop, shutdown, gate)`.
type SpawnTicker =
    fn(Engine, Arc<AtomicBool>, Arc<AtomicBool>, Arc<EpochGate>) -> std::io::Result<JoinHandle<()>>;

/// The thread that advances the engine's epoch every [`TICK`] while a call into a plugin
/// runs (the wall-clock deadline of every call). It parks while none runs.
fn epoch_ticker(
    engine: Engine,
    stop: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
    gate: Arc<EpochGate>,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("plugin-epoch".into())
        .spawn(move || {
            // Publish the handle before the first `idle` check: a call that starts
            // earlier is seen as busy, one that starts later unparks this thread.
            let _ = gate.ticker.set(std::thread::current());
            // After shutdown starts, keep ticking for a grace period so a plugin
            // thread that `Drop` let go of still hits its deadline.
            let mut end = None;
            while !stop.load(Ordering::Relaxed) {
                if gate.idle() {
                    // Every entry into wasm holds the gate, so nothing can run past its
                    // deadline while this thread sleeps. `unpark` before `park` is kept.
                    std::thread::park();
                    continue;
                }
                if shutdown.load(Ordering::Relaxed) {
                    let e = *end.get_or_insert_with(|| Instant::now() + Duration::from_secs(40));
                    if Instant::now() > e {
                        break;
                    }
                }
                std::thread::sleep(TICK);
                engine.increment_epoch();
            }
        })
}

/// The `wasi:io/poll` version `add_to_linker_sync` defines (wasmtime-wasi 51); imports of
/// any 0.2.x resolve to it.
const WASI_IO_POLL: &str = "wasi:io/poll@0.2.12";

/// Replaces the WASI functions that wait inside the host (`poll`, `pollable.block`) with
/// traps. A wait there (for example on a `monotonic-clock` subscription) runs no wasm,
/// so neither fuel nor the epoch deadline could end it. `pollable.ready` stays: it never
/// waits.
fn trap_blocking_wasi(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    linker.allow_shadowing(true);
    let mut poll = linker.instance(WASI_IO_POLL)?;
    for f in ["poll", "[method]pollable.block"] {
        poll.func_new(f, move |_, _, _, _| {
            Err(wasmtime::format_err!("plugins may not block in {f}"))
        })?;
    }
    linker.allow_shadowing(false);
    Ok(())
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
        Self::start_with(plugins, cfg, epoch_ticker)
    }

    /// [`Self::start`] with the epoch ticker's spawn injectable (tests).
    fn start_with(
        plugins: Vec<InstalledPlugin>,
        cfg: HostConfig,
        spawn_ticker: SpawnTicker,
    ) -> (Self, tmpsc::Receiver<Effect>, Vec<HostError>) {
        let (etx, erx) = tmpsc::channel(1024);
        let fleet: Fleet = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(AtomicBool::new(false));
        let gate = Arc::new(EpochGate::default());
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
                        min_poll_interval: cfg.min_poll_interval,
                        plugins: vec![],
                        fleet,
                        stop,
                        shutdown,
                        ticker: None,
                        gate,
                    },
                    erx,
                    errs,
                );
            }
        };
        // The epoch ticker runs before any plugin code does (instantiation can run a
        // component's start function), so every call into a plugin has a wall-clock
        // deadline. Without it nothing loads (fail closed). It is stopped again below if
        // no plugin loads.
        let (mut ticker, ticker_err) = match (!plugins.is_empty())
            .then(|| spawn_ticker(engine.clone(), stop.clone(), shutdown.clone(), gate.clone()))
        {
            Some(Ok(t)) => (Some(t), None),
            Some(Err(e)) => (None, Some(format!("cannot start the epoch ticker: {e}"))),
            None => (None, None),
        };
        let mut linker = Linker::<State>::new(&engine);
        let linked = wasmtime_wasi::p2::add_to_linker_sync(&mut linker)
            .and_then(|_| trap_blocking_wasi(&mut linker))
            .and_then(|_| Plugin::add_to_linker::<State, HasSelf<State>>(&mut linker, |s| s))
            .and_then(|_| PluginV2::add_to_linker::<State, HasSelf<State>>(&mut linker, |s| s))
            .map_err(|e| e.to_string());
        let transport: Arc<dyn Transport> = cfg
            .transport
            .clone()
            .unwrap_or_else(|| crate::transport::ReqwestTransport::new(cfg.use_system_proxy));
        if let Some(e) = ticker_err.or(linked.err()) {
            errs.extend(
                plugins
                    .iter()
                    .map(|p| HostError::Load(p.manifest.name.clone(), e.clone())),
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
                let broker = p
                    .granted
                    .contains(&Capability::Http)
                    .then(|| {
                        Broker::new(
                            &p.manifest,
                            transport.clone(),
                            cfg.secrets.clone(),
                            cfg.broker.clone(),
                            cfg.redact.clone(),
                            shutdown.clone(),
                        )
                    })
                    .flatten()
                    .map(Arc::new);
                let kv = Arc::new(Mutex::new(if p.granted.contains(&Capability::Kv) {
                    KvStore::open(p.dir.join("kv.json"))
                } else {
                    KvStore::memory()
                }));
                let (tx, rx) = mpsc::sync_channel::<Job>(cfg.queue.max(1));
                let mut w = Worker {
                    engine: engine.clone(),
                    component,
                    linker: linker.clone(),
                    cfg: cfg.clone(),
                    manifest: p.manifest.clone(),
                    broker,
                    kv,
                    plugin: name.clone(),
                    granted: p.granted.clone(),
                    effects: etx.clone(),
                    fleet: fleet.clone(),
                    stats: stats.clone(),
                    live: None,
                    gate: gate.clone(),
                };
                let thread = std::thread::Builder::new()
                    .name(format!("plugin-{name}"))
                    .spawn(move || {
                        // Instantiate up front so the first event does not pay for it;
                        // on the plugin's own thread (under fuel and the epoch
                        // deadline), never on the caller's.
                        let busy = w.gate.enter();
                        if let Ok(l) = w.instantiate() {
                            w.live = Some(l);
                        }
                        drop(busy);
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
                        last_poll: Mutex::new(None),
                    }),
                    Err(e) => errs.push(HostError::Load(name, e.to_string())),
                }
            }
        }
        if handles.is_empty() {
            stop.store(true, Ordering::Relaxed);
            gate.wake();
            if let Some(t) = ticker.take() {
                let _ = t.join();
            }
        }
        (
            Self {
                min_poll_interval: cfg.min_poll_interval,
                plugins: handles,
                fleet,
                stop,
                shutdown,
                ticker,
                gate,
            },
            erx,
            errs,
        )
    }

    /// Changes the floor between two polls of one plugin (tests, config reload).
    pub fn set_min_poll_interval(&mut self, d: Duration) {
        self.min_poll_interval = d;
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

    /// Queues a poll (API v2, capability `poll`, a `[poll]` section). The result (new
    /// cursor and emitted events) arrives on the returned channel; never blocks the
    /// caller. Polls closer together than `min_poll_interval` are refused.
    pub fn poll(
        &self,
        plugin: &str,
        cursor: Option<String>,
    ) -> Result<oneshot::Receiver<Result<PollOut, String>>, HostError> {
        let h = self
            .plugins
            .iter()
            .find(|h| {
                h.manifest.name == plugin
                    && h.manifest.api >= 2
                    && h.has(Capability::Poll)
                    && h.manifest.poll.is_some()
            })
            .ok_or_else(|| HostError::NotV2(plugin.into()))?;
        if cursor.as_ref().is_some_and(|c| c.len() > 4096) {
            return Err(HostError::NotV2(plugin.into()));
        }
        {
            let mut last = h
                .last_poll
                .lock()
                .map_err(|_| HostError::Busy(plugin.into()))?;
            if last.is_some_and(|t| t.elapsed() < self.min_poll_interval) {
                return Err(HostError::TooSoon(plugin.into()));
            }
            *last = Some(Instant::now());
        }
        let (tx, rx) = oneshot::channel();
        if h.send(Job::Poll { cursor, reply: tx }) {
            Ok(rx)
        } else {
            Err(HostError::Busy(plugin.into()))
        }
    }

    /// Runs a manifest `[[action]]` (API v2, capability `palette`). The answer arrives
    /// on the returned channel (redacted); never blocks the caller.
    pub fn run_action(
        &self,
        plugin: &str,
        action: &str,
        args_json: &str,
    ) -> Result<oneshot::Receiver<Result<String, String>>, HostError> {
        let h = self
            .plugins
            .iter()
            .find(|h| {
                h.manifest.name == plugin
                    && h.manifest.api >= 2
                    && h.has(Capability::Palette)
                    && (h.manifest.actions.iter()).any(|a| a.id == action && a.kind.is_none())
            })
            .ok_or_else(|| HostError::NoCommand(format!("{plugin}/{action}")))?;
        if args_json.len() > 16 * 1024 {
            return Err(HostError::NotV2(plugin.into()));
        }
        let (tx, rx) = oneshot::channel();
        if h.send(Job::Action {
            action: action.into(),
            args: args_json.into(),
            reply: tx,
        }) {
            Ok(rx)
        } else {
            Err(HostError::Busy(plugin.into()))
        }
    }

    /// Runs item action `action` of `[[activity]]` kind `kind` on item `id` (the `.` menu
    /// of a plugin item row; capability `activities`). The plugin's `on-action` gets
    /// `{"kind": kind, "id": id}` as its args: no shell, no command line. A `write` action
    /// also needs the `request-write` grant, else [`HostError::NoWrite`]. The call has the
    /// `poll_budget` deadline (epoch): a plugin that hangs is stopped there. The answer
    /// (redacted) arrives on the returned channel; never blocks the caller.
    pub fn run_item_action(
        &self,
        plugin: &str,
        action: &str,
        kind: &str,
        id: &str,
    ) -> Result<oneshot::Receiver<Result<String, String>>, HostError> {
        let what = || format!("{plugin}/{action}");
        let h = (self.plugins.iter())
            .find(|h| h.manifest.name == plugin && h.manifest.api >= 2)
            .filter(|h| h.has(Capability::Activities))
            .ok_or_else(|| HostError::NoCommand(what()))?;
        let a = (h.manifest.actions.iter())
            .find(|a| a.id == action && a.kind.as_deref() == Some(kind))
            .ok_or_else(|| HostError::NoCommand(what()))?;
        if a.write && !h.has(Capability::RequestWrite) {
            return Err(HostError::NoWrite(plugin.into()));
        }
        if id.is_empty() || id.chars().count() > 128 || id.chars().any(char::is_control) {
            return Err(HostError::NoCommand(what()));
        }
        let args = serde_json::json!({ "kind": kind, "id": id }).to_string();
        let (tx, rx) = oneshot::channel();
        if h.send(Job::Action {
            action: action.into(),
            args,
            reply: tx,
        }) {
            Ok(rx)
        } else {
            Err(HostError::Busy(plugin.into()))
        }
    }

    /// Item actions of plugins granted `activities`: (plugin, action, whether it may run:
    /// a `write` action needs the `request-write` grant).
    pub fn item_actions(&self) -> Vec<(String, ActionDecl, bool)> {
        (self.plugins.iter())
            .filter(|h| h.has(Capability::Activities) && h.manifest.api >= 2)
            .flat_map(|h| {
                let w = h.has(Capability::RequestWrite);
                (h.manifest.actions.iter())
                    .filter(|a| a.kind.is_some())
                    .map(move |a| (h.manifest.name.clone(), a.clone(), !a.write || w))
            })
            .collect()
    }

    /// Asks a plugin granted `activities` for the items of `kind` matching `query` (its
    /// `list-items`). The answer arrives on the returned channel (cleaned, at most
    /// [`LIST_MAX`]); never blocks the caller. A plugin without the capability, or a kind
    /// it does not declare, is refused.
    pub fn list_items(
        &self,
        plugin: &str,
        kind: &str,
        query: &str,
    ) -> Result<oneshot::Receiver<Result<Vec<crate::PluginItem>, String>>, HostError> {
        let h = self
            .plugins
            .iter()
            .find(|h| {
                h.manifest.name == plugin
                    && h.manifest.api >= 2
                    && h.has(Capability::Activities)
                    && h.manifest.activities.iter().any(|a| a.kind == kind)
            })
            .ok_or_else(|| HostError::NoItems(format!("{plugin}/{kind}")))?;
        let (tx, rx) = oneshot::channel();
        let query: String = query
            .chars()
            .filter(|c| !c.is_control())
            .take(200)
            .collect();
        if h.send(Job::List {
            kind: kind.into(),
            query,
            reply: tx,
        }) {
            Ok(rx)
        } else {
            Err(HostError::Busy(plugin.into()))
        }
    }

    /// Item kinds of plugins granted `activities`: (plugin, declaration, the hosts its
    /// item URLs may point to).
    pub fn activity_kinds(&self) -> Vec<(String, crate::ActivityDecl, Vec<String>)> {
        self.plugins
            .iter()
            .filter(|h| h.has(Capability::Activities) && h.manifest.api >= 2)
            .flat_map(|h| {
                let hosts = h.manifest.item_hosts();
                (h.manifest.activities.iter())
                    .map(move |a| (h.manifest.name.clone(), a.clone(), hosts.clone()))
            })
            .collect()
    }

    /// Plugins that can be polled: (plugin, `every_secs` from the manifest, never below
    /// 60). The scheduler (a `kind = "plugin"` subscription) owns the pace.
    pub fn pollers(&self) -> Vec<(String, u64)> {
        self.plugins
            .iter()
            .filter(|h| h.has(Capability::Poll))
            .filter_map(|h| {
                let p = h.manifest.poll.as_ref()?;
                Some((h.manifest.name.clone(), p.every_secs.max(60)))
            })
            .collect()
    }

    /// Event kinds plugins granted `emit-events` may emit: (plugin, declaration), for
    /// the Feed's kind list.
    pub fn emit_kinds(&self) -> Vec<(String, EmitDecl)> {
        self.plugins
            .iter()
            .filter(|h| h.has(Capability::EmitEvents))
            .flat_map(|h| {
                h.manifest
                    .emits
                    .iter()
                    .map(|e| (h.manifest.name.clone(), e.clone()))
            })
            .collect()
    }

    /// Palette actions (no `kind`) of plugins granted `palette`: (plugin, action).
    pub fn actions(&self) -> Vec<(String, ActionDecl)> {
        self.plugins
            .iter()
            .filter(|h| h.has(Capability::Palette) && h.manifest.api >= 2)
            .flat_map(|h| {
                h.manifest
                    .actions
                    .iter()
                    .filter(|a| a.kind.is_none())
                    .map(|a| (h.manifest.name.clone(), a.clone()))
            })
            .collect()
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
        // Closing the queues ends each worker after its current job. Pending HTTP waits
        // give up at once (`shutdown`). A plugin thread that is still busy after
        // `JOIN_GRACE` is let go (it ends by itself at its fuel / epoch limit), so a hung
        // plugin can delay shutdown by seconds, never indefinitely.
        self.shutdown.store(true, Ordering::Relaxed);
        for h in &mut self.plugins {
            h.tx.take();
        }
        let end = Instant::now() + JOIN_GRACE;
        let mut abandoned = false;
        for h in &mut self.plugins {
            if let Some(t) = h.thread.take() {
                while !t.is_finished() && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(2));
                }
                if t.is_finished() {
                    let _ = t.join();
                } else {
                    abandoned = true;
                }
            }
        }
        if !abandoned {
            self.stop.store(true, Ordering::Relaxed);
            self.gate.wake();
            if let Some(t) = self.ticker.take() {
                let _ = t.join();
            }
        }
    }
}

/// Loads the test fixture, which needs the compiler.
#[cfg(all(test, feature = "compile"))]
mod tests {
    use super::*;

    fn no_ticker(
        _: Engine,
        _: Arc<AtomicBool>,
        _: Arc<AtomicBool>,
        _: Arc<EpochGate>,
    ) -> std::io::Result<JoinHandle<()>> {
        Err(std::io::Error::other("no threads"))
    }

    /// SA-23: without the epoch ticker a plugin would run with no wall-clock deadline,
    /// so nothing loads.
    #[test]
    fn no_epoch_ticker_means_no_plugin_loads() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(
            src.join("plugin.toml"),
            "name = \"fx\"\nversion = \"0.1.0\"\napi = 1\ncapabilities = [\"palette\"]\n",
        )
        .unwrap();
        fs::write(
            src.join("plugin.wasm"),
            include_bytes!("../tests/fixtures/test-plugin.wasm"),
        )
        .unwrap();
        let r = crate::Registry::open(t.path().join("plugins"));
        r.install(&src).unwrap();
        r.enable("fx", &crate::capability::parse_list("palette").unwrap())
            .unwrap();
        let cfg = || HostConfig {
            cache: false,
            ..HostConfig::default()
        };
        // The same plugin loads with a ticker.
        let (h, _rx, errs) = PluginHost::start(r.loadable().0, cfg());
        assert!(errs.is_empty() && h.plugins.len() == 1, "{errs:?}");
        drop(h);
        let (h, _rx, errs) = PluginHost::start_with(r.loadable().0, cfg(), no_ticker);
        assert!(h.plugins.is_empty() && h.ticker.is_none());
        assert!(
            matches!(&errs[..], [HostError::Load(n, e)] if n == "fx" && e.contains("epoch ticker")),
            "{errs:?}"
        );
    }
}
