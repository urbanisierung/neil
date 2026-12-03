//! Sessions left behind by a restart of Neil: classify them, list them, resume one on request.
//! A leftover process is never signalled or killed (pids get reused); it is only checked.
use crate::orchestrator::{OrchError, Orchestrator, lock};
use neil_backend::{LaunchExtras, PtySize, SpawnSpec};
use neil_core::{ConfigError, EnvId, SessionId};
use neil_storage::{ResumeRow, ResumeState, SessionRow, SessionStatus};
use serde_json::json;

/// One session from the previous run, as the CLI and the window show it. No secrets: the
/// title is stored redacted, `reason` is plain words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResumeEntry {
    pub id: SessionId,
    pub title: String,
    pub work_dir: Option<String>,
    pub resumable: bool,
    /// Why not (or a warning when resumable but the old process still runs).
    pub reason: String,
    /// The previous claude process is still running (resume is refused until it is closed).
    pub old_pid: Option<u32>,
}

impl Orchestrator {
    pub(crate) fn classify_lost(&self, r: &SessionRow) -> (ResumeState, String) {
        let no = |m: &str| (ResumeState::NotResumable, m.to_string());
        if r.status == SessionStatus::Queued {
            return no("it never started");
        }
        if r.agent != "claude" {
            return no("only Claude Code sessions can be resumed");
        }
        if r.location != "local" {
            return no("cloud sessions cannot be resumed from Neil");
        }
        let info = self.d.db.resume_info(&r.id).ok().flatten();
        if info.is_none_or(|i| i.claude_session_id.is_empty()) {
            return no("it started before resume support (no Claude session id stored)");
        }
        match &r.work_dir {
            Some(d) if std::path::Path::new(d).is_dir() => {}
            _ => return no("its working directory is gone"),
        }
        (ResumeState::Resumable, String::new())
    }

    fn old_process_alive(&self, i: &ResumeRow) -> Option<u32> {
        let (pid, start) = (i.pid?, i.pid_start?);
        let probe = lock(&self.probe).clone();
        (probe(pid) == Some(start)).then_some(pid)
    }

    /// Replace how process liveness is read (tests).
    pub fn set_proc_probe(&self, p: std::sync::Arc<crate::orchestrator::ProcProbe>) {
        *lock(&self.probe) = p;
    }

    fn entry(&self, row: &SessionRow, i: &ResumeRow) -> ResumeEntry {
        let old_pid = self.old_process_alive(i);
        let resumable = i.state == ResumeState::Resumable;
        let reason = match (resumable, old_pid) {
            (true, Some(p)) => format!(
                "the previous claude process ({p}) is still running; close it first, Neil does not stop it"
            ),
            _ => i.reason.clone(),
        };
        ResumeEntry {
            id: row.id.clone(),
            title: row.title.clone(),
            work_dir: row.work_dir.clone(),
            resumable,
            reason,
            old_pid,
        }
    }

    /// Sessions left by an earlier run that were marked on startup, resumable first. Ended
    /// ones (resumed, archived) are not listed.
    pub fn resume_entries(&self) -> Result<Vec<ResumeEntry>, OrchError> {
        let mut v = vec![];
        for st in [ResumeState::Resumable, ResumeState::NotResumable] {
            for i in self.d.db.list_resume(st)? {
                let row = self.d.db.get_session(&i.session_id)?;
                if row.status == SessionStatus::Failed && row.archived_at.is_none() {
                    v.push(self.entry(&row, &i));
                }
            }
        }
        Ok(v)
    }

    /// Resume one session with `claude --resume <its Claude session id>` in its working
    /// directory (re-validated against the profile). Refused while the old process still runs.
    pub async fn resume(&self, id: &SessionId) -> Result<(), OrchError> {
        if let Some(reason) = self.safe_mode() {
            return Err(OrchError::SafeMode(reason));
        }
        let row = self.d.db.get_session(id)?;
        let info = self
            .d
            .db
            .resume_info(id)?
            .ok_or_else(|| OrchError::NotResumable("nothing to resume".into()))?;
        if info.state != ResumeState::Resumable {
            let why = if info.reason.is_empty() {
                "not marked resumable".to_string()
            } else {
                info.reason.clone()
            };
            return Err(OrchError::NotResumable(why));
        }
        if row.status != SessionStatus::Failed
            || lock(&self.live).contains_key(id)
            || lock(&self.queue).contains(id)
        {
            return Err(OrchError::Active(id.clone()));
        }
        if let Some(p) = self.old_process_alive(&info) {
            return Err(OrchError::NotResumable(format!(
                "the previous claude process ({p}) is still running; close it first, Neil does not stop it"
            )));
        }
        let agent: neil_core::Agent = row.agent.parse().unwrap_or_default();
        let cfg_arc = self.cfg();
        let cfg = &*cfg_arc;
        let profile = neil_core::config::profile(cfg, &row.profile)
            .ok_or_else(|| ConfigError::invalid("profile", format!("unknown {:?}", row.profile)))?;
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let roots = neil_core::local::local_roots(&profile.work_dirs, home.as_deref());
        let dir = row
            .work_dir
            .as_deref()
            .ok_or_else(|| OrchError::NotResumable("its working directory is gone".into()))?;
        let dir =
            neil_core::local::resolve_local_dir(std::path::Path::new(dir), &roots, home.as_deref())
                .map_err(|m| ConfigError::invalid("dir", m))?;
        let env: EnvId = row.env_id.parse()?;
        let cloud_env_id = neil_core::config::environment(cfg, env.as_str())
            .map(|e| e.cloud_env_id.clone())
            .ok_or_else(|| ConfigError::invalid("environment", format!("unknown {env}")))?;
        self.d
            .db
            .update_status(id, SessionStatus::Failed, SessionStatus::Queued)?;
        self.d.db.set_resume_state(id, ResumeState::None, "")?;
        lock(&self.queue).push(
            id.clone(),
            SpawnSpec {
                session_id: id.clone(),
                env,
                cloud_env_id,
                prompt: String::new(),
                cwd: Some(dir),
                size: PtySize {
                    rows: 40,
                    cols: 120,
                },
                agent_bin: profile.agent_bin(cfg, agent).to_string(),
                agent,
                profile_env: profile.launch_env(home.as_deref()),
                profile: row.profile.clone(),
                extra: LaunchExtras {
                    args: vec!["--resume".into(), info.claude_session_id],
                    env: vec![],
                },
                location: neil_core::Location::Local,
                permission_mode: profile.permission_mode(),
                granted_env: profile.local_env.clone(),
            },
        );
        self.emit(id, "session.resumed", json!({})).await;
        self.start_ready_now().await;
        Ok(())
    }
}
