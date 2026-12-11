#![forbid(unsafe_code)]
mod agents_source;
mod anu;
mod capabilities;
mod check_cmd;
mod cli;
mod cloud_api_source;
mod cloud_doctor;
#[cfg(feature = "app-handle")]
mod cloud_guide;
mod cloud_source;
mod config_cmd;
mod connect;
#[cfg(feature = "app-handle")]
mod demo;
#[cfg(feature = "app-handle")]
mod demo_agents;
#[cfg(feature = "app-handle")]
mod demo_links;
#[cfg(feature = "app-handle")]
mod demo_scheduled;
mod detach;
#[cfg(feature = "app-handle")]
mod detail_hook;
mod doctor;
#[cfg(feature = "app-handle")]
mod feedback_ai;
mod feedback_cmd;
#[cfg(feature = "tui")]
mod home_store;
#[cfg(feature = "app-handle")]
mod hub;
mod init;
mod keyprobe;
mod ledger_cmd;
mod limits_cmd;
#[cfg(feature = "app-handle")]
mod naming;
mod open_cmd;
#[cfg(feature = "app-handle")]
mod organize;
mod plan;
mod plugin;
mod projects_cmd;
mod retention;
mod routines;
#[cfg(feature = "app-handle")]
mod search_corpus;
mod sessions;
#[cfg(feature = "app-handle")]
mod slack_post;
mod source;
mod startup;
mod subscribe;
#[cfg(feature = "app-handle")]
mod summarise;
mod tools;
mod tui_launch;
mod watch_cmds;
mod watch_gap;
#[cfg(feature = "web")]
mod web;
mod wire;
mod workflows;

use anyhow::{Result, anyhow};
use clap::Parser;
use cli::{Cli, Cmd, ConfigCmd, DoctorCmd, FeedbackCmd, NotifyCmd, SecretCmd, ToolsCmd};
use neil_core::{EnvId, RepoSlug, SessionId};
use neil_orchestrator::SpawnRequest;
use neil_storage::SessionStatus;
use std::{process::ExitCode, sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

/// The shared runtime (P3; the orchestrator's loops have their own thread, see
/// [`spawn_orchestrator`]): 2 async workers and at most 8 blocking threads instead of one
/// worker per core and 512 blocking threads. Everything slow runs on the blocking pool or its
/// own thread, so a small pool keeps RSS and thread count low. Several instances on one
/// machine multiply this, which is why it is small.
fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(8)
        .thread_name("neil-rt")
        .enable_all()
        .build()
}

/// The orchestrator's loops on their own thread and current-thread runtime (improve 8.4):
/// their database writes are synchronous and may wait for another process's lock, which
/// must not hold one of the two workers above. Falls back to this runtime when the thread
/// cannot be started. The handle ends when the loops have ended.
fn spawn_orchestrator(
    o: &Arc<neil_orchestrator::Orchestrator>,
    stop: &CancellationToken,
) -> tokio::task::JoinHandle<()> {
    match o.clone().run_isolated(stop.clone()) {
        Ok(done) => tokio::spawn(neil_core::task::boxed(async move {
            let _ = done.await;
        })),
        Err(e) => {
            tracing::warn!("orchestrator thread not started ({e}); using the shared runtime");
            tokio::spawn(o.clone().run(stop.clone()))
        }
    }
}

fn main() -> ExitCode {
    // A claude hook's helper: one datagram and out, before any other start-up step.
    if let Some(code) = cli::hook_event() {
        return code;
    }
    startup::span("exec");
    // A Finder/Dock launch has a minimal PATH: re-exec with the login shell's (unix only).
    neil_core::local::import_login_shell_path();
    startup::span("login-path");
    // SA-33: without an absolute HOME every `~/…` path would resolve against the cwd.
    if cfg!(unix) && !home_is_absolute(std::env::var_os("HOME")) {
        eprintln!("error: HOME is unset or not an absolute path; set it and start Neil again");
        return ExitCode::from(1);
    }
    wire::init_tracing();
    let rt = match runtime() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("error: cannot start the async runtime: {e}");
            return ExitCode::from(1);
        }
    };
    startup::span("runtime");
    match rt.block_on(run(Cli::parse())) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(1)
        }
    }
}

fn home_is_absolute(h: Option<std::ffi::OsString>) -> bool {
    h.is_some_and(|h| std::path::Path::new(&h).is_absolute())
}

fn parse<T: std::str::FromStr>(s: &str) -> Result<T>
where
    T::Err: std::fmt::Display,
{
    s.parse().map_err(|e: T::Err| anyhow!("{s:?}: {e}"))
}

/// The config for a subcommand that acts (D4): defaults plus one hint without a file;
/// exit 2 with every problem when the config is invalid.
macro_rules! cli_cfg {
    ($paths:expr) => {
        match wire::cfg_for_cli($paths) {
            Ok(c) => c,
            Err(code) => return Ok(code),
        }
    };
}

/// Name the instance (flag, else `NEIL_INSTANCE`) before any config is read: the data dir
/// default and the web port default depend on it.
fn init_instance(flag: Option<&str>) -> Result<()> {
    let env = std::env::var(neil_core::config::INSTANCE_ENV).ok();
    let Some(n) = flag
        .or(env.as_deref())
        .map(str::trim)
        .filter(|n| !n.is_empty())
    else {
        return Ok(());
    };
    if !neil_core::config::valid_instance_name(n) {
        return Err(anyhow!(
            "invalid instance name {n:?}: use 1-32 of a-z 0-9 - _ (start with a letter or digit)"
        ));
    }
    neil_core::config::set_instance(n);
    Ok(())
}

/// A data dir moved under `instances/<name>` for a named instance (idempotent).
fn scope_dir(p: std::path::PathBuf) -> std::path::PathBuf {
    match neil_core::config::instance() {
        Some(n) => neil_core::config::instance_dir(&p.to_string_lossy(), n).into(),
        None => p,
    }
}

/// The profile a named instance is pinned to: `--profile`, else the profile called like the
/// instance when the config defines it. `None` for no instance or no such profile (the
/// normal resolution then applies, and is what the instance keeps for its whole life).
fn instance_pin(paths: &[std::path::PathBuf], flag: Option<&str>) -> Option<String> {
    let n = neil_core::config::instance()?;
    if let Some(f) = flag {
        return Some(f.to_string());
    }
    match wire::startup(paths) {
        wire::Startup::Ready(cfg, _) if neil_core::config::profile(&cfg, n).is_some() => {
            Some(n.to_string())
        }
        _ => None,
    }
}

/// Fail early, in the foreground, when this instance (data dir) is already running, so the
/// terminal says so instead of a background copy dying unseen. A try-lock: never waits,
/// never holds.
fn probe_running(dir: &std::path::Path) -> Result<()> {
    drop(lock_data_dir(dir)?);
    Ok(())
}

