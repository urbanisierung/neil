//! Services in the desktop app (docs/SERVICES.md, lane `tui10-service`): the one
//! [`Host`] of this Neil, the actions of a service row, "start with Neil", and the stop on
//! quit or on a signal. Every function here BLOCKS (storage, a fork): call it from a job.

use crate::wire::Wire;
use neil_core::project::{ActivityId, ActivityKind};
use neil_orchestrator::service::{Act, Host, Spec, View};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

static HOST: OnceLock<Arc<Host>> = OnceLock::new();

/// This Neil's service host (made on first use; it announces changes on the app's bus).
pub(crate) fn host(w: &Wire) -> &'static Arc<Host> {
    HOST.get_or_init(|| Arc::new(Host::new(Some(w.bus.clone()))))
}

/// The registry key of a running service (`Peer::sessions`), so other instances show `⧉`.
pub(crate) fn key(a: ActivityId) -> String {
    neil_orchestrator::service::registry_key(a)
}

/// The registry keys of the services running here.
pub(crate) fn keys() -> Vec<String> {
    HOST.get()
        .map(|h| h.running().into_iter().map(key).collect())
        .unwrap_or_default()
}

/// What the views show of every service this Neil started.
pub(crate) fn views() -> Vec<(ActivityId, View)> {
    HOST.get().map(|h| h.views()).unwrap_or_default()
}

/// The stored spec of service row `a`.
fn spec(w: &Wire, a: ActivityId) -> Result<Spec, String> {
    let text = (w.db.activity_spec(a).map_err(|e| e.to_string()))?
        .ok_or("this service has no command stored")?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Spec::parse(&v)
}

/// The local checkout of `repo` (`owner/name`), if there is one.
fn checkout(w: &Wire, repo: &str) -> Option<PathBuf> {
    let slug = repo.parse::<neil_core::RepoSlug>().ok()?;
    let home = neil_core::local::home_dir();
    let cfg = w.orchestrator.cfg();
    let work = neil_core::config::profile(&cfg, &w.orchestrator.active_profile())
        .map(|p| p.work_dirs.clone())
        .unwrap_or_default();
    w.orchestrator.repo_checkout(&slug, &work, home.as_deref())
}

/// The folder `spec` runs in: the typed one, else the checkout of its repository. A repo
/// command's relative `cwd` (`.neil/commands.toml`) is inside that checkout.
fn folder(w: &Wire, spec: &Spec) -> Result<PathBuf, String> {
    let home = neil_core::local::home_dir();
    let co = || {
        let r =
            (spec.repo.as_deref()).ok_or("no folder: add one to the command as `@ <folder>`")?;
        checkout(w, r)
            .ok_or_else(|| format!("no checkout of {r} here: add a folder as `@ <folder>`"))
    };
    match &spec.dir {
        Some(d) if d.starts_with('~') || std::path::Path::new(d).is_absolute() => {
            Ok(neil_core::config::expand_home(d, home.as_deref()))
        }
        Some(d) if spec.repo.is_some() => Ok(co()?.join(d)),
        Some(d) => Ok(neil_core::config::expand_home(d, home.as_deref())),
        None => co(),
    }
}

/// The saved commands of project `project` (with `repos`): the user config's, then the
/// first repository checkout's `.neil/commands.toml` (read only). BLOCKS: a file read.
pub(crate) fn commands(
    w: &Wire,
    project: &str,
    repos: &[String],
) -> (Vec<neil_core::commands::Command>, Option<String>) {
    let cfg = w.orchestrator.cfg();
    // The file itself, so a change made in the palette shows before the config reloads.
    let user = neil_core::commands::read_user(&|k| std::env::var_os(k))
        .unwrap_or_else(|| neil_core::commands::user(&cfg));
    let (repo, warn) = match repos.first().and_then(|r| checkout(w, r)) {
        Some(dir) => neil_core::commands::read_repo(&dir),
        None => (vec![], None),
    };
    (
        neil_core::commands::for_project(&user, &repo, project, repos),
        warn,
    )
}

/// The other live instance that runs service `a`, by name.
fn elsewhere(a: ActivityId) -> Option<String> {
    let s = neil_core::instance::current()?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp() * 1000;
    s.live_in(&key(a), now).map(String::from)
}

fn is_service(w: &Wire, a: ActivityId) -> bool {
    (w.db.activities(neil_storage::ActivityScope::All).ok())
        .and_then(|v| v.into_iter().find(|x| x.id == a))
        .is_some_and(|x| x.kind == ActivityKind::Service)
}

fn start(w: &Wire, a: ActivityId) -> Result<String, String> {
    if let Some(n) = elsewhere(a) {
        return Err(format!("It runs in instance {n}: stop it there first"));
    }
    let s = spec(w, a)?;
    let dir = folder(w, &s)?;
    host(w).start(a, s, &dir)?;
    Ok("Service started".into())
}

