#![forbid(unsafe_code)]
mod backup;
mod db;
mod events;
mod migrate;
mod overlay;
mod prs;
mod resume;
mod sessions;
mod subs;
mod threads;

pub use backup::{
    AppLock, BackupError, Busy, backup_file, backup_name, restore, rotate, schema_version, verify,
};
pub use db::{Db, StorageError, private_data_dir, use_lock_path};
pub use migrate::migrate;
pub use overlay::OverlayRow;
pub use prs::PrTrackerRow;
pub use resume::{ResumeRow, ResumeState};
pub use sessions::{SessionFilter, SessionRow, SessionStatus};
pub use subs::{SUB_HOST_LOCATION, SubRow};
pub use threads::ThreadRow;

pub type Result<T> = std::result::Result<T, StorageError>;
