#![forbid(unsafe_code)]
mod cli;
#[cfg(feature = "gui")]
mod demo;
mod source;
#[cfg(feature = "web")]
mod web;
mod wire;

use anyhow::{Result, anyhow};
use clap::Parser;
use cli::{Cli, Cmd, ConfigCmd, NotifyCmd, SecretCmd};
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
        Some(Cmd::Secret(SecretCmd::Set { name })) => secret_set(&name),
        Some(Cmd::Explain { session, json }) => {
            let w = wire::build_wire(&paths)?;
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
            let w = wire::build_wire(&paths)?;
            let req = SpawnRequest {
                repo: repo.as_deref().map(parse::<RepoSlug>).transpose()?,
                env: env.as_deref().map(parse::<EnvId>).transpose()?,
                task,
                title,
                parent: parent.as_deref().map(parse::<SessionId>).transpose()?,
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
        None => run_app(&paths).await,
    }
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

async fn self_update(check: bool) -> Result<ExitCode> {
    use neil_update::Outcome;
    match neil_update::update(env!("CARGO_PKG_VERSION"), check).await? {
        Outcome::UpToDate(v) => println!("neil {v} is up to date"),
        Outcome::Available(v) => println!("neil {v} is available; run `neil update`"),
        Outcome::Updated { from, to } => println!("updated neil {from} -> {to}"),
    }
    Ok(ExitCode::SUCCESS)
}

async fn run_app(paths: &[std::path::PathBuf]) -> Result<ExitCode> {
    let w = Arc::new(wire::build_wire(paths)?);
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
