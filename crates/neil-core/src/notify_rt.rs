//! Process-wide notification runtime flags shared by the GUI and the notifier. Plain
//! atomics and a set of repository names: no text, no session data.
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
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

static OPEN_SESSION: Mutex<Option<String>> = Mutex::new(None);
/// A notification about one session was clicked: the GUI should come up with that session
/// (stage layout: on the stage, as a deep link; classic: the inbox, as [`request_inbox`]).
/// The newest click wins.
pub fn request_session(id: &str) {
    *OPEN_SESSION.lock().unwrap_or_else(|e| e.into_inner()) = Some(id.to_string());
    // The idle window loop sleeps long: wake it, as a deep link file does.
    crate::activity::data_changed();
}
/// The session of the last click, once per [`request_session`].
pub fn take_session_request() -> Option<String> {
    OPEN_SESSION
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}

static MISSED: AtomicUsize = AtomicUsize::new(0);
/// A notification was shown while the window had no focus (the "while you were away"
/// digest counts these). A count only: no text, no session.
pub fn note_missed() {
    MISSED.fetch_add(1, Relaxed);
}
/// Notifications shown without the focus since the digest was last marked seen.
pub fn missed() -> usize {
    MISSED.load(Relaxed)
}
/// The digest was marked seen: the count starts again.
pub fn clear_missed() {
    MISSED.store(0, Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test for the process-wide state: the test threads share it.
    #[test]
    fn session_click_and_missed_count() {
        assert_eq!(take_session_request(), None);
        request_session("a1");
        request_session("b2");
        assert_eq!(
            take_session_request().as_deref(),
            Some("b2"),
            "the newest wins"
        );
        assert_eq!(take_session_request(), None, "once per click");
        assert!(!take_inbox_request(), "a session click is no inbox click");

        clear_missed();
        note_missed();
        note_missed();
        assert_eq!(missed(), 2);
        clear_missed();
        assert_eq!(missed(), 0);
    }
}
