//! Session detail (WP6 of `docs/design/ui-redesign/round-3.md`): the COMMITS and FILES lists
//! of one session, loaded off the UI thread, cached, rate-limit friendly. Pure: no I/O here;
//! the fetch lives in `neil_github::detail`, the driver (spawn + repaint) in the GUI.
//!
//! # Interface (what the brief renders from)
//! * [`Loader`] — one per app. `select(id, last_change, now_ms)` on selection change
//!   (never blocks; the brief paints from the board row first). A timer calls
//!   `due(now_ms)`; `Some(`[`Request`]`)` means "run `neil_github::detail::fetch` on the
//!   blocking thread, then `finish(&req, outcome, now_ms)`". `prefetch(id, last_change)`
//!   gives the next `g` target's request.
//! * [`Loader::view`]`(id, last_change)` -> [`Block`]: `Loading` (draw a static skeleton of
//!   [`SKELETON_COMMITS`] / [`SKELETON_FILES`] rows so height never jumps), `Ready(`
//!   [`Lists`]`)` or `Failed{cause}` (only the list block turns yellow, others stay).
//! * [`Lists`]: `commits` (newest first, max 50), `files` (max 300), totals, `+`/`−`.
//! * At most one load per rest ([`REST_MS`] = 120 ms); results of an older generation are
//!   dropped; cache holds [`CACHE_MAX`] = 32 sessions (LRU); entry refreshed only when the
//!   board row's `last_change` moved (then an ETag request: a 304 costs no rate limit).
use serde_json::Value;
use std::sync::Arc;

