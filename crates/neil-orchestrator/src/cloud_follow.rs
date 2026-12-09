//! Cloud sessions after create. A real `claude --cloud "<task>"` (2.1.x) prints
//!
//! ```text
//! Created cloud session: <title>
//! View: https://claude.ai/code/session_…?from=cli&m=0
//! Resume with: claude --teleport session_…
//! ```
//!
//! and exits 0 at once: the session keeps running on claude.ai. That exit is not "done": the
//! session goes to the state `in_cloud` (event `session.in_cloud`); its result comes back as a
//! pull request found by the desktop app's GitHub source (`gh pr list --search <id>`).
//!
//! Following it from Neil:
//! * [`CloudFollow::Attach`]: `claude --cloud <id>`. Account-gated: claude answers
//!   "Attaching to an existing cloud session is not enabled for your account." Neil records
//!   that per profile (event `session.cloud_attach_unavailable`), never retries, and stops
//!   offering Attach for that profile.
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

/// What claude prints when attaching is not enabled for the account (real capture).
pub const ATTACH_UNAVAILABLE: &str = "not enabled for your account";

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
        self.wait_recovered().await?;
        let row = self.d.db.get_session(id)?;
        let csid = followable_id(&row).map_err(OrchError::NotResumable)?;
        if how == CloudFollow::Attach && self.attach_unavailable(&row.profile) {
            return Err(OrchError::NotResumable(attach_unavailable_msg()));
        }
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
                // Plain `--teleport <id>` (verified on a real account); the local copy's own
                // id is read from its transcript afterwards (`find_teleported`).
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
            if let Some(d) = &dir {
                let config =
                    claude_config_dir(&profile.launch_env(home.as_deref()), home.as_deref());
                if let Some(project) = config.and_then(|c| project_dir(&c, d)) {
                    lock(&self.teleports).insert(
                        id.clone(),
                        Teleport {
                            project,
                            since: std::time::SystemTime::now(),
                        },
                    );
                }
            }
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
                extra: LaunchExtras {
                    args,
                    ..Default::default()
                },
                location,
                permission_mode: profile.permission_mode(),
                granted_env: profile.local_env.clone(),
            },
        );
        self.emit(id, how.event(), json!({})).await;
        self.start_ready_now().await;
        Ok(())
    }

    /// PR links already recorded for `id` (a re-attach replays the transcript: no duplicates).
    pub(crate) fn recorded_pr_urls(&self, id: &SessionId) -> std::collections::HashSet<String> {
        self.d
            .db
            .events_since(id, 0)
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.kind == "session.pr_url")
            .filter_map(|e| e.data.get("url")?.as_str().map(str::to_string))
            .collect()
    }

    /// Profiles whose account cannot attach to an existing cloud session (from the events).
    pub fn attach_unavailable_profiles(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .d
            .db
            .recent_events(&["session.cloud_attach_unavailable"], 10_000)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|e| e.data.get("profile")?.as_str().map(str::to_string))
            .collect();
        v.sort();
        v.dedup();
        v
    }

    pub fn attach_unavailable(&self, profile: &str) -> bool {
        self.attach_unavailable_profiles()
            .iter()
            .any(|p| p == profile)
    }

    /// After the local claude of a cloud session exited. Returns true when the exit is not
    /// an end: the session runs on in the cloud (create printed its id and exited 0, or an
    /// attach was refused for the account).
    pub(crate) async fn after_cloud_exit(
        &self,
        id: &SessionId,
        code: Option<i32>,
        terminating: bool,
        screen: &str,
    ) -> bool {
        let Ok(row) = self.d.db.get_session(id) else {
            return false;
        };
        if terminating || followable_id(&row).is_err() {
            return false;
        }
        let refused = screen.contains(ATTACH_UNAVAILABLE);
        if refused && !self.attach_unavailable(&row.profile) {
            self.emit(
                id,
                "session.cloud_attach_unavailable",
                json!({"profile": row.profile, "reason": attach_unavailable_msg()}),
            )
            .await;
        }
        if code == Some(0) || refused {
            let url = row
                .cloud_session_id
                .as_deref()
                .and_then(neil_core::claude_ai::session_url);
            self.emit(id, "session.in_cloud", json!({"url": url})).await;
            return true;
        }
        false
    }
}

fn attach_unavailable_msg() -> String {
    "attaching to an existing cloud session is not enabled for this account; open it on \
     claude.ai or teleport it"
        .into()
}

/// Where claude keeps a teleported session's local transcript (checked against 2.1.335).
#[derive(Clone)]
pub(crate) struct Teleport {
    /// `<claude config dir>/projects/<cwd with every non-alphanumeric as '-'>`.
    project: std::path::PathBuf,
    /// Spawn time: the transcript is a `.jsonl` written after it.
    since: std::time::SystemTime,
}

/// File times can lag the wall clock a little (coarse kernel clock).
const MTIME_SLACK: std::time::Duration = std::time::Duration::from_millis(500);

/// How long to look for a teleported session's transcript.
const TELEPORT_LOOKUP: std::time::Duration = std::time::Duration::from_secs(600);

