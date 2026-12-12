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

fn old_running_msg(pid: u32, certain: bool) -> String {
    if certain {
        format!(
            "the previous claude process ({pid}) is still running; close it first, Neil does not stop it"
        )
    } else {
        format!(
            "a process with the previous claude pid ({pid}) exists and its start time is unknown, so it may still be running; close it first, Neil does not stop it"
        )
    }
}

impl Orchestrator {
    pub(crate) fn classify_lost(&self, r: &SessionRow) -> (ResumeState, String) {
        let no = |m: &str| (ResumeState::NotResumable, m.to_string());
        if r.status == SessionStatus::Queued {
            return no("it never started");
        }
        let agent: neil_core::Agent = r.agent.parse().unwrap_or_default();
        if agent != neil_core::Agent::Claude {
            // A table agent resumes with its own argv in the old folder (docs/AGENTS.md),
            // by its own session id when Neil learned it (`crate::agent_ids`).
            let stored = (self.d.db.resume_info(&r.id).ok().flatten())
                .map(|i| i.claude_session_id)
                .filter(|i| !i.is_empty());
            let can = neil_core::agents::spec(&self.cfg(), agent)
                .is_some_and(|s| s.can_resume_with(stored.as_deref()));
            if !can {
                return no(&format!("{agent} has no resume command"));
            }
            if r.location != "local" {
                return no("unknown session location");
            }
            return match &r.work_dir {
                Some(d) if std::path::Path::new(d).is_dir() => {
                    (ResumeState::Resumable, String::new())
                }
                _ => no("its working directory is gone"),
            };
        }
        if r.location == "cloud" {
            // re-attached with `claude --cloud <id>` (crate::cloud_follow)
            return match crate::cloud_follow::followable_id(r) {
                Ok(_) if self.attach_unavailable(&r.profile) => {
                    no("attaching to a cloud session is not enabled for this account")
                }
                Ok(_) => (ResumeState::Resumable, String::new()),
                Err(why) => (ResumeState::NotResumable, why),
            };
        }
        if r.location != "local" {
            return no("unknown session location");
        }
        let info = self.d.db.resume_info(&r.id).ok().flatten();
        if r.cloud_session_id.is_some()
            && info.as_ref().is_none_or(|i| i.claude_session_id.is_empty())
        {
            return no(
                "it was teleported from the cloud; teleport it again from claude.ai or `claude --teleport`",
            );
        }
        if info.is_none_or(|i| i.claude_session_id.is_empty()) {
            return no("it started before resume support (no Claude session id stored)");
        }
        match &r.work_dir {
            Some(d) if std::path::Path::new(d).is_dir() => {}
            _ => return no("its working directory is gone"),
        }
        (ResumeState::Resumable, String::new())
    }

    /// The previous claude process, if it may still run: `(pid, certain)`. Certain when the
    /// recorded start time matches; uncertain when the start time is unknown (not readable on
    /// this platform) but the pid exists. A reused pid with another start time is not it.
    fn old_process_alive(&self, i: &ResumeRow) -> Option<(u32, bool)> {
        let pid = i.pid?;
        let now = (lock(&self.probe).clone())(pid);
        match (i.pid_start, now) {
            (Some(start), Some(n)) => (n == start).then_some((pid, true)),
            // start unknown at spawn or now: the pid existing is all we can tell
            (None, _) | (Some(_), None) => {
                (lock(&self.exists).clone())(pid).then_some((pid, false))
            }
        }
    }

    /// Replace how process liveness is read (tests). A pid is taken to exist exactly when the
    /// probe knows its start time; see [`Self::set_pid_exists_probe`].
    pub fn set_proc_probe(&self, p: std::sync::Arc<crate::orchestrator::ProcProbe>) {
        let q = p.clone();
        *lock(&self.probe) = p;
        *lock(&self.exists) = std::sync::Arc::new(move |pid| q(pid).is_some());
    }

    /// Replace the plain "does this pid exist" check (tests).
    pub fn set_pid_exists_probe(&self, p: std::sync::Arc<dyn Fn(u32) -> bool + Send + Sync>) {
        *lock(&self.exists) = p;
    }

