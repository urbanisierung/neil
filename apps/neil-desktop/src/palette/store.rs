//! `StoreNeil`: the `Neil` contract answered in-process from neil's own storage, so `serve`
//! (which is the neil binary) does not start a subprocess per request. It calls the same
//! functions as the CLI commands (`projects_cmd`, `spawn_inbox`, `open_cmd`), so every rule
//! (cycle, depth, account, work folders) stays in one place.
//!
//! The database opens lazily on the first request, in a worker thread, and stays open. It is
//! SQLite in WAL mode with busy timeouts (reads 1 s, writes 3 s), and the app's data-dir lock
//! is never taken: a running Neil UI on the same data dir is unaffected. Each call waits at
//! most 5 s for the worker. When the instance or the database cannot be had in-process, the
//! `CliNeil` fallback answers (D2).

use super::backend::{CliNeil, Dir, Neil, Opened, Project, Res, Spawned};
use crate::{projects_cmd, spawn_inbox, wire};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::Duration;

const BUDGET: Duration = Duration::from_secs(5);

struct Ctx {
    db: neil_storage::Db,
    cfg: neil_core::config::Config,
    data: PathBuf,
    instance: Option<String>,
    /// Profile an instance is pinned to (as `main` does for the CLI).
    pin: Option<String>,
}

enum Slot {
    Closed,
    Ready(Box<Ctx>),
    /// Could not open (or wrong instance): the CLI answers for the rest of the run.
    Failed,
}

type Job = Box<dyn FnOnce(&mut Slot) + Send>;

pub struct StoreNeil {
    cli: CliNeil,
    worker: Mutex<Option<mpsc::Sender<Job>>>,
    config: Option<PathBuf>,
}

fn open(instance: Option<String>, config: Option<&Path>) -> Result<Ctx, String> {
    if let Some(n) = &instance
        && neil_core::config::instance().is_none()
    {
        neil_core::config::set_instance(n);
    }
    if neil_core::config::instance().map(str::to_string) != instance {
        return Err("instance differs from this process".into());
    }
    let paths = wire::config_paths(config);
    let wire::Startup::Ready(cfg, _) = wire::startup(&paths) else {
        return Err("config is invalid".into());
    };
    let data = wire::data_dir(&cfg);
    neil_storage::private_data_dir(&data).map_err(|e| e.to_string())?;
    let db = neil_storage::Db::open(&data.join("neil.db")).map_err(|e| e.to_string())?;
    let pin = instance
        .clone()
        .filter(|n| neil_core::config::profile(&cfg, n).is_some());
    Ok(Ctx {
        db,
        cfg,
        data,
        instance,
        pin,
    })
}

impl StoreNeil {
    pub fn new(cli: CliNeil, config: Option<PathBuf>) -> Self {
        Self {
            cli,
            worker: Mutex::new(None),
            config,
        }
    }

    /// Run `f` in the worker; `None` = not possible in-process, ask the CLI.
    fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Ctx) -> Res<Option<T>> + Send + 'static,
    ) -> Option<Res<T>> {
        let instance = self.cli.instance();
        let config = self.config.clone();
        let (tx, rx) = mpsc::channel();
        let job: Job = Box::new(move |slot| {
            if matches!(slot, Slot::Closed) {
                *slot = match open(instance.clone(), config.as_deref()) {
                    Ok(c) => Slot::Ready(Box::new(c)),
                    Err(e) => {
                        eprintln!("neil palette: in-process backend off ({e}); using the CLI");
                        Slot::Failed
                    }
                };
            }
            let out = match slot {
                Slot::Ready(c) if c.instance == instance => f(c).transpose(),
                _ => None,
            };
            let _ = tx.send(out);
        });
        {
            let mut w = self.worker.lock().ok()?;
            let send = |w: &Option<mpsc::Sender<Job>>, j: Job| match w {
                Some(s) => s.send(j).map_err(|e| e.0),
                None => Err(j),
            };
            if let Some(j) = send(&w, job).err() {
                let (jtx, jrx) = mpsc::channel::<Job>();
                std::thread::spawn(move || {
                    let mut slot = Slot::Closed;
                    for j in jrx {
                        j(&mut slot);
                    }
                });
                jtx.send(j).ok()?;
                *w = Some(jtx);
            }
        }
        match rx.recv_timeout(BUDGET) {
            Ok(r) => r,
            Err(_) => Some(Err(format!("neil timed out after {} s", BUDGET.as_secs()))),
        }
    }

    fn try_or<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Ctx) -> anyhow::Result<T> + Send + 'static,
        cli: impl FnOnce(&CliNeil) -> Res<T>,
    ) -> Res<T> {
        match self.with(move |c| f(c).map(Some).map_err(|e| format!("{e:#}"))) {
            Some(r) => r,
            None => cli(&self.cli),
        }
    }
}