/// `CLAUDE_CONFIG_DIR` of the profile, else `<HOME>/.claude` (profile `HOME` first).
fn claude_config_dir(
    env: &[(String, String)],
    home: Option<&std::path::Path>,
) -> Option<std::path::PathBuf> {
    let get = |k: &str| {
        env.iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| std::path::PathBuf::from(v))
    };
    get("CLAUDE_CONFIG_DIR").or_else(|| {
        get("HOME")
            .or_else(|| home.map(Into::into))
            .map(|h| h.join(".claude"))
    })
}

/// claude's project folder for `cwd`: every character but `[A-Za-z0-9]` becomes `-`. Longer
/// than 200 characters claude adds a hash Neil does not compute: `None`.
pub(crate) fn project_dir(
    config: &std::path::Path,
    cwd: &std::path::Path,
) -> Option<std::path::PathBuf> {
    let enc: String = cwd
        .to_str()?
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    (enc.len() <= 200).then(|| config.join("projects").join(enc))
}

/// The one transcript `<uuid>.jsonl` in `t.project` written since the teleport started.
/// None when there is none yet or more than one (another claude in the same folder).
pub(crate) fn find_teleported(t: &Teleport) -> Option<String> {
    let mut found = vec![];
    for e in std::fs::read_dir(&t.project).ok()?.flatten() {
        let p = e.path();
        let stem = p.file_stem()?.to_str()?.to_string();
        let fresh = e
            .metadata()
            .and_then(|m| m.modified())
            // file times come from a coarse clock: allow a little slack
            .is_ok_and(|m| m + MTIME_SLACK >= t.since);
        if p.extension().is_some_and(|x| x == "jsonl") && fresh && is_uuid(&stem) {
            found.push(stem);
        }
    }
    (found.len() == 1).then(|| found.remove(0))
}

fn is_uuid(s: &str) -> bool {
    s.len() == 36
        && s.chars().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

impl Orchestrator {
    /// Store the local claude id of teleported sessions once their transcript appears, so a
    /// restart can offer `claude --resume <it>` (from `tick`).
    pub(crate) async fn note_teleports(&self) {
        self.note_teleports_with(find_teleported).await;
    }

    /// [`Self::note_teleports`] with the directory read given: it runs on the blocking
    /// pool (a slow or remote home directory must not hold up the tick), and only while a
    /// teleport is pending.
    pub(crate) async fn note_teleports_with(
        &self,
        find: impl Fn(&Teleport) -> Option<String> + Send + 'static,
    ) {
        let waiting: Vec<(SessionId, Teleport)> = lock(&self.teleports)
            .iter()
            .map(|(id, t)| (id.clone(), t.clone()))
            .collect();
        if waiting.is_empty() {
            return;
        }
        let look = move || -> Vec<(SessionId, Option<String>, bool)> {
            waiting
                .into_iter()
                .map(|(id, t)| {
                    let old = t.since.elapsed().is_ok_and(|e| e > TELEPORT_LOOKUP);
                    let found = find(&t);
                    (id, found, old)
                })
                .collect()
        };
        // A lookup that could not run (runtime shutting down) is tried on the next tick.
        let Ok(pending) = tokio::task::spawn_blocking(look).await else {
            return;
        };
        for (id, found, old) in pending {
            if let Some(c) = &found {
                self.dbw(&id, self.d.db.set_resume_claude_id(&id, c));
            }
            if found.is_some() || old {
                lock(&self.teleports).remove(&id);
            }
        }
    }
}

#[cfg(test)]
impl Teleport {
    pub(crate) fn at(project: std::path::PathBuf) -> Self {
        Self {
            project,
            since: std::time::SystemTime::now(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_dir_encodes_like_claude() {
        let p = project_dir(
            std::path::Path::new("/c"),
            std::path::Path::new("/home/user/my.repo_x"),
        )
        .unwrap();
        assert_eq!(p, std::path::Path::new("/c/projects/-home-user-my-repo-x"));
        let long = format!("/{}", "a".repeat(250));
        assert!(project_dir(std::path::Path::new("/c"), std::path::Path::new(&long)).is_none());
    }

    #[test]
    fn finds_the_one_new_transcript_only() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join("11111111-1111-4111-8111-111111111111.jsonl");
        std::fs::write(&old, "{}").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(700));
        let tp = Teleport {
            project: t.path().into(),
            since: std::time::SystemTime::now(),
        };
        assert_eq!(find_teleported(&tp), None);
        std::fs::write(
            t.path().join("22222222-2222-4222-8222-222222222222.jsonl"),
            "{}",
        )
        .unwrap();
        std::fs::write(t.path().join("notes.jsonl"), "{}").unwrap();
        assert_eq!(
            find_teleported(&tp).as_deref(),
            Some("22222222-2222-4222-8222-222222222222")
        );
        // a second new one (another claude here): ambiguous, nothing is taken
        std::fs::write(
            t.path().join("33333333-3333-4333-8333-333333333333.jsonl"),
            "{}",
        )
        .unwrap();
        assert_eq!(find_teleported(&tp), None);
    }
}
