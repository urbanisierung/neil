#![forbid(unsafe_code)]
//! Session backends: PTY host, `claude --cloud` CLI, local `claude`, local `opencode`, fleet
//! router, fake,
//! direct-API stub.
mod backend;
mod cloud_cli;
mod direct_api;
mod fake;
mod fleet;
mod local_claude;
mod local_opencode;
mod pty;
mod tree;

pub use backend::*;
pub use cloud_cli::{
    CLOUD_ARGS, CLOUD_ENV_VAR, CloudCliBackend, CommandLine, MAX_PROMPT_ARG, prompt_arg,
    prompt_bytes, prompt_text_ok,
};
pub use direct_api::DirectApiBackend;
pub use fake::FakeBackend;
pub use fleet::FleetBackend;
pub use local_claude::{LOCAL_FORBIDDEN_ARGS, LocalClaudeBackend};
pub use local_opencode::LocalOpencodeBackend;
pub use pty::PtyHost;