async fn run(mut cli: Cli) -> Result<ExitCode> {
    // The probe needs no config, instance or data dir.
    if let Some(Cmd::Keyprobe {
        macos_option_as_alt,
    }) = &cli.cmd
    {
        return keyprobe::run(*macos_option_as_alt);
    }
    // `neil open <link>` runs as the instance the link names (or the flag's).
    let instance = match &cli.cmd {
        Some(Cmd::Open { link, .. }) => {
            open_cmd::instance_for(cli.instance.as_deref(), Some(link))?
        }
        _ => cli.instance.clone(),
    };
    init_instance(instance.as_deref())?;
    let paths = wire::config_paths(cli.config.as_deref());
    cli.profile = instance_pin(&paths, cli.profile.as_deref()).or(cli.profile);
    startup::span("config");
    let ui = tui_launch::decide(
        cli.gui || cli.detached_child,
        cli.headless,
        tui_launch::tty(),
        gui_available(),
    );
    if cli.detached_child {
        detach::become_session_leader();
        prefer_gpu_backend();
        startup::span("gpu-backend");
    } else if cli.cmd.is_none() {
        use std::io::IsTerminal;
        let detach = detach::should_detach(
            ui == tui_launch::Ui::Gui,
            gui_available(),
            false,
            cli.foreground,
            std::env::var("NEIL_FOREGROUND").ok().as_deref(),
        );
        if !detach && ui == tui_launch::Ui::Gui {
            prefer_gpu_backend();
            startup::span("gpu-backend");
        }
        let dir = match wire::startup(&paths) {
            wire::Startup::Ready(cfg, _) => wire::data_dir(&cfg),
            wire::Startup::Safe(_) => scope_dir(wire::safe_data_dir(&paths).dir),
        };
        probe_running(&dir)?;
        startup::span("preflight");
        let log = if detach {
            detach::log_file(&dir).display().to_string()
        } else {
            "this terminal".to_string()
        };
        let tty = std::io::stderr().is_terminal();
        let rows = detach::path_rows(detach::config_file(&paths).as_deref(), &log);
        eprint!(
            "neil {} ({})\n{}",
            env!("CARGO_PKG_VERSION"),
            env!("NEIL_BUILD_ID"),
            detach::render_rows(&rows, tty)
        );
        if detach {
            match detach::spawn_background(&dir) {
                Ok(_) => {
                    eprintln!("Started in the background (--foreground to stay attached).");
                    return Ok(ExitCode::SUCCESS);
                }
                Err(e) => eprintln!(
                    "neil: could not start in the background ({e}); staying in the foreground"
                ),
            }
        }
    }
    #[cfg(feature = "gui")]
    if cli.inbox {
        neil_ui::gui::start_in_inbox();
    }
    match cli.cmd {
        Some(Cmd::Config(ConfigCmd::Check { path, file, json })) if json || file.is_some() => {
            Ok(check_cmd::run(path, file, json, &paths))
        }
        Some(Cmd::Config(ConfigCmd::Check { path, .. })) => {
            if let Some(p) = &path
                && !p.exists()
            {
                eprintln!("{}: no such file", p.display());
                return Ok(ExitCode::from(2));
            }
            let paths = path.map(|p| vec![p]).unwrap_or(paths);
            Ok(match wire::startup(&paths) {
                wire::Startup::Ready(_, neil_core::config::Source::Defaults) => {
                    println!("no config file: built-in defaults in effect");
                    ExitCode::SUCCESS
                }
                wire::Startup::Ready(cfg, _) => {
                    neil_core::config::warnings(&cfg)
                        .iter()
                        .for_each(|w| eprintln!("warning: {w}"));
                    println!("ok");
                    ExitCode::SUCCESS
                }
                wire::Startup::Safe(es) => {
                    es.iter().for_each(|e| eprintln!("{e}"));
                    ExitCode::from(2)
                }
            })
        }
        Some(Cmd::Config(ConfigCmd::Explain { key })) => {
            Ok(doctor::explain(key.as_deref(), cli.config.as_deref()))
        }
        Some(Cmd::Config(ConfigCmd::Schema { format })) => Ok(doctor::schema(&format)),
        Some(Cmd::Config(ConfigCmd::Prompt { item, file })) => Ok(doctor::prompt(
            item.as_deref(),
            file.as_deref(),
            cli.config.as_deref(),
        )),
        Some(Cmd::Config(ConfigCmd::Agent { model, request })) => {
            let env = |k: &str| std::env::var_os(k);
            let w = wire::build_wire_cfg(cli_cfg!(&paths), cli.profile.as_deref())?;
            let profile = w.orchestrator.active_profile();
            let req = request.join(" ");
            let plan = neil_ui::configure::plan_agent(
                Some(&req),
                &w.cfg,
                &profile,
                neil_core::config::user_config_path(&env),
                std::env::current_exe().ok().as_deref(),
                model.as_deref(),
            )
            .map_err(|e| anyhow::anyhow!(e))?;
            let id = w.orchestrator.spawn(plan.req).await?;
            println!("{id}");
            eprintln!("Open it in Neil: neil open neil://session/{id}");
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
        Some(Cmd::Config(ConfigCmd::Path)) => Ok(doctor::config_path(cli.config.as_deref())),
        Some(Cmd::Config(
            c @ (ConfigCmd::Set { .. }
            | ConfigCmd::Unset { .. }
            | ConfigCmd::Add { .. }
            | ConfigCmd::Rm { .. }
            | ConfigCmd::Rename { .. }),
        )) => Ok(config_cmd::run(c)),
        Some(Cmd::Doctor {
            json,
            what: Some(DoctorCmd::Cloud { repos, verbose }),
        }) => Ok(cloud_doctor::run_cloud(json, verbose, repos, &paths)),
        Some(Cmd::Doctor { json, what: None }) => Ok(doctor::run(json, &paths)),
        Some(Cmd::Capabilities { json }) => Ok(capabilities::run(json, &paths)),
        Some(Cmd::Feedback {
            sub: Some(FeedbackCmd::Draft { kind, text, agent }),
            ..
        }) => Ok(feedback_cmd::run_draft(
            &kind,
            &text,
            agent.as_deref(),
            &paths,
        )),
        Some(Cmd::Feedback {
            kind,
            title,
            text,
            no_env,
            print,
            sub: None,
        }) => Ok(feedback_cmd::run(
            feedback_cmd::Args {
                kind,
                title,
                text,
                no_env,
                print,
            },
            &paths,
        )),
        Some(Cmd::Connect(a)) => {
            Ok(connect::cli(a, cli.config.as_deref(), cli.profile.as_deref()).await)
        }
        Some(Cmd::Notify(NotifyCmd::Test { kind })) => {
            let cfg = cli_cfg!(&paths);
            notify_test(&cfg, kind.as_deref())
        }
        Some(Cmd::Secret(SecretCmd::Set { name })) => {
            // Secrets are per profile: resolve the profile exactly like the app does, and
            // refuse rather than guess when the config does not load.
            if !neil_core::config::profile::valid_secret_name(&name) {
                return Err(anyhow!(
                    "invalid secret name {name:?} (use [a-z0-9][a-z0-9_-]*, no '/')"
                ));
            }
            // An invalid config leaves the profile unknown: refuse rather than guess.
            let cfg = cli_cfg!(&paths);
            let profile = wire::resolve_profile(&cfg, cli.profile.as_deref())?;
            secret_set(&neil_core::config::profile::secret_account(&profile, &name))
        }
        Some(Cmd::Wf(c)) => {
            let w = wire::build_wire_cfg(cli_cfg!(&paths), cli.profile.as_deref())?;
            let profile = wire::resolve_profile(&w.cfg, cli.profile.as_deref())?;
            workflows::cmd(c, w, profile).await
        }
        Some(Cmd::Anu(a)) => {
            let p = loose_profile(&paths, cli.profile.as_deref())?;
            anu::cli(a, &p).await
        }
        Some(Cmd::Tools(t)) => {
            let file = tools::file_or_default(t.file);
            let profile = || loose_profile(&paths, cli.profile.as_deref());
            match t.cmd {
                ToolsCmd::Add(add) => {
                    println!("{}", tools::register(&file, *add)?);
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
            let w = wire::build_wire_cfg(cli_cfg!(&paths), cli.profile.as_deref())?;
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
            agent,
        }) => {
            let w = wire::build_wire_cfg(cli_cfg!(&paths), cli.profile.as_deref())?;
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
                agent,
                extra_root: None,
                allowed_tools: Vec::new(),
                model: None,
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
        Some(Cmd::Sub(c)) => {
            let w = Arc::new(wire::build_wire_cfg(
                cli_cfg!(&paths),
                cli.profile.as_deref(),
            )?);
            subscribe::cmd(w, c)
                .await
                .map(|()| std::process::ExitCode::SUCCESS)
        }
        Some(Cmd::Ledger(a)) => {
            let w = Arc::new(wire::build_wire_cfg(
                cli_cfg!(&paths),
                cli.profile.as_deref(),
            )?);
            ledger_cmd::run(&w, &a)
        }
        #[cfg(feature = "gui")]
        Some(Cmd::Name { session, dry_run }) => {
            let w = wire::build_wire_cfg(cli_cfg!(&paths), cli.profile.as_deref())?;
            naming::cmd_name(&w, &parse(&session)?, dry_run).await?;
            Ok(ExitCode::SUCCESS)
        }
        #[cfg(feature = "gui")]
        Some(Cmd::Organize {
            dry_run,
            json,
            apply,
        }) => {
            let w = wire::build_wire_cfg(cli_cfg!(&paths), cli.profile.as_deref())?;
            organize::cmd_organize(&w, dry_run, json, apply).await?;
            Ok(ExitCode::SUCCESS)
        }
        #[cfg(feature = "gui")]
        Some(Cmd::Rename { session, title }) => {
            let w = wire::build_wire_cfg(cli_cfg!(&paths), cli.profile.as_deref())?;
            naming::cmd_rename(&w, &parse(&session)?, &title)?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Cmd::Project(c)) => {
            let w = wire::build_wire_cfg(cli_cfg!(&paths), cli.profile.as_deref())?;
            projects_cmd::run_project(&w, c)
        }
        Some(Cmd::Accounts(a)) => {
            let w = wire::build_wire_cfg(cli_cfg!(&paths), cli.profile.as_deref())?;
            projects_cmd::run_accounts(&w, a)
        }
        Some(Cmd::Prompts(c)) => projects_cmd::run_prompts(c),
        Some(Cmd::Plan {
            prompt,
            json,
            yes,
            budget,
        }) => {
            let w = wire::build_wire_cfg(cli_cfg!(&paths), cli.profile.as_deref())?;
            projects_cmd::run_plan(&w, &prompt.join(" "), json, yes, budget).await
        }
        Some(Cmd::Usage { json }) => {
            let w = Arc::new(wire::build_wire_cfg(
                cli_cfg!(&paths),
                cli.profile.as_deref(),
            )?);
            limits_cmd::run(&w, json)
        }
        Some(Cmd::Sessions(c)) => {
            let w = Arc::new(wire::build_wire_cfg(
                cli_cfg!(&paths),
                cli.profile.as_deref(),
            )?);
            sessions::run(w, c).await
        }
        Some(Cmd::Init(a)) => init::run(a, cli.config.as_deref()),
        #[cfg(feature = "app-handle")]
        Some(Cmd::Demo) => demo::run().await,
        Some(Cmd::Update { check }) => self_update(check).await,
        Some(Cmd::Plugin(c)) => {
            cli_cfg!(&paths);
            plugin::cli(&paths, c)
        }
        Some(Cmd::Open { link, no_start }) => {
            let cfg = cli_cfg!(&paths);
            open_cmd::run(
                &link,
                &wire::data_dir(&cfg),
                cli.config.as_deref(),
                cli.profile.as_deref(),
                neil_core::config::instance(),
                !no_start,
            )
        }
        Some(Cmd::Backup { out }) => backup_cmd(&cli_cfg!(&paths), out),
        Some(Cmd::Restore { path }) => restore_cmd(&cli_cfg!(&paths), &path),
        Some(Cmd::Keyprobe { .. }) => unreachable!("handled before the config loads"),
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
fn notify_test(cfg: &neil_core::config::Config, kind: Option<&str>) -> Result<ExitCode> {
    use neil_bridge::{Notifier, NotifyKind, NotifyOutcome, NotifyRequest};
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
    let ctx = neil_bridge::NotifyCtx::live(&n.cfg());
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

fn backup_cmd(
    cfg: &neil_core::config::Config,
    out: Option<std::path::PathBuf>,
) -> Result<ExitCode> {
    let db = wire::data_dir(cfg).join("neil.db");
    if !db.exists() {
        return Err(anyhow!("no database at {}", db.display()));
    }
    let out = out.unwrap_or_else(|| {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        backup_dir(cfg).join(neil_storage::backup_name(now))
    });
    neil_storage::backup_file(&db, &out)?;
    println!("{}", out.display());
    Ok(ExitCode::SUCCESS)
}

fn restore_cmd(cfg: &neil_core::config::Config, backup: &std::path::Path) -> Result<ExitCode> {
    let dir = wire::data_dir(cfg);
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
    tokio::spawn(neil_core::task::boxed(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(b.interval_secs));
        tick.tick().await;
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tick.tick() => {}
            }
            let (db, dir) = (db.clone(), dir.clone());
            let keep = b.keep.max(1) as usize;
            let r = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
                let now = time::OffsetDateTime::now_utc().unix_timestamp();
                let dest = dir.join(neil_storage::backup_name(now));
                if !dest.exists() {
                    neil_storage::backup_file(&db, &dest)?;
                }
                neil_storage::rotate(&dir, keep).map(|_| ())
            }))
            .await;
            match r {
                Ok(Ok(())) => tracing::info!("database backup written"),
                Ok(Err(e)) => tracing::error!("database backup failed: {e}"),
                Err(e) => tracing::error!("database backup task failed: {e}"),
            }
        }
    }));
}

