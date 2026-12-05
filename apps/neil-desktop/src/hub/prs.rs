//! PRs view: data and background task (hub plan 3 §3.3). The task polls the user's own
//! open PRs and review requests every five minutes and on refresh
//! (`neil_github::ext_prs::poll`, local `gh` through compiled shapes, titles redacted);
//! [`load`] merges nothing itself: it hands the view Neil's PRs (archived sessions included),
//! the stored external rows, the config's repositories and the state of the reads.
use super::HubCtx;
use neil_core::Light;
use neil_github::ext_prs::{self, KV_SIGNED_OUT};
use neil_storage::SessionFilter;
use neil_ui::chart::ChartSource;
use neil_ui::registry::ViewId;
use neil_ui::views::prs::{Data, ExtPr, Gh, NeilPr, Role, SCOPE_KEY};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(5 * 60);
/// A refresh (or a view load) polls again only after this long.
const MIN_GAP_SECS: i64 = 30;

/// Unix time of the last poll start (process-wide: one hub per process).
static LAST_POLL: AtomicI64 = AtomicI64::new(0);

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// The view's background task.
pub fn spawn(ctx: &Arc<HubCtx>) {
    let c = ctx.clone();
    let task = async move {
        loop {
            let t = now();
            LAST_POLL.store(t, Ordering::Relaxed);
            ext_prs::poll(&c.db, &c.runner, &c.redactor, t).await;
            let _ = c.changed.send(ViewId::Prs);
            tokio::select! {
                () = neil_core::activity::sleep(EVERY) => {}
                () = c.prs_poke.notified() => {}
            }
        }
    };
    match tokio::runtime::Handle::try_current() {
        Ok(h) => {
            h.spawn(task);
        }
        // Wired outside a runtime: the task gets its own thread.
        Err(_) => {
            std::thread::spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    rt.block_on(task);
                }
            });
        }
    }
}

fn snap_str(v: &serde_json::Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).map(str::to_string)
}

/// The view's data now. Called on a blocking thread. A refresh (`r`, or opening the view
/// after a while) also asks the poller for a new round.
pub fn load(ctx: &HubCtx) -> Data {
    let t = now();
    if t - LAST_POLL.load(Ordering::Relaxed) >= MIN_GAP_SECS {
        ctx.prs_poke.notify_one();
    }
    let red = &ctx.redactor;
    let flows = neil_rules::FlowEngine::compile(&ctx.cfg).ok();
    let mut neil = vec![];
    let sessions = ctx
        .db
        .list_sessions(SessionFilter {
            include_archived: true,
            parent: None,
        })
        .unwrap_or_default();
    for s in &sessions {
        for p in ctx.db.prs_for(&s.id).unwrap_or_default() {
            // Open pull requests only.
            if matches!(p.stage.as_str(), "merged" | "closed") {
                continue;
            }
            let light = flows
                .as_ref()
                .and_then(|f| f.evaluate("pr", &p.snapshot).ok())
                .map_or(Light::Unknown, |f| f.light);
            neil.push(NeilPr {
                title: red.redact(
                    &snap_str(&p.snapshot, "title")
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| s.title.clone()),
                ),
                session_title: red.redact(&s.title),
                session: s.id.clone(),
                archived: s.archived_at.is_some(),
                stage: p.stage,
                light,
                problems: p
                    .problems
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(|x| red.redact(x)))
                            .collect()
                    })
                    .unwrap_or_default(),
                updated_at: p.updated_at,
                checks: snap_str(&p.snapshot, "checks"),
                draft: p.snapshot.get("is_draft").and_then(|x| x.as_bool()),
                head_ref: snap_str(&p.snapshot, "head_ref"),
                additions: p.snapshot.get("additions").and_then(|x| x.as_u64()),
                deletions: p.snapshot.get("deletions").and_then(|x| x.as_u64()),
                repo: p.repo,
                number: p.number,
            });
        }
    }
    let ext = ctx
        .db
        .list_ext_prs(None)
        .unwrap_or_default()
        .into_iter()
        .map(|r| ExtPr {
            role: if r.role == "review" {
                Role::Review
            } else {
                Role::Author
            },
            repo: r.repo,
            number: r.number,
            title: r.title,
            author: r.author,
            draft: r.draft,
            updated_at: r.updated_at,
        })
        .collect();
    let kv = |k: &str| ctx.db.ui_kv_get(k).ok().flatten().unwrap_or_default();
    let gh = match ext_prs::paused_until(&ctx.db, t) {
        Some(until) => Gh::Paused { until },
        None if kv(KV_SIGNED_OUT) == "1" => Gh::SignedOut,
        None => Gh::Ok,
    };
    Data {
        neil,
        ext,
        configured: ctx.cfg.repos.iter().map(|r| r.slug.to_string()).collect(),
        external_all: kv(SCOPE_KEY) == "1",
        gh,
        now: t,
        charts: super::charts::PrStats(ctx).charts(),
    }
}
