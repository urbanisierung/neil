#![forbid(unsafe_code)]
//! GitHub routing, policy (keelstack/bosun), PR snapshots, review flow, tracker.
pub mod copilot;
pub mod detail;
pub mod ext_prs;
pub mod gh;
pub mod issue;
pub mod loop_flow;
pub mod policy;
pub mod pr_detail;
pub mod pr_subs;
pub mod pr_task;
pub mod pr_watch;
pub mod review_flow;
pub mod routing;
pub mod run;
pub mod tracker;

pub use gh::{
    CheckRun, GhClient, GhError, PrSnapshot, parse_check_runs, parse_checks, parse_checks_detail,
    parse_pr_view, pr_refs_in,
};
pub use policy::{
    ActionArgs, GhAction, PolicyError, PolicyKind, PolicyVerdict, permits, permits_repo, shape_for,
    verdict, verdicts,
};
pub use pr_task::{error_lines, first_failure};
pub use review_flow::{
    Advance, ReviewStep, advance, auto_merge_op, complete_step, next_step, step_key,
};
pub use routing::{glob_match, route_repo};
pub use tracker::to_tracker_event;
