//! Finding, and when there is none cloning, the checkout of a cloud session's repository.
//!
//! Sessions Neil did not start (found on claude.ai) have no working directory. The
//! checkout is then, in this order: a `[[repos]]` entry's `path`; a clone Neil made; a git
//! checkout one level under the profile's work folders whose `origin` remote names the
//! repository. The scan of the work folders runs once per config load and profile, off the
//! caller's thread ([`CheckoutResolver::lookup`] never blocks unless asked); the views only
//! read its result. Nothing here reads a token: a clone is plain `git` with the user's own
//! credential helper.
use neil_core::checkout::{
    ClonePlan, RemoteForm, TargetState, choose_form, clone_target, clone_url, parse_remote,
    slug_key,
};
use neil_core::config::{Config, expand_home};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Folders read in one scan, and the time one scan may take.
const SCAN_MAX_DIRS: usize = 4000;
const SCAN_BUDGET: Duration = Duration::from_secs(20);
/// A clone gives up after this long.
pub const CLONE_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// What a lookup found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    Found(PathBuf),
    /// Looked everywhere: none.
    Missing,
    /// The scan of the work folders has not finished (a later call has the answer).
    Pending,
}

#[derive(Default)]
struct Scan {
    /// `owner/name` (lowercase) → checkout.
    by_slug: HashMap<String, PathBuf>,
    forms: Vec<RemoteForm>,
}

enum ScanState {
    Running,
    Done(Arc<Scan>),
}

#[derive(Default)]
struct State {
    cfg: Option<Arc<Config>>,
    scans: HashMap<String, ScanState>,
    /// Clones made by Neil: (profile, `owner/name` lowercase) → folder. Not config.
    cloned: HashMap<(String, String), PathBuf>,
    plans: HashMap<(String, String), Option<ClonePlan>>,
}

impl State {
    /// A new config load forgets what was scanned (the next lookup scans again).
    fn follow(&mut self, cfg: &Arc<Config>) {
        if !self.cfg.as_ref().is_some_and(|c| Arc::ptr_eq(c, cfg)) {
            self.cfg = Some(cfg.clone());
            self.scans.clear();
            self.plans.clear();
        }
    }
}

/// The cache of checkouts, shared by the board's views and the follow-up flows.
#[derive(Clone, Default)]
pub struct CheckoutResolver {
    st: Arc<Mutex<State>>,
}

