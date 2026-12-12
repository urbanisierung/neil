//! Browser checks (screenshots, smoke UI test) through Narro for one session, on the user's
//! explicit request in the local window only. Results are session events; screenshots are
//! files under the Narro root (paths only in the DB). See `docs/NARRO.md`.
use crate::orchestrator::{OrchError, Orchestrator, lock};
use neil_board::Surface;
use neil_core::SessionId;
use neil_narro::{
    CheckKind, Finding, Job, NarroClient, NarroError, Severity, Summary, TargetUrl, Verdict,
    Viewport, check_shot,
    findings::{MAX_EVIDENCE, cut as fcut},
    off_allowlist, strip_query,
};
use serde_json::json;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

/// Event kinds written by a check.
pub const EV_REQUESTED: &str = "narro.requested";
pub const EV_RESULT: &str = "narro.result";
/// At most this many screenshots are kept per run.
pub const MAX_SHOTS: usize = 4;

#[derive(Default)]
pub(crate) struct NarroSlot {
    client: OnceLock<(Arc<dyn NarroClient>, PathBuf)>,
    busy: Mutex<HashSet<SessionId>>,
}

/// What a finished check reported (the same facts as the `narro.result` event).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NarroReport {
    pub run: String,
    pub verdict: Verdict,
    pub summary: Summary,
    pub shots: Vec<PathBuf>,
    pub error: Option<String>,
}

/// Releases the per-session "check running" mark on every exit path.
struct Busy<'a>(&'a Mutex<HashSet<SessionId>>, SessionId);
impl Drop for Busy<'_> {
    fn drop(&mut self) {
        lock(self.0).remove(&self.1);
    }
}

fn cut(s: &str, n: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(n).collect()
}

impl Orchestrator {
    /// Installs the adapter and the directory runs are written under (`<data_dir>/narro`).
    /// Once per process; a second call is ignored.
    pub fn set_narro(&self, client: Arc<dyn NarroClient>, root: PathBuf) {
        let _ = self.narro.client.set((client, root));
    }

    /// Whether checks can run at all: config on, adapter installed.
    pub fn narro_enabled(&self) -> bool {
        self.d
            .cfg
            .integrations
            .narro
            .as_ref()
            .is_some_and(|n| n.enabled)
            && self.narro.client.get().is_some()
    }

