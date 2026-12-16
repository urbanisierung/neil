//! Composition root: config → validated → everything wired.
use anyhow::{Context, Result, anyhow};
use neil_backend::{
    CloudCliBackend, FleetBackend, LocalAgentBackend, LocalClaudeBackend, LocalOpencodeBackend,
    SessionBackend,
};
use neil_board::{Board, BoardFilter, BoardInput, Gate, Overlay, PrView, SessionView, build};
use neil_bridge::{CommBridge, OsNotifyBridge};
use neil_core::{
    ConfigError, EventBus, Light, LightRank, Located,
    config::{
        Config, GuardCeiling, Source, ValidateCtx, default_paths,
        hot::{self, Reload},
        load_outcome_checked, validate,
    },
};
use neil_github::GhClient;
use neil_orchestrator::{Deps, Orchestrator, SystemClock};
use neil_rules::{Rules, SessionFacts};
use neil_runner::{ProcessExec, Redactor, Runner, RunnerPolicy, Shape};
use neil_storage::{Db, SessionFilter, SessionRow};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Compiled-in ceiling: config may only narrow these.
pub const GUARD_CEILING: GuardCeiling = GuardCeiling {
    verbs: &[
        "view",
        "answer",
        "send_line",
        "compact",
        "archive",
        "spawn",
        "terminate",
    ],
    shapes: Shape::NAMES,
    fields: &[
        "id", "title", "light", "state", "repo", "unread", "pinned", "location",
    ],
    overlay: &["pin", "mute", "note", "snooze"],
};

pub struct Wire {
    /// Config, rules and gate as wired. Hot sections (`config::hot`) may have changed since:
    /// read those from `orchestrator.cfg()` / `orchestrator.rules()`.
    pub cfg: Arc<Config>,
    pub db: Db,
    pub bus: EventBus,
    pub orchestrator: Arc<Orchestrator>,
    pub rules: Arc<Rules>,
    pub gate: Gate,
    /// The desktop notifier (`None` in safe mode), swapped on [`Wire::apply`].
    pub notifier: Option<Arc<neil_bridge::Notifier>>,
    pub runner: Arc<Runner<ProcessExec>>,
    #[allow(dead_code)]
    pub gh: GhClient<ProcessExec>,
    /// Views of archived rows, kept while nothing they are built from changed (plan 5.3).
    archived_cache: std::sync::Mutex<ArchivedViews>,
    /// Unarchived rows the last [`Self::views`] hid by profile scope.
    scope_hidden: std::sync::atomic::AtomicUsize,
    /// The database was damaged at start and moved aside; this says where (improve 8.2).
    /// New sessions are off until the next start.
    pub db_note: Option<String>,
}

/// Archived rows change rarely and rank nowhere, so their view is rebuilt only when the
/// fingerprint of its inputs (row, overlay, name, prs, unread, change/seen times, rules)
/// moves. Adopted (discovered) rows read the status layer and are never cached.
#[derive(Default)]
struct ArchivedViews {
    map: std::collections::HashMap<neil_core::SessionId, (u64, SessionView)>,
    hits: usize,
}

pub fn data_dir(cfg: &Config) -> PathBuf {
    // A relative `~/…` result would land in the working directory (SA-33).
    let home = crate::tools::user_home();
    let d = neil_core::config::expand_home(&cfg.global.data_dir, home.as_deref());
    if d.is_absolute() {
        d
    } else {
        std::env::temp_dir().join(format!("neil-no-home-{}", rustix_uid()))
    }
}

#[cfg(unix)]
fn rustix_uid() -> u32 {
    rustix::process::getuid().as_raw()
}
#[cfg(not(unix))]
fn rustix_uid() -> u32 {
    0
}

// ---------- startup outcome (D1, D3, D4) ----------

/// How the app starts: on a valid config (built-in defaults when no file exists), or in
/// safe mode with every problem found. Never an error.
// Built once per start or file change: the size difference does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum Startup {
    Ready(Config, Source),
    Safe(Vec<Located>),
}

fn validate_ctx() -> ValidateCtx<'static> {
    ValidateCtx {
        ceiling: &GUARD_CEILING,
        compile_expr: &neil_rules::compile_check,
    }
}

/// Load every layer and validate it. A broken config is [`Startup::Safe`], never an error.
pub fn startup(paths: &[PathBuf]) -> Startup {
    // A project `./neil.toml` that breaks the config is skipped (a warning), not Safe mode.
    let env = |k: &str| std::env::var_os(k);
    let l = match load_outcome_checked(paths, &env, &|c| validate(c, &validate_ctx())) {
        Ok(l) => l,
        Err(es) => return Startup::Safe(es),
    };
    match validate(&l.cfg, &validate_ctx()) {
        Ok(()) => Startup::Ready(l.cfg, l.source),
        Err(es) => Startup::Safe(locate_validation_errors(es, &l.layers)),
    }
}

/// Everything in the working directory that Neil ignores, one line each: keys of
/// `./neil.toml` that only your own config may set, repository workflow files, and a
/// repository subscriptions file.
pub fn local_notes(paths: &[PathBuf]) -> Vec<String> {
    let env = |k: &str| std::env::var_os(k);
    let user = neil_core::config::user_config_path(&env);
    let cwd = std::env::current_dir().ok();
    let mut v = Vec::new();
    let env = |k: &str| std::env::var_os(k);
    if let Ok(l) = load_outcome_checked(paths, &env, &|c| validate(c, &validate_ctx())) {
        v.extend(neil_core::config::ignored_note(&l.ignored, user.as_deref()));
        v.extend(l.warnings);
    }
    v.extend(crate::workflows::repo_warning());
    v.extend(crate::subscribe::repo_file_warning(
        cwd.as_deref(),
        user.as_deref(),
    ));
    v
}

/// [`local_notes`] as one banner text (lines joined), if anything was ignored.
pub fn local_note(paths: &[PathBuf]) -> Option<String> {
    let v = local_notes(paths);
    (!v.is_empty()).then(|| v.join("\n"))
}

/// Load layered config and run full validation; returns every error, located when known.
/// No file at all is `Ok` (the built-in defaults).
pub fn load_validated(paths: &[PathBuf]) -> Result<Config, Vec<Located>> {
    match startup(paths) {
        Startup::Ready(cfg, _) => Ok(cfg),
        Startup::Safe(es) => Err(es),
    }
}

/// The one stderr hint when no config file exists (§9).
pub const NO_CONFIG_HINT: &str = "neil: no config file, using defaults. Set up: neil init";

/// Events shown in the session detail (center pane, inspector): the newest this many.
const DETAIL_EVENTS: usize = 40;

/// Config for a CLI subcommand that acts (D4). No file: built-in defaults plus one stderr
/// hint. Invalid: every problem on stderr, a fix line, and exit code 2 for the caller.
pub fn cfg_for_cli(paths: &[PathBuf]) -> Result<Config, std::process::ExitCode> {
    match startup(paths) {
        Startup::Ready(cfg, Source::Defaults) => {
            eprintln!("{NO_CONFIG_HINT}");
            Ok(cfg)
        }
        Startup::Ready(cfg, Source::Files) => Ok(cfg),
        Startup::Safe(es) => {
            es.iter().for_each(|e| eprintln!("{e}"));
            eprintln!("Fix the file or run: neil config check");
            Err(std::process::ExitCode::from(2))
        }
    }
}

