//! Ledger view: data and background task. The ingestion itself lives in `ledger_cmd.rs`
//! (it also serves `neil ledger`, which must work without the GUI).
use super::HubCtx;
use crate::ledger_cmd::{
    Scope, budget_check, collect_scoped, home, ingest_pass, local_offset, now_unix,
};
use crate::limits_cmd;
use neil_ui::chart::ChartSource;
use neil_ui::registry::ViewId;
use neil_ui::views::ledger::Data;
use std::sync::Arc;
use std::time::Duration;

/// Seconds between passes over the running local sessions.
const TICK: Duration = Duration::from_secs(60);

fn send_kind(kind: neil_bridge::NotifyKind, title: &str, body: &str) -> bool {
    use neil_bridge::{NotifyOutcome as Outcome, NotifyRequest};
    matches!(
        neil_bridge::send_notification(&NotifyRequest::new(kind, title, body)),
        Ok(Outcome::Shown)
    )
}

fn send_budget(title: &str, body: &str) -> bool {
    send_kind(neil_bridge::NotifyKind::BudgetWarn, title, body)
}

fn send_limit(e: limits_cmd::Event, title: &str, body: &str) -> bool {
    use limits_cmd::Event;
    use neil_bridge::NotifyKind as Kind;
    let kind = match e {
        Event::Warn => Kind::LimitWarn,
        Event::Hit => Kind::LimitHit,
        Event::Reset => Kind::LimitReset,
    };
    send_kind(kind, title, body)
}

/// Seconds between limit checks. Reads the database only: no process, no network.
const LIMITS_TICK: Duration = Duration::from_secs(20);

/// Limits poller: recompute the view from what the cloud host stored, notify on changes,
/// and tell the UI when the lines changed. Nothing here touches the UI thread.
fn spawn_limits(ctx: &Arc<HubCtx>) {
    let ctx = ctx.clone();
    let Ok(rt) = tokio::runtime::Handle::try_current() else {
        return;
    };
    rt.spawn(neil_core::task::boxed(async move {
        let mut last = None;
        loop {
            let c = ctx.clone();
            let v = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
                let (offset, now) = (local_offset(), now_unix());
                let v = limits_cmd::view(&c.db, &c.cfg, now, offset);
                limits_cmd::notify_pass(&c.db, &v, now, offset, &send_limit);
                v
            }))
            .await;
            if let Ok(v) = v {
                // The countdown text changes every minute; only a changed line set redraws.
                let key = (v.pill(), v.lines.len(), v.stale);
                if last.as_ref() != Some(&key) {
                    last = Some(key);
                    let _ = ctx.changed.send(ViewId::Ledger);
                }
            }
            neil_core::activity::sleep(LIMITS_TICK).await;
        }
    }));
}

/// The view's background task: ingest at start, then on every tick and session end.
pub fn spawn(ctx: &Arc<HubCtx>) {
    spawn_limits(ctx);
    let ctx = ctx.clone();
    let Ok(rt) = tokio::runtime::Handle::try_current() else {
        return;
    };
    rt.spawn(neil_core::task::boxed(async move {
        let mut bus = ctx.bus.subscribe();
        // Backs off while the window is not in front; the timer survives bus events.
        let mut nap = Box::pin(neil_core::activity::sleep(TICK));
        let mut scope = Some(None::<String>); // None = all
        loop {
            if let Some(one) = scope.take() {
                let c = ctx.clone();
                let ok = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
                    let (offset, now) = (local_offset(), now_unix());
                    let home = home();
                    let sc = match &one {
                        Some(id) => Scope::One(id),
                        None => Scope::All,
                    };
                    let changed = ingest_pass(&c.db, &c.cfg, sc, offset, now, home.as_deref());
                    budget_check(&c.db, &c.cfg, offset, now, &send_budget);
                    changed
                }))
                .await
                .unwrap_or(false);
                if ok {
                    let _ = ctx.changed.send(ViewId::Ledger);
                }
            }
            tokio::select! {
                () = &mut nap => {
                    nap = Box::pin(neil_core::activity::sleep(TICK));
                    let c = ctx.clone();
                    let changed = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
                        let (offset, now) = (local_offset(), now_unix());
                        let home = home();
                        let ch = ingest_pass(&c.db, &c.cfg, Scope::Running, offset, now, home.as_deref());
                        budget_check(&c.db, &c.cfg, offset, now, &send_budget);
                        ch
                    })).await.unwrap_or(false);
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
    }));
}

/// The view's data now. Called on a blocking thread.
pub fn load(ctx: &HubCtx) -> Data {
    let (offset, now) = (local_offset(), now_unix());
    let scope = (ctx.scope)();
    let mut d = collect_scoped(&ctx.db, &ctx.cfg, offset, now, Some(&*scope));
    d.limits = limits_cmd::view(&ctx.db, &ctx.cfg, now, offset);
    d.charts = super::charts::Budget {
        ctx,
        rows: &d.rows,
        prices: &d.prices,
    }
    .charts();
    d
}