fn locked(m: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A folder that exists and is a git checkout (`.git` is a folder, or a file in a worktree).
pub fn is_checkout(p: &Path) -> bool {
    p.is_dir() && p.join(".git").exists()
}

impl CheckoutResolver {
    pub fn new() -> Self {
        Self::default()
    }

    /// `owner/name`'s checkout. `block`: scan the work folders now when that has not been
    /// done (callers on a blocking thread); otherwise start the scan in the background and
    /// answer [`Lookup::Pending`] until it is done. `[[repos]]` and clones are read at once.
    pub fn lookup(
        &self,
        cfg: &Arc<Config>,
        profile: &str,
        repo: &str,
        home: Option<&Path>,
        block: bool,
    ) -> Lookup {
        let key = slug_key(repo);
        let ckey = (profile.to_string(), key.clone());
        if let Some(p) = cfg
            .repos
            .iter()
            .find(|r| slug_key(r.slug.as_str()) == key)
            .and_then(|r| r.path.as_deref())
            .map(|p| expand_home(p, home))
            && is_checkout(&p)
        {
            return Lookup::Found(p);
        }
        match self.scan_of(cfg, profile, home, block) {
            Some(scan) => {
                let st = locked(&self.st);
                if let Some(p) = st.cloned.get(&ckey).filter(|p| is_checkout(p)) {
                    return Lookup::Found(p.clone());
                }
                drop(st);
                match scan.by_slug.get(&key).filter(|p| is_checkout(p)) {
                    Some(p) => Lookup::Found(p.clone()),
                    None => Lookup::Missing,
                }
            }
            None => {
                let st = locked(&self.st);
                match st.cloned.get(&ckey).filter(|p| is_checkout(p)) {
                    Some(p) => Lookup::Found(p.clone()),
                    None => Lookup::Pending,
                }
            }
        }
    }

    /// The finished scan of `profile`'s work folders; starts it when it was not started.
    fn scan_of(
        &self,
        cfg: &Arc<Config>,
        profile: &str,
        home: Option<&Path>,
        block: bool,
    ) -> Option<Arc<Scan>> {
        {
            let mut st = locked(&self.st);
            st.follow(cfg);
            match st.scans.get(profile) {
                Some(ScanState::Done(s)) => return Some(s.clone()),
                Some(ScanState::Running) if !block => return None,
                Some(ScanState::Running) => {}
                None if !block => {
                    st.scans.insert(profile.to_string(), ScanState::Running);
                }
                None => {}
            }
        }
        let roots = roots_of(cfg, profile, home);
        if block {
            let scan = Arc::new(scan_roots(&roots));
            let mut st = locked(&self.st);
            if st.cfg.as_ref().is_some_and(|c| Arc::ptr_eq(c, cfg)) {
                st.scans
                    .insert(profile.to_string(), ScanState::Done(scan.clone()));
            }
            return Some(scan);
        }
        let (me, cfg, name) = (self.clone(), cfg.clone(), profile.to_string());
        let spawned = std::thread::Builder::new()
            .name("neil-checkout-scan".into())
            .spawn(move || {
                let scan = Arc::new(scan_roots(&roots));
                let mut st = locked(&me.st);
                if st.cfg.as_ref().is_some_and(|c| Arc::ptr_eq(c, &cfg)) {
                    st.scans.insert(name, ScanState::Done(scan));
                }
            });
        if spawned.is_err() {
            locked(&self.st).scans.remove(profile);
        }
        None
    }

    /// What a clone of `repo` would do, once the scan is done (it names the URL form the
    /// user's checkouts use). `None`: no work folder to clone into, a malformed slug, or
    /// the scan has not finished.
    pub fn clone_plan(
        &self,
        cfg: &Arc<Config>,
        profile: &str,
        repo: &str,
        home: Option<&Path>,
        block: bool,
    ) -> Option<ClonePlan> {
        let scan = self.scan_of(cfg, profile, home, block)?;
        let key = (profile.to_string(), slug_key(repo));
        if let Some(p) = locked(&self.st).plans.get(&key) {
            return p.clone();
        }
        let plan = plan_for(cfg, profile, repo, home, &scan.forms);
        locked(&self.st).plans.insert(key, plan.clone());
        plan
    }

    /// Checkouts found under the work folders of `profile`, once scanned: `(owner/name as
    /// the remote spells it, folder)`, for the Repositories page.
    pub fn detected(
        &self,
        cfg: &Arc<Config>,
        profile: &str,
        home: Option<&Path>,
        block: bool,
    ) -> Vec<(String, PathBuf)> {
        let Some(scan) = self.scan_of(cfg, profile, home, block) else {
            return vec![];
        };
        let mut v: Vec<_> = scan
            .by_slug
            .iter()
            .map(|(k, p)| (k.clone(), p.clone()))
            .collect();
        v.sort();
        v
    }

    /// The URL form a new clone uses (what most of the user's checkouts use). Blocks on the
    /// first scan: a blocking thread only.
    pub fn form_blocking(
        &self,
        cfg: &Arc<Config>,
        profile: &str,
        home: Option<&Path>,
    ) -> RemoteForm {
        self.scan_of(cfg, profile, home, true)
            .map_or(RemoteForm::Https, |s| choose_form(&s.forms))
    }

    /// Remember a clone Neil made (in memory: not config, not the database).
    pub fn remember(&self, profile: &str, repo: &str, path: PathBuf) {
        let mut st = locked(&self.st);
        st.cloned
            .insert((profile.to_string(), slug_key(repo)), path);
        st.plans.clear();
    }
}

pub(crate) fn roots_of(cfg: &Config, profile: &str, home: Option<&Path>) -> Vec<PathBuf> {
    match neil_core::config::profile(cfg, profile) {
        Some(p) => neil_core::local::local_roots(&p.work_dirs, home),
        None => neil_core::local::local_roots(&[], home),
    }
}

/// The plan for `repo`: `<work_dirs[0]>/<name>` (see [`clone_target`]) and the URL form.
fn plan_for(
    cfg: &Config,
    profile: &str,
    repo: &str,
    home: Option<&Path>,
    forms: &[RemoteForm],
) -> Option<ClonePlan> {
    let (owner, name) = repo.trim().split_once('/')?;
    // The same checks a remote URL passes (a slug becomes a path and a URL).
    parse_remote(&clone_url(owner, name, RemoteForm::Https))?;
    let base = neil_core::config::profile(cfg, profile)?.work_dir(home)?;
    let state = |p: &Path| target_state(p, owner, name);
    let target = clone_target(&base, owner, name, &state);
    Some(ClonePlan {
        repo: repo.trim().to_string(),
        url: clone_url(owner, name, choose_form(forms)),
        target: target.to_string_lossy().into_owned(),
    })
}

/// What is at `p`, for [`clone_target`].
pub fn target_state(p: &Path, owner: &str, name: &str) -> TargetState {
    if !p.exists() {
        return TargetState::Free;
    }
    if is_checkout(p) {
        return match origin_of(p) {
            Some((_, o, n)) if o.eq_ignore_ascii_case(owner) && n.eq_ignore_ascii_case(name) => {
                TargetState::ThisRepo
            }
            _ => TargetState::Taken,
        };
    }
    match std::fs::read_dir(p).map(|mut d| d.next().is_none()) {
        Ok(true) => TargetState::Free,
        _ => TargetState::Taken,
    }
}

/// The `origin` remote of a checkout, parsed. Read as configured (`remote.origin.url`, what
/// `git remote get-url origin` prints before any `url.<base>.insteadOf` rewrite), so the
/// form the user chose (https or ssh) shows even where git rewrites it.
fn origin_of(dir: &Path) -> Option<(RemoteForm, String, String)> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["config", "--get", "remote.origin.url"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    parse_remote(String::from_utf8_lossy(&out.stdout).trim())
}

/// The git checkouts one or two levels under each root (`<root>/<name>`,
/// `<root>/<owner>/<name>`; a root that is one counts too), by their `origin`.
fn scan_roots(roots: &[PathBuf]) -> Scan {
    let t = Instant::now();
    let mut out = Scan::default();
    let mut reads = 0usize;
    let see = |dir: &Path, out: &mut Scan| {
        if let Some((form, o, n)) = origin_of(dir) {
            out.forms.push(form);
            out.by_slug
                .entry(slug_key(&format!("{o}/{n}")))
                .or_insert_with(|| dir.to_path_buf());
        }
    };
    for root in roots {
        if is_checkout(root) {
            see(root, &mut out);
            continue;
        }
        let Ok(rd) = std::fs::read_dir(root) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
            .map(|e| e.path())
            .collect();
        dirs.sort();
        // `<root>/<name>` and `<root>/<owner>/<name>`: an owner folder is looked into once.
        let mut queue: std::collections::VecDeque<(PathBuf, bool)> =
            dirs.into_iter().map(|d| (d, true)).collect();
        while let Some((d, deeper)) = queue.pop_front() {
            if reads >= SCAN_MAX_DIRS || t.elapsed() > SCAN_BUDGET {
                break;
            }
            reads += 1;
            if is_checkout(&d) {
                see(&d, &mut out);
            } else if deeper && let Ok(rd) = std::fs::read_dir(&d) {
                let mut sub: Vec<PathBuf> = rd
                    .filter_map(Result::ok)
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
                    .map(|e| e.path())
                    .collect();
                sub.sort();
                queue.extend(sub.into_iter().map(|d| (d, false)));
            }
        }
    }
    tracing::debug!(
        ?roots,
        found = out.by_slug.len(),
        ms = t.elapsed().as_millis() as u64,
        "checkout scan"
    );
    out
}

// ---------------------------------------------------------------------------------------
// The clone
// ---------------------------------------------------------------------------------------

/// Why a clone did not finish.
#[derive(Debug, PartialEq, Eq)]
pub enum CloneError {
    Cancelled,
    TimedOut,
    /// git's own words (redacted).
    Failed(String),
}

impl std::fmt::Display for CloneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("the clone was cancelled"),
            Self::TimedOut => f.write_str("the clone took too long and was stopped"),
            Self::Failed(m) => f.write_str(m),
        }
    }
}

