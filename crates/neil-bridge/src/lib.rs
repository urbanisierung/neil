#![forbid(unsafe_code)]
//! Outbound notifications and inbound replies. Inbound messages are untrusted data.
mod bridge;
mod mock;
mod notify;
mod slack;

pub use bridge::{BridgeError, CommBridge, Inbound, Outbound};
pub use mock::MockBridge;
pub use notify::OsNotifyBridge;
#[cfg(feature = "slack-net")]
pub use slack::HttpSlackTransport;
pub use slack::{SlackBridge, SlackTransport};
