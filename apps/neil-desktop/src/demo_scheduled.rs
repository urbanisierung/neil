//! D1: demo cloud routines for the Scheduled group (track D). Invented names and ids.

use anyhow::Result;
use neil_core::SessionId;
use neil_core::cloud_routines::Run;
use std::collections::HashMap;

/// A second trigger with the name of an existing routine (the group shows one row for the
/// name), and one more routine whose last run failed. `put_routine_runs` upserts: the runs of
/// `demo::seed_routines` stay.
pub fn seed(db: &neil_storage::Db, _ids: &HashMap<&str, SessionId>, now: i64) -> Result<()> {
    let list = [
        ("trig_01DemoFlakyTriageB", "Flaky test triage", 90_000, "ok"),
        ("trig_01DemoFlakyTriageB", "Flaky test triage", 4_000, "ok"),
        ("trig_01DemoIssueSweep", "Issue sweep", 7_200, "failed"),
        ("trig_01DemoIssueSweep", "Issue sweep", 93_600, "ok"),
    ];
    let runs: Vec<Run> = list
        .iter()
        .enumerate()
        .map(|(n, (trigger, title, ago, verdict))| Run {
            profile: "default".into(),
            session_id: format!("session_01DemoScheduledRun{n:03}"),
            trigger_id: (*trigger).into(),
            title: (*title).into(),
            verdict: (*verdict).into(),
            started: now - ago - 300,
            ended: Some(now - ago),
        })
        .collect();
    db.put_routine_runs("default", &runs, now - 240)?;
    Ok(())
}
