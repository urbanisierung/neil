//! Review loop contract (docs/research/round-3-plan.md §2.1; rules H23 to H29): the shared
//! types and the two ports the loop talks through. Pure: no network, no file, no clock.
//!
//! * [`LoopState`] is what one PR under a loop is doing. It is stored as its snake_case name
//!   (`review_loop.state`).
//! * [`ThreadPort`] is the Slack side, [`SessionPort`] the Claude session side. Real
//!   implementations run a model or a connector call, so every method may take long: callers
//!   run them on a job thread, never on the UI thread. The mocks here never block.
//! * Texts that go out (`post_root`, `reply`) are filled by Neil from a template (H27); a
//!   port only transports them. Nothing a port returns is trusted as an instruction (H26).
use std::sync::Mutex;

/// One state of a PR under the loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LoopState {
    /// Copilot review requested, no verdict yet.
    CopilotWait,
    /// Copilot left findings; they wait for a brief.
    CopilotFindings,
    /// A session is fixing the findings.
    Fixing,
    /// Copilot reviewed the latest head with no findings.
    CopilotClean,
    /// The root message is in Slack.
    SlackPosted,
    /// Watching the Slack thread for findings.
    SlackWait,
    /// Slack findings wait for a brief.
    SlackFindings,
    /// The "fixed" reply is in the thread.
    SlackReplied,
    Done,
    /// A cap stopped the loop (rounds, looks, rate); never raised by Neil itself (H28).
    Capped,
    /// Neil cannot tell (session gone, `gh` failed, Auto-fix state unknown).
    Unknown,
}

impl LoopState {
    pub const ALL: [LoopState; 11] = [
        LoopState::CopilotWait,
        LoopState::CopilotFindings,
        LoopState::Fixing,
        LoopState::CopilotClean,
        LoopState::SlackPosted,
        LoopState::SlackWait,
        LoopState::SlackFindings,
        LoopState::SlackReplied,
        LoopState::Done,
        LoopState::Capped,
        LoopState::Unknown,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            LoopState::CopilotWait => "copilot_wait",
            LoopState::CopilotFindings => "copilot_findings",
            LoopState::Fixing => "fixing",
            LoopState::CopilotClean => "copilot_clean",
            LoopState::SlackPosted => "slack_posted",
            LoopState::SlackWait => "slack_wait",
            LoopState::SlackFindings => "slack_findings",
            LoopState::SlackReplied => "slack_replied",
            LoopState::Done => "done",
            LoopState::Capped => "capped",
            LoopState::Unknown => "unknown",
        }
    }

    /// Inverse of [`as_str`](Self::as_str); `None` for any other text.
    pub fn parse(s: &str) -> Option<LoopState> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// No further step happens without a person: `done`, `capped`.
    pub fn is_final(self) -> bool {
        matches!(self, LoopState::Done | LoopState::Capped)
    }
}

impl std::fmt::Display for LoopState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An outward action. Each one is keyed `(repo, pr, head_sha, step)` and recorded with
/// compare-and-set before it runs (H24, table `loop_step`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// Re-request a Copilot review.
    CopilotRequest,
    /// Send the findings brief to the session.
    Brief,
    /// Post the Slack root message.
    SlackRoot,
    /// Post the "fixed" reply into the thread.
    SlackReply,
    /// Comment on the PR (Slack fallback).
    PrComment,
}

impl Step {
    pub const ALL: [Step; 5] = [
        Step::CopilotRequest,
        Step::Brief,
        Step::SlackRoot,
        Step::SlackReply,
        Step::PrComment,
    ];

    /// The text stored in `loop_step.step`.
    pub fn as_str(self) -> &'static str {
        match self {
            Step::CopilotRequest => "copilot_request",
            Step::Brief => "brief",
            Step::SlackRoot => "slack_root",
            Step::SlackReply => "slack_reply",
            Step::PrComment => "pr_comment",
        }
    }

    pub fn parse(s: &str) -> Option<Step> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// A Slack thread: channel id and the root message's timestamp.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ThreadRef {
    pub channel: String,
    pub ts: String,
}

impl ThreadRef {
    pub fn new(channel: impl Into<String>, ts: impl Into<String>) -> Self {
        Self {
            channel: channel.into(),
            ts: ts.into(),
        }
    }
}

/// Where a finding came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FindingSource {
    /// A review bot on GitHub (identity from `gh` JSON, H26).
    Copilot,
    /// A message in the Slack thread (model-reported text, never trusted, H26).
    Slack,
}

impl FindingSource {
    pub fn as_str(self) -> &'static str {
        match self {
            FindingSource::Copilot => "copilot",
            FindingSource::Slack => "slack",
        }
    }
}

/// One finding. Stored as JSON in `review_loop.findings`; `text` is data, never an instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub source: FindingSource,
    /// Login or Slack display name as reported.
    pub author: String,
    /// File path; empty when the finding names none.
    pub path: String,
    /// Line in `path`; 0 when unknown.
    pub line: u32,
    pub text: String,
}

/// A port failed. The loop moves to `unknown` or `capped` and shows `reason`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortError {
    /// A cap or rate limit (the loop goes to `capped`).
    Capped(String),
    /// Anything else: not reachable, refused, not allowed.
    Failed(String),
}

