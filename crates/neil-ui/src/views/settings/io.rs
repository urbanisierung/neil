//! The Settings view's requests to the app (save, undo, test notification, open a file) and
//! their outcomes. The reducer stays free of I/O: it posts a [`Request`] and asks for a
//! reload of the view; the app's `hub::settings::load` takes the requests, carries them out
//! (config writes through the checked writer, `write_user`) and returns the outcome with the
//! fresh data.
use neil_core::onboard::write::Edits;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Apply the draft to the user config file. `repair`: safe mode (the result may keep
    /// the file's old problems, it may not add any).
    Save {
        seq: u64,
        edits: Edits,
        base_hash: String,
        repair: bool,
    },
    /// Put back the file as it was before the last save.
    Undo { seq: u64 },
    /// Send the test notification with the saved notification settings.
    TestNotify { seq: u64 },
    /// Run the read-only cloud sync check (`neil doctor cloud`) with the saved config.
    CloudDoctor { seq: u64 },
    /// Open a file (a workflow) with the OS opener.
    OpenFile { seq: u64, path: String },
}

impl Request {
    pub fn seq(&self) -> u64 {
        match self {
            Request::Save { seq, .. }
            | Request::Undo { seq }
            | Request::TestNotify { seq }
            | Request::CloudDoctor { seq }
            | Request::OpenFile { seq, .. } => *seq,
        }
    }
}

/// How one cloud sync check came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Fail,
    Skip,
}

impl Level {
    pub fn word(self) -> &'static str {
        match self {
            Level::Ok => "ok",
            Level::Warn => "warn",
            Level::Fail => "fail",
            Level::Skip => "skip",
        }
    }
}

/// One line of the cloud sync check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckLine {
    pub level: Level,
    pub id: String,
    pub detail: String,
    pub fix: Option<String>,
}

/// What became of a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Written. The sections that wait for a restart (`config::hot::classify`).
    Saved {
        restart: Vec<String>,
    },
    Undone,
    /// The test notification: shown, or why not.
    Notified(Result<(), String>),
    /// The cloud sync check, line by line.
    CloudChecked(Vec<CheckLine>),
    /// The file was handed to the OS opener.
    Opened,
    /// The file changed on disk since it was read (`WriteError::Changed`).
    Changed,
    /// Refused or failed: the writer's message.
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    pub seq: u64,
    pub outcome: Outcome,
}

static OUTBOX: Mutex<Vec<Request>> = Mutex::new(Vec::new());
static SEQ: AtomicU64 = AtomicU64::new(1);

/// A fresh request number (unique in the process).
pub fn next_seq() -> u64 {
    SEQ.fetch_add(1, Ordering::Relaxed)
}

/// Hand a request to the app.
pub fn post(r: Request) {
    if let Ok(mut q) = OUTBOX.lock() {
        q.push(r);
    }
}

/// Take every waiting request (the app, in `hub::settings::load`).
pub fn take() -> Vec<Request> {
    OUTBOX
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

/// Take only the request with this number (tests share the process-wide box).
pub fn take_seq(seq: u64) -> Option<Request> {
    let mut q = OUTBOX.lock().ok()?;
    let i = q.iter().position(|r| r.seq() == seq)?;
    Some(q.remove(i))
}
