#![forbid(unsafe_code)]
//! Session lifecycle, FIFO spawn queue, zero-token watchdog, auto-archive.
mod agent_ids;
pub mod allow;
pub mod archive;
pub mod branch_here;
pub mod checkouts;
mod clone_flow;
mod cloud_follow;
mod csid;
pub mod grants;
pub mod handoff;
pub mod hooks;
pub mod loop_send;
pub mod narro;
mod orchestrator;
mod pr_urls;
pub mod project_thread;
pub mod queue;
mod quiet;
pub mod remote_control;
pub mod resume;
pub mod review;
pub mod service;
pub mod tree;
pub mod watchdog;

pub use agent_ids::agent_home_for;
pub use allow::AllowSuggestion;
pub use clone_flow::{CheckoutHow, CheckoutReader, CloneJob};
pub use cloud_follow::{ATTACH_UNAVAILABLE, CloudFollow};
pub use orchestrator::{
    AskedPrompt, Clock, Deps, GroupEdit, OrchError, Orchestrator, OverlayEdit, ProcProbe,
    ProfileLaunch, SYNC_HOLD, SpawnRequest, SystemClock, TestClock, error_chain,
    no_checkout_message,
};
pub use project_thread::{ThreadHint, ThreadHow, ThreadOutcome};
pub use resume::ResumeEntry;

/// Policy verdicts for display ([`Orchestrator::policy_verdicts`]).
pub use neil_github::{GhAction, PolicyVerdict};
