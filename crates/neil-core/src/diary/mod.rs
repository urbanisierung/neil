//! Diary model (hub plan 3 §3.6, D4, D8, D9): sessions grouped over time (ISO weeks → days) and
//! by topic (area → topic), cross-session search, topic paths, learning capture and the
//! read-only memory listing. Renderer-free and I/O-free except [`memory`].
//!
//! The app fills [`Data`] from the database (`apps/neil-desktop/src/hub/diary.rs`); the view
//! (`neil-ui`) only reads it.
pub mod memory;
mod model;

pub use model::{
    Area, Day, Learning, PathError, Topic, TopicNode, Week, area_of, learning_matches,
    matches_entry, parse_learning, parse_topic_path, timeline, topic_path, topics_tree,
};

/// One session as the diary shows it ("an entry is a session").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub repo: Option<String>,
    /// Local filesystem path of a local session (`CLAUDE.md` and memory live here).
    pub work_dir: Option<String>,
    pub profile: String,
    /// `local` | `cloud`.
    pub location: String,
    /// Unix seconds.
    pub created_at: i64,
    pub updated_at: i64,
    pub archived: bool,
    pub topic: Option<i64>,
    /// `user` | `inherited` | `proposed`.
    pub topic_origin: Option<String>,
    pub note: Option<String>,
    pub summary: Option<String>,
    /// `user` | `proposed` | `accepted`.
    pub summary_origin: Option<String>,
    /// Titles of the session's pull requests.
    pub pr_titles: Vec<String>,
    /// `merged #482`, `PR open`, `no PR`, or empty while the session is active.
    pub outcome: String,
    /// `~$3.10` (an estimate), or empty when unknown.
    pub cost: String,
    /// The estimate behind `cost`, for sums per topic.
    pub cost_usd: Option<f64>,
}

/// Everything the Diary view and the Ledger "Learnings" mode show, as loaded by the app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    pub entries: Vec<Entry>,
    pub topics: Vec<Topic>,
    pub learnings: Vec<Learning>,
    /// Seconds east of UTC used to turn timestamps into local days.
    pub offset: i32,
    /// Today as `YYYY-MM-DD` (local), for the "today" mark.
    pub today: String,
}

#[cfg(test)]
mod tests;
