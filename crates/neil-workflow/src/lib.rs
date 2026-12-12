#![forbid(unsafe_code)]
//! Workflows: declarative, repeatable tasks (see `docs/WORKFLOWS.md`).
pub mod cron;
pub mod def;
pub mod discover;
pub mod dur;
pub mod engine;
pub mod history;
pub mod host;
pub mod kinds;
pub mod proc;
pub mod redact;
pub mod sched;
pub mod schedule;
pub mod template;
pub mod validate;

pub use def::{Step, Trigger, Workflow};
pub use discover::{
    LoadError, Loaded, Origin, discover, ignored_repo_files, load_file, repo_dir,
    repo_files_warning, user_dir, user_dirs, user_dirs_from,
};
pub use engine::{Engine, LogLine, RunOpts, RunReport, StepReport};
pub use history::History;
pub use host::{ClaudeReq, GhRead, GhWrite, Host, ProcOut, ProcSpec, SessionState};
pub use kinds::{Outputs, Registry, StepCx, StepKind};
pub use sched::Scheduler;
pub use validate::{validate, warnings};