pub const REST_MS: u64 = 120;
pub const CACHE_MAX: usize = 32;
/// A failed load is retried after this long, never on every rest.
pub const RETRY_FAILED_MS: u64 = 30_000;
pub const SKELETON_COMMITS: usize = 5;
pub const SKELETON_FILES: usize = 5;
pub const MAX_COMMITS: usize = 50;
pub const MAX_FILES: usize = 300;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitRow {
    pub sha7: String,
    pub subject: String,
    /// Unix seconds, 0 when unknown.
    pub at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRow {
    pub path: String,
    /// `A` added, `M` modified, `D` removed, `R` renamed, `?` untracked/other.
    pub status: char,
    pub additions: u32,
    pub deletions: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lists {
    pub commits: Vec<CommitRow>,
    pub files: Vec<FileRow>,
    /// Commits ahead of the base (may exceed `commits.len()`).
    pub total_commits: u64,
    pub total_files: u64,
    pub additions: u64,
    pub deletions: u64,
}

/// What a finished load reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Fresh { lists: Lists, etag: Option<String> },
    NotModified,
    Failed { cause: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Loading,
    Ready(Arc<Lists>),
    Failed { cause: String },
}

/// One load to run. `generation` ties the result to the selection that asked for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    pub generation: u64,
    pub prefetch: bool,
    pub last_change: i64,
    /// ETag of the cached reply, for a conditional GET.
    pub etag: Option<String>,
}

/// Parses a GitHub compare reply. `last_page` is an optional later page used only for the
/// newest commits when the branch is more than one page ahead.
pub fn parse_compare_detail(page1: &str, last_page: Option<&str>) -> Option<Lists> {
    let v: Value = serde_json::from_str(page1).ok()?;
    let commit_rows = |v: &Value| -> Vec<CommitRow> {
        v["commits"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|c| CommitRow {
                        sha7: c["sha"].as_str().unwrap_or("").chars().take(7).collect(),
                        subject: c["commit"]["message"]
                            .as_str()
                            .and_then(|m| m.lines().next())
                            .unwrap_or("")
                            .to_string(),
                        at: c["commit"]["committer"]["date"]
                            .as_str()
                            .and_then(crate::cloud_discovery::parse_time)
                            .unwrap_or(0),
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut commits = match last_page.and_then(|p| serde_json::from_str::<Value>(p).ok()) {
        Some(l) => commit_rows(&l),
        None => commit_rows(&v),
    };
    commits.reverse(); // GitHub lists oldest first
    commits.truncate(MAX_COMMITS);
    let files_json = v["files"].as_array().cloned().unwrap_or_default();
    let mut files: Vec<FileRow> = files_json
        .iter()
        .map(|f| FileRow {
            path: f["filename"].as_str().unwrap_or("").to_string(),
            status: match f["status"].as_str().unwrap_or("") {
                "added" => 'A',
                "removed" => 'D',
                "renamed" => 'R',
                "modified" | "changed" => 'M',
                _ => '?',
            },
            additions: f["additions"].as_u64().unwrap_or(0) as u32,
            deletions: f["deletions"].as_u64().unwrap_or(0) as u32,
        })
        .collect();
    let total_files = files.len() as u64;
    let additions = files.iter().map(|f| u64::from(f.additions)).sum();
    let deletions = files.iter().map(|f| u64::from(f.deletions)).sum();
    files.truncate(MAX_FILES);
    Some(Lists {
        total_commits: v["total_commits"].as_u64().unwrap_or(commits.len() as u64),
        commits,
        files,
        total_files,
        additions,
        deletions,
    })
}

/// Files of a local working tree from `git status --porcelain=v1`.
pub fn parse_porcelain(out: &str) -> Lists {
    let files: Vec<FileRow> = out
        .lines()
        .filter(|l| l.len() > 3)
        .map(|l| {
            let (xy, rest) = l.split_at(2);
            let path = rest.trim_start();
            let path = path.rsplit(" -> ").next().unwrap_or(path);
            let status = match xy.trim().chars().next() {
                Some('A') => 'A',
                Some('M') => 'M',
                Some('D') => 'D',
                Some('R') => 'R',
                _ => '?',
            };
            FileRow {
                path: path.trim_matches('"').to_string(),
                status,
                additions: 0,
                deletions: 0,
            }
        })
        .collect();
    Lists {
        total_files: files.len() as u64,
        files: files.into_iter().take(MAX_FILES).collect(),
        ..Lists::default()
    }
}

#[derive(Clone, Debug)]
struct Entry {
    id: String,
    last_change: i64,
    etag: Option<String>,
    block: Block,
    at_ms: u64,
}

/// Selection-driven loader with a bounded LRU cache. See the module docs.
#[derive(Debug, Default)]
pub struct Loader {
    generation: u64,
    selected: Option<(String, i64)>,
    since_ms: u64,
    asked: bool,
    cache: Vec<Entry>, // most recently used last
    in_flight: Vec<String>,
}

impl Loader {
    pub fn new() -> Self {
        Self::default()
    }

    /// The selection moved (or stayed). A new id starts a new generation and rest timer.
    pub fn select(&mut self, id: &str, last_change: i64, now_ms: u64) {
        if self.selected.as_ref().map(|(i, c)| (i.as_str(), *c)) == Some((id, last_change)) {
            return;
        }
        self.generation += 1;
        self.selected = Some((id.to_string(), last_change));
        self.since_ms = now_ms;
        self.asked = false;
    }

    /// Nothing to load is selected (a table, a live terminal, a session without a branch):
    /// a rest timer still running is dropped, and so is a late result for the old selection.
    pub fn clear(&mut self) {
        if self.selected.take().is_some() {
            self.generation += 1;
        }
        self.asked = true;
    }

    /// When [`Loader::due`] can next return a request (ms clock of `select`); `None` when
    /// nothing waits for the rest.
    pub fn due_at(&self) -> Option<u64> {
        (!self.asked && self.selected.is_some()).then_some(self.since_ms + REST_MS)
    }

    /// A load for `id` is under way.
    pub fn loading(&self, id: &str) -> bool {
        self.in_flight.iter().any(|i| i == id)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn cached(&self) -> usize {
        self.cache.len()
    }

    fn wants(&self, id: &str, last_change: i64, now_ms: u64) -> Option<Option<String>> {
        if self.in_flight.iter().any(|i| i == id) {
            return None;
        }
        match self.cache.iter().find(|e| e.id == id) {
            None => Some(None),
            Some(e) => match &e.block {
                Block::Failed { .. } => {
                    (now_ms.saturating_sub(e.at_ms) >= RETRY_FAILED_MS).then_some(e.etag.clone())
                }
                _ => (e.last_change != last_change).then(|| e.etag.clone()),
            },
        }
    }

    /// The load to start now, if the selection has rested for [`REST_MS`]: at most one per
    /// selection.
    pub fn due(&mut self, now_ms: u64) -> Option<Request> {
        if self.asked || now_ms.saturating_sub(self.since_ms) < REST_MS {
            return None;
        }
        let (id, lc) = self.selected.clone()?;
        self.asked = true;
        let etag = self.wants(&id, lc, now_ms)?;
        self.in_flight.push(id.clone());
        Some(Request {
            id,
            generation: self.generation,
            prefetch: false,
            last_change: lc,
            etag,
        })
    }

    /// Request for a session the user will likely open next; `None` when cached or loading.
    pub fn prefetch(&mut self, id: &str, last_change: i64, now_ms: u64) -> Option<Request> {
        let etag = self.wants(id, last_change, now_ms)?;
        self.in_flight.push(id.to_string());
        Some(Request {
            id: id.to_string(),
            generation: self.generation,
            prefetch: true,
            last_change,
            etag,
        })
    }

    /// Stores a result. A selection load of an older generation is dropped (`false`).
    pub fn finish(&mut self, req: &Request, outcome: Outcome, now_ms: u64) -> bool {
        self.in_flight.retain(|i| i != &req.id);
        if !req.prefetch && req.generation != self.generation {
            return false;
        }
        let prev = self
            .cache
            .iter()
            .position(|e| e.id == req.id)
            .map(|i| self.cache.remove(i));
        let entry = match (outcome, prev) {
            (Outcome::Fresh { lists, etag }, _) => Entry {
                id: req.id.clone(),
                last_change: req.last_change,
                etag,
                block: Block::Ready(Arc::new(lists)),
                at_ms: now_ms,
            },
            (Outcome::NotModified, Some(mut p)) if matches!(p.block, Block::Ready(_)) => {
                p.last_change = req.last_change;
                p.at_ms = now_ms;
                p
            }
            (Outcome::NotModified, _) => Entry {
                id: req.id.clone(),
                last_change: req.last_change,
                etag: None,
                block: Block::Failed {
                    cause: "unexpected 304".into(),
                },
                at_ms: now_ms,
            },
            (Outcome::Failed { cause }, prev) => Entry {
                id: req.id.clone(),
                last_change: req.last_change,
                etag: prev.as_ref().and_then(|p| p.etag.clone()),
                // keep showing old lists? No: the block says why it failed.
                block: Block::Failed { cause },
                at_ms: now_ms,
            },
        };
        self.cache.push(entry);
        if self.cache.len() > CACHE_MAX {
            self.cache.remove(0);
        }
        true
    }

    /// What to draw now. Touches the LRU only on [`Loader::touch`] (views are `&self`).
    pub fn view(&self, id: &str) -> Block {
        self.cache
            .iter()
            .find(|e| e.id == id)
            .map_or(Block::Loading, |e| e.block.clone())
    }

    /// Marks `id` most recently used (call when it is selected and drawn).
    pub fn touch(&mut self, id: &str) {
        if let Some(i) = self.cache.iter().position(|e| e.id == id) {
            let e = self.cache.remove(i);
            self.cache.push(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> Outcome {
        Outcome::Fresh {
            lists: Lists::default(),
            etag: Some("\"e1\"".into()),
        }
    }

    #[test]
    fn clear_drops_the_rest_timer_and_late_results() {
        let mut l = Loader::new();
        l.select("a", 1, 0);
        assert_eq!(l.due_at(), Some(REST_MS));
        let r = l.due(REST_MS).unwrap();
        l.select("b", 1, 200);
        l.clear();
        assert_eq!(l.due_at(), None);
        assert!(l.due(10_000).is_none());
        assert!(!l.finish(&r, fresh(), 300));
        assert!(!l.loading("a"));
    }

    #[test]
    fn one_load_per_rest_while_j_is_held() {
        let mut l = Loader::new();
        let mut loads = 0;
        for i in 0..200u64 {
            l.select(&format!("s{i}"), 1, i * 20); // 20 ms apart: never rests
            loads += l.due(i * 20 + 5).iter().count();
        }
        assert_eq!(loads, 0);
        let r = l.due(200 * 20 + REST_MS).expect("rest -> one load");
        assert_eq!(r.id, "s199");
        assert!(l.due(200 * 20 + 5 * REST_MS).is_none(), "once per rest");
    }

    #[test]
    fn late_result_of_an_older_generation_is_dropped() {
        let mut l = Loader::new();
        l.select("a", 1, 0);
        let ra = l.due(REST_MS).unwrap();
        l.select("b", 1, 200);
        assert!(!l.finish(&ra, fresh(), 300));
        assert_eq!(l.view("a"), Block::Loading);
        let rb = l.due(200 + REST_MS).unwrap();
        assert!(l.finish(&rb, fresh(), 400));
        assert!(matches!(l.view("b"), Block::Ready(_)));
    }

    #[test]
    fn prefetch_result_is_kept_even_after_selection_moved() {
        let mut l = Loader::new();
        l.select("a", 1, 0);
        let p = l.prefetch("n", 1, 0).unwrap();
        assert!(l.prefetch("n", 1, 0).is_none(), "already loading");
        l.select("b", 1, 10);
        assert!(l.finish(&p, fresh(), 20));
        assert!(matches!(l.view("n"), Block::Ready(_)));
    }

    #[test]
    fn cache_is_bounded_and_lru() {
        let mut l = Loader::new();
        for i in 0..40 {
            let id = format!("s{i}");
            l.select(&id, 1, i * 1000);
            let r = l.due(i * 1000 + REST_MS).unwrap();
            l.finish(&r, fresh(), 0);
            l.touch("s0");
        }
        assert_eq!(l.cached(), CACHE_MAX);
        assert!(matches!(l.view("s0"), Block::Ready(_)), "touched stays");
        assert_eq!(l.view("s1"), Block::Loading, "oldest untouched evicted");
    }

    #[test]
    fn reload_only_when_last_change_moves_and_uses_etag() {
        let mut l = Loader::new();
        l.select("a", 1, 0);
        let r = l.due(REST_MS).unwrap();
        l.finish(&r, fresh(), 0);
        l.select("b", 1, 500);
        l.select("a", 1, 600);
        assert!(
            l.due(600 + REST_MS).is_none(),
            "same last_change: cache hit"
        );
        l.select("a", 2, 900);
        let r2 = l.due(900 + REST_MS).unwrap();
        assert_eq!(r2.etag.as_deref(), Some("\"e1\""));
        assert!(l.finish(&r2, Outcome::NotModified, 1000));
        assert!(matches!(l.view("a"), Block::Ready(_)));
    }

    #[test]
    fn failure_shows_cause_and_retries_slowly() {
        let mut l = Loader::new();
        l.select("a", 1, 0);
        let r = l.due(REST_MS).unwrap();
        l.finish(
            &r,
            Outcome::Failed {
                cause: "HTTP 403".into(),
            },
            1000,
        );
        assert_eq!(
            l.view("a"),
            Block::Failed {
                cause: "HTTP 403".into()
            }
        );
        l.select("b", 1, 2000);
        l.select("a", 1, 3000);
        assert!(l.due(3000 + REST_MS).is_none());
        l.select("b", 1, 40_000);
        l.select("a", 1, 41_000);
        assert!(l.due(41_000 + REST_MS).is_some());
    }

    #[test]
    fn parses_compare_newest_first_with_files() {
        let j = r#"{"total_commits":2,"commits":[
          {"sha":"aaaaaaaaaa","commit":{"message":"first\n\nbody","committer":{"date":"2026-01-01T00:00:00Z"}}},
          {"sha":"bbbbbbbbbb","commit":{"message":"second","committer":{"date":"2026-01-02T00:00:00Z"}}}],
          "files":[{"filename":"a.rs","status":"added","additions":10,"deletions":0},
                   {"filename":"b.rs","status":"modified","additions":2,"deletions":3}]}"#;
        let l = parse_compare_detail(j, None).unwrap();
        assert_eq!(l.commits[0].subject, "second");
        assert_eq!(l.commits[0].sha7, "bbbbbbb");
        assert_eq!((l.additions, l.deletions, l.total_files), (12, 3, 2));
        assert_eq!(l.files[0].status, 'A');
        assert!(parse_compare_detail("nope", None).is_none());
    }

    #[test]
    fn parses_porcelain() {
        let l = parse_porcelain(" M src/a.rs\n?? new.txt\nR  old -> new\n");
        assert_eq!(l.files.len(), 3);
        assert_eq!(l.files[2].path, "new");
        assert_eq!(l.files[2].status, 'R');
        assert_eq!(l.files[1].status, '?');
    }
}
