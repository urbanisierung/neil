//! Detached local spawns (C6, docs/LOCAL.md): `neil spawn --local --detach` checks the request
//! and leaves it in the data dir's inbox (`neil_core::spawn_inbox`); the running instance takes
//! it about once a second, checks the folder again and starts the session, filed into its
//! project. The posting side never builds the wire or runs claude, so it returns at once.
use crate::projects_cmd;
use crate::wire::{self, Wire};
use anyhow::{Result, anyhow};
use neil_core::config::Config;
use neil_core::spawn_inbox::{self, Request};
use neil_storage::ProjectRow;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The profile of a new local session of `p`: the one asked for, else the project's account
/// (when the config defines it), else `fallback`.
fn profile_for(cfg: &Config, asked: Option<&str>, p: &ProjectRow, fallback: &str) -> String {
    asked
        .map(str::to_string)
        .or_else(|| {
            p.account
                .clone()
                .filter(|a| neil_core::config::profile(cfg, a).is_some())
        })
        .unwrap_or_else(|| fallback.to_string())
}

/// `dir` canonical and inside the work folders of `profile`, else why not.
fn check_dir(cfg: &Config, profile: &str, dir: &Path) -> Result<PathBuf> {
    let roots = projects_cmd::profile_roots(cfg, profile);
    let home = crate::tools::user_home();
    neil_core::local::resolve_local_dir(dir, &roots, home.as_deref()).map_err(|e| anyhow!("{e}"))
}

/// What [`post`] left behind.
pub struct Posted {
    pub id: String,
    pub running: bool,
    pub instance: String,
}

/// Check the request and leave it in the inbox of `data` (C6); `db` is that dir's database.
pub fn post(
    cfg: &Config,
    db: &neil_storage::Db,
    data: &Path,
    profile: Option<&str>,
    project: i64,
    dir: &Path,
    task: &str,
) -> Result<Posted> {
    if task.trim().is_empty() {
        return Err(anyhow!("--task is empty"));
    }
    let p = db
        .project_get(project)?
        .ok_or_else(|| anyhow!("no project {project} (see `neil project list`)"))?;
    let fallback = wire::resolve_profile(cfg, None)?;
    let prof = profile_for(cfg, profile, &p, &fallback);
    let dir = check_dir(cfg, &prof, dir)?;
    let t = now();
    let req = Request::new(p.id, dir, task.to_string(), profile.map(str::to_string), t);
    let id = spawn_inbox::post(data, &req, t)
        .map_err(|e| anyhow!("cannot leave the request in {}: {e}", data.display()))?;
    Ok(Posted {
        id,
        running: crate::open_cmd::running(data),
        instance: neil_core::config::instance().unwrap_or("main").to_string(),
    })
}

/// `neil spawn --local --detach --project ID --dir PATH --task TEXT [--json]`.
pub fn detach(
    cfg: &Config,
    profile: Option<&str>,
    project: i64,
    dir: &Path,
    task: &str,
    json: bool,
) -> Result<ExitCode> {
    if task.trim().is_empty() {
        return Err(anyhow!("--task is empty"));
    }
    let data = wire::data_dir(cfg);
    neil_storage::private_data_dir(&data)
        .map_err(|e| anyhow!("cannot create {}: {e}", data.display()))?;
    let db = neil_storage::Db::open(&data.join("neil.db"))?;
    let Posted {
        id,
        running,
        instance,
    } = post(cfg, &db, &data, profile, project, dir, task)?;
    if json {
        println!(
            "{}",
            serde_json::json!({"queued": true, "running": running, "instance": instance,
                "request": id})
        );
    } else if running {
        println!("queued {id}: the running Neil starts it within a second");
    } else {
        println!("queued {id}: Neil is not running; the request waits 5 minutes for it");
    }
    Ok(ExitCode::SUCCESS)
}

/// Start one request: the project must exist and the folder pass the `work_dirs` rule again.
async fn start(w: &Wire, r: Request) -> Result<neil_core::SessionId> {
    let p =
        w.db.project_get(r.project)?
            .ok_or_else(|| anyhow!("no project {}", r.project))?;
    let prof = profile_for(
        &w.cfg,
        r.profile.as_deref(),
        &p,
        &w.orchestrator.active_profile(),
    );
    let dir = check_dir(&w.cfg, &prof, &r.dir)?;
    let req = neil_orchestrator::SpawnRequest {
        task: r.task,
        profile: r.profile.or(Some(prof)),
        location: Some(neil_core::Location::Local),
        dir: Some(dir),
        ..Default::default()
    };
    projects_cmd::spawn_into(w, req, Some(p.id)).await
}

