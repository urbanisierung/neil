//! Ledger view: data and background task. The ingestion itself lives in `ledger_cmd.rs`
//! (it also serves `neil ledger`, which must work without the GUI).
use super::HubCtx;
use crate::ledger_cmd::{Scope, home, budget_check, collect, ingest_pass, local_offset, now_unix};
use neil_ui::registry::ViewId;
use neil_ui::views::ledger::Data;
use std::sync::Arc;
use std::time::Duration;

/// Seconds between passes over the running local sessions.
const TICK: Duration = Duration::from_secs(60);

fn send_budget(title: &str, body: &str) -> bool {
    use neil_bridge::{NotifyKind as Kind, NotifyOutcome as Outcome, NotifyRequest};
    matches!(
        neil_bridge::send_notification(&NotifyRequest::new(Kind::BudgetWarn, title, body)),
        Ok(Outcome::Shown)
    )
}

/// The view's background task: ingest at start, then on every tick and session end.
pub fn spawn(ctx: &Arc<HubCtx>) {
    let ctx = ctx.clone();
    let Ok(rt) = tokio::runtime::Handle::try_current() else {
        return;
    };
    rt.spawn(async move {
        let mut bus = ctx.bus.subscribe();
        let mut tick = tokio::time::interval(TICK);
        tick.tick().await; // the first one fires at once
        let mut scope = Some(None::<String>); // None = all
        loop {
            if let Some(one) = scope.take() {
                let c = ctx.clone();
                let ok = tokio::task::spawn_blocking(move || {
                    let (offset, now) = (local_offset(), now_unix());
                    let home = home();
                    let sc = match &one {
                        Some(id) => Scope::One(id),
                        None => Scope::All,
                    };
                    let changed = ingest_pass(&c.db, &c.cfg, sc, offset, now, home.as_deref());
                    budget_check(&c.db, &c.cfg, offset, now, &send_budget);
                    changed
                })
                .await
                .unwrap_or(false);
                if ok {
                    let _ = ctx.changed.send(ViewId::Ledger);
                }
            }
            tokio::select! {
                _ = tick.tick() => {
                    let c = ctx.clone();
                    let changed = tokio::task::spawn_blocking(move || {
                        let (offset, now) = (local_offset(), now_unix());
                        let home = home();
                        let ch = ingest_pass(&c.db, &c.cfg, Scope::Running, offset, now, home.as_deref());
                        budget_check(&c.db, &c.cfg, offset, now, &send_budget);
                        ch
                    }).await.unwrap_or(false);
                    if changed { let _ = ctx.changed.send(ViewId::Ledger); }
                }
                ev = bus.recv() => {
                    match ev {
                        Ok(e) if matches!(e.kind.as_str(), "session.exited" | "session.terminated" | "session.failed" | "session.lost") => {
                            scope = Some(Some(e.session_id.as_str().to_string()));
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                        _ => {}
                    }
                }
            }
        }
    });
}

/// The view's data now. Called on a blocking thread.
pub fn load(ctx: &HubCtx) -> Data {
    collect(&ctx.db, &ctx.cfg, local_offset(), now_unix())
}

