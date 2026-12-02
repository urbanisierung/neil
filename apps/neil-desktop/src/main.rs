#![forbid(unsafe_code)]
mod anu;
mod cli;
#[cfg(feature = "gui")]
mod demo;
mod init;
mod plugin;
mod slack_threads;
mod source;
mod tools;
#[cfg(feature = "web")]
mod web;
mod wire;
mod workflows;

use anyhow::{Result, anyhow};
use clap::Parser;
use cli::{Cli, Cmd, ConfigCmd, NotifyCmd, SecretCmd, ToolsCmd};
use neil_core::{EnvId, RepoSlug, SessionId};
use neil_orchestrator::SpawnRequest;
use neil_storage::SessionStatus;
use std::{process::ExitCode, sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> ExitCode {
    wire::init_tracing();
    match run(Cli::parse()).await {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(1)
        }
    }
}

fn parse<T: std::str::FromStr>(s: &str) -> Result<T>
where
    T::Err: std::fmt::Display,
{
    s.parse().map_err(|e: T::Err| anyhow!("{s:?}: {e}"))
}

async fn run(cli: Cli) -> Result<ExitCode> {
    let paths = wire::config_paths(cli.config.as_deref());
    #[cfg(feature = "gui")]
    if cli.inbox {
        neil_ui::gui::start_in_inbox();
    }
    match cli.cmd {
        Some(Cmd::Config(ConfigCmd::Check { path })) => {
            let paths = path.map(|p| vec![p]).unwrap_or(paths);
            Ok(match wire::load_validated(&paths) {
                Ok(_) => {
                    println!("ok");
                    ExitCode::SUCCESS
                }
                Err(es) => {
                    es.iter().for_each(|e| eprintln!("{e}"));
                    ExitCode::from(2)
                }
            })
        }
        Some(Cmd::Notify(NotifyCmd::Test { kind })) => notify_test(&paths, kind.as_deref()),
        Some(Cmd::Secret(SecretCmd::Set { name })) => {
            // Secrets are per profile: resolve the profile exactly like the app does, and
            // refuse rather than guess when the config does not load.
            if !neil_core::config::profile::valid_secret_name(&name) {
                return Err(anyhow!(
                    "invalid secret name {name:?} (use [a-z0-9][a-z0-9_-]*, no '/')"
                ));
            }
            let cfg = wire::load_validated(&paths).map_err(|es| {
                anyhow!(
                    "config does not load, so the profile is unknown:\n{}",
                    es.iter()
                        .map(|e| e.to_string())
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            })?;
            let profile = wire::resolve_profile(&cfg, cli.profile.as_deref())?;
            secret_set(&neil_core::config::profile::secret_account(&profile, &name))
        }
        Some(Cmd::Wf(c)) => {
            let w = wire::build_wire(&paths, cli.profile.as_deref())?;
            let profile = wire::resolve_profile(&w.cfg, cli.profile.as_deref())?;
            workflows::cmd(c, w, profile).await
        }
        Some(Cmd::Slack(c)) => slack_threads::cli(&paths, cli.profile.as_deref(), c).await,
        Some(Cmd::Anu(a)) => {
            let p = loose_profile(&paths, cli.profile.as_deref())?;
            anu::cli(a, &p).await
        }
        Some(Cmd::Tools(t)) => {
            let file = tools::file_or_default(t.file);
            let profile = || loose_profile(&paths, cli.profile.as_deref());
            match t.cmd {
                ToolsCmd::Add(add) => {
                    let cli::AddTool {
                        name,
                        bin,
                        purpose,
                        allow,
                        deny,
                        env,
                        pass_env,
                        expose,
                        cwd,
                        timeout,
                        test,
                        only_profile,
                    } = *add;
                    let mut d = neil_tools::ToolDef::new(&name, &bin, &purpose);
                    d.allow = allow;
                    d.deny = deny;
                    d.env = env
                        .iter()
                        .map(|e| tools::parse_env(e))
                        .collect::<Result<_>>()?;
                    d.pass_env = pass_env;
                    d.expose = match expose.as_str() {
                        "mcp" => neil_tools::Expose::Mcp,
                        "bash" => neil_tools::Expose::Bash,
                        "both" => neil_tools::Expose::Both,
                        x => return Err(anyhow!("--expose {x:?}: use mcp | bash | both")),
                    };
                    d.cwd = cwd;
                    d.timeout_secs = timeout;
                    if let Some(t) = test {
                        d.test = t.split_whitespace().map(String::from).collect();
                    }
                    d.profiles = only_profile;
                    let mut reg = neil_tools::Registry::load(&file)?;
                    reg.upsert(d)?;
                    reg.save(&file)?;
                    println!("registered {name} in {}", file.display());
                    Ok(ExitCode::SUCCESS)
                }
                ToolsCmd::List { json } => tools::list(&file, json),
                ToolsCmd::Test { name } => tools::test(&file, name.as_deref(), &profile()?).await,
                ToolsCmd::Remove { name } => {
                    let mut reg = neil_tools::Registry::load(&file)?;
                    reg.remove(&name)?;
                    reg.save(&file)?;
                    println!("removed {name}");
                    Ok(ExitCode::SUCCESS)
                }
                ToolsCmd::Preview => tools::preview(&file, &profile()?),
                ToolsCmd::Mcp => tools::mcp(&file, &profile()?).await,
            }
        }
        Some(Cmd::Explain { session, json }) => {
            let w = wire::build_wire(&paths, cli.profile.as_deref())?;
            let id: SessionId = parse(&session)?;
            let row = w.db.get_session(&id)?;
            let events = w.db.events_since(&id, 0)?;
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            let x = neil_rules::explain(&w.rules, &events, &w.facts(&row, now));
            if json {
                let v = serde_json::json!({
                    "state": x.state, "light": x.light,
                    "trace": x.trace.iter().map(|t| serde_json::json!({
                        "from": t.from, "to": t.to, "event_id": t.event_id, "rule": t.rule, "expr": t.expr
                    })).collect::<Vec<_>>(),
                    "attention": x.attention.iter().map(|a| a.name.clone()).collect::<Vec<_>>(),
                    "queues": x.queues,
                });
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                print!("{x}");
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Cmd::Spawn {
            repo,
            task,
            env,
            parent,
            title,
            local,
            cloud,
            dir,
        }) => {
            let w = wire::build_wire(&paths, cli.profile.as_deref())?;
            let req = SpawnRequest {
                repo: repo.as_deref().map(parse::<RepoSlug>).transpose()?,
                env: env.as_deref().map(parse::<EnvId>).transpose()?,
                task,
                title,
                parent: parent.as_deref().map(parse::<SessionId>).transpose()?,
                profile: None, // the orchestrator's active profile (resolved from --profile)
                location: match (local, cloud) {
                    (true, _) => Some(neil_core::Location::Local),
                    (_, true) => Some(neil_core::Location::Cloud),
                    _ => None, // the profile's default_location
                },
                dir,
            };
            let id = w.orchestrator.spawn(req).await?;
            println!("{id}");
            // Host the session in-process until it ends (or Ctrl-C).
            let ctrl_c = tokio::signal::ctrl_c();
            tokio::pin!(ctrl_c);
            loop {
                tokio::select! {
                    _ = &mut ctrl_c => break,
                    _ = tokio::time::sleep(Duration::from_millis(200)) => {}
                }
                w.orchestrator.tick().await;
                let st = w.db.get_session(&id)?.status;
                if !matches!(
                    st,
                    SessionStatus::Queued | SessionStatus::Spawning | SessionStatus::Running
                ) {
                    break;
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Some(Cmd::Init(a)) => init::run(a, cli.config.as_deref()),
        #[cfg(feature = "gui")]
        Some(Cmd::Demo) => demo::run().await,
        Some(Cmd::Update { check }) => self_update(check).await,
        Some(Cmd::Plugin(c)) => plugin::cli(&paths, c),
        Some(Cmd::Backup { out }) => backup_cmd(&paths, out),
        Some(Cmd::Restore { path }) => restore_cmd(&paths, &path),
        None => run_app(&paths, cli.profile.as_deref()).await,
    }
}

/// The profile for registry commands (`tools`, `anu`): resolved like the app when the
/// config loads, else `--profile` / `default`; always a valid profile name.
fn loose_profile(paths: &[std::path::PathBuf], flag: Option<&str>) -> Result<String> {
    // No config file at all: built-in defaults, which define no profile, so stay loose.
    let from_file = matches!(
        neil_core::config::load_outcome(paths),
        Ok(l) if l.source == neil_core::config::Source::Files
    );
    let p = match wire::load_validated(paths) {
        Ok(cfg) if from_file => wire::resolve_profile(&cfg, flag)?,
        // Like `resolve_profile`: the flag, then `NEIL_PROFILE` (a workflow `run` step's
        // child gets the run's profile there), then `default`.
        _ => flag
            .map(String::from)
            .or_else(|| std::env::var(neil_core::config::PROFILE_ENV).ok())
            .unwrap_or_else(|| neil_core::config::DEFAULT_PROFILE.into()),
    };
    if !neil_core::config::valid_profile_name(&p) {
        return Err(anyhow!("invalid profile name {p:?}"));
    }
    Ok(p)
}

/// `neil notify test [kind]`: needs only the config, not the database.
fn notify_test(paths: &[std::path::PathBuf], kind: Option<&str>) -> Result<ExitCode> {
    use neil_bridge::{Notifier, NotifyKind, NotifyOutcome, NotifyRequest};
    let cfg = wire::load_validated(paths).map_err(|es| {
        anyhow!(
            es.iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("; ")
        )
    })?;
    let kind = match kind {
        None => NotifyKind::Test,
        Some(k) => NotifyKind::parse(k).ok_or_else(|| anyhow!("unknown kind {k:?}"))?,
    };
    let n = Notifier::os(cfg.notify.clone(), neil_runner::Redactor::default());
    let r = NotifyRequest::new(
        kind,
        "neil test notification",
        format!("This is a test ({}).", kind.as_str()),
    );
    // The test kind skips the policy; other kinds are the real thing, so say if one is held back.
    let ctx = neil_bridge::NotifyCtx::live(n.cfg());
    match n.send_with(&r, ctx, Box::new(|| println!("clicked"))) {
        Ok(NotifyOutcome::Shown) => {
            println!("sent {} notification", kind.as_str());
            // Give a click on the notification a moment to report back.
            std::thread::sleep(Duration::from_secs(2));
            Ok(ExitCode::SUCCESS)
        }
        Ok(NotifyOutcome::Skipped(s)) => {
            println!("not shown: {}", s.as_str());
            Ok(ExitCode::SUCCESS)
        }
        Err(e) => {
            eprintln!("notification failed: {e}");
            Ok(ExitCode::from(1))
        }
    }
}

fn secret_set(name: &str) -> Result<ExitCode> {
    #[cfg(feature = "keychain")]
    {
        let s = neil_runner::Secret::from_stdin_line()?;
        keyring::Entry::new("neil", name)?.set_password(s.expose())?;
        println!("stored {name}");
        Ok(ExitCode::SUCCESS)
    }
    #[cfg(not(feature = "keychain"))]
    {
        let _ = name;
        eprintln!(
            "keychain support not compiled in; rebuild with --features keychain (secrets are never stored in config)"
        );
        Ok(ExitCode::from(2))
    }
}

fn backup_dir(cfg: &neil_core::config::Config) -> std::path::PathBuf {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    match cfg.backup.as_ref().and_then(|b| b.dir.as_deref()) {
        Some(d) => neil_core::config::expand_home(d, home.as_deref()),
        None => wire::data_dir(cfg).join("backups"),
    }
}

fn backup_cmd(paths: &[std::path::PathBuf], out: Option<std::path::PathBuf>) -> Result<ExitCode> {
    let cfg = wire::load_validated(paths).map_err(|es| anyhow!("{}", es[0]))?;
    let db = wire::data_dir(&cfg).join("neil.db");
    if !db.exists() {
        return Err(anyhow!("no database at {}", db.display()));
    }
    let out = out.unwrap_or_else(|| {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        backup_dir(&cfg).join(neil_storage::backup_name(now))
    });
    neil_storage::backup_file(&db, &out)?;
    println!("{}", out.display());
    Ok(ExitCode::SUCCESS)
}

fn restore_cmd(paths: &[std::path::PathBuf], backup: &std::path::Path) -> Result<ExitCode> {
    let cfg = wire::load_validated(paths).map_err(|es| anyhow!("{}", es[0]))?;
    let dir = wire::data_dir(&cfg);
    let _lock = neil_storage::AppLock::acquire(&dir)?;
    let aside = neil_storage::restore(backup, &dir.join("neil.db"))?;
    println!(
        "restored {}; previous database kept at {}",
        backup.display(),
        aside.display()
    );
    Ok(ExitCode::SUCCESS)
}

/// Periodic backup + rotation while the app runs; errors are logged, never fatal.
fn spawn_auto_backup(w: &wire::Wire, stop: CancellationToken) {
    let Some(b) = w.cfg.backup.clone().filter(|b| b.interval_secs > 0) else {
        return;
    };
    let dir = backup_dir(&w.cfg);
    // Own read-only connection: the app's connection (one mutex) is never held for a backup.
    let db = wire::data_dir(&w.cfg).join("neil.db");
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(b.interval_secs));
        tick.tick().await;
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tick.tick() => {}
            }
            let (db, dir) = (db.clone(), dir.clone());
            let keep = b.keep.max(1) as usize;
            let r = tokio::task::spawn_blocking(move || {
                let now = time::OffsetDateTime::now_utc().unix_timestamp();
                let dest = dir.join(neil_storage::backup_name(now));
                if !dest.exists() {
                    neil_storage::backup_file(&db, &dest)?;
                }
                neil_storage::rotate(&dir, keep).map(|_| ())
            })
            .await;
            match r {
                Ok(Ok(())) => tracing::info!("database backup written"),
                Ok(Err(e)) => tracing::error!("database backup failed: {e}"),
                Err(e) => tracing::error!("database backup task failed: {e}"),
            }
        }
    });
}

