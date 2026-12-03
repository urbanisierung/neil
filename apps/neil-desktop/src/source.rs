//! Event sources. `github_pr` is real; the generic engine is a v0.4 stub.
use crate::wire::Wire;
use async_trait::async_trait;
use neil_core::{NewEvent, PrRef};
use neil_github::{GhClient, PrSnapshot, to_tracker_event};
use neil_rules::Rules;
use neil_runner::Exec;
use neil_storage::{Db, PrTrackerRow, SessionFilter};
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("not supported: {0}")]
    NotSupported(&'static str),
    #[error("{0}")]
    Failed(String),
}

#[async_trait]
pub trait Source: Send + Sync {
    fn id(&self) -> &str;
    async fn poll(&self) -> Result<Vec<NewEvent>, SourceError>;
}

/// Refreshes tracked PRs (`pr_trackers`), feeds `FlowEngine`, emits `pr.*` events.
pub struct GithubPrSource<E: Exec> {
    pub id: String,
    pub gh: GhClient<E>,
    pub db: Db,
    /// The rules in effect (they follow a config applied in place).
    pub rules: Arc<dyn Fn() -> Arc<Rules> + Send + Sync>,
    pub now: Arc<dyn Fn() -> i64 + Send + Sync>,
}

#[async_trait]
impl<E: Exec + 'static> Source for GithubPrSource<E> {
    fn id(&self) -> &str {
        &self.id
    }
    async fn poll(&self) -> Result<Vec<NewEvent>, SourceError> {
        let fail = |e: &dyn std::fmt::Display| SourceError::Failed(e.to_string());
        let mut out = vec![];
        let rows = self
            .db
            .list_sessions(SessionFilter::default())
            .map_err(|e| fail(&e))?;
        for s in rows {
            for row in self.db.prs_for(&s.id).map_err(|e| fail(&e))? {
                let Ok(repo) = row.repo.parse() else { continue };
                let pr = PrRef {
                    repo,
                    number: row.number,
                };
                let cur = match self.gh.snapshot(&pr).await {
                    Ok(c) => c,
                    Err(e) => {
                        out.push(NewEvent {
                            session_id: s.id.clone(),
                            kind: "pr.poll_failed".into(),
                            data: serde_json::json!({ "pr": row.number, "error": e.to_string() }),
                        });
                        continue;
                    }
                };
                let prev: Option<PrSnapshot> = serde_json::from_value(row.snapshot.clone()).ok();
                for (kind, data) in to_tracker_event(prev.as_ref(), &cur) {
                    out.push(NewEvent {
                        session_id: s.id.clone(),
                        kind,
                        data,
                    });
                }
                let subject = serde_json::to_value(&cur).map_err(|e| fail(&e))?;
                let f = (self.rules)().flows.evaluate("pr", &subject).ok();
                self.db
                    .upsert_pr(&PrTrackerRow {
                        stage: f.as_ref().map(|f| f.stage.clone()).unwrap_or(row.stage),
                        problems: serde_json::json!(
                            f.map(|f| f
                                .problems
                                .iter()
                                .map(|p| p.name.clone())
                                .collect::<Vec<_>>())
                                .unwrap_or_default()
                        ),
                        snapshot: subject,
                        updated_at: (self.now)(),
                        ..row
                    })
                    .map_err(|e| fail(&e))?;
            }
        }
        Ok(out)
    }
}

/// v0.4 generic source engine.
pub struct GenericSource(pub String);

#[async_trait]
impl Source for GenericSource {
    fn id(&self) -> &str {
        &self.0
    }
    async fn poll(&self) -> Result<Vec<NewEvent>, SourceError> {
        Err(SourceError::NotSupported("generic source engine: v0.4"))
    }
}

/// Poll every configured source forever; events are appended + published on the bus.
/// Only `github_pr` is active; other kinds log once and stop (v0.4).
pub fn spawn_all(w: &Arc<Wire>, stop: CancellationToken) {
    for s in &w.cfg.source {
        let src: Box<dyn Source> = if s.kind == "github_pr" {
            Box::new(GithubPrSource {
                id: s.id.clone(),
                gh: GhClient::new(w.runner.clone()),
                db: w.db.clone(),
                rules: {
                    let o = w.orchestrator.clone();
                    Arc::new(move || o.rules())
                },
                now: Arc::new(|| time::OffsetDateTime::now_utc().unix_timestamp()),
            })
        } else {
            Box::new(GenericSource(s.id.clone()))
        };
        let (w, stop, every) = (
            w.clone(),
            stop.clone(),
            Duration::from_secs(s.every_secs.max(1)),
        );
        tokio::spawn(async move {
            loop {
                match src.poll().await {
                    Ok(evs) => {
                        let now = time::OffsetDateTime::now_utc().unix_timestamp();
                        for e in evs {
                            if let Ok(ev) = w.db.append_event(&e, now) {
                                w.bus.publish(ev);
                            }
                        }
                    }
                    Err(SourceError::NotSupported(m)) => {
                        tracing::warn!("source {}: {m}", src.id());
                        return;
                    }
                    Err(e) => tracing::warn!("source {}: {e}", src.id()),
                }
                tokio::select! { _ = stop.cancelled() => return, _ = tokio::time::sleep(every) => {} }
            }
        });
    }
}
