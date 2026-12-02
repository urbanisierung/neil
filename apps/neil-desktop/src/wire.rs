//! Composition root: config → validated → everything wired.
use anyhow::{Context, Result, anyhow};
use neil_backend::{CloudCliBackend, FleetBackend, LocalClaudeBackend, SessionBackend};
use neil_board::{Board, BoardFilter, BoardInput, Gate, Overlay, PrView, SessionView, build};
use neil_bridge::{CommBridge, OsNotifyBridge};
use neil_core::{
    ConfigError, EventBus, Light, LightRank,
    config::{Config, GuardCeiling, ValidateCtx, default_paths, load_layered, validate},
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
    pub cfg: Arc<Config>,
    pub db: Db,
    pub bus: EventBus,
    pub orchestrator: Arc<Orchestrator>,
    pub rules: Arc<Rules>,
    pub gate: Gate,
    pub runner: Arc<Runner<ProcessExec>>,
    #[allow(dead_code)]
    pub gh: GhClient<ProcessExec>,
}

pub fn data_dir(cfg: &Config) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    neil_core::config::expand_home(&cfg.global.data_dir, home.as_deref())
}

/// Load layered config and run full validation; returns every error.
pub fn load_validated(paths: &[PathBuf]) -> Result<Config, Vec<ConfigError>> {
    let cfg = load_layered(paths).map_err(|e| vec![e])?;
    let ctx = ValidateCtx {
        ceiling: &GUARD_CEILING,
        compile_expr: &neil_rules::compile_check,
    };
    validate(&cfg, &ctx)?;
    Ok(cfg)
}

pub fn config_paths(explicit: Option<&Path>) -> Vec<PathBuf> {
    default_paths(explicit)
}

fn join_errors(es: Vec<ConfigError>) -> anyhow::Error {
    anyhow!(
        es.iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    )
}

#[cfg(feature = "gui")]
/// Where UI preferences live: the profile's `data_dir` if set, else `global.data_dir`.
pub fn prefs_dir(cfg: &Config, profile: &str) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    neil_core::config::profile(cfg, profile)
        .and_then(|p| p.data_dir.clone())
        .map(|d| neil_core::config::expand_home(&d, home.as_deref()))
        .unwrap_or_else(|| data_dir(cfg))
}

/// `--profile` > `NEIL_PROFILE` > `global.default_profile` (see `neil_core::config::profile`).
pub fn resolve_profile(cfg: &Config, cli: Option<&str>) -> Result<String> {
    let env = std::env::var(neil_core::config::PROFILE_ENV).ok();
    neil_core::config::active_profile_name(cfg, cli, env.as_deref()).map_err(|e| anyhow!("{e}"))
}