async fn self_update(check: bool) -> Result<ExitCode> {
    use neil_update::{Outcome, progress::Reporter};
    use std::io::IsTerminal;
    let err = std::io::stderr();
    let tty = err.is_terminal();
    let mut rep = Reporter::new(err, tty);
    let res =
        neil_update::update_with(env!("CARGO_PKG_VERSION"), check, &mut |e| rep.event(&e)).await;
    rep.finish();
    match res {
        Ok(Outcome::UpToDate(v)) => println!("Already up to date (neil {v})."),
        Ok(Outcome::Available(v)) => println!("neil {v} is available; run `neil update`"),
        Ok(Outcome::Updated { from, to }) => println!("Done: updated neil {from} -> {to}."),
        Err(e) => {
            let mut msg = e.to_string();
            let mut src = std::error::Error::source(&e);
            while let Some(c) = src {
                msg.push_str(&format!(": {c}"));
                src = c.source();
            }
            return Err(anyhow!("update failed while {}: {msg}", rep.step()));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Lock the data dir before the database is opened or migrated, so `neil restore` can
/// never swap the file under a starting app. "Cannot write" and "already running" are
/// told apart (§9).
fn lock_data_dir(dir: &std::path::Path) -> Result<neil_storage::AppLock> {
    neil_storage::private_data_dir(dir)
        .map_err(|e| anyhow!("cannot write {}: {e}", dir.display()))?;
    let lock = dir.join("neil.lock");
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&lock)
        .map_err(|e| anyhow!("cannot write {}: {e}", lock.display()))?;
    neil_storage::AppLock::acquire(dir).map_err(|_| match neil_core::config::instance() {
        Some(n) => anyhow!(
            "Neil instance {n:?} is already running (data dir {} is in use): use its window, or start another instance with a different --instance name",
            dir.display()
        ),
        None => anyhow!(
            "Neil is already running (data dir {} is in use); to run several at once give each its own name: neil --instance NAME",
            dir.display()
        ),
    })
}

/// How a safe-mode run ended.
#[cfg_attr(feature = "gui", allow(dead_code))]
enum SafeEnd {
    /// Ctrl-C or the window closed.
    Quit,
    /// The config is valid now: start again on it.
    Fixed,
}

/// Watch the parent directories of the config files; every event pokes `poke`. `None` when
/// the watcher cannot start (the slow poll then covers it).
fn start_config_watcher(
    paths: &[std::path::PathBuf],
    poke: tokio::sync::mpsc::UnboundedSender<()>,
) -> Option<notify::RecommendedWatcher> {
    use notify::Watcher;
    let mut w = notify::recommended_watcher(move |_ev: notify::Result<notify::Event>| {
        let _ = poke.send(());
    })
    .ok()?;
    let mut dirs: Vec<&std::path::Path> = paths.iter().filter_map(|p| p.parent()).collect();
    dirs.sort();
    dirs.dedup();
    let mut any = false;
    for d in dirs {
        any |= w.watch(d, notify::RecursiveMode::NonRecursive).is_ok();
    }
    any.then_some(w)
}

/// Watch what the board is read from outside the bus (P5): the data directory (the database
/// and its WAL, written by this or another `neil` process, and deep links), the tool
/// registry and the workflow folders. A change pings `activity::data_changed` once the
/// writes settle (50 ms), and the window re-reads its board then instead of every second.
/// Only file metadata events are seen; nothing is read here. When no watch starts the
/// window keeps its 1 Hz read (`activity::data_watch` stays false); logged once.
#[cfg(feature = "gui")]
fn spawn_data_watch(w: &Arc<wire::Wire>, data: std::path::PathBuf, stop: CancellationToken) {
    let mut dirs = vec![
        data.clone(),
        neil_core::deeplink::inbox_dir(&data),
        wire::prefs_dir(&w.cfg, &w.orchestrator.active_profile()),
    ];
    dirs.extend(
        neil_tools::Registry::default_path()
            .parent()
            .map(std::path::Path::to_path_buf),
    );
    dirs.extend(neil_workflow::user_dirs());
    if !start_data_watch(dirs, &data, stop) {
        eprintln!("neil: data folder not watched; the window re-reads its board every second");
    }
}

/// [`spawn_data_watch`] for given folders; `false` when `data` could not be watched.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
fn start_data_watch(
    mut dirs: Vec<std::path::PathBuf>,
    data: &std::path::Path,
    stop: CancellationToken,
) -> bool {
    use notify::{EventKind, RecursiveMode, Watcher};
    dirs.sort();
    dirs.dedup();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let watcher = notify::recommended_watcher(move |ev: notify::Result<notify::Event>| {
        // Writes only: SQLite reads (and opens) must not wake the board read that does them.
        if let Ok(e) = ev
            && matches!(
                e.kind,
                EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
            )
        {
            let _ = tx.send(());
        }
    });
    let Ok(mut watcher) = watcher else {
        return false;
    };
    let mut data_ok = false;
    for d in &dirs {
        let ok = watcher.watch(d, RecursiveMode::NonRecursive).is_ok();
        data_ok |= ok && d == data;
    }
    // The data directory is the one that matters (the database); without it, poll.
    if !data_ok {
        return false;
    }
    neil_core::activity::set_data_watch(true);
    tokio::spawn(neil_core::task::boxed(async move {
        let _watcher = watcher; // dropped with the task
        // Leading edge: the first write after a quiet spell wakes the board at once; a
        // storm (one commit is several writes) wakes it at most every `MIN_GAP`.
        let mut gap = watch_gap::Gap::new(watch_gap::MIN_GAP);
        loop {
            tokio::select! {
                _ = stop.cancelled() => break,
                e = rx.recv() => {
                    if e.is_none() {
                        break;
                    }
                    let wait = gap.wait(std::time::Instant::now());
                    if !wait.is_zero() {
                        tokio::time::sleep(wait).await;
                    }
                    while rx.try_recv().is_ok() {}
                    gap.fired(std::time::Instant::now());
                    neil_core::activity::data_changed();
                }
            }
        }
        neil_core::activity::set_data_watch(false);
    }));
    true
}

/// Watch the config layers (D12): file events, with a slow poll as fallback; each change
/// updates `status` and is handed to the caller.
fn spawn_config_watch(
    paths: &[std::path::PathBuf],
    current: wire::Startup,
    status: tokio::sync::watch::Sender<wire::StartupStatus>,
    stop: CancellationToken,
) -> tokio::sync::mpsc::UnboundedReceiver<wire::Change> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut watch = wire::ConfigWatch::new(paths, current);
    let paths = paths.to_vec();
    // File events wake the loop (the parent directories are watched, so a file that does not
    // exist yet or is replaced atomically is still seen); the slow poll is the fallback for a
    // watcher that did not start or misses events (network file systems).
    let (ev_tx, mut ev_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let watcher = start_config_watcher(&paths, ev_tx);
    tokio::spawn(neil_core::task::boxed(async move {
        let _watcher = watcher; // dropped with the task
        // The first pass polls at once: an edit made before the watcher started has no event.
        let mut first = true;
        loop {
            tokio::select! {
                () = std::future::ready(()), if std::mem::take(&mut first) => {}
                _ = stop.cancelled() => return,
                e = ev_rx.recv(), if _watcher.is_some() => {
                    if e.is_none() {
                        return;
                    }
                    // Debounce: one save is often several events.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    while ev_rx.try_recv().is_ok() {}
                }
                // No watcher (a directory missing at start): poll every 5 s instead.
                () = neil_core::activity::sleep(Duration::from_secs(if _watcher.is_some() { 30 } else { 5 })) => {}
            }
            // A few small file reads: fine on the runtime thread.
            let Some(c) = watch.poll() else {
                continue;
            };
            let note = wire::local_note(&paths);
            status.send_modify(|s| {
                s.apply(&c);
                s.local_note = note;
            });
            // The window re-reads its config status and board on it (no 1 Hz poll).
            neil_core::activity::data_changed();
            if tx.send(c).is_err() {
                return;
            }
        }
    }));
    rx
}

fn print_problems(problems: &[neil_core::Located]) {
    problems.iter().for_each(|p| eprintln!("{p}"));
}

/// Never fails on config (D1, D3): no file runs on defaults with one hint, a broken file
/// runs in safe mode until it is fixed.
async fn run_app(paths: &[std::path::PathBuf], profile: Option<&str>) -> Result<ExitCode> {
    // One Ctrl-C listener for the whole run: once tokio handles SIGINT, a signal that
    // arrives between two listeners (safe mode ending, the app re-wiring) would be lost.
    let quit = CancellationToken::new();
    {
        let quit = quit.clone();
        tokio::spawn(neil_core::task::boxed(async move {
            let _ = tokio::signal::ctrl_c().await;
            quit.cancel();
        }));
    }
    loop {
        match wire::startup(paths) {
            wire::Startup::Ready(cfg, source) => {
                if source == neil_core::config::Source::Defaults {
                    eprintln!("{}", wire::NO_CONFIG_HINT);
                }
                for w in neil_core::config::warnings(&cfg) {
                    eprintln!("neil: warning: {w}");
                }
                return run_ready(paths, cfg, source, profile, quit).await;
            }
            wire::Startup::Safe(problems) => match run_safe(paths, problems, &quit).await? {
                SafeEnd::Quit => return Ok(ExitCode::SUCCESS),
                SafeEnd::Fixed => {
                    eprintln!("neil: config ok, leaving safe mode");
                    continue;
                }
            },
        }
    }
}

/// Safe mode (D3): existing sessions can be viewed, answered and stopped; spawning,
/// workflows, schedules, bridges, web, plugins, sources and backups stay off.
async fn run_safe(
    paths: &[std::path::PathBuf],
    problems: Vec<neil_core::Located>,
    #[allow(unused_variables)] quit: &CancellationToken,
) -> Result<SafeEnd> {
    let mut dd = wire::safe_data_dir(paths);
    dd.dir = scope_dir(dd.dir);
    print_problems(&problems);
    eprintln!(
        "neil: safe mode: the config is invalid, so new sessions, workflows, bridges, web and plugins are off. Fix the file (it is watched) or run: neil config check"
    );
    if let Some(n) = &dd.note {
        eprintln!("neil: {n}");
    }
    let app_lock = lock_data_dir(&dd.dir)?;
    let w = Arc::new(wire::build_safe_wire(
        &dd.dir,
        wire::safe_reason(&problems),
    )?);
    // Safe mode starts nothing, but still attaches to sessions kept by an earlier run.
    w.orchestrator
        .enable_keep(&dd.dir, std::env::current_exe().ok());
    w.orchestrator.recover().await?;
    let stop = CancellationToken::new();
    let current = wire::Startup::Safe(problems.clone());
    let (status_tx, status_rx) = tokio::sync::watch::channel(
        wire::StartupStatus::safe(problems, dd.note).with_db_note(w.db_note.clone()),
    );
    let mut changes = spawn_config_watch(paths, current, status_tx, stop.clone());
    let orch = spawn_orchestrator(&w.orchestrator, &stop);
    // In a terminal the TUI runs in safe mode: banner, every problem, setup to fix them.
    #[cfg(feature = "tui")]
    if tui_launch::ui() == tui_launch::Ui::Tui {
        let wf = workflows::Live::new(
            &w,
            w.orchestrator.active_profile(),
            neil_workflow::Registry::builtin(),
        )?;
        let h = neil_ui::handle::AppHandle {
            setup: Some(setup_hooks(&w, status_rx, paths)),
            ..app_handle(&w, wf, Default::default())
        };
        let log = detach::log_file(&dd.dir);
        let end = run_safe_tui(h, &log, changes, quit).await;
        stop.cancel();
        let _ = orch.await;
        drop(app_lock);
        return end;
    }
    #[cfg(feature = "gui")]
    let end = if tui_launch::ui() != tui_launch::Ui::Gui {
        headless_safe(quit, &mut changes, status_rx).await
    } else {
        // On a fix the safe wiring stops and the full app starts; the open window swaps to
        // it (AC5, no restart). Changes are reported on stderr meanwhile.
        let full = Arc::new(tokio::sync::Mutex::new(None::<Ready>));
        tokio::spawn(rewire_on_fix(
            changes,
            (stop.clone(), orch, app_lock),
            paths.to_vec(),
            full.clone(),
        ));
        let wf = workflows::Live::new(
            &w,
            w.orchestrator.active_profile(),
            neil_workflow::Registry::builtin(),
        )?;
        launch_gui(&w, wf, None, Default::default(), status_rx, paths);
        stop.cancel();
        if let Some(r) = full.lock().await.take() {
            r.shutdown().await;
        }
        return Ok(SafeEnd::Quit);
    };
    #[cfg(not(feature = "gui"))]
    let end = headless_safe(quit, &mut changes, status_rx).await;
    stop.cancel();
    let _ = orch.await;
    drop(app_lock);
    Ok(end)
}

/// Safe mode in the terminal UI: it runs until the user quits, or until the config watch sees
/// a valid file; then the TUI is stopped and the full app starts (the caller loops).
#[cfg(feature = "tui")]
async fn run_safe_tui(
    h: neil_ui::handle::AppHandle,
    log: &std::path::Path,
    mut changes: tokio::sync::mpsc::UnboundedReceiver<wire::Change>,
    quit: &CancellationToken,
) -> Result<SafeEnd> {
    let tui_quit = CancellationToken::new();
    let watcher = {
        let (tq, quit) = (tui_quit.clone(), quit.clone());
        tokio::spawn(neil_core::task::boxed(async move {
            loop {
                tokio::select! {
                    () = quit.cancelled() => {
                        tq.cancel();
                        break false;
                    }
                    c = changes.recv() => match c {
                        Some(wire::Change::LeaveSafe(..)) => {
                            tq.cancel();
                            break true;
                        }
                        Some(c) => report_change(&c),
                        None => break false,
                    }
                }
            }
        }))
    };
    let r = tui_launch::run(h, None, log, tui_quit).await;
    let fixed = if watcher.is_finished() {
        watcher.await.unwrap_or(false)
    } else {
        watcher.abort();
        false
    };
    r?;
    Ok(if fixed { SafeEnd::Fixed } else { SafeEnd::Quit })
}

/// Safe mode in an open window: wait for the config to become valid, stop the safe wiring
/// (releasing its data-dir lock), start the full app and swap the window over to it.
#[cfg(feature = "gui")]
async fn rewire_on_fix(
    mut changes: tokio::sync::mpsc::UnboundedReceiver<wire::Change>,
    safe: (
        CancellationToken,
        tokio::task::JoinHandle<()>,
        neil_storage::AppLock,
    ),
    paths: Vec<std::path::PathBuf>,
    full: Arc<tokio::sync::Mutex<Option<Ready>>>,
) {
    let (cfg, source) = loop {
        match changes.recv().await {
            Some(wire::Change::LeaveSafe(cfg, source)) => break (cfg, source),
            Some(c) => report_change(&c),
            None => return,
        }
    };
    let (stop, orch, lock) = safe;
    stop.cancel();
    let _ = orch.await;
    drop(lock);
    match start_ready(&paths, cfg, source, None).await {
        Ok(r) => {
            eprintln!("neil: config ok, leaving safe mode");
            neil_ui::gui::set_hub(wire::start_hub(&r.w).hooks());
            neil_ui::gui::reload(gui_handle(
                &r.w,
                r.wf.clone(),
                None,
                r.plugin_hooks(),
                r.status_rx.clone(),
                &paths,
            ));
            *full.lock().await = Some(r);
        }
        Err(e) => eprintln!("neil: config ok, but the app could not start ({e:#}); restart Neil"),
    }
}

/// Whether a window can be opened. On Linux and the BSDs a display server must be
/// reachable; without one the GUI build runs headless instead of failing.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
/// The process about to open the window starts only the GPU backend it will use
/// (docs/design/gui-memory.md): with a hardware Vulkan adapter, re-exec with
/// `WGPU_BACKEND=vulkan` so wgpu skips the GL driver (about 20 MB RSS; the answer is cached in
/// `~/.cache/neil/gpu-backend`, so only the first start probes). Setting the variable
/// in-process needs `unsafe`; the re-exec mirrors the login-PATH one. Returns when it does not
/// re-exec (no window, the user chose a backend, no hardware Vulkan, or exec failed).
#[cfg(all(feature = "gui", unix))]
fn prefer_gpu_backend() {
    use std::os::unix::process::CommandExt;
    if !gui_available() {
        return;
    }
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".cache")))
        .map(|d| d.join("neil").join("gpu-backend"));
    let Some(backend) = neil_ui::gui::gpu::preferred_backend(cache.as_deref()) else {
        return;
    };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut args = std::env::args_os();
    let arg0 = args.next().unwrap_or_else(|| exe.clone().into_os_string());
    let e = std::process::Command::new(&exe)
        .arg0(arg0)
        .args(args)
        .env(neil_ui::gui::gpu::BACKEND_ENV, backend)
        .exec();
    tracing::debug!("gpu backend: re-exec failed ({e}); keeping the default backends");
}

