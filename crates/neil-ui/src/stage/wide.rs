//! The wide Triage (stage-spec §6.4, §4.1 "wide ≥ 1600: main + up next 400 + right 440")
//! and the main column's terminal budget (§6.1; backlog B5).
//!
//! The third column: the next seven items of the queue, read only (the same row form as the
//! Up next block of the right column, which it replaces), and the fleet by repository and
//! state. The counts are the queue's own ([`crate::stage::queue::Counts`], one count
//! function, §3.1, I16); the words are the state words of the Sessions lens
//! ([`crate::stage::lens::STATES`], `asks` first). A row holds a repository name, titles,
//! kinds and counts: never question text (I10). Seeing a repository's state mix costs no
//! key. Made when the pane is made (data change), never per frame.
//!
//! Readings:
//! - **Up next** is the items after the one on the stage, as in the right column; the item
//!   on the stage is never in it.
//! - **The fleet** lists the repositories that need the person first, at most
//!   [`FLEET_ROWS`]; the rest is one `+n repositories` line (node budget).
//! - **The terminal lines** of the main column fill the height the recap leaves
//!   ([`term_lines`]); the line count is a number of the window height, so it changes with a
//!   resize and not with a frame.
use super::{
    age,
    fit::{LINE_H, StageClass},
    lens::STATES,
    line::kind_tag,
    pane::{TERMINAL_LINES, UpNextRow, item_mark},
    queue::{Counts, Queue, QueueItem},
};

/// Items of the up-next column (§6.4).
pub const UP_NEXT_WIDE_ROWS: usize = 7;
/// Repositories of the fleet table before `+n repositories`.
pub const FLEET_ROWS: usize = 12;
/// Most terminal lines of a main column (node budget: a line is two nodes).
pub const TERMINAL_LINES_MAX: usize = 60;
/// Height of a terminal line in the main column (`.stage-tl`, 12 px text).
pub const TERMINAL_LINE_PX: f32 = 16.0;
/// What the recap block costs in height: padding, caption and gaps, then a line each.
const RECAP_BASE_PX: f32 = 20.0 + 17.0 + 12.0;
const RECAP_LINE_PX: f32 = 20.0;
/// Height of a Changed block under the recap (no room beside it): its frame and a row each.
const CHANGED_BASE_PX: f32 = 20.0 + 17.0 + 12.0 + 6.0;
const CHANGED_ROW_PX: f32 = 31.0;

/// The words over the five count columns, in the order of the Sessions lens head.
pub const FLEET_WORDS: [&str; 5] = [
    STATES[0].3,
    STATES[1].3,
    STATES[2].3,
    STATES[3].3,
    STATES[4].3,
];

/// One repository of the fleet table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetRow {
    /// `acme/api`; `no repository` for sessions with none.
    pub repo: String,
    /// asks, stuck, review, moving, quiet ([`FLEET_WORDS`]).
    pub counts: [usize; 5],
}

/// The third column of the wide Triage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WideVm {
    pub up_next: Vec<UpNextRow>,
    /// The words over the count cells.
    pub words: [&'static str; 5],
    pub fleet: Vec<FleetRow>,
    /// Repositories after [`FLEET_ROWS`].
    pub more: usize,
}

/// The five counts of a repository in the order of [`FLEET_WORDS`].
pub fn state_counts(c: &Counts) -> [usize; 5] {
    [c.asks, c.stuck, c.review, c.moving, c.quiet]
}

/// Whether a window of this width has the third column.
pub fn applies(class: StageClass) -> bool {
    class == StageClass::Wide
}

/// The next items after the one at `at` (the head when none is on the stage), read only.
pub fn up_next(items: &[QueueItem], at: Option<usize>, now: i64) -> Vec<UpNextRow> {
    (items.iter())
        .skip(at.map_or(0, |i| i + 1))
        .take(UP_NEXT_WIDE_ROWS)
        .map(|i| UpNextRow {
            tag: kind_tag(i.kind),
            title: i.title.clone(),
            wait: age::wait_text(i.since, now, i.wait_at_least),
            detail: String::new(),
            mark: item_mark(i.kind),
        })
        .collect()
}

