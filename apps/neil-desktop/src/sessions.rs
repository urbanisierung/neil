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

/// `neil sessions cloud-hook [DIR] [--write | --setup-script]`: preview, write, or print as an
/// environment setup script, Neil's cloud status hook.
pub fn cloud_hook(
    dir: Option<std::path::PathBuf>,
    write: bool,
    setup_script: bool,
) -> Result<ExitCode> {
    if setup_script {
        print!("{}", neil_core::cloud_hook::setup_script());
        return Ok(ExitCode::SUCCESS);
    }
    use neil_core::cloud_hook::{SCRIPT, SCRIPT_PATH, SETTINGS_PATH, merge_settings};
    let dir = match dir {
        Some(d) => d,
        None => std::env::current_dir()?,
    };
    if !dir.join(".git").exists() {
        anyhow::bail!("{} is not a git checkout", dir.display());
    }
    let settings = dir.join(SETTINGS_PATH);
    let old = std::fs::read_to_string(&settings).ok();
    let new = merge_settings(old.as_deref()).map_err(anyhow::Error::msg)?;
    if !write {
        println!("# {SCRIPT_PATH} (new)\n{SCRIPT}");
        println!(
            "# {SETTINGS_PATH} ({})\n{new}",
            if old.is_some() { "updated" } else { "new" }
        );
        println!(
            "In a cloud session this pushes refs/neil/<session>/busy|idle|done (an empty commit, \
             no branch commits) so Neil can show the session's status. Nothing runs outside \
             cloud sessions. Write with --write, then commit and push the two files."
        );
        return Ok(ExitCode::SUCCESS);
    }
    let script = dir.join(SCRIPT_PATH);
    std::fs::create_dir_all(script.parent().expect("has parent"))?;
    std::fs::write(&script, SCRIPT)?;
    std::fs::write(&settings, new)?;
    println!(
        "wrote {SCRIPT_PATH} and {SETTINGS_PATH} in {}; commit and push them",
        dir.display()
    );
    Ok(ExitCode::SUCCESS)
}

pub async fn run(w: Arc<wire::Wire>, cmd: SessionsCmd) -> Result<ExitCode> {
    if let SessionsCmd::CloudHook {
        dir,
        write,
        setup_script,
    } = cmd
    {
        return cloud_hook(dir, write, setup_script); // no data folder needed
    }
    // With no Neil running this process owns the data folder, so unfinished rows are stale:
    // classify them first. With Neil running, rows are read as stored (the app did it).
    let lock = lock_data_dir(&wire::data_dir(&w.cfg));
    let owner = lock.is_ok();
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
        SessionsCmd::CloudHook {
            dir,
            write,
            setup_script,
        } => cloud_hook(dir, write, setup_script),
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
                    let mut v = vec![];
                    for e in &es {
                        eprint!("resume {}  {}? [y/N] ", e.id, e.title);
                        let mut a = String::new();
                        std::io::stdin().read_line(&mut a)?;
                        if a.trim().eq_ignore_ascii_case("y") {
                            v.push(e.id.clone());
                        }
                    }
                    v
                }
            };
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