#[cfg(not(all(feature = "gui", unix)))]
fn prefer_gpu_backend() {}

fn gui_available() -> bool {
    if cfg!(any(target_os = "macos", windows)) {
        return true;
    }
    ["DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
        .iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
}

/// Safe mode without a window: report config changes until fixed or Ctrl-C.
async fn headless_safe(
    quit: &CancellationToken,
    changes: &mut tokio::sync::mpsc::UnboundedReceiver<wire::Change>,
    status_rx: tokio::sync::watch::Receiver<wire::StartupStatus>,
) -> SafeEnd {
    drop(status_rx);
    loop {
        tokio::select! {
            _ = quit.cancelled() => break SafeEnd::Quit,
            c = changes.recv() => match c {
                Some(wire::Change::LeaveSafe(..)) => break SafeEnd::Fixed,
                Some(c) => report_change(&c),
                None => break SafeEnd::Quit,
            }
        }
    }
}

/// One stderr line per config change seen by the watch.
fn report_change(c: &wire::Change) {
    match c {
        wire::Change::LeaveSafe(..) => eprintln!("neil: config ok, leaving safe mode"),
        wire::Change::SafeChanged(p) => {
            print_problems(p);
            eprintln!("neil: still in safe mode");
        }
        wire::Change::Applied(_) => eprintln!("neil: config applied"),
        wire::Change::RestartNeeded(s) => {
            eprintln!(
                "neil: config changed ({}); restart Neil to apply it",
                s.join(", ")
            )
        }
        wire::Change::BecameInvalid(p) => {
            print_problems(p);
            eprintln!("neil: the config is invalid now; the running settings stay in effect");
        }
        wire::Change::InEffect => eprintln!("neil: config matches the running settings again"),
    }
}

/// The full app on a valid config: data-dir lock, wire, services and the config watch.
/// Everything runs until [`Ready::shutdown`].
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
struct Ready {
    _lock: neil_storage::AppLock,
    w: Arc<wire::Wire>,
    wf: Arc<workflows::Live>,
    stop: CancellationToken,
    orch: tokio::task::JoinHandle<()>,
    #[cfg(feature = "plugins")]
    plugins: Option<Arc<neil_plugin::host::PluginHost>>,
    status_rx: tokio::sync::watch::Receiver<wire::StartupStatus>,
}

impl Ready {
    /// Palette commands of the loaded plugins.
    #[cfg(feature = "app-handle")]
    fn plugin_hooks(&self) -> neil_ui::handle::PluginHooks {
        #[cfg(feature = "plugins")]
        return plugin::gui_hooks(self.plugins.as_ref());
        #[cfg(not(feature = "plugins"))]
        Default::default()
    }

    async fn shutdown(self) {
        // Manual shells die with the app (session terminals, decision D3).
        #[cfg(feature = "gui")]
        neil_ui::gui::stop_every_shell();
        self.stop.cancel();
        let _ = self.orch.await;
        // Stops the plugin workers (each finishes its current call, bounded by its budget).
        #[cfg(feature = "plugins")]
        drop(self.plugins);
    }
}

/// Lock, wire and start everything a valid config asks for (also used when safe mode ends
/// in an open window).
async fn start_ready(
    paths: &[std::path::PathBuf],
    cfg: neil_core::config::Config,
    source: neil_core::config::Source,
    profile: Option<&str>,
) -> Result<Ready> {
    startup::span("config-load");
    let lock = lock_data_dir(&wire::data_dir(&cfg))?;
    let w = Arc::new(wire::build_app_wire(cfg.clone(), profile)?);
    startup::span("wire");
    // Detection layers: the claude version probe, and claude hooks as wake hints (only
    // here, in the process that holds the data dir's lock).
    w.orchestrator.enable_version_probe();
    if let Ok(exe) = std::env::current_exe() {
        w.orchestrator
            .enable_hooks(&wire::data_dir(&w.cfg), exe.clone());
        // Kept sessions (`global.keep_sessions`): recover attaches to their holders.
        w.orchestrator
            .enable_keep(&wire::data_dir(&w.cfg), Some(exe));
    }
    let stop = CancellationToken::new();
    spawn_recover(&w, stop.clone());
    // A damaged database was moved aside: the window shows it as safe mode (improve 8.2).
    let mut status = wire::StartupStatus::ready(source).with_db_note(w.db_note.clone());
    status.local_note = wire::local_note(paths);
    let (status_tx, status_rx) = tokio::sync::watch::channel(status);
    let changes = spawn_config_watch(
        paths,
        wire::Startup::Ready(cfg, source),
        status_tx,
        stop.clone(),
    );
    spawn_auto_backup(&w, stop.clone());
    retention::spawn(&w, stop.clone());
    #[cfg(feature = "gui")]
    spawn_data_watch(&w, wire::data_dir(&w.cfg), stop.clone());
    startup::span("watchers");
    let orch = spawn_orchestrator(&w.orchestrator, &stop);
    // Plugins run on their own threads; the orchestrator only ever try_sends to them.
    #[cfg(feature = "plugins")]
    let plugins = plugin::start(&w, stop.clone());
    startup::span("plugins");
    let profile_name = wire::resolve_profile(&w.cfg, profile)?;
    #[allow(unused_mut)]
    let mut wf_kinds = neil_workflow::Registry::builtin();
    #[cfg(feature = "plugins")]
    if let Some(h) = &plugins {
        plugin::register_steps(h, &mut wf_kinds);
    }
    let wf = workflows::Live::new(&w, profile_name, wf_kinds)?;
    startup::span("workflows");
    spawn_deferred(&w, &wf, stop.clone());
    let r = Ready {
        _lock: lock,
        w,
        wf,
        stop,
        orch,
        #[cfg(feature = "plugins")]
        plugins,
        status_rx,
    };
    // Hot changes apply in place; the open window (if any) gets a handle on the new config
    // and keeps its state.
    #[cfg(feature = "gui")]
    let window = (tui_launch::ui() == tui_launch::Ui::Gui).then(|| {
        let (w, wf, hooks, st) = (
            r.w.clone(),
            r.wf.clone(),
            r.plugin_hooks(),
            r.status_rx.clone(),
        );
        let (profile, paths) = (profile.map(str::to_string), paths.to_vec());
        Box::new(move || {
            gui_handle(
                &w,
                wf.clone(),
                profile.as_deref(),
                hooks.clone(),
                st.clone(),
                &paths,
            )
        }) as Box<dyn Fn() -> neil_ui::handle::AppHandle + Send>
    });
    let w = r.w.clone();
    tokio::spawn(neil_core::task::boxed(async move {
        let mut changes = changes;
        while let Some(c) = changes.recv().await {
            let wire::Change::Applied(cfg) = c else {
                report_change(&c);
                continue;
            };
            if let Err(e) = w.apply(cfg) {
                eprintln!("neil: config changed but not applied ({e:#}); restart Neil");
                continue;
            }
            eprintln!("neil: config applied");
            #[cfg(feature = "gui")]
            if let Some(h) = &window {
                neil_ui::gui::apply_config(h());
            }
        }
    }));
    Ok(r)
}

/// What the first frame does not need (PLAN 6.2) starts after it: the update check, the
/// web surface, sources, subscriptions, the workflow scheduler and the login
/// `PATH` refresh. Without a window it starts at once.
fn spawn_deferred(w: &Arc<wire::Wire>, wf: &Arc<workflows::Live>, stop: CancellationToken) {
    if tui_launch::ui() != tui_launch::Ui::Gui {
        startup::first_read();
    }
    let (w, wf) = (w.clone(), wf.clone());
    tokio::spawn(neil_core::task::boxed(async move {
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = startup::after_first_frame() => {}
        }
        if neil_update::auto_check_allowed(w.cfg.update.auto, |k| std::env::var(k).ok()) {
            neil_update::spawn_startup_check(env!("CARGO_PKG_VERSION"), wire::data_dir(&w.cfg));
        }
        #[cfg(feature = "web")]
        {
            let (w, stop) = (w.clone(), stop.clone());
            tokio::spawn(neil_core::task::boxed(async move {
                if let Err(e) = web::serve(w, stop).await {
                    eprintln!("neil: web surface stopped: {e:#}");
                }
            }));
        }
        source::spawn_all(&w, stop.clone());
        subscribe::spawn_all(&w, stop.clone());
        watch_cmds::spawn_watch_cmds(&w, stop.clone());
        wf.spawn_scheduler(stop);
        // PATH from the cache this start (6.4): ask the login shell later, for the next one.
        neil_core::local::spawn_login_path_refresh(Duration::from_secs(10));
        startup::span("deferred");
    }));
}

