//! Composition root: config → validated → everything wired.
use anyhow::{Context, Result, anyhow};
use neil_backend::{CloudCliBackend, SessionBackend};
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
    fields: &["id", "title", "light", "state", "repo", "unread", "pinned"],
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
    let d = &cfg.global.data_dir;
    match (d.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(h)) => Path::new(&h).join(rest),
        _ => PathBuf::from(d),
    }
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

pub fn build_wire(paths: &[PathBuf]) -> Result<Wire> {
    let cfg = load_validated(paths).map_err(join_errors)?;
    let dir = data_dir(&cfg);
    wire_from(cfg, &dir, Arc::new(CloudCliBackend::new()))
}

/// Validate + wire an already-loaded config against an explicit data dir.
#[cfg(feature = "gui")]
pub fn build_wire_in(cfg: Config, dir: &Path, backend: Arc<dyn SessionBackend>) -> Result<Wire> {
    let ctx = ValidateCtx {
        ceiling: &GUARD_CEILING,
        compile_expr: &neil_rules::compile_check,
    };
    validate(&cfg, &ctx).map_err(join_errors)?;
    wire_from(cfg, dir, backend)
}

fn wire_from(cfg: Config, dir: &Path, backend: Arc<dyn SessionBackend>) -> Result<Wire> {
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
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
    let bridges: Vec<Arc<dyn CommBridge>> =
        vec![Arc::new(OsNotifyBridge::new(Redactor::default()))];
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
            context_pct: None,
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
        }
    }

    /// Terminal snapshot (styled HTML + plain text) of a live session.
    #[cfg(feature = "gui")]
    pub fn term(&self, id: &neil_core::SessionId) -> Option<neil_ui::TermSnap> {
        Some(neil_ui::TermSnap {
            html: self.orchestrator.vt_html(id)?,
            text: self.orchestrator.screen_text(id).unwrap_or_default(),
        })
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
