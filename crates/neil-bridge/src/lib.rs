#![forbid(unsafe_code)]
//! Outbound notifications and inbound replies. Inbound messages are untrusted data.
mod bridge;
mod mock;
mod notify;
mod slack;
pub mod thread;

pub use bridge::{BridgeError, CommBridge, Inbound, Outbound};
pub use mock::MockBridge;
pub use notify::{
    Ctx as NotifyCtx, Kind as NotifyKind, NoBackend, Notifier, NotifyRequest, OsNotifyBridge,
    Outcome as NotifyOutcome, Skip as NotifySkip, Sound, Toast, ToastBackend,
    Urgency as NotifyUrgency, in_quiet, install as install_notifier, play_file, send_notification,
};
pub use slack::{
    ClaudeSlack, MockSlack, PairOutcome, Posted, SlackPostError, SlackPoster, SlackRun, ThreadPost,
    post_root_with_thread, prepare as prepare_slack_post, retry_thread, tool_server,
    valid_channel as valid_slack_channel,
};
