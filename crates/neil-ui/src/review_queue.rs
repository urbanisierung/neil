//! The review queue's data and ports (plan §2.5), shared by the terminal lens
//! (`neil-tui` `views::lens::review_queue`) and the app's wiring (`HubHooks::review_loop`).
//! Toolkit-free; every port call blocks, so callers run them on a job thread only.

use neil_core::review_loop::{Finding, LoopState, PortError, SessionPort, ThreadPort, ThreadRef};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    Needs,
    Returned,
    WaitBot,
    WaitHuman,
    Clean,
    Done,
}

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::Needs => "Needs my review",
            Section::Returned => "Returned to me",
            Section::WaitBot => "Waiting on a bot",
            Section::WaitHuman => "Waiting on a person",
            Section::Clean => "Clean",
            Section::Done => "Done today",
        }
    }
    pub fn waiting(self) -> bool {
        matches!(self, Section::WaitBot | Section::WaitHuman)
    }
}

/// The loop facts of one PR (read from storage by the wiring).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopRow {
    pub state: LoopState,
    pub round: u32,
    pub max_rounds: u32,
    pub looks: u32,
    pub max_looks: u32,
    /// H23: does the cloud session run Auto-fix? `None`: cannot tell.
    pub auto_fix: Option<bool>,
    pub session: Option<String>,
    pub thread: Option<ThreadRef>,
    pub cursor: String,
    pub findings: Vec<Finding>,
    /// The thread root `p` posts (the thread lane's template, H27), filled by the loader.
    /// `None`: the lens's own text (tests, the mock path).
    pub slack_root: Option<String>,
    /// The "fixed" reply `f` posts (template; needs the head commit), as `slack_root`.
    pub slack_reply: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub repo: String,
    pub pr: u32,
    pub title: String,
    pub section: Section,
    pub at: i64,
    pub lp: Option<LoopRow>,
}

impl Item {
    /// `owner/name#12`.
    pub fn key(&self) -> String {
        format!("{}#{}", self.repo, self.pr)
    }
}

/// The writes the queue asks the loop for. The app implements it over the loop's keyed steps
/// (`neil-desktop` `hub::review_queue`); [`MockLoop`] in tests.
pub trait LoopPort: Send + Sync {
    fn request_copilot(&self, repo: &str, pr: u32) -> Result<(), PortError>;
    fn mark_done(&self, repo: &str, pr: u32) -> Result<(), PortError>;
    fn snooze(&self, repo: &str, pr: u32, until: i64) -> Result<(), PortError>;
    /// Stores the thread of a posted root (so the loop watches it).
    fn set_thread(&self, repo: &str, pr: u32, t: &ThreadRef) -> Result<(), PortError>;
    /// Starts a loop on an own, open PR (H25 is checked by the implementor).
    fn start(&self, repo: &str, pr: u32) -> Result<(), PortError>;
    /// Sends the loop's own findings brief to the PR's session (the loop's keyed `brief` step).
    fn brief(&self, repo: &str, pr: u32) -> Result<(), PortError>;
    /// Posts the thread root of the PR's head commit with the template, keyed before the
    /// write (H24), and stores the thread. `Ok(false)`: already posted, nothing sent.
    fn post_root(&self, repo: &str, pr: u32, channel: &str) -> Result<bool, PortError>;
    /// Posts the "fixed" reply of the head commit in the stored thread, keyed before the
    /// write (H24). `Ok(false)`: already posted, nothing sent.
    fn reply_fixed(&self, repo: &str, pr: u32) -> Result<bool, PortError>;
}

/// Records calls as text; `fail` makes the next call fail once.
#[derive(Default)]
pub struct MockLoop {
    pub calls: Mutex<Vec<String>>,
    pub fail: Mutex<Option<PortError>>,
}

impl MockLoop {
    fn rec(&self, s: String) -> Result<(), PortError> {
        self.calls.lock().unwrap().push(s);
        match self.fail.lock().unwrap().take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

impl LoopPort for MockLoop {
    fn request_copilot(&self, repo: &str, pr: u32) -> Result<(), PortError> {
        self.rec(format!("copilot {repo}#{pr}"))
    }
    fn mark_done(&self, repo: &str, pr: u32) -> Result<(), PortError> {
        self.rec(format!("done {repo}#{pr}"))
    }
    fn snooze(&self, repo: &str, pr: u32, until: i64) -> Result<(), PortError> {
        self.rec(format!("snooze {repo}#{pr} {until}"))
    }
    fn set_thread(&self, repo: &str, pr: u32, t: &ThreadRef) -> Result<(), PortError> {
        self.rec(format!("thread {repo}#{pr} {}", t.ts))
    }
    fn start(&self, repo: &str, pr: u32) -> Result<(), PortError> {
        self.rec(format!("start {repo}#{pr}"))
    }
    fn brief(&self, repo: &str, pr: u32) -> Result<(), PortError> {
        self.rec(format!("brief {repo}#{pr}"))
    }
    fn post_root(&self, repo: &str, pr: u32, channel: &str) -> Result<bool, PortError> {
        self.rec(format!("root {repo}#{pr} {channel}"))
            .map(|()| true)
    }
    fn reply_fixed(&self, repo: &str, pr: u32) -> Result<bool, PortError> {
        self.rec(format!("reply {repo}#{pr}")).map(|()| true)
    }
}

#[derive(Clone)]
pub struct Ports {
    pub thread: Arc<dyn ThreadPort>,
    pub session: Arc<dyn SessionPort>,
    pub lp: Arc<dyn LoopPort>,
}

/// A [`ThreadPort`] for builds without Slack: every call says so.
pub struct NoThread;

impl ThreadPort for NoThread {
    fn post_root(&self, _: &str, _: &str) -> Result<ThreadRef, PortError> {
        Err(PortError::Failed("Slack is not connected".into()))
    }
    fn reply(&self, _: &ThreadRef, _: &str) -> Result<(), PortError> {
        Err(PortError::Failed("Slack is not connected".into()))
    }
    fn look(&self, _: &ThreadRef, _: &str) -> Result<neil_core::review_loop::Looked, PortError> {
        Err(PortError::Failed("Slack is not connected".into()))
    }
}

/// Loads the queue at `now` (unix s): the PRs and their loops, snoozed rows left out.
/// Blocking: called off the UI thread.
pub type LoadFn = dyn Fn(i64) -> Vec<Item> + Send + Sync;

/// `HubHooks::review_loop`: the review queue lens's loader and ports.
#[derive(Clone)]
pub struct LoopHooks {
    pub load: Arc<LoadFn>,
    pub ports: Ports,
    /// `[review_loop] channel`.
    pub channel: Option<String>,
    /// `b`, `p` and `f` run the loop's keyed steps ([`LoopPort::brief`], [`LoopPort::post_root`],
    /// [`LoopPort::reply_fixed`]) instead of the lens's own text through the raw ports.
    pub by_loop: bool,
}