/// Segments of a validation key path: `repos[acme/api].environment` ⇒
/// `[("repos", Some("acme/api")), ("environment", None)]`.
fn key_segments(path: &str) -> Vec<(&str, Option<&str>)> {
    let mut raw = Vec::new();
    let (mut depth, mut start) = (0usize, 0usize);
    for (i, b) in path.bytes().enumerate() {
        match b {
            b'[' => depth += 1,
            b']' => depth = depth.saturating_sub(1),
            b'.' if depth == 0 => {
                raw.push(&path[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    raw.push(&path[start..]);
    raw.into_iter()
        .map(|s| match s.split_once('[') {
            Some((n, id)) => (n, Some(id.trim_end_matches(']'))),
            None => (s, None),
        })
        .collect()
}

/// `[a.b]` / `[[a.b]]` ⇒ `["a", "b"]`; `None` for a line that is not a table header.
fn header_of(line: &str) -> Option<Vec<String>> {
    let t = line.trim();
    if !t.starts_with('[') {
        return None;
    }
    let inner = t.trim_start_matches('[').split(']').next()?;
    Some(
        inner
            .split('.')
            .map(|s| s.trim().trim_matches('"').to_string())
            .collect(),
    )
}

/// Best-effort 1-based `(line, col)` of a validation key in `src` (a simple line scan:
/// table headers, dotted keys, and `[id]` segments matched by a quoted id in the block).
/// `None` when the key is not written in this file.
pub fn locate_key(src: &str, path: &str) -> Option<(usize, usize)> {
    let segs = key_segments(path);
    let names: Vec<&str> = segs.iter().map(|(n, _)| *n).collect();
    // Blocks: (header, header line index, lines of the block).
    let lines: Vec<&str> = src.lines().collect();
    let mut blocks: Vec<(Vec<String>, Option<usize>, usize, usize)> = vec![(vec![], None, 0, 0)];
    for (i, l) in lines.iter().enumerate() {
        if let Some(h) = header_of(l) {
            blocks.push((h, Some(i), i + 1, i + 1));
        }
        if let Some(b) = blocks.last_mut() {
            b.3 = i + 1;
        }
    }
    let ids_ok = |k: usize, from: usize, to: usize| {
        segs[..k].iter().filter_map(|(_, id)| *id).all(|id| {
            let q = format!("\"{id}\"");
            lines[from..to].iter().any(|l| l.contains(&q))
        })
    };
    // Most specific first: a key line under its table, then the table header itself.
    for k in (0..names.len()).rev() {
        let (head, rest) = (&names[..k], names[k..].join("."));
        for (h, _, from, to) in &blocks {
            if h.len() != head.len() || h.iter().zip(head).any(|(a, b)| a != b) {
                continue;
            }
            if !ids_ok(k, *from, *to) {
                continue;
            }
            for (i, l) in lines.iter().enumerate().take(*to).skip(*from) {
                let t = l.trim_start();
                if let Some(after) = t.strip_prefix(rest.as_str())
                    && after.trim_start().starts_with('=')
                {
                    return Some((i + 1, l.len() - t.len() + 1));
                }
            }
        }
    }
    blocks.iter().find_map(|(h, at, from, to)| {
        let same = h.len() == names.len() && h.iter().zip(&names).all(|(a, b)| a == b);
        let at = (*at)?;
        (same && ids_ok(names.len(), *from, *to)).then_some((at + 1, 1))
    })
}

/// Attach a file and line to validation errors (AC19). The strongest layer that writes the
/// key wins; with a single layer the file is named even when the key is not written there.
pub fn locate_validation_errors(errs: Vec<ConfigError>, layers: &[PathBuf]) -> Vec<Located> {
    let srcs: Vec<(PathBuf, String)> = layers
        .iter()
        .filter_map(|p| Some((p.clone(), std::fs::read_to_string(p).ok()?)))
        .collect();
    errs.into_iter()
        .map(|err| {
            let key = match &err {
                ConfigError::Invalid { path, .. } | ConfigError::WidensGuard { path, .. } => {
                    Some(path.clone())
                }
                _ => None,
            };
            let hit = key.as_deref().and_then(|k| {
                srcs.iter()
                    .rev()
                    .find_map(|(p, s)| locate_key(s, k).map(|lc| (p.clone(), lc)))
            });
            match hit {
                Some((file, (line, col))) => Located {
                    file: Some(file),
                    line: Some(line),
                    col: Some(col),
                    err,
                },
                None => Located {
                    file: (layers.len() == 1).then(|| layers[0].clone()),
                    line: None,
                    col: None,
                    err,
                },
            }
        })
        .collect()
}

// ---------- safe mode (D3) ----------

/// What safe mode runs on: built-in defaults with everything that acts on its own off
/// (surfaces, bridges, integrations, sources, backups, update check). Spawning is refused
/// by the orchestrator on top of this.
pub fn safe_config() -> Config {
    let mut c = Config::default();
    c.surface.web.enabled = false;
    c.surface.remote.enabled = false;
    c.bridges = Default::default();
    c.integrations = Default::default();
    c.source.clear();
    c.backup = None;
    c.update.auto = false;
    c
}

/// One line naming the config problems, for the orchestrator's refusal and the banner.
pub fn safe_reason(problems: &[Located]) -> String {
    match problems {
        [] => "the config is invalid".into(),
        [one] => one.to_string(),
        [first, rest @ ..] => format!("{first} (and {} more)", rest.len()),
    }
}

/// Where safe mode keeps its database, plus a banner note when that differs from what the
/// broken file asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct SafeDataDir {
    pub dir: PathBuf,
    pub note: Option<String>,
}

/// The data dir in safe mode: the broken file's `global.data_dir` when it can still be
/// read leniently (first layer that sets it, like the narrowing merge), else the default.
/// `./neil.toml` is never trusted for this.
pub fn safe_data_dir(paths: &[PathBuf]) -> SafeDataDir {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let default = neil_core::config::expand_home(&safe_config().global.data_dir, home.as_deref());
    let mut unreadable = None;
    for p in paths {
        if p.as_path() == Path::new("neil.toml") {
            continue;
        }
        let Ok(s) = std::fs::read_to_string(p) else {
            continue;
        };
        match toml::from_str::<toml::Value>(&s) {
            Ok(v) => {
                if let Some(d) = v
                    .get("global")
                    .and_then(|g| g.get("data_dir"))
                    .and_then(|d| d.as_str())
                {
                    return SafeDataDir {
                        dir: neil_core::config::expand_home(d, home.as_deref()),
                        note: None,
                    };
                }
            }
            Err(_) if s.lines().any(|l| l.trim_start().starts_with("data_dir")) => {
                unreadable.get_or_insert_with(|| p.clone());
            }
            Err(_) => {}
        }
    }
    SafeDataDir {
        note: unreadable.map(|p| {
            format!(
                "{} sets data_dir but cannot be read; sessions stored there are not shown until it is fixed (using {})",
                p.display(),
                default.display()
            )
        }),
        dir: default,
    }
}

// ---------- file watch (D12) ----------

/// The startup outcome as the app should show it, kept current by the config watch.
/// T12 puts a `watch::Receiver` of this on the GUI handle.
#[derive(Clone, Debug, PartialEq)]
pub struct StartupStatus {
    /// Safe mode is in effect (spawning and services are off).
    pub safe: bool,
    /// Running on built-in defaults: no config file exists.
    pub defaults: bool,
    /// Problems in the file as it is now (in safe mode, or after a running app's file
    /// became invalid; then the running settings stay in effect).
    pub problems: Vec<Located>,
    /// The file changed after start; the new settings apply after a restart.
    pub restart_needed: bool,
    /// Safe mode could not use the broken file's `data_dir` (see [`safe_data_dir`]).
    pub data_dir_note: Option<String>,
    /// What `./neil.toml` set that was ignored (see [`local_note`]).
    pub local_note: Option<String>,
    /// The database was moved aside at start ([`Wire::db_note`]); stays for the whole run.
    pub storage: Option<Located>,
}

impl StartupStatus {
    pub fn ready(source: Source) -> Self {
        Self {
            safe: false,
            defaults: source == Source::Defaults,
            problems: vec![],
            restart_needed: false,
            data_dir_note: None,
            local_note: None,
            storage: None,
        }
    }

    pub fn safe(problems: Vec<Located>, data_dir_note: Option<String>) -> Self {
        Self {
            safe: true,
            defaults: false,
            problems,
            restart_needed: false,
            data_dir_note,
            local_note: None,
            storage: None,
        }
    }

    /// A database moved aside at start shows as safe mode with one more problem row.
    pub fn with_db_note(mut self, note: Option<String>) -> Self {
        if let Some(n) = note {
            let p = Located {
                file: None,
                line: None,
                col: None,
                err: neil_core::ConfigError::invalid("database", n),
            };
            self.safe = true;
            self.problems.push(p.clone());
            self.storage = Some(p);
        }
        self
    }

    /// Fold one watched change in. Leaving safe mode in a process that cannot re-wire
    /// (the open window) reads as `restart_needed`; a headless host starts over instead.
    pub fn apply(&mut self, c: &Change) {
        match c {
            Change::LeaveSafe(_, s) => {
                self.problems.clear();
                self.defaults = *s == Source::Defaults;
                self.restart_needed = true;
            }
            Change::SafeChanged(p) | Change::BecameInvalid(p) => self.problems = p.clone(),
            Change::RestartNeeded(_) => {
                self.problems.clear();
                self.restart_needed = true;
            }
            Change::Applied(_) | Change::InEffect => {
                self.problems.clear();
                self.restart_needed = false;
            }
        }
        if let Some(p) = self.storage.as_ref().filter(|p| !self.problems.contains(p)) {
            self.problems.push(p.clone());
        }
    }
}

/// A config change seen by [`ConfigWatch`].
// Built once per start or file change: the size difference does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Safe mode ends: wire this config and start the deferred services.
    LeaveSafe(Config, Source),
    /// Still invalid, with a different problem list.
    SafeChanged(Vec<Located>),
    /// A running app's valid config changed only where it can swap in place
    /// (`config::hot`): apply this config ([`Wire::apply`]); it is what runs from now on.
    Applied(Config),
    /// A running app's valid config changed in these sections, which only a restart applies.
    RestartNeeded(Vec<&'static str>),
    /// A running app's config became invalid: banner only, nothing changes in effect.
    BecameInvalid(Vec<Located>),
    /// The file matches the config in effect again (clears an earlier report).
    InEffect,
}

/// What moving from `prev` to `now` means for a running app; `None` when nothing does.
pub fn change(prev: &Startup, now: &Startup) -> Option<Change> {
    match (prev, now) {
        (Startup::Safe(a), Startup::Safe(b)) => (a != b).then(|| Change::SafeChanged(b.clone())),
        (Startup::Safe(_), Startup::Ready(c, s)) => Some(Change::LeaveSafe(c.clone(), *s)),
        (Startup::Ready(a, _), Startup::Ready(b, _)) => match hot::classify(a, b) {
            Reload::Same => None,
            Reload::Hot => Some(Change::Applied(b.clone())),
            Reload::Restart(s) => Some(Change::RestartNeeded(s)),
        },
        (Startup::Ready(..), Startup::Safe(p)) => Some(Change::BecameInvalid(p.clone())),
    }
}

/// Polls the layer files (their bytes, so no timestamp granularity issue) and re-runs
/// [`startup`] when any of them changed. No new dependency, no OS watcher.
pub struct ConfigWatch {
    paths: Vec<PathBuf>,
    seen: Vec<Option<Vec<u8>>>,
    effective: Startup,
    reported: bool,
    /// The first poll always re-reads: an edit between the read that produced `effective`
    /// and the snapshot in `new` would otherwise never be seen.
    fresh: bool,
}

fn layer_bytes(paths: &[PathBuf]) -> Vec<Option<Vec<u8>>> {
    paths.iter().map(|p| std::fs::read(p).ok()).collect()
}

impl ConfigWatch {
    pub fn new(paths: &[PathBuf], current: Startup) -> Self {
        Self {
            paths: paths.to_vec(),
            seen: layer_bytes(paths),
            effective: current,
            reported: false,
            fresh: true,
        }
    }

    /// One poll: `Some` when a file changed in a way that matters. While safe, the watch
    /// follows the file (after `LeaveSafe` the caller wires the new config). While ready,
    /// it compares against the config in effect, which only `Applied` moves.
    pub fn poll(&mut self) -> Option<Change> {
        let now = layer_bytes(&self.paths);
        let first = std::mem::take(&mut self.fresh);
        if now == self.seen && !first {
            return None;
        }
        self.seen = now;
        let next = startup(&self.paths);
        let c = change(&self.effective, &next);
        if matches!(
            (&self.effective, &c),
            (Startup::Safe(_), _) | (_, Some(Change::Applied(_)))
        ) {
            self.effective = next;
            self.reported = false;
            return c;
        }
        // Back to what is in effect after an edit that was reported: clear that report.
        let c = match c {
            None if self.reported => Some(Change::InEffect),
            c => c,
        };
        self.reported = matches!(c, Some(Change::RestartNeeded(_) | Change::BecameInvalid(_)));
        c
    }
}

pub fn config_paths(explicit: Option<&Path>) -> Vec<PathBuf> {
    default_paths(explicit)
}

#[cfg(feature = "app-handle")]
fn join_errors(es: Vec<ConfigError>) -> anyhow::Error {
    anyhow!(
        es.iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    )
}

#[cfg(feature = "app-handle")]
/// Where UI preferences live: the profile's `data_dir` if set, else `global.data_dir`.
pub fn prefs_dir(cfg: &Config, profile: &str) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    neil_core::config::profile(cfg, profile)
        .and_then(|p| p.data_dir.clone())
        .map(|d| neil_core::config::expand_home(&d, home.as_deref()))
        .inspect(|d| {
            // Same owner-only rule as `global.data_dir` (0700 on unix, tightened if looser).
            let _ = neil_storage::private_data_dir(d);
        })
        .unwrap_or_else(|| data_dir(cfg))
}

/// `--profile` > `NEIL_PROFILE` > `global.default_profile` (see `neil_core::config::profile`).
pub fn resolve_profile(cfg: &Config, cli: Option<&str>) -> Result<String> {
    let env = std::env::var(neil_core::config::PROFILE_ENV).ok();
    neil_core::config::active_profile_name(cfg, cli, env.as_deref()).map_err(|e| anyhow!("{e}"))
}

/// Load, validate and wire. Prefer [`build_wire_cfg`] when the config is already loaded.
#[allow(dead_code)]
pub fn build_wire(paths: &[PathBuf], profile: Option<&str>) -> Result<Wire> {
    let cfg = load_validated(paths).map_err(|es| {
        anyhow!(
            es.iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        )
    })?;
    build_wire_cfg(cfg, profile)
}

fn fleet_backend() -> Arc<dyn SessionBackend> {
    Arc::new(crate::tools::ToolingBackend {
        // Mixed fleet: `claude --cloud`, local `claude` and local `opencode` side by side.
        inner: Arc::new(
            FleetBackend::new(
                Arc::new(CloudCliBackend::new()),
                Arc::new(LocalClaudeBackend::new()),
            )
            .with_opencode(Arc::new(LocalOpencodeBackend::new()))
            .with_agents(Arc::new(LocalAgentBackend::new())),
        ),
        file: neil_tools::Registry::default_path(),
        anu_file: neil_anu::AnuFile::default_path(),
    })
}

/// Wire an already loaded and validated config (from [`startup`] or [`cfg_for_cli`]).
pub fn build_wire_cfg(mut cfg: Config, profile: Option<&str>) -> Result<Wire> {
    let dir = data_dir(&cfg);
    crate::plugin::merge_rules(&mut cfg, &dir.join("plugins"));
    let profile = resolve_profile(&cfg, profile)?;
    let w = wire_from(cfg, &dir, fleet_backend(), profile, true)?;
    install_narro(&w, &dir);
    Ok(w)
}

/// [`build_wire_cfg`] for the app itself (it holds the data dir's lock): a damaged
/// database is moved aside and a fresh one opened, with new sessions off
/// ([`Wire::db_note`]). CLI commands use [`build_wire_cfg`] and fail instead.
pub fn build_app_wire(mut cfg: Config, profile: Option<&str>) -> Result<Wire> {
    let dir = data_dir(&cfg);
    crate::plugin::merge_rules(&mut cfg, &dir.join("plugins"));
    let profile = resolve_profile(&cfg, profile)?;
    let (db, note) = open_app_db(&dir)?;
    let w = with_db_note(wire_with(cfg, db, fleet_backend(), profile, true)?, note);
    install_narro(&w, &dir);
    Ok(w)
}

/// Open the app's database; a damaged file is renamed `neil.db.corrupt-<UTC time>` (with
/// its `-wal`/`-shm`), never deleted, and the returned note says so.
fn open_app_db(dir: &Path) -> Result<(Db, Option<String>)> {
    neil_storage::private_data_dir(dir).with_context(|| format!("create {}", dir.display()))?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let (db, moved) = Db::open_or_quarantine(&dir.join("neil.db"), now)?;
    let note = moved.map(|p| {
        format!(
            "the database was damaged and was moved to {}; Neil started with an empty one. Quit and run `neil restore <backup>` to get your sessions back, or restart Neil to go on with the empty one",
            p.display()
        )
    });
    if let Some(n) = &note {
        eprintln!("neil: {n}");
    }
    Ok((db, note))
}

/// New sessions stay off for this run when the database was replaced.
fn with_db_note(mut w: Wire, note: Option<String>) -> Wire {
    if let Some(n) = &note {
        let reason = match w.orchestrator.safe_mode() {
            Some(cfg) => format!("{cfg}; {n}"),
            None => n.clone(),
        };
        w.orchestrator.set_safe_mode(Some(reason));
    }
    w.db_note = note;
    w
}

/// Safe mode (D3): [`safe_config`] over `dir`, no bridges, no browser checks, and an
/// orchestrator that refuses every spawn with `reason`. Existing sessions stay visible
/// and answerable.
pub fn build_safe_wire(dir: &Path, reason: String) -> Result<Wire> {
    let cfg = safe_config();
    let profile = neil_core::config::active_profile_name(&cfg, None, None)
        .unwrap_or_else(|_| neil_core::config::DEFAULT_PROFILE.into());
    let (db, note) = open_app_db(dir)?;
    let w = wire_with(cfg, db, fleet_backend(), profile, false)?;
    w.orchestrator.set_safe_mode(Some(reason));
    Ok(with_db_note(w, note))
}

/// The real Narro adapter (local `narro` CLI), only when `integrations.narro.enabled`.
/// Runs are written under `<data_dir>/narro/<run>/`.
fn install_narro(w: &Wire, dir: &Path) {
    if let Some(n) = w.cfg.integrations.narro.as_ref().filter(|n| n.enabled) {
        w.orchestrator.set_narro(
            Arc::new(neil_narro::CliNarro::new(
                &n.bin,
                std::time::Duration::from_secs(n.timeout_secs),
            )),
            dir.join("narro"),
        );
    }
}

/// Start the hub views of one wiring (plan 3 D16): the one place the app starts each
/// view's background task and builds its loader (`hub::<view>::{spawn, load}`).
#[cfg(feature = "app-handle")]
pub fn start_hub(w: &Wire) -> crate::hub::Hub {
    crate::hub::start(
        w.db.clone(),
        w.bus.clone(),
        w.orchestrator.cfg(),
        Arc::new(Redactor::default()),
        w.runner.clone(),
        {
            let o = w.orchestrator.clone();
            Arc::new(move || o.scope())
        },
    )
}

/// Validate + wire an already-loaded config against an explicit data dir.
#[cfg(feature = "app-handle")]
pub fn build_wire_in(cfg: Config, dir: &Path, backend: Arc<dyn SessionBackend>) -> Result<Wire> {
    validate(&cfg, &validate_ctx()).map_err(join_errors)?;
    let profile = resolve_profile(&cfg, None)?;
    wire_from(cfg, dir, backend, profile, true)
}

/// A wire on `backend` and the data dir `dir`, for tests (no bridges).
#[cfg(test)]
pub(crate) fn wire_for_test(
    cfg: Config,
    dir: &Path,
    backend: Arc<dyn SessionBackend>,
) -> Result<Wire> {
    let profile = resolve_profile(&cfg, None)?;
    wire_from(cfg, dir, backend, profile, false)
}

fn wire_from(
    cfg: Config,
    dir: &Path,
    backend: Arc<dyn SessionBackend>,
    profile: String,
    with_bridges: bool,
) -> Result<Wire> {
    // Owner-only (0700 on unix); an existing looser data dir is tightened.
    neil_storage::private_data_dir(dir).with_context(|| format!("create {}", dir.display()))?;
    let db = Db::open(&dir.join("neil.db"))?;
    wire_with(cfg, db, backend, profile, with_bridges)
}

fn wire_with(
    cfg: Config,
    db: Db,
    backend: Arc<dyn SessionBackend>,
    profile: String,
    with_bridges: bool,
) -> Result<Wire> {
    let cfg = Arc::new(cfg);
    let rules = Arc::new(Rules::compile(&cfg)?);
    let gate = Gate::from_config(&cfg, &GUARD_CEILING)?;
    let bus = EventBus::new(256);
    let writes: Vec<&str> = cfg.write.values().map(|w| w.shape.as_str()).collect();
    let runner = Arc::new(Runner::new(
        ProcessExec::new(),
        RunnerPolicy::with_writes(&writes)?,
        Redactor::default(),
    ));
    // Safe mode runs without bridges (D3).
    let mut bridges: Vec<Arc<dyn CommBridge>> = vec![];
    let mut notifier = None;
    if with_bridges {
        let os_bridge = OsNotifyBridge::with_config(cfg.notify.clone(), Redactor::default());
        // Other features send through `neil_bridge::send_notification`.
        neil_bridge::install_notifier(os_bridge.notifier());
        notifier = Some(os_bridge.notifier());
        bridges.push(Arc::new(os_bridge));
    }
    let orchestrator = Orchestrator::new(Deps {
        cfg: cfg.clone(),
        db: db.clone(),
        bus: bus.clone(),
        backend,
        rules: rules.clone(),
        gate: gate.clone(),
        bridges,
        clock: Arc::new(SystemClock),
        redactor: Arc::new(Redactor::default()),
        profile,
    });
    {
        // Queued work waits (stays queued) while the profile's plan limit is reached.
        let gdb = db.clone();
        orchestrator.set_queue_gate(Arc::new(move |cfg, profile, now| {
            match crate::limits_cmd::queue_gate(&gdb, cfg, profile, now) {
                crate::limits_cmd::Gate::Go => neil_orchestrator::queue::QueueGate::Go,
                crate::limits_cmd::Gate::Wait { until, why } => {
                    neil_orchestrator::queue::QueueGate::Wait { until, why }
                }
            }
        }));
    }
    Ok(Wire {
        gh: GhClient::new(runner.clone()),
        cfg,
        db,
        bus,
        orchestrator,
        rules,
        gate,
        runner,
        notifier,
        archived_cache: Default::default(),
        scope_hidden: Default::default(),
        db_note: None,
    })
}

impl Wire {
    /// Apply a hot change ([`Change::Applied`]) in place: plugin rules merged as in
    /// [`build_wire_cfg`], then the orchestrator (config, rules, gate) and the notifier swap.
    pub fn apply(&self, mut cfg: Config) -> Result<()> {
        let plugins = data_dir(&cfg).join("plugins");
        crate::plugin::merge_rules(&mut cfg, &plugins);
        let notify = cfg.notify.clone();
        self.orchestrator.reload_config(cfg, &GUARD_CEILING)?;
        if let Some(n) = &self.notifier {
            n.set_cfg(notify);
        }
        Ok(())
    }

    pub fn facts(&self, r: &SessionRow, now: i64) -> SessionFacts {
        self.facts_with(r, now, self.db.unread_count(&r.id).unwrap_or(0))
    }

    /// [`Self::facts`] with the unread count already read (the board reads them all at once).
    fn facts_with(&self, r: &SessionRow, now: i64, unread: u32) -> SessionFacts {
        SessionFacts {
            id: r.id.clone(),
            repo: r.repo.clone(),
            status: r.status.as_str().into(),
            state: r.state.clone(),
            light: r.light,
            age_secs: now.saturating_sub(r.created_at).max(0) as u64,
            unread,
            // read-only: what the watchdog last saw on a terminal hosted here
            context: self.orchestrator.context_usage(&r.id),
            blocked_children: 0,
        }
    }

    /// Every stored session the current config lets show (profile `cloud_scope` / `repos`,
    /// see [`neil_core::scope_filter`]): hidden rows stay in the database.
    pub fn views(&self) -> Vec<SessionView> {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let mut rows = self
            .db
            .list_sessions(SessionFilter {
                include_archived: true,
                parent: None,
            })
            .unwrap_or_default();
        let scope = self.orchestrator.scope();
        let mut hidden = 0;
        if !scope.is_noop() {
            rows.retain(|r| {
                let keep = scope.visible_at(&r.profile, &r.location, r.repo.as_deref());
                hidden += usize::from(!keep && r.archived_at.is_none());
                keep
            });
        }
        self.scope_hidden
            .store(hidden, std::sync::atomic::Ordering::Relaxed);
        let rules = self.orchestrator.rules();
        // Status layer (opt-in): newest `session.cloud_status` of each adopted session.
        // One read per kind for all sessions, not one per adopted session (that was
        // O(adopted x events of the kind), ~50 ms a second with 500 adopted rows).
        let adopted: std::collections::HashSet<&neil_core::SessionId> = rows
            .iter()
            .filter(|r| neil_core::cloud_discovery::is_adopted(&r.prompt_sha))
            .map(|r| &r.id)
            .collect();
        let (mut status, mut found) = if adopted.is_empty() {
            Default::default()
        } else {
            (
                self.db
                    .latest_event_data_all("session.cloud_status")
                    .unwrap_or_default(),
                self.db
                    .latest_event_data_all("session.discovered")
                    .unwrap_or_default(),
            )
        };
        status.retain(|id, _| adopted.contains(id));
        found.retain(|id, _| adopted.contains(id));
        // Cloud id of every row, by session id (parent lookups without a scan per row).
        let csid_of: std::collections::HashMap<&neil_core::SessionId, Option<&str>> = rows
            .iter()
            .map(|r| (&r.id, r.cloud_session_id.as_deref()))
            .collect();
        // One query per table, not per session (B4: `views()` was N+1).
        let unread = self.db.unread_counts().unwrap_or_default();
        let mut overlays = self.db.overlays_all().unwrap_or_default();
        let mut all_prs = self.db.prs_all().unwrap_or_default();
        // Manual or AI names (docs/ORGANIZE.md); the stored title is the fallback.
        let names = self.db.session_names().unwrap_or_default();
        // Round 3 rail: newest change and "seen" time per session (one read each).
        let changed = self.db.last_change_all().unwrap_or_default();
        let seen = self.db.last_seen_all().unwrap_or_default();
        let mut cache = self
            .archived_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let rules_key = Arc::as_ptr(&rules) as usize;
        // Live children that wait, per parent: from the rows in hand, not a query per row.
        let blocked = neil_orchestrator::tree::blocked_counts(&rows);
        let mut out: Vec<SessionView> = rows
            .iter()
            .map(|r| {
                let fp = (r.archived_at.is_some()
                    && !neil_core::cloud_discovery::is_adopted(&r.prompt_sha))
                .then(|| {
                    archived_fingerprint(
                        r,
                        rules_key,
                        overlays.get(&r.id),
                        names.get(r.id.as_str()),
                        all_prs.get(&r.id),
                        (
                            unread.get(&r.id).copied(),
                            changed.get(&r.id).copied(),
                            seen.get(&r.id).copied(),
                        ),
                    )
                });
                if let Some(fp) = fp
                    && let Some((f, v)) = cache.map.get(&r.id)
                    && *f == fp
                {
                    let mut v = v.clone();
                    v.facts.age_secs = now.saturating_sub(r.created_at).max(0) as u64;
                    cache.hits += 1;
                    return v;
                }
                let view = self.build_view(
                    r,
                    now,
                    &rules,
                    &csid_of,
                    &status,
                    &found,
                    &unread,
                    &names,
                    &changed,
                    &seen,
                    &mut overlays,
                    &mut all_prs,
                );
                if let Some(fp) = fp {
                    cache.map.insert(r.id.clone(), (fp, view.clone()));
                }
                view
            })
            .collect();
        let archived_now: std::collections::HashSet<&neil_core::SessionId> = rows
            .iter()
            .filter(|r| r.archived_at.is_some())
            .map(|r| &r.id)
            .collect();
        cache.map.retain(|id, _| archived_now.contains(id));
        drop(cache);
        // After the archived cache, which does not key on it.
        // Cloud sessions found on claude.ai have no working directory: read their
        // repository's checkout from the resolver's cache (never scanning here: the scan
        // runs on its own thread, once per config load). One read per repository.
        type Found = (Option<String>, Option<neil_core::checkout::ClonePlan>);
        let reader = self.orchestrator.checkout_reader();
        let mut by_repo: std::collections::HashMap<
            String,
            std::collections::HashMap<String, Found>,
        > = Default::default();
        // Project tags of pasted session links (one read); applied after the archived cache.
        let tags: std::collections::HashMap<String, String> = self
            .db
            .project_tags()
            .unwrap_or_default()
            .into_iter()
            .collect();
        for v in out.iter_mut() {
            v.overlay.project = tags.get(v.facts.id.as_str()).cloned();
            v.facts.blocked_children = blocked.get(&v.facts.id).copied().unwrap_or(0);
            let Some(repo) = v.facts.repo.as_deref().filter(|r| !r.is_empty()) else {
                continue;
            };
            if v.location != neil_core::Location::Cloud || v.work_dir.is_some() || v.archived {
                continue;
            }
            // Keys are cloned only when a repository is first seen.
            if !by_repo
                .get(&v.profile)
                .is_some_and(|m| m.contains_key(repo))
            {
                let (c, plan) = reader.view(&v.profile, repo);
                by_repo.entry(v.profile.clone()).or_default().insert(
                    repo.to_string(),
                    (c.map(|p| p.to_string_lossy().into_owned()), plan),
                );
            }
            let (checkout, plan) = &by_repo[&v.profile][repo];
            v.checkout = checkout.clone();
            v.clone_plan = plan.clone();
        }
        out
    }

    /// Unarchived sessions the last [`Self::views`] hid by profile scope.
    pub fn scope_hidden(&self) -> usize {
        self.scope_hidden.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Times the archived-view cache served a row (tests, bench).
    #[cfg(test)]
    pub fn archived_cache_hits(&self) -> usize {
        self.archived_cache.lock().unwrap().hits
    }

    #[allow(clippy::too_many_arguments)]
    fn build_view(
        &self,
        r: &SessionRow,
        now: i64,
        rules: &Rules,
        csid_of: &std::collections::HashMap<&neil_core::SessionId, Option<&str>>,
        status: &std::collections::HashMap<neil_core::SessionId, serde_json::Value>,
        found: &std::collections::HashMap<neil_core::SessionId, serde_json::Value>,
        unread: &std::collections::HashMap<neil_core::SessionId, u32>,
        names: &std::collections::HashMap<String, String>,
        changed: &std::collections::HashMap<neil_core::SessionId, i64>,
        seen: &std::collections::HashMap<neil_core::SessionId, i64>,
        overlays: &mut std::collections::HashMap<neil_core::SessionId, neil_storage::OverlayRow>,
        all_prs: &mut std::collections::HashMap<
            neil_core::SessionId,
            Vec<neil_storage::PrTrackerRow>,
        >,
    ) -> SessionView {
        let facts = self.facts_with(r, now, unread.get(&r.id).copied().unwrap_or(0));
        let (branch, subagents, status_child, from_api) =
            self.status_bits(r, csid_of, status, found);
        let o = overlays
            .remove(&r.id)
            .unwrap_or_else(|| neil_storage::OverlayRow {
                session_id: r.id.clone(),
                pinned: false,
                muted: false,
                note: None,
                snooze_until: None,
            });
        let prs = all_prs
            .remove(&r.id)
            .unwrap_or_default()
            .into_iter()
            .map(|p| PrView {
                light: rules
                    .flows
                    .evaluate("pr", &p.snapshot)
                    .map(|f| f.light)
                    .unwrap_or(Light::Unknown),
                repo: p.repo,
                number: p.number,
                stage: p.stage,
            })
            .collect();
        SessionView {
            attention: rules.attention(&facts).unwrap_or_default(),
            facts,
            parent: r.parent_id.clone(),
            title: if let Some(n) = names.get(r.id.as_str()) {
                n.clone()
            } else if branch.is_some() || r.state.starts_with("cloud_") {
                r.title.replace("claude/", "")
            } else {
                r.title.clone()
            },
            overlay: Overlay {
                pinned: o.pinned,
                muted: o.muted,
                note: o.note,
                snooze_until: o.snooze_until,
                project: None,
            },
            prs,
            archived: r.archived_at.is_some(),
            profile: r.profile.clone(),
            // Only a well-formed id is passed on; links are built from it later.
            cloud_session_id: r
                .cloud_session_id
                .clone()
                .filter(|c| neil_core::claude_ai::valid_session_id(c)),
            // An unreadable column reads as the default (cloud), like a legacy row.
            location: r.location.parse().unwrap_or_default(),
            work_dir: r.work_dir.clone(),
            checkout: None,
            clone_plan: None,
            // Unreadable reads as claude (every row before the column existed).
            agent: r.agent.parse().unwrap_or_default(),
            // DISCOVERED means "guessed from GitHub"; a row the claude login listed is a
            // plain cloud row (CLOUD badge).
            discovered: neil_core::cloud_discovery::is_adopted(&r.prompt_sha) && !from_api,
            branch,
            subagents,
            status_child,
            last_change: changed.get(&r.id).copied().unwrap_or(r.updated_at),
            last_seen: seen.get(&r.id).copied(),
        }
    }

    /// Branch (discovery event), subagents (own newest status) and whether the parent's
    /// status names this session a child (true link) for one adopted row.
    fn status_bits(
        &self,
        r: &neil_storage::SessionRow,
        csid_of: &std::collections::HashMap<&neil_core::SessionId, Option<&str>>,
        status: &std::collections::HashMap<neil_core::SessionId, serde_json::Value>,
        found: &std::collections::HashMap<neil_core::SessionId, serde_json::Value>,
    ) -> (Option<String>, Vec<neil_board::SubagentView>, bool, bool) {
        if !neil_core::cloud_discovery::is_adopted(&r.prompt_sha) {
            return (None, vec![], false, false);
        }
        let found = found.get(&r.id);
        let branch = found.and_then(|d| d.get("branch")?.as_str().map(str::to_string));
        let subagents = status.get(&r.id).map(subagents_of).unwrap_or_default();
        let from_api = found_by_api(found);
        // `cloud_api`: the service named the parent when the session was found
        let api_child = r.parent_id.as_ref().is_some_and(|p| {
            let named = found
                .filter(|d| d.get("source").and_then(|s| s.as_str()) == Some("cloud_api"))
                .and_then(|d| d.get("parent")?.as_str());
            named.is_some() && csid_of.get(p).is_some_and(|c| *c == named)
        });
        let status_child = api_child
            || r.parent_id.as_ref().is_some_and(|p| {
                let (Some(cid), Some(d)) = (r.cloud_session_id.as_deref(), status.get(p)) else {
                    return false;
                };
                // ids in `children` are bare ids; the row holds `session_<id>`.
                d.get("children")
                    .and_then(|c| c.as_array())
                    .is_some_and(|c| {
                        c.iter().filter_map(|x| x.as_str()).any(|x| {
                            cid == x
                                || cid.strip_prefix("session_")
                                    == Some(x.trim_start_matches("session_"))
                        })
                    })
                    && csid_of.contains_key(p)
            });
        (branch, subagents, status_child, from_api)
    }

    /// Read-only detail for the GUI's center pane and inspector (and the web info route).
    /// The events part of [`Self::detail`] alone (newest [`DETAIL_EVENTS`], oldest first),
    /// for many sessions in one read.
    #[cfg(feature = "app-handle")]
    pub fn events(
        &self,
        ids: &[neil_core::SessionId],
    ) -> std::collections::HashMap<neil_core::SessionId, Vec<neil_core::Event>> {
        self.db
            .last_events_many(ids, DETAIL_EVENTS)
            .unwrap_or_default()
    }

    pub fn detail(&self, id: &neil_core::SessionId) -> neil_ui::SessionDetail {
        // Only the newest 40, read as such (B5: the whole log was read, then cut).
        let events = self.db.last_events(id, DETAIL_EVENTS).unwrap_or_default();
        let rules = self.orchestrator.rules();
        let prs = self
            .db
            .prs_for(id)
            .unwrap_or_default()
            .into_iter()
            .map(|p| neil_ui::PrInfo {
                checks: snap_str(&p.snapshot, "checks"),
                approved: snap_bool(&p.snapshot, "approved"),
                review_requested: snap_bool(&p.snapshot, "review_requested"),
                auto_merge: snap_bool(&p.snapshot, "auto_merge"),
                mergeable: snap_str(&p.snapshot, "mergeable"),
                draft: snap_bool(&p.snapshot, "is_draft"),
                title: snap_str(&p.snapshot, "title").filter(|t| !t.is_empty()),
                additions: p.snapshot.get("additions").and_then(|x| x.as_u64()),
                deletions: p.snapshot.get("deletions").and_then(|x| x.as_u64()),
                head_ref: snap_str(&p.snapshot, "head_ref"),
                checks_failing: p
                    .snapshot
                    .get("checks_failing")
                    .and_then(|x| x.as_u64())
                    .map(|n| n.min(u32::MAX as u64) as u32),
                check_runs: p
                    .snapshot
                    .get("check_runs")
                    .and_then(|x| x.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|c| {
                                Some((
                                    c.get("name")?.as_str()?.to_string(),
                                    c.get("bucket")?.as_str()?.to_string(),
                                ))
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                light: rules
                    .flows
                    .evaluate("pr", &p.snapshot)
                    .map(|f| f.light)
                    .unwrap_or(Light::Unknown),
                problems: p
                    .problems
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default(),
                repo: p.repo,
                number: p.number,
                stage: p.stage,
                updated_at: p.updated_at,
            })
            .collect();
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let usage = self
            .db
            .session_token_hours(
                id.as_str(),
                (now / 3600 - 23) * 3600,
                (now / 3600 + 1) * 3600,
            )
            .unwrap_or_default();
        neil_ui::SessionDetail {
            live: self.orchestrator.is_live(id),
            events,
            prs,
            now,
            usage,
            why: Default::default(),
            environment: self.db.get_session(id).ok().map(|r| r.env_id),
        }
    }

    /// The rule engine's explanation of a session (what `neil explain` prints), as data.
    #[cfg(feature = "app-handle")]
    pub fn why(&self, id: &neil_core::SessionId) -> neil_ui::Why {
        let Ok(row) = self.db.get_session(id) else {
            return Default::default();
        };
        let events = self.db.events_since(id, 0).unwrap_or_default();
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let x = neil_rules::explain(&self.orchestrator.rules(), &events, &self.facts(&row, now));
        neil_ui::Why {
            trace: x
                .trace
                .into_iter()
                .map(|t| (t.from, t.to, t.rule, t.expr))
                .collect(),
            considered: x
                .considered
                .into_iter()
                .map(|c| (c.rule, c.expr, c.result))
                .collect(),
            queues: x.queues,
        }
    }

    /// Terminal snapshot (styled HTML + plain text) of a live session.
    /// `back` lines above the live tail (clamped to what the terminal keeps). The text
    /// is always the live screen: prompts are read from there, never from history.
    #[cfg(feature = "app-handle")]
    pub fn term(&self, id: &neil_core::SessionId, back: usize) -> Option<neil_ui::TermSnap> {
        let (grid, max_back) = self.orchestrator.vt_grid_at(id, back)?;
        Some(neil_ui::TermSnap {
            html: String::new(),
            grid: Some(grid),
            text: self.orchestrator.screen_text(id).unwrap_or_default(),
            back: back.min(max_back),
            max_back,
        })
    }

    /// Notifications Neil sent, newest first (bridge + rule name only; read-only).
    #[cfg(feature = "app-handle")]
    pub fn notices(&self) -> Vec<neil_ui::Notice> {
        self.db
            .recent_events(&["notify.sent"], 50)
            .unwrap_or_default()
            .into_iter()
            .map(|e| neil_ui::Notice {
                at: e.ts.unix_timestamp(),
                bridge: snap_str(&e.data, "bridge").unwrap_or_default(),
                reason: snap_str(&e.data, "reason").unwrap_or_default(),
                session: e.session_id,
            })
            .collect()
    }

    pub fn board(&self, views: &[SessionView], filter: BoardFilter) -> Board {
        let cfg = self.orchestrator.cfg();
        let rank =
            LightRank::from_config(&cfg.light.rank).unwrap_or_else(|_| LightRank::default_rank());
        let groups = user_groups(&self.db);
        build(&BoardInput {
            cfg: &cfg,
            rank: &rank,
            sessions: views,
            now: time::OffsetDateTime::now_utc().unix_timestamp(),
            filter,
            user_groups: &groups,
        })
    }
}

/// Hash of everything an archived row's view is built from, except age (patched on a hit).
fn archived_fingerprint(
    r: &SessionRow,
    rules_key: usize,
    overlay: Option<&neil_storage::OverlayRow>,
    name: Option<&String>,
    prs: Option<&Vec<neil_storage::PrTrackerRow>>,
    times: (Option<u32>, Option<i64>, Option<i64>),
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    rules_key.hash(&mut h);
    (
        (&r.id, &r.parent_id, &r.repo, &r.title, r.status.as_str()),
        (&r.state, r.light.as_str(), &r.cloud_session_id),
        (r.created_at, r.updated_at, r.archived_at, &r.profile),
        (&r.location, &r.work_dir, &r.agent),
    )
        .hash(&mut h);
    if let Some(o) = overlay {
        (o.pinned, o.muted, &o.note, o.snooze_until).hash(&mut h);
    }
    name.hash(&mut h);
    for p in prs.into_iter().flatten() {
        (
            &p.repo,
            p.number,
            &p.stage,
            p.updated_at,
            p.snapshot.to_string(),
        )
            .hash(&mut h);
    }
    times.hash(&mut h);
    h.finish()
}

/// The stored user groups as the board's I/O-free mirror (one query per table).
pub fn user_groups(db: &Db) -> Vec<neil_board::UserGroup> {
    db.groups_all()
        .unwrap_or_default()
        .into_iter()
        .map(|g| neil_board::UserGroup {
            id: g.id,
            title: g.title,
            collapsed: g.collapsed,
            auto: g.source == neil_storage::GroupSource::Auto,
            members: g.members,
        })
        .collect()
}

fn snap_str(v: &serde_json::Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).map(str::to_string)
}

fn snap_bool(v: &serde_json::Value, k: &str) -> Option<bool> {
    v.get(k).and_then(|x| x.as_bool())
}

/// The GUI's profile switch: the orchestrator's in-memory setting (validated there).
#[cfg(feature = "app-handle")]
pub fn profile_switcher(o: Arc<Orchestrator>) -> Arc<neil_ui::handle::SwitchProfileFn> {
    Arc::new(move |name: &str| o.set_active_profile(name).map_err(|e| e.to_string()))
}

/// Hand a link to the browser of `profile` (`None`: the active profile): its
/// `profiles.<p>.browser`, else `global.browser`, else the OS default. The argument is a
/// `BrowserLink`: a `PrLink` or a `ClaudeLink`, checked once more here (fail closed); then
/// `neil_core::browser::open` validates http(s) and starts the argv directly (no shell).
#[cfg(feature = "app-handle")]
pub fn open_in_browser(
    o: &Orchestrator,
    l: &neil_ui::BrowserLink,
    profile: Option<&str>,
) -> Result<(), String> {
    let url = l.checked_url();
    debug_assert!(url.is_some(), "browser link failed its own check");
    let Some(url) = url else {
        return Err("refused: not a GitHub pull request or claude.ai address".into());
    };
    let cfg = o.cfg();
    let name = profile.map_or_else(|| o.active_profile(), str::to_string);
    let browser = neil_core::browser::browser_for(&cfg, cfg.profiles.get(&name));
    neil_core::browser::open(&url, browser.as_deref())
}

/// Log writer that scrubs secrets before bytes reach stderr.
struct RedactWriter(Arc<Redactor>);
impl Write for RedactWriter {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let s = self.0.redact(&String::from_utf8_lossy(b));
        std::io::stderr().write_all(s.as_bytes())?;
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        std::io::stderr().flush()
    }
}

/// Neil's own crates at `info`; libraries (winit, wgpu, vello, …) only at `error`, so their
/// routine warnings do not reach the user.
///
/// `NEIL_LOG` overrides it:
/// - a bare level (`NEIL_LOG=debug`) raises Neil's own crates (`neil`, `neil_*`) to that level
///   and keeps libraries at `warn`, so a debug run is not buried under renderer noise;
/// - `all` or `<level>-all` (`NEIL_LOG=trace-all`) sets every crate to that level (`all` = `debug`);
/// - anything else is a full `target=level` directive list (`NEIL_LOG=info,wgpu=warn`).
///
/// `RUST_LOG` (read when `NEIL_LOG` is unset) is always a raw directive list, as elsewhere.
pub const DEFAULT_LOG: &str = "error,neil=info";

const LEVELS: [&str; 6] = ["trace", "debug", "info", "warn", "error", "off"];

/// The directive string `NEIL_LOG`'s value stands for (see [`DEFAULT_LOG`]).
pub fn neil_log_directives(v: &str) -> String {
    let v = v.trim().to_ascii_lowercase();
    if v == "all" {
        return "debug".into();
    }
    if let Some(l) = v.strip_suffix("-all").filter(|l| LEVELS.contains(l)) {
        return l.into();
    }
    if LEVELS.contains(&v.as_str()) {
        return format!("warn,neil={v}");
    }
    v
}

pub fn log_filter(env: impl Fn(&str) -> Option<String>) -> tracing_subscriber::filter::Targets {
    let neil = env("NEIL_LOG")
        .filter(|v| !v.trim().is_empty())
        .map(|v| neil_log_directives(&v));
    neil.or_else(|| env("RUST_LOG").filter(|v| !v.trim().is_empty()))
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| DEFAULT_LOG.parse().expect("static filter"))
}

pub fn init_tracing() {
    use std::io::IsTerminal;
    // Secret-named env values (GH_TOKEN, ANTHROPIC_API_KEY, ...) are masked from the start.
    neil_runner::register_env_secrets(std::env::vars());
    use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};
    let r = Arc::new(Redactor::default());
    let fmt = tracing_subscriber::fmt::layer()
        .with_ansi(std::io::stderr().is_terminal())
        .with_writer(move || RedactWriter(r.clone()));
    let _ = tracing_subscriber::registry()
        .with(fmt)
        .with(log_filter(|k| std::env::var(k).ok()))
        .try_init();
}

#[cfg(test)]
mod log_tests {
    use tracing::Level;

    #[test]
    fn default_filter_quiets_libraries() {
        let f = super::log_filter(|_| None);
        assert!(f.would_enable("neil_ui::stage", &Level::INFO));
        assert!(f.would_enable("neil", &Level::WARN));
        assert!(!f.would_enable("wgpu_core::device", &Level::WARN));
        assert!(!f.would_enable("winit::platform", &Level::WARN));
        assert!(!f.would_enable("vello", &Level::WARN));
        assert!(f.would_enable("wgpu_core::device", &Level::ERROR));
    }

    #[test]
    fn neil_log_level_raises_neil_only() {
        let f = super::log_filter(|k| (k == "NEIL_LOG").then(|| "debug".to_string()));
        assert!(f.would_enable("neil", &Level::DEBUG));
        assert!(f.would_enable("neil_orchestrator::orchestrator", &Level::DEBUG));
        assert!(f.would_enable("neil_backend::cloud_cli", &Level::DEBUG));
        assert!(!f.would_enable("wgpu_core::device", &Level::INFO));
        assert!(!f.would_enable("naga::front", &Level::DEBUG));
        assert!(f.would_enable("wgpu_core::device", &Level::WARN));
    }

    #[test]
    fn neil_log_all_enables_everything() {
        let f = super::log_filter(|k| (k == "NEIL_LOG").then(|| "trace-all".to_string()));
        assert!(f.would_enable("wgpu", &Level::TRACE));
        assert!(f.would_enable("neil_ui", &Level::TRACE));
        let f = super::log_filter(|k| (k == "NEIL_LOG").then(|| "all".to_string()));
        assert!(f.would_enable("vello", &Level::DEBUG));
    }

    #[test]
    fn neil_log_directive_list_is_raw() {
        let f = super::log_filter(|k| (k == "NEIL_LOG").then(|| "info,wgpu=warn".to_string()));
        assert!(f.would_enable("winit", &Level::INFO));
        assert!(!f.would_enable("wgpu", &Level::INFO));
    }

    #[test]
    fn rust_log_is_raw() {
        let f = super::log_filter(|k| (k == "RUST_LOG").then(|| "warn".to_string()));
        assert!(f.would_enable("wgpu", &Level::WARN));
        assert!(!f.would_enable("neil", &Level::INFO));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    fn mode(p: &std::path::Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    /// Profile scope is applied at view time, from the config in effect: hidden rows stay in
    /// the database and come back when the config does (hot reload, no restart).
    #[test]
    fn scope_filters_every_view_live_and_hides_never_deletes() {
        use neil_core::Light;
        use neil_runner::Redactor;
        use neil_storage::{PrTrackerRow, SessionRow, SessionStatus};
        use std::sync::Arc;
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("data");
        std::fs::create_dir(&data).unwrap();
        // Not the example config: its `[[repos]]` and sources are a scope of their own.
        let toml = format!("[global]\ndata_dir = {:?}\n", data.to_str().unwrap());
        let scoped =
            format!("{toml}\n[profiles.work]\ncloud_scope = [\"acme/*\", \"!acme/secret\"]\n");
        let w = super::build_wire_cfg(neil_core::config::load_str(&scoped).unwrap(), None).unwrap();
        for (id, repo, n) in [
            ("a1", "acme/api", 1),
            ("s1", "acme/secret", 2),
            ("x1", "other/x", 3),
        ] {
            let row = SessionRow {
                id: id.parse().unwrap(),
                parent_id: None,
                env_id: "default".into(),
                repo: Some(repo.into()),
                title: format!("title {id}"),
                status: SessionStatus::Failed,
                state: String::new(),
                light: Light::Green,
                pid: None,
                cloud_session_id: Some(format!("session_{id}")),
                prompt_sha: String::new(),
                created_at: 1_796_256_000,
                updated_at: 1_796_259_600,
                archived_at: None,
                profile: "work".into(),
                location: "cloud".into(),
                work_dir: None,
                agent: "claude".into(),
            };
            w.db.insert_session(&row).unwrap();
            w.db.set_resume_state(&row.id, neil_storage::ResumeState::NotResumable, "cloud")
                .unwrap();
            w.db.upsert_pr(&PrTrackerRow {
                session_id: row.id.clone(),
                repo: repo.into(),
                number: n,
                stage: "open".into(),
                problems: serde_json::json!([]),
                snapshot: serde_json::json!({}),
                updated_at: 1_796_259_600,
            })
            .unwrap();
        }
        let ctx = crate::hub::HubCtx {
            db: w.db.clone(),
            bus: w.bus.clone(),
            cfg: w.orchestrator.cfg(),
            redactor: Arc::new(Redactor::default()),
            runner: w.runner.clone(),
            changed: tokio::sync::broadcast::channel(1).0,
            prs_poke: tokio::sync::Notify::new(),
            config_home: Some(t.path().join("cfg")),
            scope: {
                let o = w.orchestrator.clone();
                Arc::new(move || o.scope())
            },
        };
        let shown = |w: &super::Wire| {
            let mut v: Vec<_> = w.views().into_iter().filter_map(|v| v.facts.repo).collect();
            v.sort();
            let mut prs: Vec<_> = crate::hub::prs::load(&ctx)
                .neil
                .into_iter()
                .map(|p| p.repo)
                .collect();
            prs.sort();
            let mut cli: Vec<_> = crate::sessions::entries(w, false)
                .unwrap()
                .into_iter()
                .map(|e| e.title)
                .collect();
            cli.sort();
            (v, prs, cli)
        };
        let (v, prs, cli) = shown(&w);
        assert_eq!(v, ["acme/api"]);
        assert_eq!(prs, ["acme/api"]);
        assert_eq!(cli, ["title a1"]);
        assert_eq!(w.scope_hidden(), 2);
        assert_eq!(
            crate::sessions::entries(&w, true).unwrap().len(),
            3,
            "--all"
        );
        // The scope leaves the config: everything shows at once, nothing was deleted.
        w.apply(neil_core::config::load_str(&toml).unwrap())
            .unwrap();
        assert!(w.orchestrator.scope().is_noop());
        let (v, prs, cli) = shown(&w);
        assert_eq!((v.len(), prs.len(), cli.len()), (3, 3, 3));
        assert_eq!(w.scope_hidden(), 0);
        // And it comes back.
        w.apply(neil_core::config::load_str(&scoped).unwrap())
            .unwrap();
        assert_eq!(shown(&w).0, ["acme/api"]);
        assert_eq!(w.scope_hidden(), 2);
    }

    #[test]
    fn api_rows_are_not_discovered() {
        use serde_json::json;
        assert!(super::found_by_api(Some(&json!({"source": "cloud_api"}))));
        assert!(!super::found_by_api(Some(&json!({"branch": "claude/x"}))));
        assert!(!super::found_by_api(None));
    }

    /// Improve 8.2: a damaged database never stops the app and is never deleted.
    #[test]
    fn corrupt_db_starts_in_safe_mode() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let junk = b"not a database ".repeat(300);
        std::fs::write(data.join("neil.db"), &junk).unwrap();
        let cfg = neil_core::config::load_str(
            &include_str!("../../../examples/neil.toml")
                .replace("~/.local/share/neil", data.to_str().unwrap()),
        )
        .unwrap();
        // A CLI command leaves the file alone and fails.
        assert!(super::build_wire_cfg(cfg.clone(), None).is_err());
        assert_eq!(std::fs::read(data.join("neil.db")).unwrap(), junk);

        let w = super::build_app_wire(cfg, None).unwrap();
        let note = w.db_note.clone().expect("the move is reported");
        let moved: Vec<_> = std::fs::read_dir(&data)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().contains("neil.db.corrupt-"))
            .collect();
        assert_eq!(moved.len(), 1, "{moved:?}");
        assert_eq!(std::fs::read(&moved[0]).unwrap(), junk, "kept as it was");
        assert!(note.contains(moved[0].to_str().unwrap()), "{note}");
        // fresh database, new sessions off, and the window is told
        assert!(w.db.list_sessions(Default::default()).unwrap().is_empty());
        assert_eq!(w.orchestrator.safe_mode().as_deref(), Some(note.as_str()));
        let mut st =
            super::StartupStatus::ready(super::Source::Files).with_db_note(w.db_note.clone());
        assert!(st.safe);
        assert_eq!(st.problems.len(), 1);
        assert!(st.problems[0].to_string().contains("neil restore"));
        // a hot config change does not hide it
        st.apply(&super::Change::InEffect);
        assert_eq!(st.problems.len(), 1);
        // the next start is a normal one
        drop(w);
        let cfg = neil_core::config::load_str(
            &include_str!("../../../examples/neil.toml")
                .replace("~/.local/share/neil", data.to_str().unwrap()),
        )
        .unwrap();
        let w = super::build_app_wire(cfg, None).unwrap();
        assert_eq!(w.db_note, None);
        assert_eq!(w.orchestrator.safe_mode(), None);
    }

    #[test]
    fn data_dir_and_db_are_owner_only() {
        let t = tempfile::tempdir().unwrap();
        let cfg_path = t.path().join("neil.toml");
        let fresh = t.path().join("fresh/data");
        let cfg = include_str!("../../../examples/neil.toml")
            .replace("~/.local/share/neil", fresh.to_str().unwrap());
        std::fs::write(&cfg_path, &cfg).unwrap();
        let w = super::build_wire(std::slice::from_ref(&cfg_path), None).unwrap();
        assert_eq!(mode(&fresh), 0o700);
        assert_eq!(mode(&fresh.join("neil.db")), 0o600);
        drop(w);
        // an existing world-readable data dir is tightened
        let loose = t.path().join("loose");
        std::fs::create_dir(&loose).unwrap();
        std::fs::set_permissions(&loose, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(
            &cfg_path,
            cfg.replace(fresh.to_str().unwrap(), loose.to_str().unwrap()),
        )
        .unwrap();
        let _w = super::build_wire(&[cfg_path], None).unwrap();
        assert_eq!(mode(&loose), 0o700);
    }
}

#[cfg(test)]
mod startup_tests {
    use super::*;

    fn write(dir: &Path, name: &str, s: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, s).unwrap();
        p
    }

    #[test]
    fn no_file_is_ready_on_defaults() {
        let t = tempfile::tempdir().unwrap();
        match startup(&[t.path().join("missing.toml")]) {
            Startup::Ready(cfg, Source::Defaults) => {
                let mut want = Config::default();
                neil_core::config::ensure_spawn_wizard(&mut want);
                assert_eq!(cfg, want);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn valid_file_is_ready_from_files() {
        let t = tempfile::tempdir().unwrap();
        let p = write(
            t.path(),
            "neil.toml",
            "[global]\nmax_concurrent_sessions = 2\n",
        );
        assert!(matches!(startup(&[p]), Startup::Ready(_, Source::Files)));
    }

    #[test]
    fn parse_error_is_safe_with_position() {
        let t = tempfile::tempdir().unwrap();
        let p = write(t.path(), "neil.toml", "[global]\nmax_sessions = 3\n");
        let Startup::Safe(es) = startup(std::slice::from_ref(&p)) else {
            panic!("expected safe mode");
        };
        assert_eq!(es[0].file.as_deref(), Some(p.as_path()));
        assert_eq!(es[0].line, Some(2));
        assert!(
            es[0].to_string().contains("max_concurrent_sessions"),
            "{}",
            es[0]
        );
    }

    #[test]
    fn validation_error_is_safe_and_located() {
        let t = tempfile::tempdir().unwrap();
        let src = "# top\n[global]\nmax_concurrent_sessions = 2\ndefault_environment = \"nope\"\n\n[[environments]]\nid = \"a\"\ncloud_env_id = \"env_1\"\n";
        let p = write(t.path(), "neil.toml", src);
        let Startup::Safe(es) = startup(std::slice::from_ref(&p)) else {
            panic!("expected safe mode");
        };
        let e = es
            .iter()
            .find(|e| e.to_string().contains("default_environment"))
            .unwrap_or_else(|| panic!("{es:?}"));
        assert_eq!(e.file.as_deref(), Some(p.as_path()));
        assert_eq!((e.line, e.col), (Some(4), Some(1)));
    }

    #[test]
    fn locate_key_shapes() {
        let src = "[global]\n  data_dir = \"x\"\n\n[[repos]]\nslug = \"a/b\"\nenvironment = \"e1\"\n\n[[repos]]\nslug = \"c/d\"\nenvironment = \"e2\"\n\n[profiles.work]\nclaude_bin = \"c\"\n";
        assert_eq!(locate_key(src, "global.data_dir"), Some((2, 3)));
        assert_eq!(locate_key(src, "repos[c/d].environment"), Some((10, 1)));
        assert_eq!(locate_key(src, "repos[a/b].environment"), Some((6, 1)));
        assert_eq!(locate_key(src, "profiles.work.claude_bin"), Some((13, 1)));
        // the table itself when the key is not written
        assert_eq!(locate_key(src, "profiles.work"), Some((12, 1)));
        // absent: best effort gives up
        assert_eq!(locate_key(src, "global.max_concurrent_sessions"), None);
        assert_eq!(locate_key(src, "backup.keep"), None);
        // a dotted key in the root table
        assert_eq!(locate_key("backup.keep = 0\n", "backup.keep"), Some((1, 1)));
    }

    #[test]
    fn locate_validation_errors_names_file_without_line() {
        let t = tempfile::tempdir().unwrap();
        let p = write(t.path(), "neil.toml", "");
        let es = locate_validation_errors(
            vec![ConfigError::invalid("global.default_environment", "x")],
            std::slice::from_ref(&p),
        );
        assert_eq!(es[0].file.as_deref(), Some(p.as_path()));
        assert_eq!(es[0].line, None);
        let none = locate_validation_errors(vec![ConfigError::invalid("a.b", "x")], &[]);
        assert_eq!(none[0].file, None);
    }

    #[test]
    fn safe_config_runs_nothing_on_its_own() {
        let c = safe_config();
        assert!(!c.surface.web.enabled && !c.surface.remote.enabled);
        assert!(c.integrations.narro.is_none());
        assert!(c.source.is_empty() && c.backup.is_none() && !c.update.auto);
        assert!(validate(&c, &validate_ctx()).is_ok());
    }

    #[test]
    fn safe_data_dir_reads_broken_file_leniently() {
        let t = tempfile::tempdir().unwrap();
        let p = write(
            t.path(),
            "a.toml",
            "[global]\ndata_dir = \"/srv/neil\"\nbogus = 1\n",
        );
        let d = safe_data_dir(std::slice::from_ref(&p));
        assert_eq!(d.dir, PathBuf::from("/srv/neil"));
        assert_eq!(d.note, None);
        // unreadable file that sets data_dir: default dir plus a note
        write(t.path(), "a.toml", "[global\ndata_dir = \"/srv/neil\"\n");
        let d = safe_data_dir(std::slice::from_ref(&p));
        assert_ne!(d.dir, PathBuf::from("/srv/neil"));
        assert!(d.note.unwrap().contains("data_dir"));
        // ./neil.toml is never trusted for it
        let d = safe_data_dir(&[PathBuf::from("neil.toml")]);
        assert_eq!(d.note, None);
    }

    fn bad(m: &str) -> Startup {
        Startup::Safe(vec![Located {
            file: None,
            line: None,
            col: None,
            err: ConfigError::Io(m.into()),
        }])
    }

    /// The file is fixed after the start read it broken but before the watch exists: the
    /// first poll must still leave safe mode.
    #[test]
    fn edit_before_the_watch_starts_is_seen_by_the_first_poll() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("neil.toml");
        std::fs::write(&p, "[global]\nmax_concurrent_sessions = 3\n").unwrap();
        let mut w = ConfigWatch::new(std::slice::from_ref(&p), bad("was broken"));
        assert!(matches!(w.poll(), Some(Change::LeaveSafe(..))));
        assert!(w.poll().is_none());
        // nothing happened before a watch on a good config: the first poll reports nothing
        let ready = startup(std::slice::from_ref(&p));
        assert!(matches!(ready, Startup::Ready(..)));
        let mut w = ConfigWatch::new(std::slice::from_ref(&p), ready);
        assert!(w.poll().is_none());
    }

    #[test]
    fn changes_between_outcomes() {
        let ready = Startup::Ready(Config::default(), Source::Defaults);
        let mut other = Config::default();
        other.global.max_concurrent_sessions = 1;
        let ready2 = Startup::Ready(other.clone(), Source::Files);
        assert!(matches!(
            change(&bad("a"), &ready),
            Some(Change::LeaveSafe(..))
        ));
        assert!(matches!(
            change(&bad("a"), &bad("b")),
            Some(Change::SafeChanged(_))
        ));
        assert_eq!(change(&bad("a"), &bad("a")), None);
        assert_eq!(change(&ready, &ready2), Some(Change::Applied(other)));
        let mut moved = Config::default();
        moved.global.data_dir = "/elsewhere".into();
        assert_eq!(
            change(&ready, &Startup::Ready(moved, Source::Files)),
            Some(Change::RestartNeeded(vec!["global.data_dir"]))
        );
        assert_eq!(change(&ready, &ready), None);
        assert!(matches!(
            change(&ready, &bad("a")),
            Some(Change::BecameInvalid(_))
        ));
    }

    #[test]
    fn watch_follows_file() {
        let t = tempfile::tempdir().unwrap();
        let p = write(t.path(), "neil.toml", "[global]\nmax_sessions = 3\n");
        let paths = vec![p.clone()];
        let mut w = ConfigWatch::new(&paths, startup(&paths));
        assert_eq!(w.poll(), None, "unchanged file");
        write(
            t.path(),
            "neil.toml",
            "[global]\nmax_concurrent_sessions = 3\n",
        );
        assert!(matches!(
            w.poll(),
            Some(Change::LeaveSafe(_, Source::Files))
        ));
        // running on that config now: a hot edit applies and becomes what runs
        write(
            t.path(),
            "neil.toml",
            "[global]\nmax_concurrent_sessions = 2\n",
        );
        assert!(
            matches!(w.poll(), Some(Change::Applied(c)) if c.global.max_concurrent_sessions == 2)
        );
        assert_eq!(w.poll(), None, "applied: nothing pending");
        // a data_dir edit needs a restart, a revert clears it
        let moved = "[global]\nmax_concurrent_sessions = 2\ndata_dir = \"/x\"\n";
        write(t.path(), "neil.toml", moved);
        assert_eq!(
            w.poll(),
            Some(Change::RestartNeeded(vec!["global.data_dir"]))
        );
        write(
            t.path(),
            "neil.toml",
            "[global]\nmax_concurrent_sessions = 2\n",
        );
        assert_eq!(w.poll(), Some(Change::InEffect));
        // breaking it on a running app is a banner only; fixing it with a hot edit applies
        write(t.path(), "neil.toml", "oops");
        assert!(matches!(w.poll(), Some(Change::BecameInvalid(_))));
        write(
            t.path(),
            "neil.toml",
            "[global]\nmax_concurrent_sessions = 5\n",
        );
        assert!(matches!(w.poll(), Some(Change::Applied(_))));
        // the file disappearing means defaults: hot too (same data_dir)
        std::fs::remove_file(&p).unwrap();
        // (built-in defaults, which carry the built-in spawn wizard `Config::default()` lacks)
        assert!(
            matches!(w.poll(), Some(Change::Applied(c)) if c.global == Config::default().global)
        );
    }

    /// AC5: a safe-mode host whose file gets fixed is re-wired in full on the same data dir
    /// (what the open window swaps to), with spawning allowed again.
    #[test]
    fn fixed_file_leaves_safe_mode_and_wires_in_full() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("data");
        let good = format!("[global]\ndata_dir = {:?}\n", data.to_str().unwrap());
        let p = write(t.path(), "neil.toml", &good.replace("data_dir", "data_dri"));
        let paths = vec![p];
        let Startup::Safe(problems) = startup(&paths) else {
            panic!("broken file must be safe mode")
        };
        let safe = build_safe_wire(&data, safe_reason(&problems)).unwrap();
        assert!(safe.orchestrator.safe_mode().is_some());
        let mut watch = ConfigWatch::new(&paths, Startup::Safe(problems));
        let mut status = StartupStatus::safe(vec![], None);
        write(t.path(), "neil.toml", &good);
        let c = watch.poll().expect("fix is seen");
        status.apply(&c);
        assert!(status.problems.is_empty());
        let Change::LeaveSafe(cfg, source) = c else {
            panic!("expected LeaveSafe, got {c:?}")
        };
        assert_eq!(source, Source::Files);
        drop(safe);
        let full = build_wire_cfg(cfg, None).unwrap();
        assert_eq!(full.orchestrator.safe_mode(), None);
        assert_eq!(data_dir(&full.cfg), data);
        // the full app watches from the valid config: no further change until an edit
        assert_eq!(watch.poll(), None);
    }

    #[test]
    fn status_folds_changes() {
        let mut s = StartupStatus::safe(vec![], None);
        s.apply(&Change::LeaveSafe(Config::default(), Source::Defaults));
        assert!(s.restart_needed && s.defaults && s.problems.is_empty());
        let mut r = StartupStatus::ready(Source::Files);
        r.apply(&Change::RestartNeeded(vec!["bind"]));
        assert!(r.restart_needed);
        r.apply(&Change::InEffect);
        assert!(!r.restart_needed && !r.safe);
        // an applied change clears an earlier restart note
        r.apply(&Change::RestartNeeded(vec!["bind"]));
        r.apply(&Change::Applied(Config::default()));
        assert!(!r.restart_needed && r.problems.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn profile_data_dir_for_prefs_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("p/data");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cfg =
            neil_core::config::load_str(&format!("[profiles.p]\ndata_dir = \"{}\"\n", d.display()))
                .unwrap();
        assert_eq!(prefs_dir(&cfg, "p"), d);
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&d), 0o700);
        // A missing one is created 0700 as well.
        let n = t.path().join("q/new");
        let cfg =
            neil_core::config::load_str(&format!("[profiles.q]\ndata_dir = \"{}\"\n", n.display()))
                .unwrap();
        prefs_dir(&cfg, "q");
        assert_eq!(mode(&n), 0o700);
    }
}

/// True when the `session.discovered` event came from the `cloud_api` source (the session list
/// of the claude login), not from GitHub discovery.
pub(crate) fn found_by_api(found: Option<&serde_json::Value>) -> bool {
    found.and_then(|d| d.get("source")?.as_str()) == Some("cloud_api")
}

/// `subagents` of a `session.cloud_status` event: `[{id,type,state running|done}]`.
pub fn subagents_of(d: &serde_json::Value) -> Vec<neil_board::SubagentView> {
    d.get("subagents")
        .and_then(|a| a.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    let id = x.get("id")?.as_str()?.to_string();
                    let kind = x.get("type").and_then(|t| t.as_str()).unwrap_or("subagent");
                    Some(neil_board::SubagentView {
                        id,
                        kind: kind.chars().take(32).collect(),
                        running: x.get("state").and_then(|s| s.as_str()) == Some("running"),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "board_read_bench.rs"]
mod board_read_bench;
