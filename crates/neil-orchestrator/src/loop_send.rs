//! [`SessionPort`] over the orchestrator (docs/research/round-3-plan.md §2.2): the review loop
//! hands a findings brief to the session that owns the PR.
//!
//! * A cloud session gets the brief through [`Orchestrator::send_cloud`] (`claude -p --cloud`).
//! * A local session gets it as one line through [`Orchestrator::send_line`] (`Surface::Local`:
//!   a brief is only ever sent after the owner pressed a key on the loop row).
//!
//! Both are slow. The port is synchronous, so callers run it on a blocking job
//! (`spawn_blocking`); it never runs on the UI thread or on a runtime worker.
use crate::orchestrator::Orchestrator;
use neil_board::Surface;
use neil_core::SessionId;
use neil_core::review_loop::{PortError, SessionPort};
use neil_storage::{Db, SessionRow, SessionStatus};
use std::sync::Arc;

/// Most bytes of a brief sent to a local session as one line (`guard::MAX_LINE` is 4096).
const LOCAL_MAX: usize = 4000;

pub struct LoopSender {
    orch: Arc<Orchestrator>,
    db: Db,
    rt: tokio::runtime::Handle,
}

impl LoopSender {
    pub fn new(orch: Arc<Orchestrator>, db: Db, rt: tokio::runtime::Handle) -> Self {
        Self { orch, db, rt }
    }

    fn row(&self, session_id: &str) -> Option<SessionRow> {
        let id: SessionId = session_id.parse().ok()?;
        self.db.get_session(&id).ok()
    }
}

/// Idle from a stored session: `None` when the session is gone or its state says nothing.
pub fn idle_of(status: SessionStatus, state: &str) -> Option<bool> {
    if matches!(
        status,
        SessionStatus::Archived | SessionStatus::Failed | SessionStatus::Terminated
    ) {
        return None;
    }
    match state {
        // State names of `config/defaults.toml` `[[state]]`.
        "idle" | "maybe_waiting" | "cloud_idle" | "cloud_quiet" | "cloud_done" | "done" => {
            Some(true)
        }
        "working" | "stalled" | "pending" | "needs_me" | "in_cloud" | "cloud_active"
        | "cloud_busy" | "cloud_waiting" => Some(false),
        _ => None,
    }
}

/// The brief as one line for a terminal input: line breaks become ` | `, other control
/// characters are dropped, clipped on a char boundary.
pub fn one_line(brief: &str) -> String {
    let mut s: String = brief
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" | ")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    if s.len() > LOCAL_MAX {
        let mut cut = LOCAL_MAX;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
    }
    s
}

impl SessionPort for LoopSender {
    fn send_brief(&self, session_id: &str, brief: &str) -> Result<(), PortError> {
        let row = self
            .row(session_id)
            .ok_or_else(|| PortError::Failed("session not found".into()))?;
        let id = row.id.clone();
        if row.cloud_session_id.is_some() {
            return self
                .rt
                .block_on(self.orch.send_cloud(&id, brief))
                .map(|_| ())
                .map_err(|e| PortError::Failed(e.to_string()));
        }
        let g = self
            .orch
            .issue_guard(&id)
            .ok_or_else(|| PortError::Failed("session not running".into()))?;
        self.rt
            .block_on(self.orch.send_line(g, &one_line(brief), Surface::Local))
            .map_err(|e| PortError::Failed(e.to_string()))
    }

    fn is_idle(&self, session_id: &str) -> Option<bool> {
        let row = self.row(session_id)?;
        idle_of(row.status, &row.state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_from_state() {
        assert_eq!(idle_of(SessionStatus::Running, "idle"), Some(true));
        assert_eq!(idle_of(SessionStatus::Running, "working"), Some(false));
        assert_eq!(idle_of(SessionStatus::Running, "cloud_idle"), Some(true));
        assert_eq!(idle_of(SessionStatus::Running, "unknown_screen"), None);
        assert_eq!(idle_of(SessionStatus::Archived, "idle"), None);
        assert_eq!(idle_of(SessionStatus::Terminated, "working"), None);
    }

    #[test]
    fn one_line_joins_and_clips() {
        assert_eq!(one_line("a\n\nb \r\nc\u{7}"), "a | b | c");
        let long = "é".repeat(3000);
        let s = one_line(&long);
        assert!(s.len() <= LOCAL_MAX && s.chars().all(|c| c == 'é'));
    }
}
