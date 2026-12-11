//! The Home views' store in the real app (6.8-6.10): local metadata is the database's; the
//! planner, running a plan, accounts and login are added by the view lane (V2).
use crate::wire::Wire;
use neil_core::project::{ActivityId, ProjectId};
use neil_tui::views::home::store::{Snapshot, Store};
use std::sync::Arc;

pub struct DesktopStore {
    pub w: Arc<Wire>,
}

impl DesktopStore {
    pub fn new(w: Arc<Wire>) -> Self {
        Self { w }
    }
}

impl Store for DesktopStore {
    fn snapshot(&self) -> Result<Snapshot, String> {
        self.w.db.snapshot()
    }
    fn file(&self, a: ActivityId, to: Option<ProjectId>) -> Result<(), String> {
        self.w.db.file(a, to)
    }
    fn create_project(&self, n: &str, note: &str, repos: &[String]) -> Result<ProjectId, String> {
        self.w.db.create_project(n, note, repos)
    }
}