    /// Run a screenshot or a smoke UI test against `url` for session `id`.
    ///
    /// Refused (nothing runs, nothing is written) unless: the local window asked, the
    /// integration is enabled, an adapter is installed, the session exists, the URL's host is
    /// on `integrations.narro.allowed_hosts`, and no other check runs for this session. The
    /// URL always comes from the user (typed or confirmed in the prompt bar); Neil never picks
    /// a target on its own. A check that started always ends with a `narro.result` event,
    /// `verdict = "error"` when the check itself failed.
    pub async fn narro_check(
        &self,
        id: &SessionId,
        kind: CheckKind,
        url: &str,
        via: Surface,
    ) -> Result<NarroReport, OrchError> {
        if via != Surface::Local {
            return Err(OrchError::Denied("browser checks are local only"));
        }
        let all = self.cfg();
        let Some(cfg) = all.integrations.narro.as_ref().filter(|n| n.enabled) else {
            return Err(OrchError::Denied(
                "the Narro integration is off (integrations.narro)",
            ));
        };
        let Some((client, root)) = self.narro.client.get() else {
            return Err(OrchError::Denied("no Narro adapter installed"));
        };
        let row = self.d.db.get_session(id)?;
        // A profile can narrow the hosts for its sessions (`profiles.<p>.narro_hosts`).
        let allowed: Vec<String> = match neil_core::config::profile(&all, &row.profile)
            .and_then(|p| p.narro_hosts.clone())
        {
            Some(only) => cfg
                .allowed_hosts
                .iter()
                .filter(|h| only.contains(h))
                .cloned()
                .collect(),
            None => cfg.allowed_hosts.clone(),
        };
        let url = TargetUrl::new(url, &allowed)?;
        let viewport = Viewport::parse(&cfg.viewport)?;
        {
            // One check at a time in this process: each one is a browser.
            let mut busy = lock(&self.narro.busy);
            if !busy.is_empty() {
                return Err(OrchError::Denied(
                    "another browser check is running; one at a time",
                ));
            }
            busy.insert(id.clone());
        }
        let _busy = Busy(&self.narro.busy, id.clone());
        // Unique and never reused: `create_dir` fails if the directory already exists.
        let run = uuid::Uuid::now_v7().simple().to_string();
        let work_dir = root.join(&run);
        std::fs::create_dir_all(root)
            .and_then(|_| std::fs::create_dir(&work_dir))
            .map_err(|e| NarroError::Failed(format!("run directory: {e}")))?;
        // A query can carry a token or signature: stored and shown without it.
        let shown = self.d.redactor.redact(url.without_query());
        self.emit(
            id,
            EV_REQUESTED,
            json!({"run": run, "kind": kind.as_str(), "url": shown}),
        )
        .await;
        let job = Job {
            kind,
            url: url.clone(),
            viewport,
            full_page: false,
            work_dir: work_dir.clone(),
        };
        // Each Narro command has its own timeout; this bounds the whole check (a UI test is
        // three commands).
        let total = Duration::from_secs(cfg.timeout_secs.saturating_mul(3).saturating_add(10));
        let res = match tokio::time::timeout(total, client.run(&job)).await {
            Ok(r) => r,
            Err(_) => {
                // The run was cut off mid-way: stop whatever browser it left behind.
                client.cleanup(&job).await;
                Err(NarroError::Timeout(total.as_secs()))
            }
        };
        let red = &self.d.redactor;
        let report = match res.and_then(|o| {
            // Trust nothing the adapter reports: every path is checked again.
            let shots = o
                .shots
                .iter()
                .take(MAX_SHOTS)
                .map(|p| check_shot(&work_dir, p))
                .collect::<Result<Vec<_>, _>>()?;
            // Redact whole values first, then cut (a cut token would escape the patterns).
            let mut findings: Vec<Finding> = o
                .findings
                .into_iter()
                .map(|mut f| {
                    f.evidence = fcut(&red.redact(&f.evidence), MAX_EVIDENCE);
                    f.url = fcut(&red.redact(strip_query(&f.url)), 300);
                    f
                })
                .collect();
            // The allowlist governs where a check starts; say so when the page went elsewhere.
            for host in off_allowlist(&findings, &allowed).into_iter().take(5) {
                findings.insert(
                    0,
                    Finding {
                        rule: "off-allowlist".into(),
                        severity: Severity::Error,
                        step: 0,
                        url: String::new(),
                        evidence: fcut(
                            &format!("the page reached {host}, which is not in allowed_hosts"),
                            MAX_EVIDENCE,
                        ),
                    },
                );
            }
            Ok((findings, shots))
        }) {
            Ok((findings, shots)) => NarroReport {
                run: run.clone(),
                verdict: Verdict::of(&findings),
                summary: Summary::of(&findings),
                shots,
                error: None,
            },
            Err(e) => NarroReport {
                run: run.clone(),
                verdict: Verdict::Error,
                summary: Summary::default(),
                shots: vec![],
                error: Some(cut(&red.redact(&e.to_string()), 160)),
            },
        };
        let s = &report.summary;
        self.emit(
            id,
            EV_RESULT,
            json!({
                "run": run,
                "kind": kind.as_str(),
                "url": shown,
                "verdict": report.verdict.as_str(),
                "errors": s.errors,
                "warnings": s.warnings,
                "infos": s.infos,
                "findings": s.top,
                "shots": report.shots.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
                "error": report.error,
            }),
        )
        .await;
        Ok(report)
    }
}
