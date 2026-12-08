use async_trait::async_trait;
use neil_core::{Light, SessionId};
use tokio::sync::mpsc;

#[derive(Clone, Debug, PartialEq)]
pub struct Outbound {
    pub session_id: SessionId,
    pub title: String,
    /// Already redacted by the caller; bridges redact again.
    pub text: String,
    pub light: Light,
    pub thread: Option<String>,
    /// What the session asks (redacted, then clipped by the caller). Only filled for
    /// [`CommBridge::local`] bridges; remote bridges never get it.
    pub detail: Option<String>,
    /// The session's repository (`owner/name`), for per-repository mute.
    pub repo: Option<String>,
    /// The person muted this session (its stored overlay mark).
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inbound {
    Answer { thread: String, answer: String },
    Line { thread: String, text: String },
    Read { thread: String },
}

#[derive(Debug, thiserror::Error)]
pub enum BridgeError {
    #[error("transport: {0}")]
    Transport(String),
    #[error("not supported: {0}")]
    NotSupported(&'static str),
}

#[async_trait]
pub trait CommBridge: Send + Sync {
    fn name(&self) -> &'static str;
    /// Shows on this machine only (desktop notification). Only local bridges get
    /// [`Outbound::detail`].
    fn local(&self) -> bool {
        false
    }
    /// Returns the external thread id when the transport has one.
    async fn notify(&self, m: &Outbound) -> Result<Option<String>, BridgeError>;
    async fn inbound(&self) -> Option<mpsc::Receiver<Inbound>>;
}
