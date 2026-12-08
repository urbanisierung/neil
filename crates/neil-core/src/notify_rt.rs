//! Process-wide notification runtime flags shared by the GUI and the notifier. Plain
//! atomics and a set of repository names: no text, no session data.
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering::Relaxed},
};

static MUTED: AtomicBool = AtomicBool::new(false);
static FOCUSED: AtomicBool = AtomicBool::new(false);
static OPEN_INBOX: AtomicBool = AtomicBool::new(false);

/// Mute all native notifications until restart (palette toggle). Config stays untouched.
pub fn set_muted(v: bool) {
    MUTED.store(v, Relaxed);
}
pub fn muted() -> bool {
    MUTED.load(Relaxed)
}
static MUTED_REPOS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Mute (or unmute) one repository's native notifications until restart. The persistent
/// switch is `[notify] mute_repos` in the config. Names compare without case.
pub fn set_repo_muted(repo: &str, on: bool) {
    let key = repo.to_lowercase();
    let mut g = MUTED_REPOS.lock().unwrap_or_else(|e| e.into_inner());
    g.retain(|r| *r != key);
    if on {
        g.push(key);
    }
}
pub fn repo_muted(repo: &str) -> bool {
    let key = repo.to_lowercase();
    MUTED_REPOS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&key)
}
/// The GUI reports its window focus here (false when there is no window).
pub fn set_focused(v: bool) {
    FOCUSED.store(v, Relaxed);
}
pub fn focused() -> bool {
    FOCUSED.load(Relaxed)
}
/// A notification was clicked: the GUI should come up with the inbox open.
pub fn request_inbox() {
    OPEN_INBOX.store(true, Relaxed);
}
/// True once per [`request_inbox`].
pub fn take_inbox_request() -> bool {
    OPEN_INBOX.swap(false, Relaxed)
}
