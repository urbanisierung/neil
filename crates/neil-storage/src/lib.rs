#![forbid(unsafe_code)]
mod backup;
mod db;
mod events;
mod migrate;
mod overlay;
mod prs;
mod sessions;
mod slack_threads;
mod threads;

pub use backup::{
    AppLock, BackupError, Busy, backup_file, backup_name, restore, rotate, schema_version, verify,
};
pub use db::{Db, StorageError, private_data_dir, use_lock_path};
pub use migrate::migrate;
pub use overlay::OverlayRow;
pub use prs::PrTrackerRow;
pub use sessions::{SessionFilter, SessionRow, SessionStatus};
pub use slack_threads::{SlackThreadRow, SlackThreadUpdate};
pub use threads::ThreadRow;

pub type Result<T> = std::result::Result<T, StorageError>;
