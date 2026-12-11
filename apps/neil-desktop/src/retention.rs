//! Bounded history (plan 5.6), opt-in via `retention.enabled`: a slow background pass deletes old terminal noise of archived
//! sessions and caps learnings and summaries. Batches run on a blocking thread, one small
//! transaction at a time, so the board's reads and the orchestrator's writes never wait long.
use crate::wire::Wire;
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

const FIRST_AFTER: Duration = Duration::from_secs(300);
const EVERY: Duration = Duration::from_secs(600);
const BATCH: usize = 2_000;

pub fn spawn(w: &Arc<Wire>, stop: CancellationToken) {
    let w = w.clone();
    tokio::spawn(neil_core::task::boxed(async move {
        let mut wait = FIRST_AFTER;
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tokio::time::sleep(wait) => {}
            }
            wait = EVERY;
            loop {
                // Config is read each round: a hot change applies on the next pass.
                let r = w.orchestrator.cfg().retention.clone();
                if !r.enabled {
                    break;
                }
                let lim = neil_storage::RetentionLimits {
                    archived_events_keep: r.archived_events_keep,
                    learnings_max: r.learnings_max,
                    summaries_max: r.summaries_max,
                };
                let db = w.db.clone();
                let done = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
                    db.retention_pass(&lim, BATCH)
                }))
                .await;
                match done {
                    Ok(Ok(s)) if s.events + s.learnings + s.summaries > 0 => {
                        tracing::info!(?s, "retention pass");
                        // breathe between batches
                        tokio::select! {
                            _ = stop.cancelled() => return,
                            _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                        }
                    }
                    Ok(Ok(_)) => break,
                    Ok(Err(e)) => {
                        tracing::warn!("retention pass failed: {e}");
                        break;
                    }
                    Err(e) => {
                        tracing::warn!("retention task failed: {e}");
                        break;
                    }
                }
            }
        }
    }));
}