/// Start-up recovery off the frame path (PLAN 6.3): spawns wait on the orchestrator's gate
/// until it is done. A failed pass is retried (the gate stays shut meanwhile); then the
/// resume line is printed.
fn spawn_recover(w: &Arc<wire::Wire>, stop: CancellationToken) {
    w.orchestrator.hold_spawns_until_recovered();
    let w = w.clone();
    tokio::spawn(neil_core::task::boxed(async move {
        let mut wait = Duration::from_secs(1);
        while let Err(e) = w.orchestrator.recover().await {
            eprintln!("neil: start-up check failed ({e}); new sessions wait, trying again");
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tokio::time::sleep(wait) => {}
            }
            wait = (wait * 2).min(Duration::from_secs(30));
        }
        startup::span("recover");
        sessions::announce(&w);
    }));
}

async fn run_ready(
    paths: &[std::path::PathBuf],
    cfg: neil_core::config::Config,
    source: neil_core::config::Source,
    profile: Option<&str>,
    #[allow(unused_variables)] quit: CancellationToken,
) -> Result<ExitCode> {
    let r = start_ready(paths, cfg, source, profile).await?;
    #[cfg(feature = "tui")]
    if tui_launch::ui() == tui_launch::Ui::Tui {
        let mut h = app_handle(&r.w, r.wf.clone(), r.plugin_hooks());
        h.hub = Some(Arc::new(wire::start_hub(&r.w).hooks()));
        h.integrations = Some(integration_hooks(profile, paths, r.w.orchestrator.clone()));
        h.setup = Some(setup_hooks(&r.w, r.status_rx.clone(), paths));
        let log = detach::log_file(&wire::data_dir(&r.w.cfg));
        let store: Arc<dyn neil_tui::views::home::store::Store> =
            Arc::new(home_store::DesktopStore::new(r.w.clone()));
        let end = tui_launch::run(h, Some(store), &log, quit).await;
        r.shutdown().await;
        return end.map(|()| ExitCode::SUCCESS);
    }
    #[cfg(feature = "gui")]
    if tui_launch::ui() != tui_launch::Ui::Gui {
        eprintln!("neil: no display found; running headless (Ctrl-C to stop)");
        quit.cancelled().await;
    } else {
        launch_gui(
            &r.w,
            r.wf.clone(),
            profile,
            r.plugin_hooks(),
            r.status_rx.clone(),
            paths,
        );
    }
    #[cfg(not(feature = "gui"))]
    {
        eprintln!("neil: built without the `gui` feature; running headless (Ctrl-C to stop)");
        quit.cancelled().await;
    }
    r.shutdown().await;
    Ok(ExitCode::SUCCESS)
}

