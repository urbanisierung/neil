//! `neil open <link>`: show a session, a pull request or a view in the Neil window of the
//! right instance. The link only says what to show (`neil_core::deeplink`): it is left in the
//! instance's inbox (`<data dir>/open-requests`), which the running window reads about once a
//! second. When that instance is not running and this terminal can host the terminal UI (stdin
//! and stdout are a terminal), `neil` starts it here and it shows the link at startup; with
//! `--no-start`, or without a terminal, nothing is started: the link waits (5 minutes) and the
//! command exits 1. A second instance is never started on a data dir that is in use: the lock
//! decides, and a running instance is only ever asked.
use anyhow::{Result, anyhow};
use neil_core::deeplink::{self, Link};
use std::path::Path;

/// The instance a command runs as: the flag, else `NEIL_INSTANCE`; for `neil open` the link's
/// own `?instance=` fills it in, and a different one is refused (an instance never receives
/// a link meant for another).
pub fn instance_for(flag: Option<&str>, link: Option<&str>) -> Result<Option<String>> {
    let env = std::env::var(neil_core::config::INSTANCE_ENV).ok();
    let given = flag.map(str::to_string).or(env).filter(|s| !s.is_empty());
    let link = Link::parse(link.ok_or_else(|| anyhow!("no link"))?)
        .map_err(|e| anyhow!("{e}"))?
        .instance;
    match (given, link) {
        (Some(a), Some(b)) if a != b => Err(anyhow!(
            "the link is for instance {b:?} but this command runs as instance {a:?}; drop --instance or use a link made there"
        )),
        (g, l) => Ok(l.or(g)),
    }
}

/// Is the instance that owns `dir` running? (The try-lock the app itself takes.)
pub(crate) fn running(dir: &Path) -> bool {
    std::fs::create_dir_all(dir).is_ok() && neil_storage::AppLock::acquire(dir).is_err()
}

/// What became of the link.
#[derive(Debug, PartialEq, Eq)]
pub enum Opened {
    /// A running Neil will show it.
    Running,
    /// No Neil runs here and the caller starts the terminal UI, which shows the link.
    StartHere,
    /// No Neil runs and none is started; the link waits for one.
    Waiting,
}

/// Whether `neil open` starts the terminal UI in this terminal.
fn start_here(no_start: bool, ui: crate::tui_launch::Ui) -> bool {
    !no_start && ui == crate::tui_launch::Ui::Tui
}

/// Leave `link` in `dir`'s inbox; whether a running instance owns `dir`.
pub fn post_link(link: &str, dir: &Path) -> Result<(Link, bool)> {
    let l = Link::parse(link).map_err(|e| anyhow!("{e}"))?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    deeplink::post(dir, &l, now)
        .map_err(|e| anyhow!("cannot leave the link in {}: {e}", dir.display()))?;
    Ok((l, running(dir)))
}

pub fn run(
    link: &str,
    dir: &Path,
    instance: Option<&str>,
    no_start: bool,
    ui: crate::tui_launch::Ui,
    json: bool,
) -> Result<Opened> {
    let (l, is_running) = post_link(link, dir)?;
    let name = instance.map_or("Neil".to_string(), |n| format!("Neil instance {n:?}"));
    let say = |delivered: bool, text: String| {
        if json {
            println!(
                "{}",
                serde_json::json!({"delivered": delivered, "running": delivered})
            );
        } else {
            println!("{text}");
        }
    };
    if is_running {
        say(
            true,
            format!(
                "{name} is running; it will show {} within a second.",
                l.url()
            ),
        );
        return Ok(Opened::Running);
    }
    if start_here(no_start, ui) {
        return Ok(Opened::StartHere);
    }
    let why = if no_start {
        "--no-start: nothing was started"
    } else {
        "nothing was started: this is not a terminal (run `neil open` from one, or start `neil`)"
    };
    say(
        false,
        format!("{name} is not running; the link waits for it (5 minutes); {why}."),
    );
    Ok(Opened::Waiting)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_terminal_without_no_start_starts_the_tui() {
        use crate::tui_launch::Ui;
        assert!(start_here(false, Ui::Tui));
        assert!(!start_here(true, Ui::Tui));
        assert!(!start_here(false, Ui::Headless));
    }

    #[test]
    fn the_link_names_the_instance_and_a_clash_is_refused() {
        let id = "0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";
        let plain = format!("neil://session/{id}");
        let work = format!("{plain}?instance=work");
        // Env may hold an instance in the test environment: only assert the flag paths.
        assert_eq!(
            instance_for(Some("work"), Some(&work)).unwrap().as_deref(),
            Some("work")
        );
        assert_eq!(
            instance_for(Some("work"), Some(&plain)).unwrap().as_deref(),
            Some("work")
        );
        assert!(instance_for(Some("home"), Some(&work)).is_err());
        assert!(instance_for(Some("work"), Some("neil://terminate/x")).is_err());
    }
}
