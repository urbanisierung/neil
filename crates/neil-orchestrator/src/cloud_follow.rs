//! Following a cloud session once its `claude --cloud "<task>"` process has ended (closed,
//! crashed, or Neil restarted): Neil can only see a cloud session through a local claude
//! process attached to it, so "follow" means starting one again in the same session view.
//!
//! * [`CloudFollow::Attach`]: `claude --cloud <id>` re-attaches the claude TUI to the running
//!   (or finished) cloud session: its live transcript, prompts and PR links show up in the
//!   session's terminal again, and the usual screen rules / PR harvest apply.
//! * [`CloudFollow::Teleport`]: `claude --teleport <id>` in the session's checkout pulls the
//!   conversation and branch to this machine; from then on the work is local.
//!
//! Only an id that passes [`neil_core::claude_ai::valid_session_id`] is ever passed to claude.
//! Nothing here reads a secret or needs one: claude uses the profile's own login.
use crate::orchestrator::{OrchError, Orchestrator, lock};
use neil_backend::{LaunchExtras, PtySize, SpawnSpec};
use neil_core::{ConfigError, EnvId, Location, SessionId};
use neil_storage::{SessionRow, SessionStatus};
use serde_json::json;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudFollow {
    /// `claude --cloud <id>`: watch / steer the cloud session live from Neil.
    Attach,
    /// `claude --teleport <id>`: continue the session locally in its checkout.
    Teleport,
}

impl CloudFollow {
    fn event(self) -> &'static str {
        match self {
            Self::Attach => "session.cloud_attached",
            Self::Teleport => "session.teleported",
        }
    }
}

/// The session's claude.ai id when it can be followed: a cloud session with a valid id.
pub(crate) fn followable_id(r: &SessionRow) -> Result<String, String> {
    if r.location != "cloud" {
        return Err("only cloud sessions can be attached or teleported".into());
    }
    match r.cloud_session_id.as_deref() {
        Some(c) if neil_core::claude_ai::valid_session_id(c) => Ok(c.to_string()),
        Some(_) => Err("its stored claude.ai session id is malformed".into()),
        None => Err("claude never printed the session's claude.ai id".into()),
    }
}

impl Orchestrator {
    /// Start a local claude that follows cloud session `id` (see [`CloudFollow`]) in the same
    /// session view. Refused while the session is queued or running, for local sessions, and
    /// when no valid claude.ai id was seen.
    pub async fn follow_cloud(&self, id: &SessionId, how: CloudFollow) -> Result<(), OrchError> {
        if let Some(reason) = self.safe_mode() {
            return Err(OrchError::SafeMode(reason));
        }
        let row = self.d.db.get_session(id)?;
        let csid = followable_id(&row).map_err(OrchError::NotResumable)?;
        let from = row.status;
        if !matches!(
            from,
            SessionStatus::Exited | SessionStatus::Failed | SessionStatus::Terminated
        ) || lock(&self.live).contains_key(id)
            || lock(&self.queue).contains(id)
        {
            return Err(OrchError::Active(id.clone()));
        }
        let cfg_arc = self.cfg();
        let cfg = &*cfg_arc;
        let profile = neil_core::config::profile(cfg, &row.profile)
            .ok_or_else(|| ConfigError::invalid("profile", format!("unknown {:?}", row.profile)))?;
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        // The checkout the session started in, re-validated against the profile's roots.
        let checkout = row.work_dir.as_deref().and_then(|d| {
            let roots = neil_core::local::local_roots(&profile.work_dirs, home.as_deref());
            neil_core::local::resolve_local_dir(std::path::Path::new(d), &roots, home.as_deref())
                .ok()
        });
        let env: EnvId = row.env_id.parse()?;
        let cloud_env_id = neil_core::config::environment(cfg, env.as_str())
            .map(|e| e.cloud_env_id.clone())
            .ok_or_else(|| ConfigError::invalid("environment", format!("unknown {env}")))?;
        let (location, prompt, args) = match how {
            // CloudCliBackend passes the prompt right after `--cloud`: here the id.
            CloudFollow::Attach => (Location::Cloud, csid, vec![]),
            CloudFollow::Teleport => {
                if checkout.is_none() {
                    return Err(OrchError::NotResumable(
                        "teleport needs the session's checkout, and it is gone".into(),
                    ));
                }
                (
                    Location::Local,
                    String::new(),
                    vec!["--teleport".to_string(), csid],
                )
            }
        };
        // Never Neil's own cwd: attach falls back to the profile's folder, as at create.
        let dir = match how {
            CloudFollow::Attach => checkout.or_else(|| profile.work_dir(home.as_deref())),
            CloudFollow::Teleport => checkout,
        };
        let agent = neil_core::Agent::Claude;
        self.d.db.update_status(id, from, SessionStatus::Queued)?;
        if how == CloudFollow::Teleport {
            // From here the work is local: a restart must not re-attach to the cloud copy.
            self.d.db.set_location(id, Location::Local.as_str())?;
        }
        self.d
            .db
            .set_resume_state(id, neil_storage::ResumeState::None, "")?;
        lock(&self.queue).push(
            id.clone(),
            SpawnSpec {
                session_id: id.clone(),
                env,
                cloud_env_id,
                prompt,
                cwd: dir,
                size: PtySize {
                    rows: 40,
                    cols: 120,
                },
                agent_bin: profile.agent_bin(cfg, agent).to_string(),
                agent,
                profile_env: profile.launch_env(home.as_deref()),
                profile: row.profile.clone(),
                extra: LaunchExtras { args, env: vec![] },
                location,
                permission_mode: profile.permission_mode(),
                granted_env: profile.local_env.clone(),
            },
        );
        self.emit(id, how.event(), json!({})).await;
        self.start_ready_now().await;
        Ok(())
    }
}
