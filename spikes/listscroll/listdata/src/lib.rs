//! "listscroll" workload: 2,000 session rows shaped like the sessions lens row
//! (`crates/neil-ui/src/gui/lens.rs` `LensLine`, plain session row: mark, title, repo,
//! branch, PR badge, reason, unread dot, age), a fixed per-frame schedule (scroll offset,
//! selected row) and the windowing math every spike uses (the app windows in neutral code,
//! `view::lens_window`; here it is a pixel window over fixed-height rows).
//!
//! Measurement helpers (Stats, timed, first_frame, thread_cpu) are re-used from `termgrid`
//! so the numbers mean the same as in round 1.
pub use termgrid::{Rng, Stats, first_frame, thread_cpu, timed};

pub const N: usize = 2000;
pub const W: u32 = 1600;
pub const H: u32 = 1000;
pub const ROW_H: u32 = 28;
/// The lens head bar above the rows.
pub const HEAD_H: u32 = 36;
pub const VIEW_H: u32 = H - HEAD_H;
pub const FRAMES: usize = 600;
/// Frames 0..SCROLL_FRAMES scroll at constant speed from the top to the bottom; the rest
/// move the selection up one row per frame from the last row (keep-in-view scrolls).
pub const SCROLL_FRAMES: usize = 500;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Blocked,
    Stuck,
    Ready,
    Flowing,
    Rest,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub id: u32,
    pub mark: Mark,
    pub title: String,
    pub repo: &'static str,
    pub branch: String,
    pub pr: String,
    pub reason: &'static str,
    pub unread: bool,
    pub age: String,
}

const VERBS: &[&str] = &[
    "Fix", "Add", "Paginate", "Refactor", "Speed up", "Port", "Remove", "Document", "Test",
    "Split", "Cache", "Retry", "Wire up", "Rename", "Harden",
];
const NOUNS: &[&str] = &[
    "list endpoints", "the session rail", "PTY resize handling", "glyph atlas eviction",
    "OAuth refresh", "the inbox filter", "webhook retries", "flaky CI on macOS",
    "the brief generator", "keyboard focus in dialogs", "S3 upload limits", "the lens pager",
    "billing export", "release notes", "dark theme contrast", "Slack thread sync",
];
const TAILS: &[&str] = &["", "", " for v2", " (follow-up)", " behind a flag", " in the worker", " — part 2"];
const REPOS: &[&str] = &[
    "neil", "api-gateway", "web-app", "billing", "infra", "docs-site", "mobile", "ingest",
    "auth-service", "data-pipeline",
];
const REASONS: &[&str] = &[
    "waiting for review", "asks a question", "tests failing", "ready to merge", "working",
    "idle 2h", "needs approval", "", "",
];

pub fn fleet() -> Vec<Session> {
    let mut r = Rng::new(0x1157_5c20_11ab);
    let mut pick = |n: usize| r.below(n as u64) as usize;
    (0..N)
        .map(|i| {
            let mark = match pick(10) {
                0 => Mark::Blocked,
                1 => Mark::Stuck,
                2 | 3 => Mark::Ready,
                4..=6 => Mark::Flowing,
                _ => Mark::Rest,
            };
            let title = format!("{} {}{}", VERBS[pick(VERBS.len())], NOUNS[pick(NOUNS.len())], TAILS[pick(TAILS.len())]);
            let branch = format!("claude/{}-{:04x}", NOUNS[pick(NOUNS.len())].split(' ').last().unwrap_or("x"), pick(0xffff));
            let pr = if pick(3) == 0 { String::new() } else { format!("#{} {}", 1000 + pick(9000), ["open", "draft", "merged"][pick(3)]) };
            let age = match pick(4) {
                0 => format!("{}m", 1 + pick(59)),
                1 => format!("{}h", 1 + pick(23)),
                2 => format!("{}d", 1 + pick(30)),
                _ => format!("{}w", 1 + pick(8)),
            };
            Session {
                id: i as u32,
                mark,
                title,
                repo: REPOS[pick(REPOS.len())],
                branch,
                pr,
                reason: REASONS[pick(REASONS.len())],
                unread: pick(5) == 0,
                age,
            }
        })
        .collect()
}

/// (scroll offset in px, selected row) of frame `f`.
pub fn schedule(f: usize) -> (u32, usize) {
    let max = N as u32 * ROW_H - VIEW_H;
    if f < SCROLL_FRAMES {
        let s = (max as u64 * f as u64 / (SCROLL_FRAMES as u64 - 1)) as u32;
        (s.min(max), 3)
    } else {
        // Keyboard path: Up from the last row, the window follows (keep in view).
        let sel = N - 1 - (f - SCROLL_FRAMES);
        (max.min(sel as u32 * ROW_H), sel)
    }
}

/// The rows a window shows at `scroll`: first row, row count, and how many px of the
/// first row are above the top (the paint offset is `-y_off`).
pub struct Window {
    pub first: usize,
    pub count: usize,
    pub y_off: u32,
}

pub fn window(scroll: u32) -> Window {
    let first = (scroll / ROW_H) as usize;
    let y_off = scroll % ROW_H;
    let count = ((VIEW_H + y_off).div_ceil(ROW_H) as usize).min(N - first);
    Window { first, count, y_off }
}

pub fn mark_rgb(m: Mark) -> [u8; 3] {
    match m {
        Mark::Blocked => [0xf2, 0x55, 0x5a],
        Mark::Stuck => [0xf2, 0xc0, 0x37],
        Mark::Ready => [0x5b, 0x8c, 0xff],
        Mark::Flowing => [0x3f, 0xb9, 0x7f],
        Mark::Rest => [0x67, 0x6a, 0x75],
    }
}

/// Theme (neil.css dark tokens).
pub mod theme {
    pub const BG: [u8; 3] = [0x0c, 0x0d, 0x10];
    pub const PANEL: [u8; 3] = [0x12, 0x13, 0x18];
    pub const FG: [u8; 3] = [0xe7, 0xe8, 0xec];
    pub const DIM: [u8; 3] = [0xa9, 0xac, 0xb8];
    pub const FAINT: [u8; 3] = [0x91, 0x94, 0xa0];
    pub const ACC: [u8; 3] = [0x8a, 0xa6, 0xff];
    pub const SEL: [u8; 3] = [0x1c, 0x23, 0x33];
    pub const BADGE: [u8; 3] = [0x24, 0x30, 0x50];
    pub const BD: [u8; 3] = [0x23, 0x25, 0x2e];
}

/// Column layout of a row in px (the lens CSS widths): x and width of each cell, so the
/// hand-rolled spikes and egui place the same boxes Blitz computes with flexbox.
pub mod cols {
    pub const PAD_L: f32 = 14.0;
    pub const MARK: f32 = 10.0;
    pub const GAP: f32 = 8.0;
    pub const REPO_W: f32 = 110.0;
    pub const BRANCH_W: f32 = 190.0;
    pub const PR_W: f32 = 110.0;
    pub const REASON_W: f32 = 150.0;
    pub const UNREAD_W: f32 = 6.0;
    pub const AGE_W: f32 = 72.0;
    pub const PAD_R: f32 = 10.0;
}