pub fn build_wire(paths: &[PathBuf], profile: Option<&str>) -> Result<Wire> {
    let mut cfg = load_validated(paths).map_err(join_errors)?;
    let dir = data_dir(&cfg);
    crate::plugin::merge_rules(&mut cfg, &dir.join("plugins"));
    let profile = resolve_profile(&cfg, profile)?;
    let backend = Arc::new(crate::tools::ToolingBackend {
        // Mixed fleet: `claude --cloud` sessions and local `claude` sessions side by side.
        inner: Arc::new(FleetBackend::new(
            Arc::new(CloudCliBackend::new()),
            Arc::new(LocalClaudeBackend::new()),
        )),
        file: neil_tools::Registry::default_path(),
        anu_file: neil_anu::AnuFile::default_path(),
    });
    let w = wire_from(cfg, &dir, backend, profile)?;
    install_narro(&w, &dir);
    Ok(w)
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

/// Validate + wire an already-loaded config against an explicit data dir.
#[cfg(feature = "gui")]
pub fn build_wire_in(cfg: Config, dir: &Path, backend: Arc<dyn SessionBackend>) -> Result<Wire> {
    let ctx = ValidateCtx {
        ceiling: &GUARD_CEILING,
        compile_expr: &neil_rules::compile_check,
    };
    validate(&cfg, &ctx).map_err(join_errors)?;
    let profile = resolve_profile(&cfg, None)?;
    wire_from(cfg, dir, backend, profile)
}

fn wire_from(
    cfg: Config,
    dir: &Path,
    backend: Arc<dyn SessionBackend>,
    profile: String,
) -> Result<Wire> {
    // Owner-only (0700 on unix); an existing looser data dir is tightened.
    neil_storage::private_data_dir(dir).with_context(|| format!("create {}", dir.display()))?;
    let db = Db::open(&dir.join("neil.db"))?;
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
    let os_bridge = OsNotifyBridge::with_config(cfg.notify.clone(), Redactor::default());
    // Other features send through `neil_bridge::send_notification`.
    neil_bridge::install_notifier(os_bridge.notifier());
    let bridges: Vec<Arc<dyn CommBridge>> = vec![Arc::new(os_bridge)];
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
    Ok(Wire {
        gh: GhClient::new(runner.clone()),
        cfg,
        db,
        bus,
        orchestrator,
        rules,
        gate,
        runner,
    })
}

impl Wire {
    pub fn facts(&self, r: &SessionRow, now: i64) -> SessionFacts {
        SessionFacts {
            id: r.id.clone(),
            repo: r.repo.clone(),
            status: r.status.as_str().into(),
            state: r.state.clone(),
            light: r.light,
            age_secs: now.saturating_sub(r.created_at).max(0) as u64,
            unread: self.db.unread_count(&r.id).unwrap_or(0),
            // read-only: what the watchdog last saw on a terminal hosted here
            context_pct: self.orchestrator.context_pct(&r.id),
        }
    }

    pub fn views(&self) -> Vec<SessionView> {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let rows = self
            .db
            .list_sessions(SessionFilter {
                include_archived: true,
                parent: None,
            })
            .unwrap_or_default();
        rows.iter()
            .map(|r| {
                let facts = self.facts(r, now);
                let o = self
                    .db
                    .get_overlay(&r.id)
                    .unwrap_or_else(|_| neil_storage::OverlayRow {
                        session_id: r.id.clone(),
                        pinned: false,
                        muted: false,
                        note: None,
                        snooze_until: None,
                    });
                let prs = self
                    .db
                    .prs_for(&r.id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| PrView {
                        light: self
                            .rules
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
                    attention: self.rules.attention(&facts).unwrap_or_default(),
                    facts,
                    parent: r.parent_id.clone(),
                    title: r.title.clone(),
                    overlay: Overlay {
                        pinned: o.pinned,
                        muted: o.muted,
                        note: o.note,
                        snooze_until: o.snooze_until,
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
                }
            })
            .collect()
    }

    /// Read-only detail for the GUI's center pane and inspector.
    #[cfg(feature = "gui")]
    pub fn detail(&self, id: &neil_core::SessionId) -> neil_ui::SessionDetail {
        let mut events = self.db.events_since(id, 0).unwrap_or_default();
        let skip = events.len().saturating_sub(40);
        events.drain(..skip);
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
                light: self
                    .rules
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
        neil_ui::SessionDetail {
            live: self.orchestrator.is_live(id),
            events,
            prs,
            now: time::OffsetDateTime::now_utc().unix_timestamp(),
            why: Default::default(),
        }
    }

    /// The rule engine's explanation of a session (what `neil explain` prints), as data.
    #[cfg(feature = "gui")]
    pub fn why(&self, id: &neil_core::SessionId) -> neil_ui::Why {
        let Ok(row) = self.db.get_session(id) else {
            return Default::default();
        };
        let events = self.db.events_since(id, 0).unwrap_or_default();
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let x = neil_rules::explain(&self.rules, &events, &self.facts(&row, now));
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
    #[cfg(feature = "gui")]
    pub fn term(&self, id: &neil_core::SessionId, back: usize) -> Option<neil_ui::TermSnap> {
        let (html, max_back) = self.orchestrator.vt_html_at(id, back)?;
        Some(neil_ui::TermSnap {
            html,
            text: self.orchestrator.screen_text(id).unwrap_or_default(),
            back: back.min(max_back),
            max_back,
        })
    }

    /// Notifications Neil sent, newest first (bridge + rule name only; read-only).
    #[cfg(feature = "gui")]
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
        let rank = LightRank::from_config(&self.cfg.light.rank)
            .unwrap_or_else(|_| LightRank::default_rank());
        build(&BoardInput {
            cfg: &self.cfg,
            rank: &rank,
            sessions: views,
            now: time::OffsetDateTime::now_utc().unix_timestamp(),
            filter,
        })
    }
}

#[cfg(feature = "gui")]
fn snap_str(v: &serde_json::Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).map(str::to_string)
}

#[cfg(feature = "gui")]
fn snap_bool(v: &serde_json::Value, k: &str) -> Option<bool> {
    v.get(k).and_then(|x| x.as_bool())
}

/// The GUI's profile switch: the orchestrator's in-memory setting (validated there).
#[cfg(feature = "gui")]
pub fn profile_switcher(o: Arc<Orchestrator>) -> Arc<neil_ui::gui::SwitchProfileFn> {
    Arc::new(move |name: &str| o.set_active_profile(name).map_err(|e| e.to_string()))
}

/// Hand a URL to the system browser. The argument is a `BrowserLink`: a `PrLink`
/// (`https://github.com/<owner>/<name>/pull/<n>`) or a `ClaudeLink` built by
/// `neil_core::claude_ai`. The URL is checked once more here (fail closed) and passed as
/// one argv entry to a fixed program (no shell).
#[cfg(feature = "gui")]
pub fn open_in_browser(l: &neil_ui::BrowserLink) -> Result<(), String> {
    let url = l.checked_url();
    debug_assert!(url.is_some(), "browser link failed its own check");
    let Some(url) = url else {
        return Err("refused: not a GitHub pull request or claude.ai address".into());
    };
    #[cfg(target_os = "macos")]
    const PROG: &str = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    const PROG: &str = "xdg-open";
    #[cfg(unix)]
    {
        use std::process::{Command, Stdio};
        let mut child = Command::new(PROG)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("could not start {PROG}: {e}"))?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = url;
        Err("opening a browser is not supported on this platform".into())
    }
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

pub fn init_tracing() {
    let r = Arc::new(Redactor::default());
    let _ = tracing_subscriber::fmt()
        .with_writer(move || RedactWriter(r.clone()))
        .try_init();
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    fn mode(p: &std::path::Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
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
