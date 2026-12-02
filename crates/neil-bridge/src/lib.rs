#![forbid(unsafe_code)]
//! Outbound notifications and inbound replies. Inbound messages are untrusted data.
mod bridge;
mod mock;
mod notify;
mod slack;
pub mod slack_threads;

pub use bridge::{BridgeError, CommBridge, Inbound, Outbound};
pub use mock::MockBridge;
pub use notify::OsNotifyBridge;
#[cfg(feature = "slack-net")]
pub use slack::HttpSlackTransport;
pub use slack::{SlackBridge, SlackTransport};
pub use slack_threads::{
    FollowError, HttpSlackApi, SlackApi, SlackApiError, ThreadPoller, follow_link,
    parse_thread_link, send_reply,
};