/// One action on service row `a` (the row's keys); the status line.
pub(crate) fn act(w: &Wire, a: ActivityId, act: Act) -> Result<String, String> {
    if !is_service(w, a) {
        return Err("That is not a service".into());
    }
    let h = host(w);
    let running = h.view(a).is_some_and(|v| v.running());
    match act {
        Act::Toggle if running => {
            h.stop(a);
            Ok("Service stopped".into())
        }
        Act::Toggle => start(w, a),
        Act::Restart if h.view(a).is_some() => {
            h.restart(a)?;
            Ok("Restarting the service".into())
        }
        Act::Restart => start(w, a),
        Act::Browse => {
            let port = (h.view(a).and_then(|v| v.port))
                .ok_or("No port yet: the service has not named one")?;
            let url = format!("http://localhost:{port}/");
            let cfg = w.orchestrator.cfg();
            let p = neil_core::config::profile(&cfg, &w.orchestrator.active_profile());
            let b = neil_core::browser::browser_for(&cfg, p.as_deref());
            neil_core::browser::open(&url, b.as_deref())?;
            Ok(format!("Opened {url}"))
        }
        Act::Autostart => {
            let mut s = spec(w, a)?;
            s.autostart = !s.autostart;
            (w.db.activity_spec_put(a, &s.to_json().to_string())).map_err(|e| e.to_string())?;
            Ok(if s.autostart {
                "Starts with Neil".into()
            } else {
                "No longer starts with Neil".into()
            })
        }
    }
}

/// Stops service `a` before its row is archived (no-op for any other row).
pub(crate) fn forget(a: ActivityId) {
    if let Some(h) = HOST.get() {
        h.forget(a);
    }
}

/// Stops every service and waits for their processes (quit). Bounded.
pub(crate) async fn shutdown() {
    if let Some(h) = HOST.get().cloned() {
        let _ = tokio::task::spawn_blocking(move || h.shutdown(Duration::from_millis(2_500))).await;
    }
}

/// The service rows to start with Neil: `autostart` set, not archived.
fn autostart_rows(w: &Wire) -> Vec<ActivityId> {
    let Ok(rows) = w.db.activities(neil_storage::ActivityScope::All) else {
        return vec![];
    };
    rows.into_iter()
        .filter(|x| x.kind == ActivityKind::Service)
        .filter(|x| spec(w, x.id).is_ok_and(|s| s.autostart))
        .map(|x| x.id)
        .collect()
}

/// The host, the stop on a signal, and "start with Neil" (after the registry had a beat, so
/// a service another instance runs is left alone).
pub(crate) fn spawn(w: &Arc<Wire>, stop: CancellationToken) {
    neil_orchestrator::service::stop_on_signals(host(w).clone());
    notify_needs(w, stop.clone());
    crate::spawn_inbox::spawn(w, stop.clone());
    let w = w.clone();
    tokio::spawn(neil_core::task::boxed(async move {
        tokio::select! {
            () = stop.cancelled() => return,
            () = tokio::time::sleep(Duration::from_secs(3)) => {}
        }
        let _ = tokio::task::spawn_blocking(move || {
            for a in autostart_rows(&w) {
                if let Err(e) = start(&w, a) {
                    tracing::info!(a, "service not started with Neil: {e}");
                }
            }
        })
        .await;
    }));
}

/// The notification of a watch that went bad (`service.needs`, sent once per bad turn by the
/// host): `Watch needs you: <name>` and its reading. Off the UI loop; the OS call on a
/// blocking thread. Gated like every notification (`[notify]`, kind `session_failed`).
fn notify_needs(w: &Arc<Wire>, stop: CancellationToken) {
    let w = w.clone();
    let mut rx = w.bus.subscribe();
    tokio::spawn(neil_core::task::boxed(async move {
        loop {
            let e = tokio::select! {
                () = stop.cancelled() => return,
                e = rx.recv() => e,
            };
            let e = match e {
                Ok(e) => e,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return,
            };
            if e.kind != "service.needs" {
                continue;
            }
            let Some(a) = e.data["activity"].as_i64() else {
                continue;
            };
            let w = w.clone();
            let _ = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
                let Some(v) = HOST.get().and_then(|h| h.view(a)) else {
                    return;
                };
                // `notify = false | "fail"` of the saved command (View::tells).
                if !v.tells() {
                    return;
                }
                let title = (w.db.activities(neil_storage::ActivityScope::All).ok())
                    .and_then(|v| v.into_iter().find(|x| x.id == a))
                    .map(|x| x.title)
                    .unwrap_or_else(|| "a service".into());
                let (head, body) = match &v.watch {
                    Some(s) => (format!("Watch needs you: {title}"), s.text.clone()),
                    None => (format!("Service needs you: {title}"), v.word()),
                };
                let r = neil_bridge::NotifyRequest::new(
                    neil_bridge::NotifyKind::SessionFailed,
                    &head,
                    &body,
                );
                let _ = neil_bridge::send_notification(&r);
            }))
            .await;
        }
    }));
}
