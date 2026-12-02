#![forbid(unsafe_code)]
mod cli;
#[cfg(feature = "gui")]
mod demo;
mod source;
mod tools;
#[cfg(feature = "web")]
mod web;
mod wire;

use anyhow::{Result, anyhow};
use clap::Parser;
use cli::{Cli, Cmd, ConfigCmd, SecretCmd, ToolsCmd};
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
        Some(Cmd::Secret(SecretCmd::Set { name })) => {
            // Secrets are per profile: resolve the profile like the app does.
            let profile = match wire::load_validated(&paths) {
                Ok(cfg) => wire::resolve_profile(&cfg, cli.profile.as_deref())?,
                Err(_) => cli
                    .profile
                    .clone()
                    .unwrap_or_else(|| neil_core::config::DEFAULT_PROFILE.into()),
            };
            if !neil_core::config::valid_profile_name(&profile) {
                return Err(anyhow!("invalid profile name {profile:?}"));
            }
            secret_set(&neil_core::config::profile::secret_account(&profile, &name))
        }
        Some(Cmd::Tools(t)) => {
            let file = tools::file_or_default(t.file);
            let profile = || -> Result<String> {
                let p = match wire::load_validated(&paths) {
                    Ok(cfg) => wire::resolve_profile(&cfg, cli.profile.as_deref())?,
                    Err(_) => cli
                        .profile
                        .clone()
                        .unwrap_or_else(|| neil_core::config::DEFAULT_PROFILE.into()),
                };
                if !neil_core::config::valid_profile_name(&p) {
                    return Err(anyhow!("invalid profile name {p:?}"));
                }
                Ok(p)
            };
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
        }) => {
            let w = wire::build_wire(&paths, cli.profile.as_deref())?;
            let req = SpawnRequest {
                repo: repo.as_deref().map(parse::<RepoSlug>).transpose()?,
                env: env.as_deref().map(parse::<EnvId>).transpose()?,
                task,
                title,
                parent: parent.as_deref().map(parse::<SessionId>).transpose()?,
                profile: None, // the orchestrator's active profile (resolved from --profile)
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
        #[cfg(feature = "gui")]
        Some(Cmd::Demo) => demo::run().await,
        Some(Cmd::Update { check }) => self_update(check).await,
        None => run_app(&paths, cli.profile.as_deref()).await,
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
    let w = Arc::new(wire::build_wire(paths, profile)?);
    if neil_update::auto_check_allowed(w.cfg.update.auto, |k| std::env::var(k).ok()) {
        neil_update::spawn_startup_check(env!("CARGO_PKG_VERSION"), wire::data_dir(&w.cfg));
    }
    w.orchestrator.recover().await?;
    let stop = CancellationToken::new();
    #[cfg(feature = "web")]
    tokio::spawn(web::serve(w.clone(), stop.clone()));
    source::spawn_all(&w, stop.clone());
    let orch = tokio::spawn(w.orchestrator.clone().run(stop.clone()));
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
            detail: Arc::new(move |id| d.detail(id)),
            why: Arc::new(move |id| y.why(id)),
            open: Arc::new(wire::open_in_browser),
            prefs_dir: Some(wire::data_dir(&w.cfg)),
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
    Ok(ExitCode::SUCCESS)
}