/// Run `git clone --progress <url> <target>` until it ends, `cancel` is set or `timeout`
/// passes. `progress` gets git's latest progress line. On any failure the folder this
/// call created is removed (and only that: a folder that existed empty is emptied, not
/// removed). The environment carries no token and git never asks on a terminal.
pub fn run_clone(
    git: &str,
    url: &str,
    target: &Path,
    cancel: &AtomicBool,
    timeout: Duration,
    progress: &(dyn Fn(String) + Sync),
) -> Result<(), CloneError> {
    // One clone per target at a time (two sessions of one repository plan the same folder).
    let Some(_inflight) = InFlight::claim(target) else {
        return Err(CloneError::Failed(format!(
            "{} is already being cloned into",
            target.display()
        )));
    };
    if let Some(parent) = target.parent()
        && !parent.exists()
    {
        return Err(CloneError::Failed(format!(
            "{} does not exist: nothing was cloned",
            parent.display()
        )));
    }
    // Claim the folder atomically: `create_dir` fails when it exists, so what the cleanup
    // removes is only ever a folder this call made. An existing EMPTY folder is used as is
    // (and only emptied again on failure).
    let existed = match std::fs::create_dir(target) {
        Ok(()) => false,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let empty = target.is_dir()
                && !crate::checkouts::is_checkout(target)
                && std::fs::read_dir(target).is_ok_and(|mut d| d.next().is_none());
            if !empty {
                return Err(CloneError::Failed(format!(
                    "{} exists and is not empty: nothing was cloned",
                    target.display()
                )));
            }
            true
        }
        Err(e) => {
            return Err(CloneError::Failed(format!(
                "{} could not be created: {e}: nothing was cloned",
                target.display()
            )));
        }
    };
    let mut cmd = std::process::Command::new(git);
    cmd.args(["clone", "--progress", "--", url])
        .arg(target)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    // Its own process group: a cancel kills git and its helpers (which hold the pipe).
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    for k in [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
        "GIT_ASKPASS",
    ] {
        cmd.env_remove(k);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            cleanup(target, existed);
            return Err(CloneError::Failed(format!("git could not start: {e}")));
        }
    };
    let stderr = child.stderr.take();
    let stop = AtomicBool::new(false);
    let stop = &stop;
    let res = std::thread::scope(|s| {
        let reader = s.spawn(move || {
            use std::io::Read;
            let mut tail = String::new();
            let Some(mut e) = stderr else { return tail };
            let (mut buf, mut line) = ([0u8; 4096], Vec::<u8>::new());
            let mut stopped_at: Option<Instant> = None;
            loop {
                // Never block on a pipe a helper may still hold: wait for data in short
                // slices, and once the clone is over give up on a quiet pipe.
                if !readable(&e, Duration::from_millis(100)) {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    continue;
                }
                if stop.load(Ordering::Relaxed)
                    && stopped_at.get_or_insert_with(Instant::now).elapsed()
                        > Duration::from_secs(2)
                {
                    break;
                }
                let Ok(n) = e.read(&mut buf) else { break };
                if n == 0 {
                    break;
                }
                for &b in &buf[..n] {
                    if b == b'\r' || b == b'\n' {
                        if !line.is_empty() {
                            let l = String::from_utf8_lossy(&line).trim().to_string();
                            line.clear();
                            if !l.is_empty() {
                                progress(l.clone());
                                tail.push_str(&l);
                                tail.push('\n');
                                // Keep the end only: errors come last.
                                if tail.len() > 8192 {
                                    let cut = tail.len() - 4096;
                                    let cut =
                                        (cut..).find(|i| tail.is_char_boundary(*i)).unwrap_or(0);
                                    tail.drain(..cut);
                                }
                            }
                        }
                    } else {
                        line.push(b);
                    }
                }
            }
            tail
        });
        let t = Instant::now();
        let outcome = loop {
            match child.try_wait() {
                Ok(Some(st)) => break Ok(st.success()),
                Ok(None) => {}
                Err(e) => break Err(CloneError::Failed(e.to_string())),
            }
            if cancel.load(Ordering::Relaxed) {
                kill_group(&mut child);
                break Err(CloneError::Cancelled);
            }
            if t.elapsed() > timeout {
                kill_group(&mut child);
                break Err(CloneError::TimedOut);
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        stop.store(true, Ordering::Relaxed);
        let tail = reader.join().unwrap_or_default();
        match outcome {
            Ok(true) => Ok(()),
            Ok(false) => Err(CloneError::Failed(git_words(&tail))),
            Err(e) => Err(e),
        }
    });
    if res.is_err() {
        cleanup(target, existed);
    }
    res
}

/// Kill git and everything it started (its own process group), and reap it.
fn kill_group(child: &mut std::process::Child) {
    #[cfg(unix)]
    if let Ok(pid) = i32::try_from(child.id())
        && pid > 1
    {
        let _ =
            nix::sys::signal::killpg(nix::unistd::Pid::from_raw(pid), nix::sys::signal::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Whether `e` has data (or hung up) within `wait`. Non-unix: always (reads then block).
fn readable(e: &std::process::ChildStderr, wait: Duration) -> bool {
    #[cfg(unix)]
    {
        use nix::poll::{PollFd, PollFlags, PollTimeout};
        use std::os::fd::AsFd;
        let mut fds = [PollFd::new(e.as_fd(), PollFlags::POLLIN)];
        let ms = u16::try_from(wait.as_millis()).unwrap_or(u16::MAX);
        // A poll error counts as ready: the read then reports it.
        nix::poll::poll(&mut fds, PollTimeout::from(ms)) != Ok(0)
    }
    #[cfg(not(unix))]
    {
        let _ = (e, wait);
        true
    }
}

/// A target folder being cloned into, process-wide; released on drop.
struct InFlight(PathBuf);

static BUSY: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

impl InFlight {
    fn claim(target: &Path) -> Option<Self> {
        let mut g = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        if g.iter().any(|p| p == target) {
            return None;
        }
        g.push(target.to_path_buf());
        Some(Self(target.to_path_buf()))
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        let mut g = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|p| p != &self.0);
    }
}

/// What git said, the last few lines, with secrets redacted.
fn git_words(tail: &str) -> String {
    let lines: Vec<&str> = tail
        .lines()
        .filter(|l| !l.contains('%') || l.contains("fatal") || l.contains("error"))
        .collect();
    let from = lines.len().saturating_sub(4);
    let text = lines[from..].join(" ");
    let text = if text.trim().is_empty() {
        "git clone failed".to_string()
    } else {
        text
    };
    neil_runner::Redactor::default().redact(&text)
}

/// Remove what a failed or cancelled clone left: the folder it created, or, when the
/// folder existed (empty), what is inside it.
fn cleanup(target: &Path, existed: bool) {
    if existed {
        if let Ok(rd) = std::fs::read_dir(target) {
            for e in rd.filter_map(Result::ok) {
                let p = e.path();
                let _ = if p.is_dir() {
                    std::fs::remove_dir_all(&p)
                } else {
                    std::fs::remove_file(&p)
                };
            }
        }
    } else {
        let _ = std::fs::remove_dir_all(target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .status()
            .expect("git runs")
            .success();
        assert!(ok, "git {args:?}");
    }

    fn repo_with_origin(parent: &Path, dir: &str, origin: &str) -> PathBuf {
        let p = parent.join(dir);
        std::fs::create_dir_all(&p).unwrap();
        git(&p, &["init", "-q"]);
        git(&p, &["remote", "add", "origin", origin]);
        p
    }

    fn cfg_with(work: &Path, extra: &str) -> Arc<Config> {
        let toml = format!(
            "[profiles.default]\nwork_dirs = [\"{}\"]\n{extra}",
            work.display()
        );
        Arc::new(neil_core::config::load_str(&toml).expect("config"))
    }

    #[test]
    fn work_dirs_scan_matches_https_and_ssh_origins() {
        let d = tempfile::tempdir().unwrap();
        let a = repo_with_origin(d.path(), "alpha", "https://github.com/Acme/Alpha.git");
        let b = repo_with_origin(d.path(), "beta", "git@github.com:acme/beta.git");
        let c = repo_with_origin(d.path(), "gamma", "ssh://git@github.com/acme/gamma");
        let _x = repo_with_origin(d.path(), "other", "https://gitlab.com/acme/delta.git");
        std::fs::create_dir_all(d.path().join("plain/deep")).unwrap();
        let cfg = cfg_with(d.path(), "");
        let r = CheckoutResolver::new();
        let f = |repo: &str| r.lookup(&cfg, "default", repo, None, true);
        assert_eq!(f("acme/alpha"), Lookup::Found(a));
        assert_eq!(f("ACME/Beta"), Lookup::Found(b));
        assert_eq!(f("acme/gamma"), Lookup::Found(c));
        assert_eq!(f("acme/delta"), Lookup::Missing);
        assert_eq!(f("acme/nothing"), Lookup::Missing);
    }

    #[test]
    fn work_dirs_scan_finds_owner_name_checkouts() {
        let d = tempfile::tempdir().unwrap();
        let w = repo_with_origin(d.path(), "acme/widgets", "https://github.com/acme/widgets");
        // Three levels down is not looked into.
        let _deep = repo_with_origin(d.path(), "x/y/z", "https://github.com/acme/deep");
        let cfg = cfg_with(d.path(), "");
        let r = CheckoutResolver::new();
        assert_eq!(
            r.lookup(&cfg, "default", "acme/widgets", None, true),
            Lookup::Found(w.clone())
        );
        assert_eq!(
            r.lookup(&cfg, "default", "acme/deep", None, true),
            Lookup::Missing
        );
        assert_eq!(
            r.detected(&cfg, "default", None, true),
            [("acme/widgets".to_string(), w)]
        );
    }

    #[test]
    fn repos_entry_wins_and_needs_a_checkout() {
        let d = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let mine = repo_with_origin(elsewhere.path(), "mine", "https://github.com/acme/app.git");
        let _scanned = repo_with_origin(d.path(), "app", "https://github.com/acme/app.git");
        let extra = format!(
            "[[repos]]\nslug = \"Acme/App\"\npath = \"{}\"\n",
            mine.display()
        );
        let cfg = cfg_with(d.path(), &extra);
        let r = CheckoutResolver::new();
        assert_eq!(
            r.lookup(&cfg, "default", "acme/app", None, true),
            Lookup::Found(mine)
        );
        // A path that is no git checkout is not used: the scan answers.
        let extra = "[[repos]]\nslug = \"acme/app\"\npath = \"/nonexistent/app\"\n";
        let cfg = cfg_with(d.path(), extra);
        assert!(matches!(
            r.lookup(&cfg, "default", "acme/app", None, true),
            Lookup::Found(p) if p.ends_with("app") && p.starts_with(d.path())
        ));
    }

    #[test]
    fn scan_runs_off_the_caller_and_once_per_config() {
        let d = tempfile::tempdir().unwrap();
        let a = repo_with_origin(d.path(), "alpha", "https://github.com/acme/alpha.git");
        let cfg = cfg_with(d.path(), "");
        let r = CheckoutResolver::new();
        // The first read starts the scan and does not wait for it.
        let first = r.lookup(&cfg, "default", "acme/alpha", None, false);
        assert!(matches!(first, Lookup::Pending | Lookup::Found(_)));
        let t = Instant::now();
        let found = loop {
            match r.lookup(&cfg, "default", "acme/alpha", None, false) {
                Lookup::Pending if t.elapsed() < Duration::from_secs(10) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                other => break other,
            }
        };
        assert_eq!(found, Lookup::Found(a));
        // A repository cloned after the scan is not seen until the next config load.
        repo_with_origin(d.path(), "late", "https://github.com/acme/late.git");
        assert_eq!(
            r.lookup(&cfg, "default", "acme/late", None, false),
            Lookup::Missing
        );
        let cfg2 = cfg_with(d.path(), "");
        assert!(matches!(
            r.lookup(&cfg2, "default", "acme/late", None, true),
            Lookup::Found(_)
        ));
    }

    #[test]
    fn plan_names_url_form_and_a_free_target() {
        let d = tempfile::tempdir().unwrap();
        let cfg = cfg_with(d.path(), "");
        let r = CheckoutResolver::new();
        let p = r
            .clone_plan(&cfg, "default", "acme/app", None, true)
            .unwrap();
        assert_eq!(p.url, "https://github.com/acme/app.git");
        assert_eq!(Path::new(&p.target), d.path().join("app"));
        // Ssh checkouts (two of three) switch the URL; a taken `app` gives `app-acme`.
        repo_with_origin(d.path(), "one", "git@github.com:acme/one.git");
        repo_with_origin(d.path(), "two", "git@github.com:acme/two.git");
        repo_with_origin(d.path(), "app", "https://github.com/someone/app.git");
        let cfg = cfg_with(d.path(), "");
        let p = r
            .clone_plan(&cfg, "default", "acme/app", None, true)
            .unwrap();
        assert_eq!(p.url, "git@github.com:acme/app.git");
        assert_eq!(Path::new(&p.target), d.path().join("app-acme"));
        // A non-empty folder that is no checkout also counts as taken.
        let d2 = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d2.path().join("app")).unwrap();
        std::fs::write(d2.path().join("app/f"), "x").unwrap();
        let cfg = cfg_with(d2.path(), "");
        let p = r
            .clone_plan(&cfg, "default", "acme/app", None, true)
            .unwrap();
        assert_eq!(Path::new(&p.target), d2.path().join("app-acme"));
    }

    #[test]
    fn failed_clone_removes_the_folder_it_created_only() {
        let d = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let target = d.path().join("app");
        let seen = Mutex::new(vec![]);
        let log = |l: String| seen.lock().unwrap().push(l);
        let e = run_clone(
            "git",
            "/nonexistent/source/repo.git",
            &target,
            &cancel,
            Duration::from_secs(60),
            &log,
        )
        .unwrap_err();
        assert!(
            matches!(e, CloneError::Failed(ref m) if m.contains("nonexistent")),
            "{e:?}"
        );
        assert!(!target.exists(), "the partial folder is removed");
        assert!(d.path().exists(), "the parent stays");
        // A folder that existed (empty) stays, emptied.
        let pre = d.path().join("pre");
        std::fs::create_dir(&pre).unwrap();
        let e = run_clone(
            "git",
            "/nonexistent/x.git",
            &pre,
            &cancel,
            Duration::from_secs(60),
            &log,
        );
        assert!(e.is_err());
        assert!(pre.is_dir());
        assert_eq!(std::fs::read_dir(&pre).unwrap().count(), 0);
        // A non-empty folder is never touched.
        let full = d.path().join("full");
        std::fs::create_dir(&full).unwrap();
        std::fs::write(full.join("keep"), "x").unwrap();
        assert!(
            run_clone(
                "git",
                "/nonexistent/x.git",
                &full,
                &cancel,
                Duration::from_secs(60),
                &log
            )
            .is_err()
        );
        assert!(full.join("keep").exists());
    }

    #[test]
    fn cancelled_clone_cleans_up_and_a_good_clone_is_remembered() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        std::fs::create_dir(&src).unwrap();
        git(&src, &["init", "-q"]);
        git(
            &src,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "x",
            ],
        );
        let target = d.path().join("work/copy");
        std::fs::create_dir(d.path().join("work")).unwrap();
        let cancel = AtomicBool::new(true);
        let e = run_clone(
            "git",
            src.to_str().unwrap(),
            &target,
            &cancel,
            Duration::from_secs(60),
            &|_| {},
        );
        // Cancelled before it could finish, or it finished first: either way no half folder.
        if e == Err(CloneError::Cancelled) {
            assert!(!target.exists());
        }
        let _ = std::fs::remove_dir_all(&target);
        let cancel = AtomicBool::new(false);
        run_clone(
            "git",
            src.to_str().unwrap(),
            &target,
            &cancel,
            Duration::from_secs(60),
            &|_| {},
        )
        .unwrap();
        assert!(is_checkout(&target));
        let cfg = cfg_with(&d.path().join("work"), "");
        let r = CheckoutResolver::new();
        r.remember("default", "acme/copy", target.clone());
        // Remembered clones are found without any scan hit (no origin to read here).
        assert_eq!(
            r.lookup(&cfg, "default", "ACME/copy", None, true),
            Lookup::Found(target)
        );
    }

    #[cfg(unix)]
    #[test]
    fn cancel_kills_helpers_and_never_hangs() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        // A "git" whose helper keeps the stderr pipe open after the top process dies.
        let fake = d.path().join("fakegit");
        std::fs::write(&fake, "#!/bin/sh\nsleep 30 &\nsleep 30\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cancel = AtomicBool::new(true);
        let t = Instant::now();
        let e = run_clone(
            fake.to_str().unwrap(),
            "x",
            &d.path().join("t"),
            &cancel,
            Duration::from_secs(60),
            &|_| {},
        );
        assert_eq!(e, Err(CloneError::Cancelled));
        assert!(t.elapsed() < Duration::from_secs(10));
        assert!(!d.path().join("t").exists());
    }

    #[test]
    fn same_target_is_claimed_once_and_taken_folders_untouched() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("app");
        let g = InFlight::claim(&target).unwrap();
        assert!(InFlight::claim(&target).is_none());
        let e = run_clone(
            "git",
            "/nonexistent/x.git",
            &target,
            &AtomicBool::new(false),
            Duration::from_secs(60),
            &|_| {},
        );
        assert!(matches!(e, Err(CloneError::Failed(ref m)) if m.contains("already")));
        drop(g);
        assert!(InFlight::claim(&target).is_some());
    }

    #[test]
    fn remembered_clones_are_per_profile() {
        let d = tempfile::tempdir().unwrap();
        let cfg = cfg_with(d.path(), "");
        let r = CheckoutResolver::new();
        let co = repo_with_origin(d.path(), "elsewhere", "https://github.com/x/y.git");
        r.remember("a", "acme/app", co.clone());
        assert_eq!(
            r.lookup(&cfg, "a", "acme/app", None, true),
            Lookup::Found(co)
        );
        assert_eq!(r.lookup(&cfg, "b", "acme/app", None, true), Lookup::Missing);
    }
}