    fn entry(&self, row: &SessionRow, i: &ResumeRow) -> ResumeEntry {
        let old = self.old_process_alive(i);
        let old_pid = old.map(|(p, _)| p);
        let resumable = i.state == ResumeState::Resumable;
        let reason = match (resumable, old) {
            (true, Some((p, c))) => old_running_msg(p, c),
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
        self.resume_entries_where(|_| true)
    }

    /// [`Self::resume_entries`] without the sessions the config's scope hides (the palette
    /// and the start-up line never offer a hidden session).
    pub fn resume_entries_visible(&self) -> Result<Vec<ResumeEntry>, OrchError> {
        let scope = self.scope();
        self.resume_entries_where(|r| scope.visible_at(&r.profile, &r.location, r.repo.as_deref()))
    }

    fn resume_entries_where(
        &self,
        keep: impl Fn(&SessionRow) -> bool,
    ) -> Result<Vec<ResumeEntry>, OrchError> {
        let mut v = vec![];
        for st in [ResumeState::Resumable, ResumeState::NotResumable] {
            for i in self.d.db.list_resume(st)? {
                let row = self.d.db.get_session(&i.session_id)?;
                if row.status == SessionStatus::Failed && row.archived_at.is_none() && keep(&row) {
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
        self.wait_recovered().await?;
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
        if row.location == "cloud" {
            return self
                .follow_cloud(id, crate::cloud_follow::CloudFollow::Attach)
                .await;
        }
        if let Some((p, c)) = self.old_process_alive(&info) {
            return Err(OrchError::NotResumable(old_running_msg(p, c)));
        }
        let agent: neil_core::Agent = row.agent.parse().unwrap_or_default();
        let cfg_arc = self.cfg();
        let cfg = &*cfg_arc;
        let table = if agent == neil_core::Agent::Claude {
            None
        } else {
            let stored = Some(info.claude_session_id.as_str()).filter(|i| !i.is_empty());
            match neil_core::agents::spec(cfg, agent).filter(|s| s.can_resume_with(stored)) {
                Some(s) => Some(s),
                None => {
                    return Err(OrchError::NotResumable(format!(
                        "{agent} has no resume command"
                    )));
                }
            }
        };
        let profile = neil_core::config::profile(cfg, &row.profile)
            .ok_or_else(|| ConfigError::invalid("profile", format!("unknown {:?}", row.profile)))?;
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let mut roots = neil_core::local::local_roots(&profile.work_dirs, home.as_deref());
        if info.profile.is_some() {
            // a session profile's scratch folder (`neil_core::session_profile::scratch_root`)
            let data = neil_core::config::expand_home(&cfg.global.data_dir, home.as_deref());
            roots.push(neil_core::session_profile::scratch_root(&data));
        }
        let dir = row
            .work_dir
            .as_deref()
            .ok_or_else(|| OrchError::NotResumable("its working directory is gone".into()))?;
        let dir =
            neil_core::local::resolve_local_dir(std::path::Path::new(dir), &roots, home.as_deref())
                .map_err(|m| ConfigError::invalid("dir", m))?;
        // Back on the branch the session worked on: switched when the folder is clean, else a
        // worktree on it (another session or person may have moved the folder meanwhile).
        let dir = match self.session_branch(id) {
            Some(b) => {
                let data = neil_core::config::expand_home(&cfg.global.data_dir, home.as_deref());
                let wt =
                    crate::cloud_follow::worktree_path(&data, row.repo.as_deref(), id.as_str());
                self.on_branch(dir, wt, b)
                    .await
                    .map_err(OrchError::NotResumable)?
            }
            None => dir,
        };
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
                extra: if agent != neil_core::Agent::Claude {
                    LaunchExtras {
                        agent: table.map(|t| neil_backend::AgentLaunch {
                            args: t.resume_argv(
                                Some(info.claude_session_id.as_str()).filter(|i| !i.is_empty()),
                            ),
                            prompt: neil_core::agents::PromptAt::None,
                        }),
                        keep: self.keep_layer(),
                        ..Default::default()
                    }
                } else {
                    LaunchExtras {
                        args: ["--resume".to_string(), info.claude_session_id.clone()]
                            .into_iter()
                            .chain(crate::orchestrator::append_args(
                                info.append_prompt.as_deref(),
                            ))
                            .chain(crate::orchestrator::launch_args(
                                info.model.as_deref(),
                                &info.allowed_tools,
                            ))
                            .chain(crate::orchestrator::add_dir_args(&info.add_dirs))
                            .collect(),
                        hooks: (agent == neil_core::Agent::Claude)
                            .then(|| self.hook_layer())
                            .flatten(),
                        // Allow rules go to new sessions only (improve PLAN 12.3).
                        allow: vec![],
                        keep: self.keep_layer(),
                        ..Default::default()
                    }
                },
                location: neil_core::Location::Local,
                permission_mode: (info.permission_mode.as_deref())
                    .and_then(crate::orchestrator::parse_permission_mode)
                    .unwrap_or_else(|| profile.permission_mode()),
                granted_env: profile.local_env.clone(),
            },
        );
        self.emit(id, "session.resumed", json!({})).await;
        self.start_ready_now().await;
        Ok(())
    }
}