/// Open the window (blocks until it closes). `status` is the startup outcome kept current
/// by the config watch; T12 puts it on the handle for the safe-mode and setup screens.
#[cfg(feature = "gui")]
fn launch_gui(
    w: &Arc<wire::Wire>,
    wf: Arc<workflows::Live>,
    profile: Option<&str>,
    plugins: neil_ui::handle::PluginHooks,
    status: tokio::sync::watch::Receiver<wire::StartupStatus>,
    paths: &[std::path::PathBuf],
) {
    neil_ui::gui::set_hub(wire::start_hub(w).hooks());
    // Enterprise track B1: the local sessions of `claude agents --json`, off the UI thread.
    agents_source::spawn(
        &tokio::runtime::Handle::current(),
        w.db.clone(),
        "claude".into(),
    );
    let h = gui_handle(w, wf, profile, plugins, status, paths);
    startup::span("hub");
    neil_ui::gui::launch(h);
}

/// Everything the window draws from, for one wiring (safe or full): the shared handle plus
/// the hooks whose code is still GUI-only (setup, integrations).
#[cfg(feature = "gui")]
fn gui_handle(
    w: &Arc<wire::Wire>,
    wf: Arc<workflows::Live>,
    profile: Option<&str>,
    plugins: neil_ui::handle::PluginHooks,
    status: tokio::sync::watch::Receiver<wire::StartupStatus>,
    paths: &[std::path::PathBuf],
) -> neil_ui::handle::AppHandle {
    neil_ui::handle::AppHandle {
        setup: Some(setup_hooks(w, status, paths)),
        integrations: Some(integration_hooks(profile, paths, w.orchestrator.clone())),
        ..app_handle(w, wf, plugins)
    }
}

