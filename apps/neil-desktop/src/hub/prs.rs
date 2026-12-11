//! PRs view: data and background task (hub plan 3 §3.3). The task polls the user's own
//! open PRs and review requests every five minutes and on refresh
//! (`neil_github::ext_prs::poll`, local `gh` through compiled shapes, titles redacted);
//! [`load`] merges nothing itself: it hands the view Neil's PRs (archived sessions included),
//! the stored external rows, the config's repositories and the state of the reads.
use super::HubCtx;
use neil_core::Light;
use neil_core::sort::Gather;
use neil_github::ext_prs::{self, KV_SIGNED_OUT};
use neil_github::{GhAction, permits_repo, pr_watch};
use neil_storage::SessionFilter;
use neil_ui::chart::ChartSource;
use neil_ui::registry::ViewId;
use neil_ui::views::prs::{
    Data, ExtPr, Gh, NeilPr, RepoPolicy, Role, SCOPE_KEY, WATCH_FILTER_KEY, WatchFilter, Watched,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(5 * 60);
/// A refresh (or a view load) polls again only after this long.
const MIN_GAP_SECS: i64 = 30;

/// Unix time of the last poll start (process-wide: one hub per process).
static LAST_POLL: AtomicI64 = AtomicI64::new(0);

/// Set after a confirmed write: the watches are polled in the next round whatever their
/// interval (the rows then show the new state).
pub static WATCH_NOW: AtomicBool = AtomicBool::new(false);

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// The view's background task.
pub fn spawn(ctx: &Arc<HubCtx>) {
    let c = ctx.clone();
    let task = async move {
        // Per watch: Unix time of its last poll. The login is asked once (again next
        // round while `gh` cannot tell).
        let mut last: BTreeMap<String, i64> = BTreeMap::new();
        let mut me: Option<String> = None;
        loop {
            let t = now();
            LAST_POLL.store(t, Ordering::Relaxed);
            ext_prs::poll(&c.db, &c.runner, &c.redactor, t).await;
            let watches = pr_watch::watches(&c.cfg);
            if !watches.is_empty() {
                let _ = c.db.retain_watch_repos(&pr_watch::watched_repos(&watches));
                if me.is_none() {
                    me = pr_watch::login(&c.runner).await;
                }
                let force = WATCH_NOW.swap(false, Ordering::Relaxed);
                if let Some(me) = &me {
                    for w in &watches {
                        let due = force
                            || last.get(&w.id).is_none_or(|l| {
                                t - l >= i64::try_from(w.every_secs).unwrap_or(i64::MAX)
                            });
                        if due {
                            last.insert(w.id.clone(), t);
                            pr_watch::poll(&c.db, &c.runner, &c.redactor, w, me, t).await;
                        }
                    }
                }
            }
            let _ = c.changed.send(ViewId::Prs);
            // Five minutes, or the shortest watch interval when that is shorter.
            let wait = watches
                .iter()
                .map(|w| w.every_secs)
                .min()
                .map_or(EVERY, |s| EVERY.min(Duration::from_secs(s)));
            tokio::select! {
                () = neil_core::activity::sleep(wait) => {}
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
    let scope = (ctx.scope)();
    for s in sessions
        .iter()
        .filter(|s| scope.visible_at(&s.profile, &s.location, s.repo.as_deref()))
    {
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
        .filter(|r| scope.repo_visible(&r.repo))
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
    let labels: BTreeMap<String, String> = pr_watch::watches(&ctx.cfg)
        .into_iter()
        .map(|w| (w.id, w.label.as_str().to_string()))
        .gather();
    let watched: Vec<Watched> = ctx
        .db
        .list_watch_prs()
        .unwrap_or_default()
        .into_iter()
        .filter(|r| labels.contains_key(&r.source))
        .map(|r| Watched {
            label: labels.get(&r.source).cloned().unwrap_or_default(),
            reasons: r
                .reasons
                .split("; ")
                .filter(|x| !x.is_empty())
                .map(str::to_string)
                .collect(),
            repo: r.repo,
            number: r.number,
            title: r.title,
            author: r.author,
            mine: r.mine,
            ready: r.ready,
            head_sha: r.head_sha,
            url: r.url,
        })
        .collect();
    let policies = ctx
        .cfg
        .repos
        .iter()
        .map(|r| RepoPolicy {
            repo: r.slug.to_string(),
            approve_allowed: permits_repo(r, GhAction::Approve),
            auto_merge_allowed: permits_repo(r, GhAction::EnableAutoMerge),
        })
        .collect();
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
        watched,
        policies,
        watch_filter: WatchFilter::parse(&kv(WATCH_FILTER_KEY)),
        now: t,
        charts: super::charts::PrStats(ctx).charts(),
    }
}