/// Take and start what waits in `data`'s inbox; one result per request, in order.
pub(crate) async fn drain(
    w: &Wire,
    data: &Path,
    at: u64,
) -> Vec<Result<neil_core::SessionId, String>> {
    let d = data.to_path_buf();
    let reqs = tokio::task::spawn_blocking(move || spawn_inbox::take(&d, at))
        .await
        .unwrap_or_default();
    let mut out = vec![];
    for r in reqs {
        let (project, dir) = (r.project, r.dir.display().to_string());
        let res = start(w, r).await.map_err(|e| format!("{e:#}"));
        match &res {
            Ok(id) => tracing::info!(%id, project, dir, "detached spawn started"),
            Err(e) => {
                tracing::warn!(project, dir, "detached spawn refused: {e}");
                let n = neil_bridge::NotifyRequest::new(
                    neil_bridge::NotifyKind::SessionFailed,
                    "Session not started",
                    e,
                );
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = neil_bridge::send_notification(&n);
                })
                .await;
            }
        }
        out.push(res);
    }
    out
}

/// The consumer: about once a second, until `stop`. Only this instance's data dir is read.
pub(crate) fn spawn(w: &Arc<Wire>, stop: CancellationToken) {
    let w = w.clone();
    let data = wire::data_dir(&w.cfg);
    tokio::spawn(neil_core::task::boxed(async move {
        loop {
            tokio::select! {
                () = stop.cancelled() => return,
                () = tokio::time::sleep(Duration::from_secs(1)) => {}
            }
            drain(&w, &data, now()).await;
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::project::ActivityKind;

    fn wire_in(dir: &Path, work: &Path) -> (Wire, neil_backend::FakeBackend) {
        let mut cfg = Config::default();
        cfg.global.data_dir = dir.display().to_string();
        cfg.profiles.insert(
            "work".into(),
            neil_core::config::Profile {
                work_dirs: vec![work.display().to_string()],
                default_location: Some(neil_core::Location::Local),
                ..Default::default()
            },
        );
        cfg.global.default_profile = "work".into();
        let fake = neil_backend::FakeBackend::new(vec![]);
        let w = wire::wire_for_test(cfg, dir, Arc::new(fake.clone())).unwrap();
        (w, fake)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn starts_the_request_and_files_it_into_the_project() {
        let t = tempfile::tempdir().unwrap();
        let (data, work) = (t.path().join("data"), t.path().join("work"));
        std::fs::create_dir_all(work.join("api")).unwrap();
        let (w, fake) = wire_in(&data, &work);
        let p = w.db.project_create("Billing", "", None, &[], 1).unwrap();
        let at = now();
        let ok = Request::new(p, work.join("api"), "add invoices".into(), None, at);
        spawn_inbox::post(&data, &ok, at).unwrap();
        let outside = Request::new(p, t.path().to_path_buf(), "x".into(), None, at);
        spawn_inbox::post(&data, &outside, at).unwrap();
        let gone = Request::new(p + 100, work.clone(), "x".into(), None, at);
        spawn_inbox::post(&data, &gone, at).unwrap();
        let res = drain(&w, &data, at).await;
        assert_eq!(res.len(), 3);
        let id = res[0].clone().unwrap();
        assert!(res[1].as_ref().unwrap_err().contains("outside"), "{res:?}");
        assert!(
            res[2].as_ref().unwrap_err().contains("no project"),
            "{res:?}"
        );
        let spawned = fake.spawned();
        assert_eq!(spawned.len(), 1);
        assert!(spawned[0].prompt.contains("add invoices"));
        assert_eq!(
            spawned[0].cwd.as_deref(),
            Some(work.join("api").canonicalize().unwrap().as_path())
        );
        let a =
            w.db.activity_by_key(ActivityKind::Local, id.as_str())
                .unwrap()
                .expect("filed");
        assert_eq!(a.project_id, Some(p));
        assert!(drain(&w, &data, at).await.is_empty(), "taken once");
        // C5: the folder of the project's local session comes first.
        let row = w.db.project_get(p).unwrap().unwrap();
        let roots = projects_cmd::profile_roots(&w.cfg, "work");
        let hits = projects_cmd::project_dirs(&w.db, &row, &roots).unwrap();
        assert_eq!(hits[0].source, "recent", "{hits:?}");
        assert_eq!(hits[0].path, work.join("api").canonicalize().unwrap());
        assert_eq!(hits[0].label, "api");
        assert_eq!(hits.last().unwrap().source, "work_dir");
    }
}