async fn self_update(check: bool) -> Result<ExitCode> {
    use neil_update::Outcome;
    match neil_update::update(env!("CARGO_PKG_VERSION"), check).await? {
        Outcome::UpToDate(v) => println!("neil {v} is up to date"),
        Outcome::Available(v) => println!("neil {v} is available; run `neil update`"),
        Outcome::Updated { from, to } => println!("updated neil {from} -> {to}"),
    }
    Ok(ExitCode::SUCCESS)
}

async fn run_app(paths: &[std::path::PathBuf], profile: Option<&str>) -> Result<ExitCode> {
    // Lock before the database is opened or migrated, so `neil restore` can never swap the
    // file under a starting app.
    let cfg = wire::load_validated(paths).map_err(|es| {
        anyhow!(
            es.iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        )
    })?;
    let _app_lock = neil_storage::AppLock::acquire(&wire::data_dir(&cfg))
        .map_err(|_| anyhow!("Neil is already running (or its data dir is not writable)"))?;
    let w = Arc::new(wire::build_wire(paths, profile)?);
    if neil_update::auto_check_allowed(w.cfg.update.auto, |k| std::env::var(k).ok()) {
        neil_update::spawn_startup_check(env!("CARGO_PKG_VERSION"), wire::data_dir(&w.cfg));
    }
    w.orchestrator.recover().await?;
    let stop = CancellationToken::new();
    spawn_auto_backup(&w, stop.clone());
    #[cfg(feature = "web")]
    tokio::spawn(web::serve(w.clone(), stop.clone()));
    source::spawn_all(&w, stop.clone());
    slack_threads::spawn(&w, profile, stop.clone());
    let orch = tokio::spawn(w.orchestrator.clone().run(stop.clone()));
    // Plugins run on their own threads; the orchestrator only ever try_sends to them.
    #[cfg(feature = "plugins")]
    let plugins = plugin::start(&w, stop.clone());
    let profile_name = wire::resolve_profile(&w.cfg, profile)?;
    #[allow(unused_mut)]
    let mut wf_kinds = neil_workflow::Registry::builtin();
    #[cfg(feature = "plugins")]
    if let Some(h) = &plugins {
        plugin::register_steps(h, &mut wf_kinds);
    }
    let wf = workflows::Live::new(&w, profile_name, wf_kinds)?;
    wf.spawn_scheduler(stop.clone());
    #[cfg(feature = "gui")]
    {
        let (v, b, t, d, y) = (w.clone(), w.clone(), w.clone(), w.clone(), w.clone());
        let n = w.clone();
        neil_ui::gui::launch(neil_ui::gui::GuiHandle {
            cfg: w.cfg.clone(),
            orch: w.orchestrator.clone(),
            bus: w.bus.clone(),
            rt: tokio::runtime::Handle::current(),
            views: Arc::new(move || v.views()),
            build: Arc::new(move |s, f| b.board(s, f)),
            term: Arc::new(move |id, back| t.term(id, back)),
            notices: Arc::new(move || n.notices()),
            tools: Arc::new(tools::lines),
            workflows: {
                let wf = wf.clone();
                Arc::new(move || wf.names())
            },
            run_workflow: {
                let wf = wf.clone();
                Arc::new(move |n: &str| wf.start(n))
            },
            schedules: {
                let wf = wf.clone();
                Arc::new(move || wf.schedules())
            },
            schedule: {
                let wf = wf.clone();
                Arc::new(move |n: &str, op| wf.schedule(n, op))
            },
            wf_log: {
                let wf = wf.clone();
                Arc::new(move || wf.lines())
            },
            detail: Arc::new(move |id| d.detail(id)),
            why: Arc::new(move |id| y.why(id)),
            open: Arc::new(wire::open_in_browser),
            switch_profile: wire::profile_switcher(w.orchestrator.clone()),
            slack: slack_threads::gui_handle(&w, profile),
            anu: Some(anu::gui_handle(w.orchestrator.clone())),
            // The active profile's own data_dir when it has one, else the shared one.
            prefs_dir: Some(wire::prefs_dir(&w.cfg, &w.orchestrator.active_profile())),
            #[cfg(feature = "plugins")]
            plugins: plugin::gui_hooks(plugins.as_ref()),
            #[cfg(not(feature = "plugins"))]
            plugins: Default::default(),
        });
        stop.cancel();
    }
    #[cfg(not(feature = "gui"))]
    {
        eprintln!("neil: built without the `gui` feature; running headless (Ctrl-C to stop)");
        tokio::signal::ctrl_c().await?;
        stop.cancel();
    }
    let _ = orch.await;
    // Stops the plugin workers (each finishes its current call, bounded by its budget).
    #[cfg(feature = "plugins")]
    drop(plugins);
    Ok(ExitCode::SUCCESS)
}
