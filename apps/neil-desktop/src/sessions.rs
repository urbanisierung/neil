//! `neil sessions list|resume`: sessions a restart of Neil left behind (docs/UX.md).
//! A leftover process is never stopped; resume only starts `claude --resume`.
use crate::{cli::SessionsCmd, lock_data_dir, wire};
use anyhow::{Result, anyhow};
use neil_core::SessionId;
use neil_orchestrator::ResumeEntry;
use neil_storage::SessionStatus;
use std::{io::IsTerminal, process::ExitCode, sync::Arc, time::Duration};

fn line(e: &ResumeEntry) -> String {
    let what = if e.resumable {
        "resumable"
    } else {
        "not_resumable"
    };
    let mut s = format!("{}  {what}  {}", e.id, e.title);
    if let Some(d) = &e.work_dir {
        s += &format!("  ({d})");
    }
    if !e.reason.is_empty() {
        s += &format!("\n    {}", e.reason);
    }
    s
}

/// One stderr line at start-up when a restart left sessions that can be resumed.
pub fn announce(w: &wire::Wire) {
    let n = w
        .orchestrator
        .resume_entries()
        .map_or(0, |v| v.iter().filter(|e| e.resumable).count());
    if n > 0 {
        eprintln!(
            "neil: {n} session(s) from the last run can be resumed (window: palette \"Resume session\"; CLI: neil sessions list)"
        );
    }
}

/// `neil sessions cloud-hook --setup-script`: the hook as an environment setup script.
pub fn cloud_hook() -> ExitCode {
    print!("{}", neil_core::cloud_hook::setup_script());
    ExitCode::SUCCESS
}

pub async fn run(w: Arc<wire::Wire>, cmd: SessionsCmd) -> Result<ExitCode> {
    if let SessionsCmd::CloudHook { .. } = cmd {
        return Ok(cloud_hook()); // no data folder needed
    }
    // With no Neil running this process owns the data folder, so unfinished rows are stale:
    // classify them first. With Neil running, rows are read as stored (the app did it).
    let dir = wire::data_dir(&w.cfg);
    let mut lock = lock_data_dir(&dir).ok();
    let owner = lock.is_some();
    if owner {
        w.orchestrator.recover().await?;
    }
    match cmd {
        SessionsCmd::List { json } => {
            let es = w.orchestrator.resume_entries()?;
            if json {
                let v: Vec<_> = es
                    .iter()
                    .map(|e| {
                        serde_json::json!({
                            "id": e.id.as_str(), "title": e.title, "work_dir": e.work_dir,
                            "state": if e.resumable { "resumable" } else { "not_resumable" },
                            "reason": e.reason,
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else if es.is_empty() {
                println!("no sessions left from an earlier run");
            } else {
                es.iter().for_each(|e| println!("{}", line(e)));
                if es.iter().any(|e| e.resumable) {
                    println!("resume one with: neil sessions resume <id>");
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        SessionsCmd::CloudHook { .. } => Ok(cloud_hook()),
        SessionsCmd::Resume { id, all } => {
            if !owner {
                return Err(anyhow!(
                    "Neil is running: resume from its window (palette: Resume session); a session is hosted by one Neil process"
                ));
            }
            let es: Vec<_> = w
                .orchestrator
                .resume_entries()?
                .into_iter()
                .filter(|e| e.resumable)
                .collect();
            let pick: Vec<SessionId> = match (id, all) {
                (Some(i), _) => vec![i.parse().map_err(|e| anyhow!("{i:?}: {e}"))?],
                (None, true) => es.iter().map(|e| e.id.clone()).collect(),
                (None, false) => {
                    if es.is_empty() {
                        println!("no resumable sessions");
                        return Ok(ExitCode::SUCCESS);
                    }
                    if !std::io::stdin().is_terminal() {
                        es.iter().for_each(|e| println!("{}", line(e)));
                        return Err(anyhow!("give a session id or --all"));
                    }
                    // B13: never hold the app lock while waiting for a person. Release it,
                    // ask, then take it again (the GUI may have started meanwhile).
                    drop(lock.take());
                    let mut v = vec![];
                    for e in &es {
                        eprint!("resume {}  {}? [y/N] ", e.id, e.title);
                        let mut a = String::new();
                        std::io::stdin().read_line(&mut a)?;
                        if a.trim().eq_ignore_ascii_case("y") {
                            v.push(e.id.clone());
                        }
                    }
                    lock = lock_data_dir(&dir).ok();
                    if lock.is_none() {
                        return Err(anyhow!(
                            "Neil started while you were choosing: resume from its window (palette: Resume session)"
                        ));
                    }
                    w.orchestrator.recover().await?;
                    v
                }
            };
            let _held = &lock; // the lock lives until the sessions end
            for i in &pick {
                w.orchestrator.resume(i).await?;
                println!("{i}");
            }
            // Host the sessions in-process until they end (or Ctrl-C), like `neil spawn`.
            let ctrl_c = tokio::signal::ctrl_c();
            tokio::pin!(ctrl_c);
            while !pick.is_empty() {
                tokio::select! {
                    _ = &mut ctrl_c => break,
                    _ = tokio::time::sleep(Duration::from_millis(200)) => {}
                }
                w.orchestrator.tick().await;
                let mut live = false;
                for i in &pick {
                    live |= matches!(
                        w.db.get_session(i)?.status,
                        SessionStatus::Queued | SessionStatus::Spawning | SessionStatus::Running
                    );
                }
                if !live {
                    break;
                }
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}
