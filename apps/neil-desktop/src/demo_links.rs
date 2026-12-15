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
    // The setup demo has no sessions at all (its Clear stage lists the checklist).
    if ids.is_empty() {
        return Ok(());
    }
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
    seed_alongside(db, now)?;
    // `NEIL_DEMO_CLONE=1` (shot 398): a cloud session found on claude.ai whose repository has
    // no checkout on this machine, so its keys offer a clone.
    if std::env::var("NEIL_DEMO_CLONE").as_deref() == Ok("1") {
        seed_no_checkout(db, now)?;
    }
    Ok(())
}

/// The title of the demo's cloud session with no checkout here (`NEIL_DEMO_CLONE=1`).
pub const NO_CHECKOUT_TITLE: &str = "Gateway rate limits";

/// A cloud session of `acme/gateway` found on claude.ai: it keeps running, its branch is
/// known, and Neil has no working directory for it (the repository has no checkout here).
fn seed_no_checkout(db: &neil_storage::Db, now: i64) -> Result<()> {
    let row = SessionRow {
        id: SessionId::new(),
        parent_id: None,
        env_id: "default".into(),
        repo: Some("acme/gateway".into()),
        title: NO_CHECKOUT_TITLE.into(),
        status: SessionStatus::Exited,
        state: "cloud_active".into(),
        light: Light::Green,
        pid: None,
        cloud_session_id: Some("session_01DemoGatewayLimitsM2".into()),
        prompt_sha: neil_core::cloud_discovery::ADOPTED_MARK.into(),
        created_at: now - 500,
        updated_at: now - 500,
        archived_at: None,
        profile: "work".into(),
        location: "cloud".into(),
        work_dir: None,
        agent: "claude".into(),
    };
    db.insert_session(&row)?;
    db.append_event(
        &neil_core::NewEvent {
            session_id: row.id.clone(),
            kind: "session.discovered".into(),
            data: json!({"repo": "acme/gateway", "branch": "claude/gateway-rate-limits",
                "url": "https://claude.ai/code/session_01DemoGatewayLimitsM2"}),
        },
        now - 490,
    )?;
    Ok(())
}

/// The title of the demo's cloud session that has two local sessions alongside.
pub const ALONGSIDE_TITLE: &str = "Rotate session tokens";

/// A cloud session that keeps running, with its branch known and two local sessions next
/// to it, each in its own worktree on its own `neil/…` branch (alongside links).
fn seed_alongside(db: &neil_storage::Db, now: i64) -> Result<()> {
    let row =
        |title: &str, cloud: Option<&str>, loc: &str, st, state: &str, dir: Option<&str>, age| {
            SessionRow {
                id: SessionId::new(),
                parent_id: None,
                env_id: "default".into(),
                repo: Some("acme/api".into()),
                title: title.into(),
                status: st,
                state: state.into(),
                light: Light::Green,
                pid: None,
                cloud_session_id: cloud.map(str::to_string),
                // A cloud row found by discovery: its branch (the event below) reaches the board.
                prompt_sha: if cloud.is_some() {
                    neil_core::cloud_discovery::ADOPTED_MARK.into()
                } else {
                    String::new()
                },
                created_at: now - age,
                updated_at: now - age,
                archived_at: None,
                profile: "work".into(),
                location: loc.into(),
                work_dir: dir.map(str::to_string),
                agent: "claude".into(),
            }
        };
    let cloud = row(
        ALONGSIDE_TITLE,
        Some("session_01DemoRotateTokensK3"),
        "cloud",
        SessionStatus::Exited,
        "cloud_active",
        Some("/home/demo/code/acme-api"),
        900,
    );
    db.insert_session(&cloud)?;
    db.append_event(
        &neil_core::NewEvent {
            session_id: cloud.id.clone(),
            kind: "session.discovered".into(),
            data: json!({"repo": "acme/api", "branch": "claude/rotate-session-tokens",
                "url": "https://claude.ai/code/session_01DemoRotateTokensK3"}),
        },
        now - 890,
    )?;
    for (n, title) in [
        (1, "Rotate tokens: review pass"),
        (2, "Rotate tokens: try a smaller diff"),
    ] {
        let dir = format!("/home/demo/.local/share/neil/worktrees/api/RotateK3-{n}");
        let local = row(
            title,
            None,
            "local",
            SessionStatus::Exited,
            "exited",
            Some(&dir),
            600 - n * 60,
        );
        db.insert_session(&local)?;
        db.add_link(
            local.id.as_str(),
            cloud.id.as_str(),
            "alongside",
            now - 600 + n * 10,
        )?;
    }
    Ok(())
}
