#![forbid(unsafe_code)]
//! Session backends: PTY host, `claude --cloud` CLI, local `claude`, local `opencode`, fleet
//! router, fake,
//! direct-API stub.
mod backend;
mod claude_hooks;
mod cloud_cli;
mod cloud_host;
mod cloud_send;
mod direct_api;
mod fake;
mod fleet;
#[cfg(unix)]
pub mod holder;
mod local_agent;
mod local_claude;
mod local_opencode;
mod pty;
mod shell;
mod shell_hooks;
pub mod term_history;
mod tree;

pub use backend::*;

/// Default time a kept session's holder lives with no Neil attached.
pub const HOLDER_TTL: std::time::Duration = std::time::Duration::from_secs(12 * 3600);
pub use claude_hooks::{
    HookLayer, add_allow, hook_settings, layered_settings, prepare_hooks_dir, remove_hook_settings,
    settings_path,
};
pub use cloud_cli::{
    CLOUD_ARGS, CloudCliBackend, CommandLine, MAX_PROMPT_ARG, prompt_arg, prompt_bytes,
    prompt_text_ok,
};
pub use cloud_host::{
    CLOUD_HOST_ARGS, CloudHostError, CloudHostSpec, CloudList, USAGE_TIMEOUT,
    command_for as cloud_host_command, list_sessions as list_cloud_sessions,
    transcript as cloud_transcript,
};
pub use cloud_send::{
    CloudSendError, CloudSendSpec, MAX_SEND as MAX_CLOUD_SEND, send as cloud_send,
};
pub use direct_api::DirectApiBackend;
pub use fake::FakeBackend;
pub use fleet::FleetBackend;
pub use local_agent::LocalAgentBackend;
pub use local_claude::{LOCAL_FORBIDDEN_ARGS, LocalClaudeBackend};
pub use local_opencode::LocalOpencodeBackend;
pub use pty::PtyHost;
pub use shell::{
    argv_builder, remote_control_command, remote_control_name, shell_builder, shell_command,
};
pub use shell_hooks::{ManualShell, manual_shell, new_nonce};
