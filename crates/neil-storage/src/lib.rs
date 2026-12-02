#![forbid(unsafe_code)]
mod db;
mod events;
mod migrate;
mod overlay;
mod prs;
mod sessions;
mod slack_threads;
mod threads;

pub use db::{Db, StorageError};
pub use migrate::migrate;
pub use overlay::OverlayRow;
pub use prs::PrTrackerRow;
pub use sessions::{SessionFilter, SessionRow, SessionStatus};
pub use slack_threads::{SlackThreadRow, SlackThreadUpdate};
pub use threads::ThreadRow;

pub type Result<T> = std::result::Result<T, StorageError>;