/// The handle every front end draws from, for one wiring (safe or full). `setup` and
/// `integrations` are still GUI-only and `None` here.
#[cfg(feature = "app-handle")]
fn app_handle(
    w: &Arc<wire::Wire>,
    wf: Arc<workflows::Live>,
    plugins: neil_ui::handle::PluginHooks,
) -> neil_ui::handle::AppHandle {
    let (v, b, t, d, y) = (w.clone(), w.clone(), w.clone(), w.clone(), w.clone());
    let n = w.clone();
    let subs = Arc::new(w.cfg.subscription.clone());
    // The config in effect: hot sections may have changed since wiring (`Wire::apply`).
    let cfg = w.orchestrator.cfg();
    neil_ui::handle::AppHandle {
        cfg: cfg.clone(),
        orch: w.orchestrator.clone(),
        bus: w.bus.clone(),
        rt: tokio::runtime::Handle::current(),
        views: Arc::new({
            let v = v.clone();
            move || v.views()
        }),
        scope_hidden: Arc::new({
            let s = w.clone();
            move || s.scope_hidden()
        }),
        build: Arc::new(move |s, f| b.board(s, f)),
        term: Arc::new(move |id, back| t.term(id, back)),
        // The last thing the window reads for a frame: the first call opens the gate for
        // the deferred start work (PLAN 6.2).
        notices: Arc::new(move || {
            let v = n.notices();
            startup::first_read();
            v
        }),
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
        subs: {
            let (w, s) = (w.clone(), subs.clone());
            Arc::new(move || subscribe::lines(&w.db, &s))
        },
        sub_pause: {
            let (w, s) = (w.clone(), subs.clone());
            Arc::new(move |id: &str, p| subscribe::set_paused(&w.db, &s, id, p))
        },
        wf_log: {
            let wf = wf.clone();
            Arc::new(move || wf.lines())
        },
        detail: Arc::new(move |id| d.detail(id)),
        events: {
            let e = w.clone();
            Arc::new(move |ids: &[neil_core::SessionId]| e.events(ids))
        },
        why: Arc::new(move |id| y.why(id)),
        open: {
            let o = w.orchestrator.clone();
            Arc::new(move |l: &neil_ui::BrowserLink, p: Option<&str>| {
                wire::open_in_browser(&o, l, p)
            })
        },
        switch_profile: match neil_core::config::instance() {
            // D6: a named instance pins one profile; switching is refused with a reason.
            Some(n) => {
                let (n, p) = (n.to_string(), w.orchestrator.active_profile());
                Arc::new(move |_: &str| {
                    Err(format!(
                        "instance {n:?} is pinned to profile {p:?}; start another instance for a different profile"
                    ))
                })
            }
            None => wire::profile_switcher(w.orchestrator.clone()),
        },
        anu: Some(anu::gui_handle(w.orchestrator.clone())),
        // The active profile's own data_dir when it has one, else the shared one.
        prefs_dir: Some(wire::prefs_dir(&cfg, &w.orchestrator.active_profile())),
        stage_seed: None,
        find_repos: Some(repo_finder(&cfg, &w.orchestrator.active_profile())),
        plugins,
        // Still GUI-only (other TUI lanes ungate them): `gui_handle` sets them.
        setup: None,
        integrations: None,
        feedback: Some(feedback_ai::gui_hooks(w)),
        cloud_guide: Some(cloud_guide::live_hooks(
            w.runner.clone(),
            cfg.clone(),
            tokio::runtime::Handle::current(),
        )),
        organize: Some(organize::gui_hooks(w)),
        slack: Some(slack_post::gui_hooks(w)),
        hub: None,
    }
}

/// The integrations hub on the real machine (`connect::Hooks::live`): it writes the same file
/// setup writes, through `onboard::write`; secrets go to the keychain only.
#[cfg(feature = "app-handle")]
fn integration_hooks(
    profile: Option<&str>,
    paths: &[std::path::PathBuf],
    o: Arc<neil_orchestrator::Orchestrator>,
) -> neil_ui::handle::IntegrationsHooks {
    let ctx = connect::Ctx {
        paths: paths.to_vec(),
        explicit: setup_target(paths),
        profile_flag: profile.map(str::to_string),
        tools_file: neil_tools::Registry::default_path(),
        anu_file: neil_anu::AnuFile::default_path(),
    };
    let c = ctx.clone();
    connect::gui_hooks(
        connect::Hooks::live(ctx),
        Arc::new(move |id| connect::card(&c, id)),
        Arc::new(move |u: &str| connect::open_url_profile(&o, u)),
        open_file_hook(),
        None,
    )
}

/// `e` in the hub: the GUI opens the OS editor; the TUI has no opener of its own (it suspends
/// to `$EDITOR` where it edits), so the card says where to go.
#[cfg(feature = "app-handle")]
fn open_file_hook() -> Arc<neil_ui::handle::OpenFileFn> {
    #[cfg(feature = "gui")]
    return Arc::new(neil_ui::gui::open_file_os);
    #[cfg(not(feature = "gui"))]
    Arc::new(|_, _| Err("open it in your editor".into()))
}

