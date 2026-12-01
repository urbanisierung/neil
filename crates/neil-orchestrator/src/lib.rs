#![forbid(unsafe_code)]
//! Session lifecycle, FIFO spawn queue, zero-token watchdog, auto-archive.
pub mod archive;
mod orchestrator;
pub mod queue;
pub mod tree;
pub mod watchdog;

pub use orchestrator::{
    Clock, Deps, OrchError, Orchestrator, SpawnRequest, SystemClock, TestClock,
};