/// The column for the queue `q`, with the item on the stage at `at`.
pub fn column(q: &Queue, at: Option<usize>, now: i64) -> WideVm {
    let fleet = (q.fleet.iter())
        .take(FLEET_ROWS)
        .map(|(repo, c)| FleetRow {
            repo: if repo.is_empty() {
                "no repository".to_string()
            } else {
                repo.clone()
            },
            counts: state_counts(c),
        })
        .collect();
    WideVm {
        up_next: up_next(&q.items, at, now),
        words: FLEET_WORDS,
        fleet,
        more: q.fleet.len().saturating_sub(FLEET_ROWS),
    }
}

/// How many terminal lines the main column of a window `win_h` px high has room for under
/// a recap of `recap` lines (0: none) and, when it is not beside the recap, a Changed block
/// of `changed` rows. At least [`TERMINAL_LINES`] (the lines of an unsized pane), at most
/// [`TERMINAL_LINES_MAX`].
pub fn term_lines(win_h: f32, recap: usize, changed: usize) -> usize {
    term_lines_in(win_h, recap, changed, false)
}

/// [`term_lines`] where Changed sits beside the recap (§6.1): the pair is as high as the
/// taller of the two, not both.
pub fn term_lines_in(win_h: f32, recap: usize, changed: usize, beside: bool) -> usize {
    // The Line, the pane head (44), the action row (36), the column's padding (2 × 14), the
    // block's border and its padding (2 × 8), and the gaps between blocks (12).
    let chrome = LINE_H as f32 + 44.0 + 36.0 + 28.0 + 2.0 + 16.0 + 12.0 - 100.0;
    let recap_px = if recap > 0 {
        RECAP_BASE_PX + RECAP_LINE_PX * recap as f32
    } else {
        0.0
    };
    let changed_px = if changed > 0 {
        CHANGED_BASE_PX + CHANGED_ROW_PX * changed as f32
    } else {
        0.0
    };
    let above = match beside {
        true => recap_px.max(changed_px),
        false => recap_px + changed_px,
    };
    let room = win_h - chrome - above;
    let n = (room / TERMINAL_LINE_PX).floor().max(0.0) as usize;
    n.clamp(TERMINAL_LINES, TERMINAL_LINES_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_column_is_for_the_wide_class_only() {
        assert!(applies(StageClass::of(1600.0)));
        for w in [1599.0, 1440.0, 1100.0, 900.0, 600.0] {
            assert!(!applies(StageClass::of(w)), "{w}");
        }
    }

    #[test]
    fn the_words_are_the_state_words_of_the_head() {
        assert_eq!(FLEET_WORDS, ["asks", "stuck", "review", "moving", "quiet"]);
    }

    #[test]
    fn beside_the_recap_changed_costs_the_taller_of_the_two() {
        let stacked = term_lines_in(1200.0, 3, 5, false);
        let beside = term_lines_in(1200.0, 3, 5, true);
        assert!(beside > stacked);
        assert_eq!(beside, term_lines_in(1200.0, 0, 5, true));
    }

    #[test]
    fn the_terminal_fills_the_height_the_recap_leaves() {
        let tall = term_lines(1000.0, 0, 0);
        let with_recap = term_lines(1000.0, 6, 0);
        let with_changed = term_lines(1000.0, 6, 5);
        assert!(
            tall > with_recap && with_recap > with_changed,
            "{tall} {with_recap} {with_changed}"
        );
        // 900 px: more than the 5 lines of B5, inside the node budget.
        let n = term_lines(900.0, 0, 0);
        assert!((TERMINAL_LINES..=TERMINAL_LINES_MAX).contains(&n), "{n}");
        // A tiny window keeps the floor, a huge one the cap.
        assert_eq!(term_lines(100.0, 6, 5), TERMINAL_LINES);
        assert_eq!(term_lines(100_000.0, 0, 0), TERMINAL_LINES_MAX);
        // The same height gives the same count: nothing per frame.
        assert_eq!(term_lines(1000.0, 3, 0), term_lines(1000.0, 3, 0));
    }
}