impl Neil for StoreNeil {
    fn list(&self) -> Res<Vec<Project>> {
        self.try_or(
            |c| {
                let v = projects_cmd::list_json(&c.db)?;
                Ok(serde_json::from_value(serde_json::Value::Array(v))?)
            },
            |n| n.list(),
        )
    }
    fn new_project(&self, name: &str, parent: Option<i64>) -> Res<i64> {
        let nm = name.to_string();
        self.try_or(
            move |c| projects_cmd::create_project(&c.db, &c.cfg, &nm, parent, &[], None, None),
            |n| n.new_project(name, parent),
        )
    }
    fn move_(&self, id: i64, parent: Option<i64>) -> Res<()> {
        self.try_or(
            move |c| {
                if c.db.project_set_parent(id, parent)? {
                    Ok(())
                } else {
                    anyhow::bail!("no project {id} (see `neil project list`)")
                }
            },
            |n| n.move_(id, parent),
        )
    }
    fn rename(&self, id: i64, name: &str) -> Res<()> {
        let nm = name.to_string();
        self.try_or(
            move |c| {
                let p = projects_cmd::project_by_id_db(&c.db, id)?;
                c.db.project_rename(p.id, &nm)?;
                Ok(())
            },
            |n| n.rename(id, name),
        )
    }
    fn archive(&self, id: i64, undo: bool) -> Res<()> {
        self.try_or(
            move |c| {
                let p = projects_cmd::project_by_id_db(&c.db, id)?;
                c.db.project_archive(p.id, (!undo).then(crate::ledger_cmd::now_unix))?;
                Ok(())
            },
            |n| n.archive(id, undo),
        )
    }
    fn rm(&self, id: i64) -> Res<()> {
        self.try_or(
            move |c| {
                let p = projects_cmd::project_by_id_db(&c.db, id)?;
                c.db.project_delete(p.id)?;
                Ok(())
            },
            |n| n.rm(id),
        )
    }
    fn dirs(&self, id: i64) -> Res<Vec<Dir>> {
        self.try_or(
            move |c| {
                let p = projects_cmd::project_by_id_db(&c.db, id)?;
                let active = wire::resolve_profile(&c.cfg, c.pin.as_deref())?;
                let prof =
                    projects_cmd::session_profile_with(&c.cfg, c.pin.as_deref(), &p, &active);
                let hits = projects_cmd::project_dirs(
                    &c.db,
                    &p,
                    &projects_cmd::profile_roots(&c.cfg, &prof),
                )?;
                Ok(hits
                    .into_iter()
                    .map(|h| Dir {
                        path: h.path.display().to_string(),
                        label: h.label,
                        source: h.source.to_string(),
                    })
                    .collect())
            },
            |n| n.dirs(id),
        )
    }
    fn spawn_detach(&self, project: i64, dir: &str, task: &str) -> Res<Spawned> {
        let (d, t) = (dir.to_string(), task.to_string());
        self.try_or(
            move |c| {
                let p = spawn_inbox::post(
                    &c.cfg,
                    &c.db,
                    &c.data,
                    c.pin.as_deref(),
                    project,
                    Path::new(&d),
                    &t,
                )?;
                Ok(Spawned {
                    queued: true,
                    running: p.running,
                    instance: Some(p.instance),
                    request: Some(p.id),
                })
            },
            |n| n.spawn_detach(project, dir, task),
        )
    }
    fn open(&self, link: &str) -> Res<Opened> {
        let l = link.to_string();
        let mine = self.cli.instance();
        // A link for another instance is that instance's business: the CLI re-targets it.
        if neil_core::deeplink::Link::parse(link)
            .ok()
            .and_then(|l| l.instance)
            .is_some_and(|i| Some(&i) != mine.as_ref())
        {
            return self.cli.open(link);
        }
        match self.with(move |c| {
            Ok(Some(
                crate::open_cmd::post_link(&l, &c.data)
                    .map(|(_, running)| Opened {
                        delivered: running,
                        running,
                    })
                    .map_err(|e| format!("{e:#}"))?,
            ))
        }) {
            Some(r) => r,
            None => self.cli.open(link),
        }
    }
    fn bin(&self) -> String {
        self.cli.bin()
    }
    fn instance(&self) -> Option<String> {
        self.cli.instance()
    }
    fn set_default_instance(&self, name: Option<String>) {
        self.cli.set_default_instance(name)
    }
}

/// The backend `serve` uses: in-process unless `NEIL_PALETTE_BACKEND=cli`.
pub fn default_backend() -> Box<dyn Neil> {
    let cli = CliNeil::from_env();
    if std::env::var("NEIL_PALETTE_BACKEND").is_ok_and(|v| v.trim().eq_ignore_ascii_case("cli")) {
        Box::new(cli)
    } else {
        Box::new(StoreNeil::new(cli, None))
    }
}