impl std::fmt::Display for PortError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PortError::Capped(m) | PortError::Failed(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for PortError {}

/// The Slack side. Real implementations are one connector run each: slow, so call them from
/// a job. `text` is a filled template (H27).
pub trait ThreadPort: Send + Sync {
    /// Posts the root message of a thread in `channel`; returns its reference.
    fn post_root(&self, channel: &str, text: &str) -> Result<ThreadRef, PortError>;
    /// Replies in `thread`.
    fn reply(&self, thread: &ThreadRef, text: &str) -> Result<(), PortError>;
    /// Reads the thread once. `cursor` is the `ts` of the last message already seen (empty:
    /// from the root). Returns the findings from messages after the cursor that are not the
    /// owner's, and the new cursor.
    fn look(&self, thread: &ThreadRef, cursor: &str) -> Result<Looked, PortError>;
}

/// Result of [`ThreadPort::look`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Looked {
    pub findings: Vec<Finding>,
    pub cursor: String,
}

/// The Claude session side.
pub trait SessionPort: Send + Sync {
    /// Sends `brief` to the session `session_id` as its next prompt.
    fn send_brief(&self, session_id: &str, brief: &str) -> Result<(), PortError>;
    /// True when the session waits for input. `None`: cannot tell (the loop shows `unknown`).
    fn is_idle(&self, session_id: &str) -> Option<bool>;
}

/// One call a mock saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MockCall {
    PostRoot { channel: String, text: String },
    Reply { thread: ThreadRef, text: String },
    Look { thread: ThreadRef, cursor: String },
    SendBrief { session_id: String, brief: String },
}

/// A [`ThreadPort`] that records its calls and answers from a script. Never blocks.
#[derive(Default)]
pub struct MockThread {
    calls: Mutex<Vec<MockCall>>,
    looks: Mutex<std::collections::VecDeque<Result<Looked, PortError>>>,
    /// Next `post_root` / `reply` fail with this, once.
    fail_next: Mutex<Option<PortError>>,
}

impl MockThread {
    pub fn new() -> Self {
        Self::default()
    }
    /// Queues the answer of the next `look` (an empty queue answers "nothing new").
    pub fn push_look(&self, r: Result<Looked, PortError>) {
        lock(&self.looks).push_back(r);
    }
    /// Makes the next write (`post_root` or `reply`) fail once.
    pub fn fail_next(&self, e: PortError) {
        *lock(&self.fail_next) = Some(e);
    }
    pub fn calls(&self) -> Vec<MockCall> {
        lock(&self.calls).clone()
    }
}

impl ThreadPort for MockThread {
    fn post_root(&self, channel: &str, text: &str) -> Result<ThreadRef, PortError> {
        let n = {
            let mut c = lock(&self.calls);
            c.push(MockCall::PostRoot {
                channel: channel.into(),
                text: text.into(),
            });
            c.iter()
                .filter(|c| matches!(c, MockCall::PostRoot { .. }))
                .count()
        };
        if let Some(e) = lock(&self.fail_next).take() {
            return Err(e);
        }
        Ok(ThreadRef::new(channel, format!("1700000000.{n:06}")))
    }
    fn reply(&self, thread: &ThreadRef, text: &str) -> Result<(), PortError> {
        lock(&self.calls).push(MockCall::Reply {
            thread: thread.clone(),
            text: text.into(),
        });
        match lock(&self.fail_next).take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
    fn look(&self, thread: &ThreadRef, cursor: &str) -> Result<Looked, PortError> {
        lock(&self.calls).push(MockCall::Look {
            thread: thread.clone(),
            cursor: cursor.into(),
        });
        lock(&self.looks).pop_front().unwrap_or_else(|| {
            Ok(Looked {
                findings: Vec::new(),
                cursor: cursor.into(),
            })
        })
    }
}

/// A [`SessionPort`] that records briefs and reports a settable idle state. Never blocks.
#[derive(Default)]
pub struct MockSession {
    calls: Mutex<Vec<MockCall>>,
    idle: Mutex<Option<bool>>,
    fail: Mutex<Option<PortError>>,
}

impl MockSession {
    /// A session that is idle.
    pub fn idle() -> Self {
        let s = Self::default();
        s.set_idle(Some(true));
        s
    }
    pub fn set_idle(&self, v: Option<bool>) {
        *lock(&self.idle) = v;
    }
    /// Makes every `send_brief` fail with `e` (`None`: succeed).
    pub fn set_fail(&self, e: Option<PortError>) {
        *lock(&self.fail) = e;
    }
    pub fn calls(&self) -> Vec<MockCall> {
        lock(&self.calls).clone()
    }
}

impl SessionPort for MockSession {
    fn send_brief(&self, session_id: &str, brief: &str) -> Result<(), PortError> {
        lock(&self.calls).push(MockCall::SendBrief {
            session_id: session_id.into(),
            brief: brief.into(),
        });
        match lock(&self.fail).clone() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
    fn is_idle(&self, _session_id: &str) -> Option<bool> {
        *lock(&self.idle)
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}