/// The file setup writes and `e` opens: the highest-precedence config file in use (never
/// the system file or `./neil.toml`), else where `neil init` would write.
#[cfg(feature = "app-handle")]
fn setup_target(paths: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    use std::path::{Path, PathBuf};
    let env = |k: &str| std::env::var_os(k);
    paths
        .iter()
        .rev()
        .filter(|p| p.as_path() != Path::new("neil.toml") && !p.starts_with("/etc"))
        .find(|p| p.is_file())
        .cloned()
        .or_else(|| {
            env("NEIL_CONFIG")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| neil_core::config::user_config_path(&env))
}

/// Repository search for the new-session picker: the profile's work folders (else the
/// common checkout folders) scanned once, plus `gh search repos`.
#[cfg(feature = "app-handle")]
fn repo_finder(
    cfg: &neil_core::config::Config,
    profile: &str,
) -> Arc<neil_ui::handle::FindReposFn> {
    use neil_core::onboard::{Probe, SystemProbe, pick};
    let home = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_default();
    let configured = neil_core::config::profile(cfg, profile)
        .map(|p| p.work_dirs.clone())
        .unwrap_or_default();
    let finder = std::sync::OnceLock::<pick::RepoFinder>::new();
    Arc::new(move |q: &str| {
        finder
            .get_or_init(|| {
                pick::RepoFinder::new(
                    Box::new(SystemProbe),
                    pick::search_dirs(&SystemProbe, &configured, &home),
                    SystemProbe.which("gh"),
                )
            })
            .search(q, neil_ui::wizard::FOUND_MAX)
    })
}

/// Opens a file for editing. The window build knows editors that open their own window; a
/// terminal-only build uses the OS opener (no line).
#[cfg(feature = "app-handle")]
fn open_file_os(path: &std::path::Path, line: Option<usize>) -> Result<(), String> {
    #[cfg(feature = "gui")]
    return neil_ui::gui::open_file_os(path, line);
    #[cfg(not(feature = "gui"))]
    {
        use std::process::{Command, Stdio};
        let _ = line;
        let mut c = if cfg!(target_os = "macos") {
            Command::new("open")
        } else if cfg!(windows) {
            Command::new("explorer.exe")
        } else {
            Command::new("xdg-open")
        };
        let mut child = c
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("could not start an editor: {e}"))?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

/// The OS folder picker (window build only; a terminal asks for a typed path).
#[cfg(feature = "app-handle")]
fn pick_folder_os() -> Result<Option<std::path::PathBuf>, String> {
    #[cfg(feature = "gui")]
    return neil_ui::gui::pick_folder_os();
    #[cfg(not(feature = "gui"))]
    Err("no folder picker in a terminal".into())
}

/// First-run setup, safe mode and the config status for the window (onboarding T12).
/// Detection, checks and writes are plain functions here; the front end runs them off its
/// thread.
#[cfg(feature = "app-handle")]
fn setup_hooks(
    w: &Arc<wire::Wire>,
    status: tokio::sync::watch::Receiver<wire::StartupStatus>,
    paths: &[std::path::PathBuf],
) -> neil_ui::handle::SetupHooks {
    use neil_core::onboard::{Answers, SystemProbe, write};
    use std::path::PathBuf;
    let target = setup_target(paths);
    let cfg = w.orchestrator.cfg();
    let ncfg = cfg.clone();
    let check_paths = paths.to_vec();
    let write_to = target.clone();
    let read_from = target.clone();
    let ccfg_dirs: Vec<String> = w
        .cfg
        .profiles
        .values()
        .flat_map(|p| p.work_dirs.iter().cloned())
        .collect();
    let path_rows = detach::path_rows(
        detach::config_file(paths).as_deref(),
        &detach::log_file(&wire::data_dir(&w.cfg))
            .display()
            .to_string(),
    )
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    neil_ui::handle::SetupHooks {
        paths: path_rows,
        status: Arc::new(move || {
            let s = status.borrow();
            neil_ui::handle::ConfigStatus {
                safe: s.safe,
                defaults: s.defaults,
                problems: s.problems.clone(),
                restart_needed: s.restart_needed,
                data_dir_note: s.data_dir_note.clone(),
                local_note: s.local_note.clone(),
            }
        }),
        detect: Arc::new(move || {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/"));
            let cwd = std::env::current_dir().unwrap_or_else(|_| home.clone());
            let limits = neil_core::onboard::Limits {
                features: neil_core::onboard::BuildFeatures {
                    keychain: cfg!(feature = "keychain"),
                    os_notify: cfg!(feature = "os-notify"),
                    gui: cfg!(feature = "gui"),
                },
                ..Default::default()
            };
            neil_core::onboard::detect(&SystemProbe, &cfg, &home, &cwd, limits)
        }),
        check: Arc::new(|f, t| Answers::default().check(f, t, &SystemProbe)),
        validator: neil_ui::setup::Validator::new(|c| {
            neil_core::config::validate(
                c,
                &neil_core::config::ValidateCtx {
                    ceiling: &wire::GUARD_CEILING,
                    compile_expr: &neil_rules::compile_check,
                },
            )
        }),
        target,
        write_config: Arc::new(move |text: &str| match &write_to {
            Some(p) => write::write(p, text).map_err(|e| e.to_string()),
            None => Err("there is no place for the config file (HOME is not set)".into()),
        }),
        open_file: Arc::new(open_file_os),
        check_config: Arc::new(move || wire::load_validated(&check_paths).map(|_| ())),
        test_notify: Arc::new(move || {
            use neil_bridge::{Notifier, NotifyKind, NotifyOutcome, NotifyRequest};
            let n = Notifier::os(ncfg.notify.clone(), neil_runner::Redactor::default());
            let r = NotifyRequest::new(
                NotifyKind::Test,
                "Neil test notification",
                "Notifications work. You see these when a session needs you.",
            );
            match n.send_with(&r, neil_bridge::NotifyCtx::live(&n.cfg()), Box::new(|| {})) {
                Ok(NotifyOutcome::Shown) => Ok(()),
                Ok(NotifyOutcome::Skipped(s)) => Err(format!("not shown: {}", s.as_str())),
                Err(e) => Err(e.to_string()),
            }
        }),
        state_dir: Some(wire::data_dir(&w.cfg)),
        no_setup: std::env::var("NEIL_NO_SETUP").as_deref() == Ok("1"),
        complete: Arc::new(|t: &str| {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default();
            neil_core::onboard::pick::complete_dir(
                &SystemProbe,
                t,
                &home,
                neil_core::onboard::pick::MAX_COMPLETIONS,
            )
        }),
        gh_repos: Arc::new(|| {
            use neil_core::onboard::{Probe, pick};
            let gh = SystemProbe.which("gh")?;
            let list = pick::gh_repo_list(&SystemProbe, &gh, pick::GH_LIST_LIMIT);
            (!list.is_empty()).then(|| list.iter().map(ToString::to_string).collect())
        }),
        pick_folder: Arc::new(pick_folder_os),
        read_config: Arc::new(move || {
            let p = read_from.clone()?;
            // A small local file; a missing one means "no file yet".
            let text = std::fs::read_to_string(&p).ok()?;
            Some((p, text))
        }),
        probe: Arc::new(SystemProbe),
        home: std::env::var_os("HOME").map(PathBuf::from),
        find_checkout: {
            let orch = w.orchestrator.clone();
            Arc::new(move |slug: &str| {
                use neil_core::onboard::pick;
                let profile = orch.active_profile();
                // A repository the config hides is not looked for (nor suggested).
                if !orch.scope().visible_at(&profile, "cloud", Some(slug)) {
                    return None;
                }
                // `[[repos]]`, Neil's own clones, then the `origin` scan of the work folders.
                if let Some(p) = orch.session_checkout_blocking(&profile, slug) {
                    return Some(p);
                }
                let slug: neil_core::RepoSlug = slug.parse().ok()?;
                let home = std::env::var_os("HOME").map(PathBuf::from)?;
                let dirs = pick::checkout_search_dirs(&SystemProbe, &ccfg_dirs, &home);
                pick::find_checkout(&SystemProbe, &slug, &dirs, Some(&home))
            })
        },
    }
}

#[cfg(test)]
mod home_tests {
    use super::home_is_absolute;

    #[test]
    fn unset_or_relative_home_refuses_start() {
        assert!(!home_is_absolute(None));
        assert!(!home_is_absolute(Some("".into())));
        assert!(!home_is_absolute(Some("rel/home".into())));
        assert!(home_is_absolute(Some(
            if cfg!(windows) { r"C:\h" } else { "/h" }.into()
        )));
    }

    /// P5: the window re-reads its board when the database changes instead of every
    /// second. A write by another connection (as another `neil` process makes) must reach
    /// the window's change signal within 200 ms (50 ms of it is the debounce).
    #[test]
    fn a_database_write_by_another_writer_wakes_the_window_within_200ms() {
        use super::{CancellationToken, start_data_watch};
        use std::time::Duration;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let t = tempfile::tempdir().unwrap();
            let path = t.path().join("neil.db");
            let _mine = neil_storage::Db::open(&path).unwrap();
            let stop = CancellationToken::new();
            assert!(start_data_watch(
                vec![t.path().to_path_buf()],
                t.path(),
                stop.clone()
            ));
            assert!(neil_core::activity::data_watch());
            // Let the events of opening (migrations) pass, and use up their ping.
            tokio::time::sleep(Duration::from_millis(200)).await;
            let _ = tokio::time::timeout(
                Duration::from_millis(100),
                neil_core::activity::data_changed_ready(),
            )
            .await;
            let other = neil_storage::Db::open(&path).unwrap();
            let t0 = std::time::Instant::now();
            other.set_scan_mark("perf-test", "1").unwrap();
            tokio::time::timeout(
                Duration::from_millis(200),
                neil_core::activity::data_changed_ready(),
            )
            .await
            .expect("no change signal within 200 ms of a write by another writer");
            assert!(t0.elapsed() < Duration::from_millis(200));
            stop.cancel();
        });
    }
}
