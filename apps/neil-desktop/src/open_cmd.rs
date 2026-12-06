//! `neil open <link>`: show a session, a pull request or a view in the Neil window of the
//! right instance. The link only says what to show (`neil_core::deeplink`): it is left in the
//! instance's inbox (`<data dir>/open-requests`), which the running window reads about once a
//! second. When that instance is not running, it is started (the same way `neil` starts it, in
//! the background) and finds the link at startup. A second instance is never started on a data
//! dir that is in use: the lock decides, and a running instance is only ever asked.
use anyhow::{Result, anyhow};
use neil_core::deeplink::{self, Link};
use std::{ffi::OsString, path::Path, process::ExitCode};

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
fn running(dir: &Path) -> bool {
    std::fs::create_dir_all(dir).is_ok() && neil_storage::AppLock::acquire(dir).is_err()
}

pub fn run(
    link: &str,
    dir: &Path,
    config: Option<&Path>,
    profile: Option<&str>,
    instance: Option<&str>,
    start: bool,
) -> Result<ExitCode> {
    let l = Link::parse(link).map_err(|e| anyhow!("{e}"))?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    deeplink::post(dir, &l, now)
        .map_err(|e| anyhow!("cannot leave the link in {}: {e}", dir.display()))?;
    let name = instance.map_or("Neil".to_string(), |n| format!("Neil instance {n:?}"));
    if running(dir) {
        println!(
            "{name} is running; it will show {} within a second.",
            l.url()
        );
        return Ok(ExitCode::SUCCESS);
    }
    if !start {
        println!("{name} is not running; the link waits for it (5 minutes).");
        return Ok(ExitCode::from(1));
    }
    let mut args: Vec<OsString> = vec![];
    if let Some(c) = config {
        args.extend(["--config".into(), c.into()]);
    }
    if let Some(p) = profile {
        args.extend(["--profile".into(), p.into()]);
    }
    if let Some(n) = instance {
        args.extend(["--instance".into(), n.into()]);
    }
    crate::detach::spawn_with(dir, args).map_err(|e| anyhow!("could not start {name}: {e}"))?;
    println!("{name} was not running: started it; it shows {}.", l.url());
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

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
