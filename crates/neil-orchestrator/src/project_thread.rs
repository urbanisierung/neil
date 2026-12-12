//! A claude.ai session link the user pasted (a "thread"), made a row and tagged with its
//! project. Neil cannot list a project's sessions (no public interface), so the link is the
//! only way in: strict id parse ([`neil_core::claude_ai::session_links_in`]), one cloud row
//! per claude.ai id, and then either
//! * [`ThreadHow::Cloud`]: the row stays a cloud row; messages go through
//!   `claude -p … --cloud <id>` ([`Orchestrator::send_cloud`]), or
//! * [`ThreadHow::Teleport`]: `claude --teleport <id>` in the project's checkout
//!   ([`Orchestrator::follow_cloud`]).
//!
//! The project tag is a link row of kind `project` (Neil's own database). It is set only when
//! the project is clear: a name the user chose, or exactly one project listing the repository.
//! Nothing here reads a token or calls claude.ai itself; claude runs with the profile's login.
use crate::cloud_follow::CloudFollow;
use crate::orchestrator::{OrchError, Orchestrator};
use neil_core::SessionId;
use neil_storage::{SessionRow, SessionStatus};
use serde_json::json;

/// `prompt_sha` of a row made from a pasted link: not "discovered", so cloud discovery never
/// archives it as a stale guess.
pub const THREAD_MARK: &str = "thread-link";

/// What the user chose to do with the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadHow {
    /// Keep it as a cloud row.
    Cloud,
    /// Continue it on this machine (`claude --teleport`).
    Teleport,
}

/// What the caller knows about where the link belongs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadHint {
    /// A project the user chose (the Left column filter).
    pub project: Option<String>,
    /// The repository of the session in focus.
    pub repo: Option<String>,
}

/// What [`Orchestrator::follow_thread`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadOutcome {
    pub id: SessionId,
    /// The project the row is tagged with, when it is clear.
    pub project: Option<String>,
    /// False when Neil already had a row for this claude.ai session.
    pub created: bool,
}

impl Orchestrator {
    /// Makes (or finds) the row of claude.ai session `csid`, tags it with its project and
    /// does `how`. Runs on the orchestrator's async threads, never on the UI thread; a
    /// teleport that fails (no checkout) leaves the tagged row in place and returns why.
    pub async fn follow_thread(
        &self,
        csid: &str,
        how: ThreadHow,
        hint: &ThreadHint,
    ) -> Result<ThreadOutcome, OrchError> {
        if !neil_core::claude_ai::valid_session_id(csid) {
            return Err(OrchError::NotResumable(
                "that is not a claude.ai session id".into(),
            ));
        }
        let cfg = self.cfg();
        let project =
            neil_core::claude_projects::pick(&cfg, hint.project.as_deref(), hint.repo.as_deref());
        let existing = self.d.db.find_by_cloud_session_id(csid)?;
        let created = existing.is_none();
        let id = match existing {
            Some(r) => r.id,
            None => {
                let repo = project.and_then(|p| {
                    let seen = hint.repo.as_deref().filter(|r| p.has_repo(r));
                    seen.or_else(|| neil_core::claude_projects::only_repo(p))
                });
                self.insert_thread_row(csid, repo)?
            }
        };
        let now = self.d.clock.now();
        let tagged = project.map(|p| p.name.clone());
        if let Some(name) = &tagged {
            self.dbw(&id, self.d.db.set_project_tag(id.as_str(), name, now));
        }
        if created {
            let url = neil_core::claude_ai::session_url(csid);
            self.emit(
                &id,
                "session.thread_linked",
                json!({"url": url, "project": tagged}),
            )
            .await;
        }
        if how == ThreadHow::Teleport {
            self.follow_cloud(&id, CloudFollow::Teleport).await?;
        }
        Ok(ThreadOutcome {
            id,
            project: tagged,
            created,
        })
    }

    fn insert_thread_row(&self, csid: &str, repo: Option<&str>) -> Result<SessionId, OrchError> {
        let id = SessionId::new();
        let now = self.d.clock.now();
        let short = csid.split_once('_').map_or(csid, |(_, r)| r);
        let short: String = short.chars().take(8).collect();
        self.d.db.insert_session(&SessionRow {
            id: id.clone(),
            parent_id: None,
            env_id: "default".into(),
            repo: repo.map(str::to_string),
            title: format!("claude.ai session {short}"),
            status: SessionStatus::Exited,
            state: "in_cloud".into(),
            light: self.rules().states.light_of("in_cloud"),
            pid: None,
            cloud_session_id: Some(csid.to_string()),
            prompt_sha: THREAD_MARK.into(),
            created_at: now,
            updated_at: now,
            archived_at: None,
            profile: self.active_profile(),
            location: "cloud".into(),
            work_dir: None,
            agent: "claude".into(),
        })?;
        Ok(id)
    }
}
