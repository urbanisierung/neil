#![forbid(unsafe_code)]
//! Session backends: PTY host, `claude --cloud` CLI, fake, direct-API stub.
mod backend;
mod cloud_cli;
mod direct_api;
mod fake;
mod pty;

pub use backend::*;
pub use cloud_cli::{
    CLOUD_ARGS, CLOUD_ENV_VAR, CloudCliBackend, CommandLine, prompt_bytes, prompt_text_ok,
};
pub use direct_api::DirectApiBackend;
pub use fake::FakeBackend;
pub use pty::PtyHost;
