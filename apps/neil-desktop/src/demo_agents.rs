//! B1: demo local sessions (`claude agents --json` rows) and `NEIL_DEMO_CLOUD` (track B).

use anyhow::Result;
use neil_core::SessionId;
use neil_ui::model::{CloudListState, LocalAgent};
use std::collections::HashMap;

/// Seeds the demo rows of the track: three outside local sessions (generic names only) and
/// the cloud list state chosen by `NEIL_DEMO_CLOUD` (`policy`, `old`; else ok).
pub fn seed(_db: &neil_storage::Db, _ids: &HashMap<&str, SessionId>, now: i64) -> Result<()> {
    let row = |title: &str, cwd: &str, status: &str, kind: &str, last: &str| LocalAgent {
        session_id: None,
        title: title.into(),
        kind: kind.into(),
        status: status.into(),
        cwd: cwd.into(),
        last: last.into(),
    };
    neil_ui::stage::sessions_head::publish_agents(vec![
        row(
            "fix flaky login test",
            "/home/demo/src/acme-web",
            "waiting",
            "interactive",
            "Should I also update the snapshot files?",
        ),
        row(
            "refactor billing client",
            "/home/demo/src/acme-api",
            "busy",
            "background",
            "Running cargo test -p billing…",
        ),
        row(
            "draft release notes",
            "/home/demo/src/acme-docs",
            "idle",
            "interactive",
            "Release notes drafted for 4.2.",
        ),
    ]);
    let state = match std::env::var("NEIL_DEMO_CLOUD").as_deref() {
        Ok("policy") => CloudListState::Refused {
            reason: "policy".into(),
            as_of: now - 47 * 60,
        },
        Ok("old") => CloudListState::Unsupported,
        _ => CloudListState::Ok,
    };
    neil_ui::stage::sessions_head::publish_state("demo", state);
    Ok(())
}
