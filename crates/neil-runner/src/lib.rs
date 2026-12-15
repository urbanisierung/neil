#![forbid(unsafe_code)]
//! The only commands Neil may execute (besides the session PTY), plus the CAS
//! write verifier, PTY guard, redaction and secret handling.
pub mod exec;
pub mod feedback;
pub mod guard;
pub mod ready;
pub mod redact;
pub mod runner;
pub mod secret;
pub mod shape;
pub mod write;

pub use exec::{Exec, MockExec, Output, ProcessExec};
pub use guard::{
    Answer, GuardError, GuardSource, MAX_BLOCK, MenuDigit, PtyGuard, check_guard, sanitize_block,
    sanitize_line,
};
pub use redact::{
    MIN_REGISTERED_LEN, Redactor, redact_command, register_env_secrets, register_secret,
};
pub use runner::{Runner, RunnerError, RunnerPolicy};
pub use secret::Secret;
pub use shape::{
    ApiPath, ArgError, Body, BranchName, ClaudeBranch, CloudSessionRef, Etag, Label, Login,
    PrSearchRole, RelPath, Rendered, SafeDir, Shape, WorkflowRef, bot_login_matches, deny_scan,
    deny_scan_argv,
};
pub use write::{
    Precondition, Verify, WriteJournal, WriteOp, WriteOutcome, WriteState, body_sha256,
};
