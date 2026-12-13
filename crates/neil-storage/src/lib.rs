#![forbid(unsafe_code)]
mod activity_state;
mod artifacts;
mod backup;
mod bulk;
mod db;
mod diary;
mod events;
mod grants;
mod groups;
mod hub;
mod ingest;
pub mod instances;
mod limits;
mod links;
mod mention;
mod migrate;
mod names;
mod overlay;
mod pr_subs;
mod projects;
mod prs;
pub mod reset;
mod resume;
mod retention;
mod review_loop;
mod routines;
mod row_overlay;
mod sessions;
mod shell;
mod subs;
mod thread_watch;
mod threads;
mod usage;

pub use activity_state::MAX_SPEC;
pub use artifacts::ArtifactRow;
pub use backup::{
    AppLock, BackupError, Busy, backup_file, backup_name, restore, rotate, schema_version, verify,
};
pub use db::{Db, StorageError, WriteFault, private_data_dir, use_lock_path};
pub use diary::{LearningRow, SessionSummaryRow, TopicRow};
pub use grants::GrantRow;
pub use groups::{GroupId, GroupRow, GroupSource};
pub use hub::{ExtPrRow, WatchPrRow};
pub use ingest::Ingest;
pub use limits::{LimitRow, LimitSnapshot, UsageHourRow};
pub use links::{LINK_KINDS, LinkRow};
pub use mention::{
    MentionIn, MentionRow, MentionState, MentionThread, MentionUpsert, should_notify,
};
pub use migrate::migrate;
pub use names::SessionNameRow;
pub use overlay::OverlayRow;
pub use pr_subs::{
    CONDITIONS, DRAFT_MODES, PR_SUB_DEFAULT_SECS, PR_SUB_MIN_SECS, PrMatch, PrSubRow,
};
pub use projects::{
    ActivityEventRow, ActivityRow, ActivityScope, MAX_EVENTS as ACTIVITY_MAX_EVENTS, ProjectRow,
    SyncStats,
};
pub use prs::PrTrackerRow;
pub use resume::{ResumeRow, ResumeState};
pub use retention::{RetentionLimits, RetentionStats};
pub use review_loop::{LoopRow, MAX_FINDING_CHARS, MAX_FINDINGS};
pub use row_overlay::{DigestFacts, DueReminder, MAX_REMIND_TEXT, RowOverlay};
pub use sessions::{ArchiveCandidate, SessionFilter, SessionRow, SessionStatus};
pub use shell::{
    MAX_PER_SESSION as SHELL_MAX_PER_SESSION, MAX_TOTAL as SHELL_MAX_TOTAL, NewShellCommand,
    ShellCommandRow,
};
pub use subs::{SUB_HOST_LOCATION, SubRow};
pub use thread_watch::{ThreadWatchRow, step_key};
pub use threads::ThreadRow;
pub use usage::{UsageAgg, UsageDayRow, UsageFileRow, UsageGroup};

pub type Result<T> = std::result::Result<T, StorageError>;
