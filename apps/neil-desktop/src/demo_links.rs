//! C1: demo link rows and pull requests of sessions (track C). Demo data only: a cloud
//! session that ended here with a checkout (so `work on it here…` is offered), its pull
//! request, and Neil's link of the session `deps` (a grouped row, so its line 2 shows the link) to it.

use anyhow::Result;
use neil_core::{Light, SessionId};
use neil_storage::{PrTrackerRow, SessionRow, SessionStatus};
use serde_json::json;
use std::collections::HashMap;

/// The title of the demo's teleport-ready cloud session.
pub const TITLE: &str = "Billing export retries";

/// Seeds the demo rows of the track.
pub fn seed(db: &neil_storage::Db, ids: &HashMap<&str, SessionId>, now: i64) -> Result<()> {
    let id = SessionId::new();
    db.insert_session(&SessionRow {
        id: id.clone(),
        parent_id: None,
        env_id: "default".into(),
        repo: Some("acme/api".into()),
        title: TITLE.into(),
        status: SessionStatus::Exited,
        state: "in_cloud".into(),
        light: Light::Yellow,
        pid: None,
        cloud_session_id: Some("session_01DemoBillingExport7Q".into()),
        prompt_sha: String::new(),
        // One time for both: Neil first saw it when it stopped (the activity and `Since`).
        created_at: now - 600,
        updated_at: now - 600,
        archived_at: None,
        profile: "work".into(),
        location: "cloud".into(),
        work_dir: Some("/home/demo/code/acme-api".into()),
        agent: "claude".into(),
    })?;
    db.upsert_pr(&PrTrackerRow {
        session_id: id.clone(),
        repo: "acme/api".into(),
        number: 1234,
        stage: "open".into(),
        problems: json!(["checks_failed"]),
        snapshot: json!({"title": "Billing export: retry with back-off", "head_ref": "claude/billing-export",
            "checks": "failing", "draft": false}),
        updated_at: now - 600,
    })?;
    if let Some(local) = ids.get("deps") {
        db.add_link(local.as_str(), id.as_str(), "manual", now - 300)?;
    }
    Ok(())
}
