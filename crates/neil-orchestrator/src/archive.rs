use neil_core::{Light, config::Thresholds};
use neil_storage::{SessionRow, SessionStatus};

/// Child Exited/Terminated for ≥ threshold, parent known, not red. Never roots.
pub fn should_archive(
    row: &SessionRow,
    parent: Option<&SessionRow>,
    ended_at: Option<i64>,
    now: i64,
    th: &Thresholds,
) -> bool {
    row.parent_id.is_some()
        && parent.is_some()
        && matches!(
            row.status,
            SessionStatus::Exited | SessionStatus::Terminated
        )
        && row.light != Light::Red
        && ended_at.is_some_and(|t| now.saturating_sub(t) >= th.auto_archive_after_secs as i64)
}
