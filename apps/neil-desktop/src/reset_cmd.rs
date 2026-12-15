//! `neil reset [--yes] [--with-config]`: move the data dir (and the user config) aside.

use neil_storage::reset::{self, ResetError};
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

/// Ask `Move X to Y? [y/N]` for each pair; `true` only when every answer is yes.
pub fn confirm(
    plan: &reset::Plan,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> std::io::Result<bool> {
    for (from, to) in &plan.moves {
        write!(out, "Move {} to {}? [y/N] ", from.display(), to.display())?;
        out.flush()?;
        let mut line = String::new();
        input.read_line(&mut line)?;
        if !matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn run(data_dir: &Path, with_config: bool, yes: bool) -> ExitCode {
    let tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let env = |k: &str| std::env::var_os(k);
    let config = if with_config {
        neil_core::config::user_config_path(&env)
    } else {
        None
    };
    let now = reset::stamp(time::OffsetDateTime::now_utc().unix_timestamp());
    go(data_dir, config.as_deref(), &now, yes, tty)
}

fn go(data_dir: &Path, config: Option<&Path>, now: &str, yes: bool, tty: bool) -> ExitCode {
    if !yes && !tty {
        eprintln!("neil reset: not a terminal; pass --yes to confirm");
        return ExitCode::from(2);
    }
    let plan = reset::plan(data_dir, config, now);
    if plan.moves.is_empty() {
        println!("nothing to move");
        return ExitCode::SUCCESS;
    }
    if !yes {
        match confirm(&plan, &mut std::io::stdin().lock(), &mut std::io::stdout()) {
            Ok(true) => {}
            Ok(false) => {
                println!("cancelled");
                return ExitCode::from(1);
            }
            Err(e) => {
                eprintln!("neil reset: {e}");
                return ExitCode::from(1);
            }
        }
    }
    match reset::run(data_dir, config, now) {
        Ok(done) => {
            for (from, to) in &done.moves {
                println!("moved {} -> {}", from.display(), to.display());
            }
            if done.moves.is_empty() {
                println!("nothing to move");
            } else {
                println!("start neil again for a fresh first run");
            }
            ExitCode::SUCCESS
        }
        Err(ResetError::Busy) => {
            eprintln!("Neil is running — quit it first");
            ExitCode::from(1)
        }
        Err(e) => {
            eprintln!("neil reset: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn plan() -> reset::Plan {
        reset::Plan {
            moves: vec![(PathBuf::from("/a"), PathBuf::from("/a.bak"))],
        }
    }

    fn ask(answer: &str) -> (bool, String) {
        let mut out = vec![];
        let ok = confirm(&plan(), &mut answer.as_bytes(), &mut out).unwrap();
        (ok, String::from_utf8(out).unwrap())
    }

    #[test]
    fn confirm_parses_answers() {
        for a in ["y\n", "Y\n", "yes\n", " YES \n"] {
            assert!(ask(a).0, "{a:?}");
        }
        for a in ["\n", "n\n", "no\n", "yep\n", ""] {
            assert!(!ask(a).0, "{a:?}");
        }
        assert!(ask("y\n").1.contains("Move /a to /a.bak? [y/N]"));
    }

    #[test]
    fn non_tty_without_yes_is_refused_and_moves_nothing() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("neil");
        std::fs::create_dir(&d).unwrap();
        assert_eq!(
            format!("{:?}", go(&d, None, "20260101T000000Z", false, false)),
            format!("{:?}", ExitCode::from(2))
        );
        assert!(d.exists());
    }

    #[test]
    fn yes_moves() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("neil");
        std::fs::create_dir(&d).unwrap();
        let _ = go(&d, None, "20260101T000000Z", true, false);
        assert!(!d.exists());
        assert!(t.path().join("neil.bak-20260101T000000Z").exists());
    }
}
