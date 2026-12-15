use crate::StorageError;
use rusqlite::Connection;

pub(crate) const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_profiles.sql"),
    // 0003 once held followed Slack threads; the table is no longer used, the step stays.
    include_str!("../migrations/0003_slack_threads.sql"),
    include_str!("../migrations/0004_local_sessions.sql"),
    include_str!("../migrations/0005_agent.sql"),
    include_str!("../migrations/0006_resume.sql"),
    include_str!("../migrations/0007_subscriptions.sql"),
    include_str!("../migrations/0008_usage.sql"),
    include_str!("../migrations/0009_diary.sql"),
    include_str!("../migrations/0010_hub.sql"),
    include_str!("../migrations/0011_limits.sql"),
    include_str!("../migrations/0012_usage_hour_session.sql"),
    include_str!("../migrations/0013_session_groups.sql"),
    include_str!("../migrations/0014_session_name.sql"),
    include_str!("../migrations/0015_lookup_indexes.sql"),
    include_str!("../migrations/0016_session_prompt.sql"),
    include_str!("../migrations/0017_last_seen.sql"),
    include_str!("../migrations/0018_cloud_routines.sql"),
    include_str!("../migrations/0019_artifacts.sql"),
    include_str!("../migrations/0020_shell_history.sql"),
    include_str!("../migrations/0021_resume_launch.sql"),
    include_str!("../migrations/0022_watch_prs.sql"),
    include_str!("../migrations/0023_session_lookup_indexes.sql"),
    include_str!("../migrations/0024_links.sql"),
    include_str!("../migrations/0025_projects.sql"),
    include_str!("../migrations/0026_project_parent.sql"),
    include_str!("../migrations/0027_resume_add_dirs.sql"),
    include_str!("../migrations/0028_activity_archive.sql"),
    include_str!("../migrations/0029_pr_subs.sql"),
    include_str!("../migrations/0030_session_profile.sql"),
    include_str!("../migrations/0031_session_grant.sql"),
    include_str!("../migrations/0032_activity_state.sql"),
    include_str!("../migrations/0033_review_loop.sql"),
    include_str!("../migrations/0034_thread_watch.sql"),
    include_str!("../migrations/0035_mention.sql"),
    include_str!("../migrations/0036_row_overlay.sql"),
];

/// Idempotent, transactional; refuses a database newer than this binary. Returns resulting version.
pub fn migrate(conn: &mut Connection) -> crate::Result<u32> {
    let cur: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let target = MIGRATIONS.len() as u32;
    if cur > target {
        return Err(StorageError::Migration {
            from: cur,
            to: target,
            msg: "database is newer than this binary".into(),
        });
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(cur as usize) {
        // IMMEDIATE: take the write lock first, so two processes opening together
        // serialise instead of failing with a stale snapshot; then re-check the version.
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let now: u32 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if now as usize > i {
            continue; // another process applied this step
        }
        tx.execute_batch(sql).map_err(|e| StorageError::Migration {
            from: i as u32,
            to: i as u32 + 1,
            msg: e.to_string(),
        })?;
        tx.pragma_update(None, "user_version", i as u32 + 1)?;
        tx.commit()?;
    }
    Ok(target)
}
