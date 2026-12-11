//! `neil plugin install`: what the user is asked, and the compile step. No wasmtime here:
//! the compiler lives in the `neil-plugin-compile` helper, run as a child process with a
//! deadline, so a stuck compile never hangs the caller for good.
use crate::registry::InstalledPlugin;
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// File name of the helper that ships next to `neil`.
pub const HELPER: &str = "neil-plugin-compile";
/// The compile of one plugin takes about 100 ms; this only bounds a hung helper.
pub const COMPILE_TIMEOUT: Duration = Duration::from_secs(120);

/// The helper next to the running executable, if it is there.
pub fn find_helper() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let name = format!("{HELPER}{}", std::env::consts::EXE_SUFFIX);
    let p = exe.parent()?.join(name);
    p.is_file().then_some(p)
}

/// The text of the one question `install` asks: the component's full sha256, every
/// capability (with its meaning), then the network surface (hosts, `POST`, secret names).
/// Never a secret value (the manifest has none).
pub fn ask_text(p: &InstalledPlugin) -> String {
    let m = &p.manifest;
    let mut out = format!("{} {} (api {})\n", m.name, m.version, m.api);
    if !m.description.is_empty() {
        out.push_str(&format!("  {}\n", m.description));
    }
    out.push_str(&format!("  sha256 {}\n  it asks for:\n", p.sha256));
    for c in &m.capabilities {
        out.push_str(&format!("    {:<15} {}\n", c.as_str(), c.describe()));
    }
    for l in m.network_summary() {
        out.push_str(&format!("    {l}\n"));
    }
    out
}

fn drain<R: Read + Send + 'static>(s: Option<R>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut b = String::new();
        if let Some(s) = s {
            let _ = s.take(8192).read_to_string(&mut b);
        }
        b
    })
}

/// Runs `helper <plugins dir> <name>` and waits at most `timeout`. `Ok` carries the
/// helper's first output line; an error carries what it said on stderr (cut).
pub fn run_helper(
    helper: &Path,
    root: &Path,
    name: &str,
    timeout: Duration,
) -> Result<String, String> {
    let mut child = Command::new(helper)
        .arg(root)
        .arg(name)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run {}: {e}", helper.display()))?;
    let (out, err) = (drain(child.stdout.take()), drain(child.stderr.take()));
    let end = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{HELPER} did not finish in {}s", timeout.as_secs()));
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    let (out, err) = (
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default(),
    );
    if status.success() {
        Ok(out.lines().next().unwrap_or("").to_string())
    } else {
        Err(err
            .lines()
            .next()
            .unwrap_or("compile failed")
            .chars()
            .take(300)
            .collect())
    }
}
