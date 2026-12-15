//! The agent's own session id for a local table agent (codex, gemini), read from its session
//! file instead of the screen (design note 13, F3). A watch is set when the session starts;
//! each tick looks for the one session file of the working folder created since the spawn,
//! on the blocking pool, and stores its id in `session_resume.claude_session_id` (the column
//! holds the agent's own id for non-claude agents). With two candidates the id stays unset.
use crate::orchestrator::{Orchestrator, lock};
use neil_core::SessionId;
use neil_core::agents::Usage;
use neil_core::ledger::agents::{self as files, Lookup, Query};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// How long a session is looked for after it started (a file appears with the first
/// message, which the person may type late).
const WATCH_FOR: Duration = Duration::from_secs(3 * 3600);

/// One session whose agent id is not known yet.
#[derive(Clone, Debug)]
pub(crate) struct AgentWatch {
    kind: Usage,
    cwd: String,
    since: SystemTime,
    /// The agent's home folder (`$CODEX_HOME`, `~/.gemini` …), resolved at the start.
    home: PathBuf,
}

#[cfg(test)]
impl AgentWatch {
    pub(crate) fn at(kind: Usage, cwd: &str, home: PathBuf) -> Self {
        Self {
            kind,
            cwd: cwd.into(),
            since: SystemTime::now(),
            home,
        }
    }
}

/// The agent's home for a session: the profile's variable, else Neil's own environment, else
/// `$HOME`. `None` when no home is known.
pub fn agent_home_for(kind: Usage, profile_env: &[(String, String)]) -> Option<PathBuf> {
    let var = files::home_var(kind)?;
    let env = profile_env
        .iter()
        .find(|(k, _)| k == var)
        .map(|(_, v)| PathBuf::from(v))
        .or_else(|| std::env::var_os(var).map(PathBuf::from));
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    files::agent_home(kind, env.as_deref(), &home)
}

impl Orchestrator {
    /// Start looking for the agent id of a local session that just started in `cwd`.
    pub(crate) fn watch_agent_id(
        &self,
        id: &SessionId,
        kind: Usage,
        cwd: Option<&std::path::Path>,
        profile_env: &[(String, String)],
    ) {
        let (Some(cwd), Some(home)) = (
            cwd.and_then(|c| c.to_str()),
            agent_home_for(kind, profile_env),
        ) else {
            return;
        };
        if self
            .d
            .db
            .resume_info(id)
            .ok()
            .flatten()
            .is_some_and(|i| !i.claude_session_id.is_empty())
        {
            return; // a resume that already has its id
        }
        lock(&self.agent_ids).insert(
            id.clone(),
            AgentWatch {
                kind,
                cwd: cwd.to_string(),
                since: SystemTime::now(),
                home,
            },
        );
    }

    pub(crate) async fn note_agent_ids(&self) {
        self.note_agent_ids_with(|w, taken| {
            files::locate(
                w.kind,
                &w.home,
                &Query {
                    cwd: &w.cwd,
                    since: w.since,
                    exclude: taken,
                },
            )
        })
        .await;
    }

    /// [`Self::note_agent_ids`] with the file search given: it runs on the blocking pool, and
    /// only while a session waits for its id.
    pub(crate) async fn note_agent_ids_with(
        &self,
        find: impl Fn(&AgentWatch, &[String]) -> Lookup + Send + 'static,
    ) {
        let now = SystemTime::now();
        let waiting: Vec<(SessionId, AgentWatch)> = {
            let live = lock(&self.live);
            let mut w = lock(&self.agent_ids);
            w.retain(|id, a| live.contains_key(id) && a.since + WATCH_FOR > now);
            w.iter().map(|(i, a)| (i.clone(), a.clone())).collect()
        };
        if waiting.is_empty() {
            return;
        }
        let taken: Vec<String> = lock(&self.agent_taken).iter().cloned().collect();
        let look = move || -> Vec<(SessionId, Lookup)> {
            let mut taken = taken;
            let mut out = vec![];
            for (id, w) in waiting {
                let r = find(&w, &taken);
                // two sessions of one folder found in one pass must not take the same file
                if let Lookup::One(s) = &r {
                    taken.push(s.id.clone());
                }
                out.push((id, r));
            }
            out
        };
        let Ok(found) = tokio::task::spawn_blocking(look).await else {
            return; // runtime shutting down: next tick
        };
        for (id, r) in found {
            match r {
                Lookup::One(s) if files::safe_id(&s.id) => {
                    if self
                        .dbw(&id, self.d.db.set_resume_claude_id(&id, &s.id))
                        .is_some()
                    {
                        lock(&self.agent_taken).insert(s.id);
                        lock(&self.agent_ids).remove(&id);
                    }
                }
                Lookup::Ambiguous(n) => {
                    tracing::debug!(%id, candidates = n, "agent session id is ambiguous; left unset");
                }
                _ => {}
            }
        }
    }
}
