//! The pane view-model (stage-spec §4.3 pane anatomy, §4.4 block priority, §6 Triage, §9.7
//! the lock, §12.3 keys on an object, §17; PLAN phase 7). Feature-free and pure: the GUI
//! maps a [`PaneVm`] to the `Pane` component and holds no logic.
//!
//! [`screen`] is the one entry: what the stage body shows, a pane ([`PaneVm`]) or the
//! stage without an item ([`ClearVm`]). It is computed when the state changes, never per
//! frame, and it is `O(visible)`: it reads the pane in focus, its session's view and
//! screen, and a few rows of the queue; nothing scans the fleet. Every count of rows is
//! bounded ([`TERMINAL_LINES`], [`FACTS_ROWS`], [`UP_NEXT_ROWS`], [`CHANGED_ROWS`],
//! [`RECAP_LINES`], [`OPTIONS_MAX`]).
//!
//! **The action row** ([`ActionRow`], §4.3) is one chip list per object kind and state.
//! Every chip comes from the registry: its chord from the scope that has the keyboard
//! ([`super::scope`]), its words from the action. Order: the registry's row order
//! ([`Scope::row_keys`]; the first chip is the primary act), then `.` and `,`. A chip is
//! there only when its key acts now (the test of the `.` list, [`dot::can_act`], and the
//! answer set of the question on the screen). [`fit_row`] drops chips whole from the end;
//! the `.` chip then says `all actions (+n)`; `.` and `,` are never dropped.
//!
//! Readings (the choice that keeps the spec's rules):
//! - **One chip for a run of keys with one action**: `y n select`, `1–3 select`,
//!   `Alt+1–2 shell tab` (§12.3 writes them so). `n` of `(+n)` counts chips.
//! - **`Enter send` with nothing selected** is not in the row (§18: a chip is drawn only
//!   when its key acts; B26 settled §6.2 that way). No chip is inert.
//! - **A field, a confirm, the lock, the `.` list** have the keyboard: the row holds
//!   their keys only (§9.7: a locked pane draws exactly three caps). `.` and `,` type or
//!   close there, so they are no chips.
//! - **Recap, Changed and the check evidence** need the session's detail, which the
//!   window loads off the reducer ([`PaneSrc`]). Without it those blocks are absent and
//!   Facts are the facts of the board ([`crate::view::session_details`]).
//! - **Terminal lines** are the last lines of the session's screen text
//!   (`ReduceCtx::screen`), redacted; no terminal handle is read (I14).
//! - **The handled card** says the key that was sent (`y`, `option 2`), never its text
//!   (§6.5 rule 2, I10).
use super::{
    ActKind, AnswerKey, Card, CardNote, DotRow, FieldUse, Layer, ObjectRef, Pane, Scope,
    StageAction, Why, act, age, answer,
    clear::{self, ClearVm},
    cloud_pane::{
        self, ActivityBlock, AsideLine, AwayCard, ChecksBlock, CommitsBlock, NoLinkCard, SaidVm,
        StuckCard,
    },
    dot,
    fit::{CARD_PROSE_MAX, StageClass},
    handoff,
    line::{STALE_SECS, kind_tag},
    queue::{AskKind, ItemKind, QueueItem},
    reach::{self, RowSource},
    watch_pane::{self, StateBlockVm, StateTodayVm, StripVm, TypeIntoVm},
};
use crate::{
    KeyChord, ReduceCtx, UiState,
    brief::{self, Lists, Load},
    hints::hint_px,
    model::SessionDetail,
    rail::{self, Mark},
    view::{Hint, char_em},
};
use neil_board::SessionView;
use neil_core::SessionId;
use neil_runner::Redactor;

/// The terminal lines of a pane, at most.
pub const TERMINAL_LINES: usize = 12;
/// Compact (§4.4): the terminal lines keep at least this many.
pub const TERMINAL_LINES_MIN: usize = 5;
/// The short pane (§4.4, under [`SHORT_PANE_PX`]): three terminal lines.
pub const TERMINAL_LINES_SHORT: usize = 3;
/// A terminal line is cut to this many columns.
pub const TERMINAL_COLS: usize = 200;
/// Facts on one page (`[` `]` page them).
pub const FACTS_ROWS: usize = 6;
/// Facts on one page when room is short (§4.4: "down to three rows").
pub const FACTS_ROWS_COMPACT: usize = 3;
/// Up next: three rows, read only (§6.1).
pub const UP_NEXT_ROWS: usize = 3;

/// Rows of Up next while Set aside has `aside` rows: it yields first (§4.4, mockup 47), a
/// row for each row of Set aside, and goes when none is left.
pub fn up_next_rows(aside: usize) -> usize {
    UP_NEXT_ROWS.saturating_sub(aside)
}
/// Changed: files shown.
pub const CHANGED_ROWS: usize = 5;
/// Recap: lines shown.
pub const RECAP_LINES: usize = 6;
/// Options of a decision card: all up to nine (§6.2).
pub const OPTIONS_MAX: usize = 9;
/// Evidence lines of the reason card.
pub const EVIDENCE_LINES: usize = 3;
/// Under this width a pane is the short pane (§4.4).
pub const SHORT_PANE_PX: f32 = 560.0;
/// The short pane: five chips and `all actions (+n)`.
pub const SHORT_PANE_CHIPS: usize = 5;
/// Changed is beside the recap above this width of the main column (§6.1).
pub const CHANGED_BESIDE_PX: f32 = 900.0;

/// Height of a terminal line, and what the terminal block adds to its lines (the tab row,
/// the border and the padding, a gap under it).
const TERM_LINE_PX: f32 = 16.0;
const TERM_CHROME_PX: f32 = 28.0 + 2.0 + 24.0 + 12.0;
/// A block's head and padding, a row of a list block, the gap between blocks.
const BLOCK_CHROME_PX: f32 = 38.0;
const GAP_PX: f32 = 12.0;

/// The room of the body of a one-column pane in a window `win_h` px high: what is left of
/// the height under the Line, the head (44 in Triage; 28 and the 26 strip in Focus), the
/// padding of the column and over the action row (§4.2).
pub fn body_px(win_h: f32, focus: bool) -> f32 {
    use super::fit::{ACTION_ROW, HEAD_FOCUS_PX, HEAD_TRIAGE_PX, LINE_H, STRIP_PX};
    let head = if focus {
        HEAD_FOCUS_PX + STRIP_PX
    } else {
        HEAD_TRIAGE_PX
    };
    (win_h - LINE_H as f32 - head - ACTION_ROW as f32 - 28.0).max(0.0)
}

/// The estimate of a block's height in px, with the gap under it. The one measure of the
/// one-column fit (§4.4); the GUI's CSS is made to these.
pub fn block_px(b: &Block) -> f32 {
    use super::fit::{OPTION_H, OPTION_H_SMALL};
    let rows = |n: usize, row: f32| BLOCK_CHROME_PX + n as f32 * row + GAP_PX;
    match b {
        Block::Decision(d) => {
            let opt = if d.options.len() <= 5 {
                OPTION_H
            } else {
                OPTION_H_SMALL
            } as f32;
            let notes = d.question_cut.is_some() as usize + d.more.is_some() as usize;
            24.0 + 17.0
                + 22.0 * d.question.len() as f32
                + opt * d.options.len() as f32
                + 18.0 * notes as f32
                + 24.0
                + GAP_PX
        }
        Block::Reason(r) => rows(r.evidence.len() + 1, 22.0) + 30.0,
        Block::Handled(_) => rows(2, 22.0),
        Block::Terminal(l) => TERM_CHROME_PX + TERM_LINE_PX * l.len() as f32,
        Block::Live(_) | Block::Snapshot(_) => 0.0,
        Block::Facts { rows: r, pages, .. } => {
            rows(r.len(), 26.0) + if *pages > 1 { 22.0 } else { 0.0 }
        }
        Block::Recap(l) => rows(l.len(), 20.0),
        Block::Changed { rows: r, .. } => rows(r.len(), 31.0),
        Block::UpNext(r) => rows(r.len(), 42.0),
        Block::Aside(l) => rows(l.len(), 40.0),
        // The foot row and a gap, as the `per` of `cloud_pane` counts them.
        Block::Activity(a) => BLOCK_CHROME_PX + 24.0 * a.rows.len() as f32 + 22.0 + 6.0 + GAP_PX,
        Block::Said(v) => cloud_pane::said_height(&v.paras, 640.0) + GAP_PX,
        Block::Away(_) | Block::NoLink(_) | Block::Stuck(_) => cloud_pane::card_height(Some(b)),
        _ => 0.0,
    }
}

/// The hint line for [`PaneVm::behind`] (§4.4): "facts, recap behind ]" when the pager
/// reaches them (it pages Facts); else "no room for changed, up next · Alt+G the queue" —
/// no key is named that would not reach them (Up next is the head of the Queue lens).
/// `None` when nothing yielded.
pub fn behind_text(behind: &[&str]) -> Option<String> {
    let names = behind.join(", ");
    match behind {
        [] => None,
        b if b.contains(&"facts") => Some(format!("{names} behind ]")),
        // B27: Up next is the head of the queue; the Queue lens (`Alt+G`, §12.1) shows it.
        b if b.contains(&"up next") => Some(format!("no room for {names} · Alt+G the queue")),
        _ => Some(format!("no room for {names}")),
    }
}

#[test]
fn behind_text_names_the_blocks_and_only_a_key_that_reaches_them() {
    assert_eq!(behind_text(&[]), None);
    assert_eq!(
        behind_text(&["facts", "recap"]).as_deref(),
        Some("facts, recap behind ]")
    );
    assert_eq!(
        behind_text(&["changed", "up next"]).as_deref(),
        Some("no room for changed, up next · Alt+G the queue")
    );
    assert_eq!(
        behind_text(&["changed"]).as_deref(),
        Some("no room for changed")
    );
}

/// The name a block has in `PaneVm::behind`; `None`: a block that never yields (the card,
/// the terminal, Activity).
fn yield_name(b: &Block) -> Option<&'static str> {
    Some(match b {
        Block::Facts { .. } => "facts",
        Block::Recap(_) | Block::Said(_) => "recap",
        Block::Changed { .. } => "changed",
        Block::UpNext(_) => "up next",
        Block::Aside(_) => "set aside",
        _ => return None,
    })
}

/// §4.4: the blocks of a one-column pane keep their order and the first keeps its room. From
/// the first block that does not fit, it and every later one yield (they are behind `]`).
/// The card, the terminal and Activity never yield; `used` is what they already take.
/// Returns what yielded, by name.
fn yield_blocks(blocks: &mut Vec<Placed>, body: f32) -> Vec<&'static str> {
    let mut used = 0.0;
    let mut cut = None;
    for (i, b) in blocks.iter().enumerate() {
        used += block_px(&b.block);
        if used > body && yield_name(&b.block).is_some() {
            cut = Some(i);
            break;
        }
    }
    let Some(at) = cut else {
        return Vec::new();
    };
    let mut behind = Vec::new();
    let mut i = 0;
    blocks.retain(|b| {
        i += 1;
        match (i > at, yield_name(&b.block)) {
            (true, Some(n)) => {
                behind.push(n);
                false
            }
            _ => true,
        }
    });
    behind.dedup();
    behind
}

/// The short pane stacked (B18): `room` px for the blocks of one column. The card and the
/// reason stay; the terminal block keeps the last lines that fit, or goes whole
/// (`terminal lines`); Activity keeps the rows that fit, at least one. What yielded is
/// named in `behind`.
fn yield_short(blocks: &mut Vec<Placed>, room: f32, behind: &mut Vec<&'static str>) {
    let fixed: f32 = (blocks.iter())
        .filter(|b| !matches!(b.block, Block::Terminal(_) | Block::Activity(_)))
        .map(|b| block_px(&b.block))
        .sum();
    let mut left = room - fixed;
    // Activity first: its rows are the facts of a watched ask.
    for b in blocks.iter_mut() {
        let whole = block_px(&b.block);
        if let Block::Activity(a) = &mut b.block {
            let own = whole - 24.0 * a.rows.len() as f32;
            let fit = (((left - own) / 24.0).floor().max(1.0)) as usize;
            let kept = fit.min(a.rows.len());
            if kept < a.rows.len() {
                a.rows.truncate(kept);
                behind.push("activity");
            }
            left -= own + 24.0 * kept as f32;
        }
    }
    blocks.retain_mut(|b| {
        let Block::Terminal(l) = &mut b.block else {
            return true;
        };
        let fit = ((left - TERM_CHROME_PX) / TERM_LINE_PX).floor().max(0.0) as usize;
        if fit >= l.len() {
            return true;
        }
        behind.push("terminal lines");
        if fit == 0 {
            return false;
        }
        l.drain(..l.len() - fit);
        true
    });
}

#[test]
fn the_stacked_short_pane_yields_terminal_lines_whole() {
    let lines = |n: usize| (0..n).map(|i| format!("line {i}")).collect::<Vec<_>>();
    let placed = |block| Placed {
        col: Col::Main,
        block,
    };
    let card = Block::Recap(lines(4));
    let card_px = block_px(&card);
    // Room for the card and two lines: the last two stay.
    let mut b = vec![placed(Block::Terminal(lines(3))), placed(card.clone())];
    let mut behind = Vec::new();
    yield_short(
        &mut b,
        card_px + TERM_CHROME_PX + 2.0 * TERM_LINE_PX,
        &mut behind,
    );
    assert_eq!(behind, ["terminal lines"]);
    assert!(matches!(&b[0].block, Block::Terminal(l) if l == &lines(3)[1..]));
    // No room for a line: the block goes whole; the card stays.
    let mut b = vec![placed(Block::Terminal(lines(3))), placed(card.clone())];
    let mut behind = Vec::new();
    yield_short(&mut b, card_px + TERM_CHROME_PX, &mut behind);
    assert_eq!(behind, ["terminal lines"]);
    assert!(b.len() == 1 && matches!(b[0].block, Block::Recap(_)));
    // Room enough: nothing yields.
    let mut b = vec![placed(Block::Terminal(lines(3))), placed(card)];
    let mut behind = Vec::new();
    yield_short(&mut b, 1000.0, &mut behind);
    assert!(behind.is_empty() && b.len() == 2);
}

/// Terminal lines of a one-column hosted pane (§4.4: at least 5; the card is first and keeps
/// its room): what `body` leaves under the card, 5 to 12.
fn compact_lines(body: f32, card: Option<&Block>) -> usize {
    let room = body - card.map_or(0.0, block_px) - TERM_CHROME_PX;
    ((room / TERM_LINE_PX).floor().max(0.0) as usize).clamp(TERMINAL_LINES_MIN, TERMINAL_LINES)
}

/// Action row: side padding and the gap between chips (px at 100 % zoom).
const ROW_PAD: f32 = 12.0 * 2.0;
const CHIP_GAP: f32 = 12.0;
/// The three caps of a locked pane (§9.7), each resolved in `Scope::Locked`: a chord the
/// registry does not bind there has no cap.
const LOCK_CAPS: [&str; 3] = ["esc", "ctrl+z", "ctrl+shift+space"];
/// The question of a card: 16 px (§6.2).
const QUESTION_FONT: f32 = 16.0;
const OPTION_FONT: f32 = 13.0;
/// Card padding, both sides.
const CARD_PAD: f32 = 24.0;

// ---------------------------------------------------------------------------------------
// Chips and the action row
// ---------------------------------------------------------------------------------------

/// What a chip is in the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipRole {
    /// A key of the object, or of what has the keyboard.
    Act,
    /// `.`: never dropped; says how many chips were dropped.
    AllActions,
    /// `,`: never dropped.
    Menu,
}

/// One key chip: chord and words, both from the registry. A click presses `chords[0]`
/// (a run of keys draws one cap a chord).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    /// One chord, or a run of chords with the same action (`y` `n`; `1`–`3`).
    pub chords: Vec<KeyChord>,
    /// The cap as drawn: `y n`, `1–3`, `Shift+Down`.
    pub cap: String,
    /// The words of the action (`StageAction::label`); on `.` with dropped chips
    /// `all actions (+n)`.
    pub label: String,
    /// `StageAction::name`.
    pub action: &'static str,
    pub role: ChipRole,
    /// The first act of the object in its state.
    pub primary: bool,
    /// Drawn dim; the key does nothing now (`Enter send` with nothing selected).
    pub inert: bool,
}

impl Chip {
    /// The label of the chip for a screen reader (§16): `key, action`. A chip with no cap
    /// is its words. A dim chip says so through `aria-disabled`, not here.
    pub fn aria(&self) -> String {
        if self.cap.is_empty() {
            self.label.clone()
        } else {
            format!("{}, {}", self.cap, self.label)
        }
    }

    /// Width of the chip (px at 100 % zoom), by the estimate of the footer hints.
    pub fn px(&self) -> f32 {
        hint_px(
            &Hint {
                keys: self.cap.clone(),
                label: self.label.clone(),
            },
            true,
        )
    }
}

/// The action row of a pane after the fit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActionRow {
    /// Left to right.
    pub chips: Vec<Chip>,
    /// Chips that did not fit; they are in the `.` list.
    pub dropped: usize,
    /// A pane without the keys: one quiet line in place of chips (324: the bar was an
    /// empty strip; no dim action chips, B26).
    pub quiet: Option<&'static str>,
}

/// The words in the row of a pane that has not the keys.
pub const QUIET_ROW: &str = "Tab or a click to focus";

fn digit(c: &KeyChord) -> Option<u8> {
    c.key.parse::<u8>().ok().filter(|_| c.key.len() == 1)
}

/// The cap of a run of chords: one label, `1–3` for digits in a row, else the labels
/// with a space between.
fn cap_of(chords: &[KeyChord]) -> String {
    let (Some(first), Some(last)) = (chords.first(), chords.last()) else {
        return String::new();
    };
    let row = chords.len() > 1
        && chords
            .windows(2)
            .all(|w| matches!((digit(&w[0]), digit(&w[1])), (Some(a), Some(b)) if b == a + 1));
    if row {
        format!("{}–{}", first.label(), last.key)
    } else {
        let v: Vec<String> = chords.iter().map(KeyChord::label).collect();
        v.join(" ")
    }
}

fn chip(chords: Vec<KeyChord>, a: &'static StageAction) -> Chip {
    let role = if *a == act::ALL_ACTIONS {
        ChipRole::AllActions
    } else if *a == act::MENU {
        ChipRole::Menu
    } else {
        ChipRole::Act
    };
    Chip {
        cap: cap_of(&chords),
        chords,
        label: a.label.to_string(),
        action: a.name,
        role,
        primary: false,
        inert: false,
    }
}

/// The chip of `chord` for action `a`, where no scope binds it (the stage with no item,
/// [`super::clear::press`]).
pub(super) fn chip_of_action(chord: KeyChord, a: &'static StageAction) -> Chip {
    chip(vec![chord], a)
}

/// The chip of `chord` in `scope`. `None`: the scope does not bind the chord, or holds
/// it back.
pub fn chip_of(scope: Scope, chord: &KeyChord) -> Option<Chip> {
    let a = scope.resolve(chord)?;
    Some(chip(vec![chord.clone()], a))
}

/// The chip of the first chord of `scope` that does `a`.
pub(super) fn chip_for(scope: Scope, a: &StageAction) -> Option<Chip> {
    let b = (scope.bindings().iter()).find(|b| b.action.is_some_and(|x| x == a))?;
    Some(chip(vec![b.chord.clone()], b.action?))
}

/// Width of a row of chips.
pub fn row_px(chips: &[Chip]) -> f32 {
    ROW_PAD + chips_px(chips)
}

/// The width of `chips` side by side with their gaps, without a row's padding.
pub fn chips_px(chips: &[Chip]) -> f32 {
    let gaps = CHIP_GAP * chips.len().saturating_sub(1) as f32;
    chips.iter().map(Chip::px).sum::<f32>() + gaps
}

/// Fit the chips of an action row into `width_px` (§4.3). `acts` are in rank order; they
/// are dropped whole from the end until the row fits. `dot` and `menu` end the row and
/// are never dropped, even when nothing fits. With dropped chips the `.` chip says
/// `all actions (+n)`. Under [`SHORT_PANE_PX`] at most [`SHORT_PANE_CHIPS`] acts stay.
pub fn fit_row(acts: Vec<Chip>, dot: Option<Chip>, menu: Option<Chip>, width_px: f32) -> ActionRow {
    let total = acts.len();
    let mut keep = if width_px < SHORT_PANE_PX {
        total.min(SHORT_PANE_CHIPS)
    } else {
        total
    };
    let words = dot.as_ref().map(|d| d.label.clone()).unwrap_or_default();
    loop {
        let dropped = total - keep;
        let mut chips: Vec<Chip> = acts[..keep].to_vec();
        if let Some(mut d) = dot.clone() {
            if dropped > 0 {
                d.label = format!("{words} (+{dropped})");
            }
            chips.push(d);
        }
        chips.extend(menu.clone());
        if keep == 0 || row_px(&chips) <= width_px {
            return ActionRow {
                chips,
                dropped,
                quiet: None,
            };
        }
        keep -= 1;
    }
}

/// Whether the key of a binding of the object acts now (§2.1 key rule), and whether it
/// is drawn inert. `None`: no chip.
fn acts_now(
    st: &UiState,
    p: &Pane,
    chord: &KeyChord,
    a: &'static StageAction,
    d: Option<&crate::decision::Decision>,
    ctx: &ReduceCtx,
) -> Option<bool> {
    if *a == act::ANSWER_SELECT {
        // The real answer set: a digit only when the question on the screen has it.
        let ok = digit(chord).is_none_or(|n| d.is_some_and(|d| d.has_option(n)));
        return ok.then_some(false);
    }
    if *a == act::ANSWER_ENTER {
        // §18 (B26): a chip is drawn only when its key acts; `Enter send` comes with a
        // selection. With none the options' `y n` / digits are the first chip.
        return p.input.selection.is_some().then_some(false);
    }
    if *a == act::NEXT_ITEM {
        // §17 row 10: the only item was skipped; there is no next.
        let q = &st.stage.queue;
        let only = q.only_skipped && q.items.iter().any(|i| p.object.is_item(&i.key));
        return (!only).then_some(false);
    }
    if a.first_key {
        return Some(false);
    }
    let row = DotRow {
        chord: chord.clone(),
        action: a,
    };
    (dot::can_act(st, a, &p.object, ctx) && !dot::no_such_shell(st, &row, &p.object))
        .then_some(false)
}

/// B12: the way out of a confirm, named beside `accept`. The confirm binds `Ctrl+Enter`
/// only; `Esc`, like every other key, closes it and is used up (I8, T2). A click on the
/// chip sends `Esc`, which does the same.
fn cancel_chip() -> Chip {
    let esc: KeyChord = "esc".parse().expect("a fixed chord");
    Chip {
        cap: cap_of(std::slice::from_ref(&esc)),
        chords: vec![esc],
        label: "cancel".into(),
        action: "confirm_cancel",
        role: ChipRole::Act,
        primary: false,
        inert: false,
    }
}

/// The chips of the object of pane `p` in `scope`, in rank order, before the fit.
pub(super) fn object_chips(st: &UiState, p: &Pane, scope: Scope, ctx: &ReduceCtx) -> Vec<Chip> {
    let d = match &p.object {
        ObjectRef::Session(id) => answer::decision(id, ctx),
        _ => None,
    };
    let mut out: Vec<Chip> = Vec::new();
    for b in scope.row_keys() {
        let Some(a) = b.action else { continue };
        let Some(inert) = acts_now(st, p, &b.chord, a, d.as_ref(), ctx) else {
            continue;
        };
        match out.last_mut() {
            Some(last) if last.action == a.name && last.inert == inert => {
                last.chords.push(b.chord.clone());
                last.cap = cap_of(&last.chords);
            }
            _ => {
                let mut c = chip(vec![b.chord.clone()], a);
                c.inert = inert;
                out.push(c);
            }
        }
    }
    if let Some(first) = out.first_mut() {
        first.primary = true;
    }
    out
}

/// The chips of a scope that is no object: the actions named, in that order.
fn scope_chips(scope: Scope, actions: &[&StageAction]) -> Vec<Chip> {
    (actions.iter())
        .filter_map(|a| chip_for(scope, a))
        .collect()
}

/// The keys a hub lens (PRs, Feed, Ledger, Diary, Settings, Workflows, Artifacts, Notices,
/// Allow rules) shows in its key row, in this order, when its scope binds them (B33, B37).
const HUB_LENS_ACTS: [&StageAction; 12] = [
    &act::ROW_OPEN,
    &act::START_SESSION_ON,
    &act::APPROVE,
    &act::AUTO_MERGE,
    &act::APPROVE_ALL,
    &act::PR_SCOPE,
    &act::ALLOW_ACCEPT,
    &act::ALLOW_REVOKE,
    &act::FILTER,
    &act::LAYOUT,
    &act::REFRESH,
    &act::BACK,
];

/// The key row of the hub lens in focus (B33, B37): its keys from the registry, then `,`;
/// over a confirm or a lock the row of the pane (`Ctrl+Enter` `Esc`, the three caps).
/// Empty with no pane.
pub fn hub_lens_row(st: &UiState, ctx: &ReduceCtx, width_px: f32) -> ActionRow {
    let Some(p) = st.stage_vm.pane() else {
        return ActionRow::default();
    };
    let scope = super::scope(st, ctx);
    if !matches!(scope, Scope::Lens { .. }) {
        return action_row(st, p, ctx, width_px, None, None);
    }
    let mut acts = scope_chips(scope, &HUB_LENS_ACTS);
    // No dead key in the row (§18): what the lens takes and does nothing with is not shown.
    if super::allow_lens::in_focus(st) {
        acts.retain(|c| c.action != act::ROW_OPEN.name && c.action != act::LAYOUT.name);
    }
    // `v` cycles list modes; a view with one mode (Settings, the named lenses) has none.
    use crate::registry::ViewId;
    let modes = matches!(
        super::hub_lens::view_in_focus(st),
        Some(ViewId::Prs | ViewId::Feed | ViewId::Ledger | ViewId::Diary)
    );
    if !modes {
        acts.retain(|c| c.action != act::LAYOUT.name);
    }
    // In a hub lens `Enter` opens what the row is: a session on the stage, a pull request
    // in the browser, a Settings section.
    if let Some(open) = acts.iter_mut().find(|c| c.action == act::ROW_OPEN.name) {
        open.label = "open".into();
    }
    // Movement first, as one chip: `j` `k`.
    let moves: Vec<KeyChord> = (scope.bindings().iter())
        .filter(|b| {
            b.action
                .is_some_and(|a| *a == act::ROW_DOWN || *a == act::ROW_UP)
        })
        .filter(|b| b.chord.key.len() == 1)
        .map(|b| b.chord.clone())
        .collect();
    if !moves.is_empty() {
        let mut c = chip(moves.clone(), &act::ROW_DOWN);
        c.cap = cap_of(&moves);
        c.label = "move".into();
        acts.insert(0, c);
    }
    if let Some(first) = acts.first_mut() {
        first.primary = false;
    }
    if let Some(open) = acts.iter_mut().find(|c| c.action == act::ROW_OPEN.name) {
        open.primary = true;
    }
    fit_row(acts, None, chip_for(scope, &act::MENU), width_px)
}

/// The action row of the pane in focus for what has the keyboard now.
/// `facts`: the page and the pages of the Facts block drawn (§2.1: `[` has a cap only with
/// an earlier page, `]` only with a later one); `None`: no Facts block, so neither key.
/// `watch_side`: the pane is the watch pane, and whether it has a side column.
fn action_row(
    st: &UiState,
    p: &Pane,
    ctx: &ReduceCtx,
    width_px: f32,
    facts: Option<(usize, usize)>,
    watch_side: Option<bool>,
) -> ActionRow {
    let scope = super::scope(st, ctx);
    let acts = match scope {
        Scope::Object(_) | Scope::Visit(_) => {
            let mut acts = object_chips(st, p, scope, ctx);
            acts.retain(|c| match c.action {
                "facts_prev" => facts.is_some_and(|(page, _)| page > 0),
                "facts_next" => facts.is_some_and(|(page, pages)| page + 1 < pages),
                _ => true,
            });
            if let Some(side) = watch_side {
                watch_pane::order_row(&mut acts, side);
            } else if scope.object_kind().is_some_and(|k| k.is_watched()) {
                cloud_pane::order_row(&mut acts);
            }
            let dot = chip_for(scope, &act::ALL_ACTIONS);
            let menu = chip_for(scope, &act::MENU);
            return fit_row(acts, dot, menu, width_px);
        }
        Scope::Field(_) => {
            let mut v = field_chips(scope);
            // A dialog names its own `Ctrl+Enter` (start, resume, run): the row says the same.
            if let Some(super::Layer::Dialog(d)) = st.stage_vm.layer
                && let Some(c) = v.iter_mut().find(|c| c.action == act::FIELD_SEND.name)
            {
                c.label = super::layers::verb_of(d).into();
            }
            v
        }
        Scope::Confirm => {
            let mut v = scope_chips(scope, &[&act::CONFIRM_ACCEPT]);
            v.push(cancel_chip());
            if matches!(
                st.stage_vm.pane().and_then(|p| p.input.confirm.as_ref()),
                Some(super::Confirm::CloneFirst(_))
            ) {
                let r = KeyChord::plain("r");
                v.push(Chip {
                    cap: cap_of(std::slice::from_ref(&r)),
                    chords: vec![r],
                    label: "set a path".into(),
                    action: "confirm_set_path",
                    role: ChipRole::Act,
                    primary: false,
                    inert: false,
                });
            }
            v
        }
        // §9.7: exactly three caps.
        Scope::Locked => (LOCK_CAPS.iter())
            .filter_map(|c| chip_of(scope, &c.parse().ok()?))
            .collect(),
        Scope::DotList => {
            let mut v = scope_chips(
                scope,
                &[&act::DOT_UP, &act::DOT_DOWN, &act::DOT_ENTER, &act::BACK],
            );
            // `Enter` acts only on a chosen row after `Up`, `Down` or a click (§12.3); a
            // chip only when it acts (§18, B26).
            let armed = st.stage_vm.dot_armed && st.stage_vm.dot_row.is_some();
            v.retain(|c| armed || c.action != act::DOT_ENTER.name);
            v
        }
        Scope::Terminal => scope_chips(scope, &[&act::LEAVE_TERMINAL]),
        _ => vec![],
    };
    fit_row(acts, None, None, width_px)
}

/// The keys of an open field (§12.5): its own keys, then `Esc`.
fn field_chips(scope: Scope) -> Vec<Chip> {
    scope_chips(
        scope,
        &[
            &act::FIELD_SEND,
            &act::NOTE_SAVE,
            &act::FIELD_NEWLINE,
            &act::BACK,
        ],
    )
}

// ---------------------------------------------------------------------------------------
// The pane
// ---------------------------------------------------------------------------------------

/// The look of a pane head (§6 rule 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadTone {
    /// A session: its mark.
    Session,
    /// Every other kind: raised, neutral, the kind as a boxed word.
    Neutral,
    /// A stuck session: the warn head and `STUCK`.
    Warn,
    /// A handled item: the green head and `HANDLED`.
    Green,
}

/// The head of a pane (§4.3), left to right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneHead {
    /// `3 of 12` for a queue item (`1 of 2 Neil items` for a Neil item when two wait,
    /// §17 row 9), else the number of the pane.
    pub position: String,
    /// The mark of a session.
    pub mark: Option<Mark>,
    /// The inverse boxed word: `STUCK`, `HANDLED`, `PULL REQUEST`, `WORKFLOW RUN`,
    /// `CONFIG CHANGE`, `NEIL`.
    pub boxed: Option<&'static str>,
    pub tone: HeadTone,
    pub title: String,
    /// The boxed `CLOUD` (§7.2): the session is not here, Neil watches it.
    pub cloud: bool,
    /// The boxed word is `GITHUB ONLY`, not `CLOUD`: no claude.ai link (§7.6; mockup 48).
    pub github_only: bool,
    /// The watch pane's last word of the head: `runs on claude.ai` (§7.3); empty elsewhere.
    pub runs_on: &'static str,
    /// Short repository name; empty when unknown.
    pub repo: String,
    /// The label of the profile; empty when unknown.
    pub profile: String,
    /// The first pull request.
    pub pr: Option<u64>,
    /// `here because: oldest ask (2d)` ([`dot::why`] has the same words); empty for an
    /// object that is no queue item.
    pub because: String,
    /// Head notes (§17 rows 6, 10, 19; §6.5 rule 3): `answered 14s ago`, `opened 10m ago
    /// · still waits`, `cloud state 6m old`, `skipped once · nothing else waits, so it
    /// is here again`.
    pub notes: Vec<String>,
}

/// One option of a decision card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardOption {
    /// The answer key; `None`: the option is on the screen but no key answers it.
    pub key: Option<AnswerKey>,
    /// `y`, `n`, `2`.
    pub cap: String,
    /// One line, cut with " …".
    pub label: String,
    pub selected: bool,
}

/// The decision card of a hosted ask (§6.2). Question and options are the ones on the
/// session's screen ([`answer::decision`]); nothing is made up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionCard {
    /// `DECISION`, or `PERMISSION` (§6.1).
    pub head: &'static str,
    /// `asked 2d ago`; empty when unknown.
    pub asked: String,
    /// The question in lines; all of it with an option selected.
    pub question: Vec<String>,
    /// "Question cut at 3 lines. The full text is the end of the terminal."
    pub question_cut: Option<String>,
    pub options: Vec<CardOption>,
    /// "3 more have no key. Name one in a reply."
    pub more: Option<String>,
    /// The status line ([`answer::card`]).
    pub status: Card,
    pub status_text: String,
    /// The key caps of the status line inside the cancel window (§11): `Esc` cancel,
    /// `Enter` send now. Empty at every other time; each is a key that acts now.
    pub status_keys: Vec<Chip>,
}

/// The reason card of a stuck session (§6.1): no answer keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReasonCard {
    /// The card of an ask that has no question to show (an unknown screen; improve 11.3):
    /// the ask's card, headed `WAITS FOR YOU`. Else a stuck session's, headed `STUCK`.
    pub ask: bool,
    pub reason: String,
    /// The failed check and its first error lines, when the detail has them.
    pub evidence: Vec<String>,
    /// The item's keys: its first acts.
    pub keys: Vec<Chip>,
}

/// The card of a handled item (§6.5 rule 3). It holds the key that was sent, never the
/// text of the answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandledCard {
    /// "You answered", "You replied".
    pub head: &'static str,
    /// `answered 14s ago`.
    pub age: String,
    /// `y`, `n`, `option 2`: drawn with the word `sent`.
    pub sent: Option<String>,
}

/// The lock card (§9.7, T5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockCard {
    /// "Keys are off. You typed `r`. Nothing was sent."
    pub text: String,
    /// In the place of the card's status line; else a 36 px bar over the action row.
    pub in_card: bool,
}

/// An open text field (§12.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldVm {
    pub what: FieldUse,
    /// The words of the key that opens it (`reply`, `follow up…`).
    pub title: &'static str,
    /// The draft.
    pub text: String,
    /// Byte offset of the cursor in `text`.
    pub cursor: usize,
    pub multiline: bool,
    /// The commit hint: `Ctrl+Enter send`, `Enter new line`, `Esc back`.
    pub hint: Vec<Chip>,
}

/// One row of the open `.` list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DotRowVm {
    pub chip: Chip,
    pub chosen: bool,
}

/// The open `.` list (§12.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DotList {
    pub rows: Vec<DotRowVm>,
    /// The dim last line: why keys are missing.
    pub note: Option<String>,
}

/// One row of Up next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpNextRow {
    /// `ask`, `stuck`, `PR`…
    pub tag: &'static str,
    pub title: String,
    pub wait: String,
    /// A watched pane's second line: `web · cloud · ≥ 1d`. Empty on a hosted pane.
    pub detail: String,
    /// The mark of the tag of an ask or a stuck session (§6 rule 4); none for the other kinds.
    pub mark: Option<Mark>,
}

/// The column of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Col {
    Main,
    /// The second column of the main area (a watched pane, §7.2: Changed, Checks, Commits).
    Main2,
    Right,
}

/// A block of the pane body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Decision(DecisionCard),
    Reason(ReasonCard),
    Handled(HandledCard),
    /// What it did.
    Recap(Vec<String>),
    /// Changed files: (path, additions, deletions), the totals, and the load state.
    Changed {
        rows: Vec<(String, u64, u64)>,
        total: u32,
        add: u64,
        del: u64,
        load: Load,
        /// Beside the recap (§6.1), not under it.
        beside_recap: bool,
        /// A watched pane's head, right side: `github 41s ago · top 8 of 14` (§7.1).
        /// Empty on a hosted pane.
        head: String,
        /// A watched pane's row height; 0 on a hosted pane.
        row_px: u32,
        /// The block takes the room that is left of its column (a watched pane's
        /// Changed alone in column 2); false under Activity in the watch pane.
        fills: bool,
    },
    /// The last lines of the session's screen; with a question it ends with it.
    Terminal(Vec<String>),
    /// The session's terminal itself (`t`, §8.1), in the place of the lines.
    Live(LiveTerm),
    /// The terminal of a session pane that has not the focus (§8): the snapshot the
    /// window keeps for it ([`super::snapshots::Snaps`]), in the place of the live
    /// terminal. Read-only: never focused, its tabs have no chord and a click on it
    /// gives no terminal focus (I11).
    Snapshot(LiveTerm),
    /// One page of facts.
    Facts {
        rows: Vec<(String, String)>,
        /// The source of each row, parallel to `rows` (§7.1). The head of a watched
        /// pane's Facts is `reach::head_ages` over it; the hosted pane draws no head.
        sources: Vec<RowSource>,
        page: usize,
        pages: usize,
        /// A watched pane's head, right side: `cloud 12s ago · github 41s ago` (§7.1).
        /// Empty on a hosted pane.
        head: String,
        /// The dim last row of a watched pane's Facts (§7.2).
        note: Option<String>,
    },
    /// The next items of the queue, read only.
    UpNext(Vec<UpNextRow>),
    /// What Neil has seen of a watched session (§7.2), one window.
    Activity(ActivityBlock),
    /// Checks by name (§7.2).
    Checks(ChecksBlock),
    /// The newest commits (§7.2).
    Commits(CommitsBlock),
    /// What it did, Its last message (§7.2).
    Said(SaidVm),
    /// The away card of a watched ask (§7.2).
    Away(AwayCard),
    /// Set aside: the opened items and what the last check said (§7.4).
    Aside(Vec<AsideLine>),
    /// A watched session with no claude.ai link (§7.6, §17 row 20).
    NoLink(NoLinkCard),
    /// A watched session that failed, went quiet beyond the stuck limit, has failed checks
    /// or has a pull request ready (§7.6; mockup 49).
    Stuck(StuckCard),
    /// A watched session with no pull request yet (§17 row 21): `No pull request yet.
    /// Neil looks again at {time}.`
    NoPr(String),
    /// State today of the watch pane's side column (§7.3).
    StateToday(StateTodayVm),
    /// "To type into it" of the watch pane's side column (§7.3).
    TypeInto(TypeIntoVm),
}

/// One tab of a hosted session's terminal (§8): `agent`, a shell, `history`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermTabVm {
    pub label: String,
    pub shown: bool,
    /// The chord a click presses (`Alt+1`–`5`, `Alt+H`); none where a click does nothing.
    pub chord: Option<KeyChord>,
}

/// The session's terminal in the pane (§8, §8.1). The window draws the session's one
/// grid here, by the session of the pane; this holds no handle and no screen (I14).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveTerm {
    /// The session, as in `PaneVm::object`.
    pub id: SessionId,
    /// `agent` first; the tab row has its room with one tab too, so a new shell tab
    /// moves no grid.
    pub tabs: Vec<TermTabVm>,
    /// The terminal has the keyboard (`Alt+Enter`, `Alt+T`, a click).
    pub focused: bool,
    /// §17 row 24: the words over a terminal that ended. It takes no keys.
    pub ended: Option<String>,
    /// The history tab: its commands, newest first, in the place of a grid.
    pub history: Option<Vec<String>>,
    /// The last lines of the screen, drawn until the window has read the grid.
    pub lines: Vec<String>,
    /// A snapshot the wheel scrolled back (§4.3, §8): `scrolled · 12 lines up`.
    pub scrolled: Option<String>,
    /// The search of the terminal's history (`/`, B53): `/ err · match 2/7 · Enter older
    /// · Shift+Enter newer` ([`super::term_find::words`]). Only the pane in focus.
    pub find: Option<String>,
    /// The search's matches to mark on the grid the window draws
    /// ([`super::term_find::hits`]). Only the pane in focus.
    pub hits: Option<crate::search::Hits>,
}

/// The words over a snapshot scrolled `back` lines into its scrollback.
pub fn scrolled_words(back: usize) -> Option<String> {
    match back {
        0 => None,
        1 => Some("scrolled · 1 line up".into()),
        n => Some(format!("scrolled · {n} lines up")),
    }
}

/// §8.1: the words over a terminal that ended.
pub const TERMINAL_ENDED: &str =
    "This terminal ended. What you see is its last screen. It takes no keys.";
/// The rows of the history tab in a pane.
pub const HISTORY_ROWS: usize = 40;

/// The room of the terminal in a one-pane stage of a `w`×`h` px window, inside its own
/// padding (§4.2, `neil.css`): what an act of the person sizes the session's grid to
/// (`view::grid_of`). `facts`: the facts column is on. Nothing of the content is read.
/// A Triage pane; [`term_room_of`] is the room of the pane in focus of the stage.
pub fn term_room(w: f32, h: f32, facts: bool) -> (f32, f32) {
    term_room_in(w, w, h, facts, false)
}

/// The room of the terminal of the pane in focus: the width of that pane (§4.1), the
/// head of its stage (§4.2: 44 in Triage, 28 in Focus) and its facts column. For the
/// one pane of a Triage stage it is [`term_room`].
pub fn term_room_of(st: &UiState, win_w: f32, win_h: f32) -> (f32, f32) {
    let vm = &st.stage_vm;
    let n = vm.panes.len().max(1);
    let w = super::panes::widths(win_w, n);
    let pane_w = w[vm.focus.min(n - 1)];
    let focus = vm.kind == super::StageKind::Focus;
    let facts = vm.stage_pane().is_some_and(|p| p.facts);
    if n == 1 {
        term_room_in(win_w, pane_w, win_h, facts, focus)
    } else {
        // Several panes: the pane has no third column and the facts rule of a pane.
        let right = super::fit::facts_col(pane_w, true, true).filter(|_| facts);
        let pw = pane_w - side_px(right) - 40.0 - 2.0 - 32.0;
        (pw, term_height(win_h, true))
    }
}

fn term_height(h: f32, focus: bool) -> f32 {
    // A session pane in Focus has the strip (26, §8.2) under its 28 head: it is always
    // there, so the grid never changes when something arrives.
    let head = if focus {
        super::fit::HEAD_FOCUS_PX + super::fit::STRIP_PX
    } else {
        super::fit::HEAD_TRIAGE_PX
    };
    // The Line, the pane head (and strip), the main column's padding (2 × 14), the tab
    // row (28), the block's border, the terminal's padding (2 × 12), the action row (36).
    h - super::fit::LINE_H as f32 - head - 28.0 - 28.0 - 2.0 - 24.0 - 36.0
}

fn term_room_in(win_w: f32, pane_w: f32, h: f32, facts: bool, focus: bool) -> (f32, f32) {
    let class = StageClass::of(win_w);
    let right = super::fit::facts_col(pane_w, focus, false).filter(|_| facts);
    // The main column's padding (2 × 20), the block's border, the terminal's padding.
    // The wide Triage's third column (§6.4) sits beside it.
    let third = if right.is_some() && super::wide::applies(class) {
        super::fit::UP_NEXT_COL as f32
    } else {
        0.0
    };
    let pw = pane_w - side_px(right) - third - 40.0 - 2.0 - 32.0;
    (pw, term_height(h, focus))
}

/// The width the facts column of a hosted session takes, its padding and border included
/// ([`super::fit::SIDE_CHROME_PX`]); none without the column.
fn side_px(right: Option<u32>) -> f32 {
    right.map_or(0.0, |r| r as f32 + super::fit::SIDE_CHROME_PX)
}

/// The terminal block of a hosted session whose pane shows its terminal.
fn live_term(
    st: &UiState,
    id: &SessionId,
    v: Option<&SessionView>,
    lines: Vec<String>,
) -> LiveTerm {
    use crate::shells::TermTab;
    let sel = st.shells.selected(id);
    let alt = |key: String| KeyChord {
        alt: true,
        ..KeyChord::plain(&key)
    };
    let shells = st.shells.tabs(id);
    // A click on `agent` presses the chord of the tab that is shown: it goes back.
    let back = match sel {
        TermTab::Agent => None,
        TermTab::Shell(n) => Some(alt(n.to_string())),
        TermTab::History => Some(alt("h".into())),
    };
    let mut tabs = vec![TermTabVm {
        label: "agent".into(),
        shown: sel == TermTab::Agent,
        chord: back,
    }];
    if !shells.is_empty() || sel == TermTab::History {
        tabs.extend(shells.iter().map(|t| {
            let shown = sel == TermTab::Shell(t.n);
            TermTabVm {
                label: format!("shell {}", t.n),
                shown,
                chord: (!shown).then(|| alt(t.n.to_string())),
            }
        }));
        tabs.push(TermTabVm {
            label: "history".into(),
            shown: sel == TermTab::History,
            chord: (sel != TermTab::History).then(|| alt("h".into())),
        });
    }
    let ended = match sel {
        TermTab::History => false,
        TermTab::Shell(n) => st.shells.get(id, n).is_some_and(|t| t.ended),
        // A session with no agent terminal here shows its first shell.
        TermTab::Agent => match shells.first() {
            Some(t) if v.is_none_or(|v| crate::next_steps::ended(&v.facts.status)) => t.ended,
            _ => v.is_some_and(|v| crate::next_steps::ended(&v.facts.status)),
        },
    };
    let h = &st.shells.history;
    let history = (sel == TermTab::History).then(|| {
        let mine = h.for_id.as_ref() == Some(id);
        (h.rows.iter().filter(|_| mine))
            .take(HISTORY_ROWS)
            .map(|r| r.cmd.chars().take(TERMINAL_COLS).collect())
            .collect()
    });
    LiveTerm {
        id: id.clone(),
        tabs,
        focused: matches!(&st.mode, crate::Mode::Terminal { id: f } if f == id),
        ended: ended.then(|| TERMINAL_ENDED.to_string()),
        history,
        lines,
        scrolled: None,
        find: super::term_find::words(st),
        hits: super::term_find::hits(st),
    }
}

/// A block and where it is. The order of [`PaneVm::blocks`] is the priority of §4.4: the
/// first keeps its room; later blocks of the same column yield.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub col: Col,
    pub block: Block,
}

/// One pane: everything the `Pane` component draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneVm {
    pub object: ObjectRef,
    /// The head is the head of a Focus pane: 28 high (§4.2); Triage 44.
    pub focus_head: bool,
    pub head: PaneHead,
    /// One column (§4.1: no right column at this width).
    pub compact: bool,
    /// The width of the right column in px (§4.1: 340, 400, 440); 0 when compact.
    pub right_px: u32,
    /// The short pane (§4.4).
    pub short: bool,
    pub blocks: Vec<Placed>,
    /// Blocks that did not fit the height of a one-column pane and moved behind `]`
    /// (§4.4), by name, in order; empty when everything is drawn.
    pub behind: Vec<&'static str>,
    /// The third column of the wide Triage (§6.4): up next and the fleet. When it is
    /// there the right column has no Up next block.
    pub wide: Option<super::wide::WideVm>,
    /// The lock (§9.7). Block heads then lose their hints and options their caps.
    pub lock: Option<LockCard>,
    pub field: Option<FieldVm>,
    /// The why view (`w`).
    pub why: Option<Why>,
    /// The open `.` list.
    pub dot: Option<DotList>,
    /// The words of the open confirm ([`super::confirm_text`]).
    pub confirm: Option<String>,
    /// The strip under the head of a session pane in Focus (§8.2); `None` elsewhere.
    pub strip: Option<StripVm>,
    /// The state block of the watch pane (§7.3); `None` elsewhere.
    pub state: Option<StateBlockVm>,
    /// Not sent / answered elsewhere (§17 rows 11 and 13); the card's status has the
    /// words.
    pub note: Option<CardNote>,
    pub actions: ActionRow,
    /// The pane is a visit (§8.3): where it is drawn and its note.
    pub visit: Option<super::visit::VisitVm>,
    /// The short pane of a visit over this pane, with the keys: this pane then has no
    /// action row, and its strip says `open below`.
    pub inset: Option<Box<PaneVm>>,
    /// A pull request pane (§6.3): its main column, ready card and policy; the blocks
    /// above hold nothing for it. `None` on every other object.
    pub pr: Option<super::pr_pane::PrPaneVm>,
    /// The body of a run, a config change or a Neil item pane (§6.1); the blocks above
    /// hold nothing for it. `None` on every other object.
    pub other: Option<super::other_pane::OtherPaneVm>,
}

/// What the stage body shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageScreen {
    Pane(Box<PaneVm>),
    /// No item (§17 rows 1 to 7): `Clear`, `Filtered` or `Stale`.
    Clear(Box<ClearVm>),
    /// A lens in the pane (phase 10): the page the lens model made.
    Lens(Box<super::lens::LensVm>),
}

/// What the window loaded for the session of the pane in focus, off the reducer. The
/// caller gives the detail of that session and of no other.
#[derive(Clone, Copy, Default)]
pub struct PaneSrc<'a> {
    pub detail: Option<&'a SessionDetail>,
    pub lists: Option<&'a Lists>,
    /// The terminal snapshots of the session panes that have not the focus (§8). Such a
    /// pane reads its screen here and never from `ReduceCtx::screen`: `None`, or no
    /// snapshot yet, and it shows no terminal content.
    pub snaps: Option<&'a super::snapshots::Snaps>,
}

pub(super) fn text_px(s: &str, font: f32) -> f32 {
    s.chars().map(char_em).sum::<f32>() * font
}

/// One line, cut with " …" when it is wider than `px`.
pub(super) fn cut_line(s: &str, px: f32, font: f32) -> String {
    if text_px(s, font) <= px {
        return s.to_string();
    }
    let room = px - text_px(" …", font);
    let (mut used, mut out) = (0.0, String::new());
    for c in s.chars() {
        used += char_em(c) * font;
        if used > room {
            break;
        }
        out.push(c);
    }
    format!("{} …", out.trim_end())
}

/// `text` wrapped at words into lines `px` wide; with `max` lines at most, the last one
/// then ends with " …". Returns the lines and whether text was cut.
pub(super) fn wrap(text: &str, px: f32, font: f32, max: Option<usize>) -> (Vec<String>, bool) {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for w in text.split_whitespace() {
        if cur.is_empty() {
            cur.push_str(w);
        } else if text_px(&cur, font) + text_px(" ", font) + text_px(w, font) <= px {
            cur.push(' ');
            cur.push_str(w);
        } else {
            lines.push(std::mem::replace(&mut cur, w.to_string()));
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    match max {
        Some(n) if lines.len() > n => {
            lines.truncate(n);
            if let Some(last) = lines.last_mut() {
                // Whole words go until " …" has room.
                while text_px(last, font) + text_px(" …", font) > px && last.contains(' ') {
                    let at = last.rfind(' ').unwrap_or(0);
                    last.truncate(at);
                }
                last.push_str(" …");
            }
            (lines, true)
        }
        _ => (lines, false),
    }
}

pub(super) fn key_word(k: AnswerKey) -> String {
    match k {
        AnswerKey::Yes => "y".into(),
        AnswerKey::No => "n".into(),
        AnswerKey::Option(n) => format!("option {n}"),
    }
}

/// The decision card of the pane in focus; `None` when it has no card state.
#[allow(clippy::too_many_arguments)]
fn decision_card(
    st: &UiState,
    p: &Pane,
    id: &SessionId,
    item: Option<&QueueItem>,
    small: bool,
    card_px: f32,
    red: &Redactor,
    ctx: &ReduceCtx,
    now: i64,
) -> Option<DecisionCard> {
    let status = answer::card_of(st, p, ctx)?;
    let d = answer::decision(id, ctx);
    // §11: inside the cancel window the answer that waits is the one drawn.
    let (sel, status_keys) = match &status {
        Card::SendingAt { key, .. } => (
            Some(*key),
            scope_chips(super::scope(st, ctx), &[&act::CANCEL_SEND, &act::SEND_NOW]),
        ),
        _ => (p.input.selection, vec![]),
    };
    let permission = item.is_some_and(|i| i.ask == Some(AskKind::Permission))
        || st.rail.get(id).is_some_and(|f| f.permission);
    let asked = item
        .map(|i| age::wait_text(i.since, now, i.wait_at_least))
        .filter(|w| !w.is_empty())
        .map_or_else(String::new, |w| format!("asked {w} ago"));
    let px = (card_px - CARD_PAD).min(CARD_PROSE_MAX as f32);
    let max = if small { 2 } else { 3 };
    let (question, cut) = match &d {
        Some(d) => wrap(
            &red.redact(&d.question),
            px,
            QUESTION_FONT,
            sel.is_none().then_some(max),
        ),
        None => (vec![], false),
    };
    let question_cut = cut
        .then(|| format!("Question cut at {max} lines. The full text is the end of the terminal."));
    let mut options = Vec::new();
    let mut more = 0;
    match &d {
        // A yes/no ask: `y` and `n`, never digits.
        Some(d) if d.options.is_empty() => {
            for (key, cap, label) in [(AnswerKey::Yes, "y", "Yes"), (AnswerKey::No, "n", "No")] {
                options.push(CardOption {
                    key: Some(key),
                    cap: cap.into(),
                    label: label.into(),
                    selected: sel == Some(key),
                });
            }
        }
        Some(d) => {
            for o in &d.options {
                if options.len() == OPTIONS_MAX {
                    more += 1;
                    continue;
                }
                // The parser's label is the row as drawn, `2. Label`.
                let label = o.label.split_once(". ").map_or(&*o.label, |l| l.1);
                let key = (d.has_option(o.number) && o.number <= 9)
                    .then_some(AnswerKey::Option(o.number));
                options.push(CardOption {
                    key,
                    cap: o.number.to_string(),
                    label: cut_line(&red.redact(label), px - 40.0, OPTION_FONT),
                    selected: key.is_some() && sel == key,
                });
            }
        }
        None => {}
    }
    Some(DecisionCard {
        head: if permission { "PERMISSION" } else { "DECISION" },
        asked,
        question,
        question_cut,
        options,
        more: (more > 0).then(|| format!("{more} more have no key. Name one in a reply.")),
        status_text: status.text(),
        status,
        status_keys,
    })
}

/// The one line of a pane out of the focus whose screen has nothing on it (B17, B22).
pub const EMPTY_SCREEN: &str = "No lines on its screen to show here.";

/// A session in Neil's queue (status `queued`): no process yet, so no terminal.
pub fn queued(v: Option<&SessionView>) -> bool {
    v.is_some_and(|v| v.facts.status == "queued")
}

/// The line of a session that waits in Neil's queue, in the place of its terminal.
pub fn queued_words(cfg: &neil_core::config::Config) -> String {
    format!(
        "Waits to start: Neil runs at most {} sessions at once (Settings, \
         max_concurrent_sessions). It starts when one of them ends.",
        cfg.global.max_concurrent_sessions
    )
}

/// The last `n` lines of the session's screen that hold something to read, redacted.
fn terminal_lines(id: &SessionId, n: usize, red: &Redactor, ctx: &ReduceCtx) -> Vec<String> {
    let Some(screen) = (ctx.screen)(id) else {
        return vec![];
    };
    lines_of(&screen, n, red)
}

/// The last `n` lines of `screen` that are not blank, redacted and cut, oldest first.
fn lines_of(screen: &str, n: usize, red: &Redactor) -> Vec<String> {
    // Redacted as one text: a secret that spans lines is only recognised whole.
    let text = red.redact(screen);
    let mut v: Vec<String> = text
        .lines()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .take(n)
        .map(|l| l.trim_end().chars().take(TERMINAL_COLS).collect())
        .collect();
    v.reverse();
    v
}

/// The facts of a session: the brief's facts when the detail is loaded, then the facts
/// of the board; a name once.
fn facts(v: &SessionView, src: &PaneSrc, hosted: bool, ctx: &ReduceCtx) -> Vec<(String, String)> {
    let mut rows = match src.detail {
        Some(d) => {
            let parent = (v.parent.as_ref())
                .and_then(|p| (ctx.view)(p))
                .map(|p| rail::clean_title(&p.title));
            brief::facts(v, d, parent.as_deref(), None)
        }
        None => vec![],
    };
    for r in crate::view::session_details(v, hosted) {
        if !rows.iter().any(|x| x.0 == r.0) {
            rows.push(r);
        }
    }
    let extra = state_facts(v, &ctx.cfg.notify.mute_repos);
    // The stage's own words for the state, and the rows of improve 11.3 under it, so they
    // are on the first page.
    let at = match rows.iter().position(|r| r.0 == "State") {
        Some(i) => {
            if let Some(w) = state_words(&v.facts.state) {
                rows[i].1 = w.into();
            }
            i + 1
        }
        None => 0,
    };
    rows.splice(at..at, extra);
    rows
}

/// The State fact in the stage's words, for the states the screen reader names
/// ([`rail::ScreenHint`]); `None`: the plain state label.
pub fn state_words(state: &str) -> Option<&'static str> {
    match rail::ScreenHint::of(state) {
        rail::ScreenHint::Unreadable => Some("waits · Neil could not read its screen"),
        // A hint only: no mark, no count, gone with the next output.
        rail::ScreenHint::MaybeWaiting => {
            Some("may be waiting · a hint, gone with the next output")
        }
        rail::ScreenHint::Read => None,
    }
}

/// Facts the board read has and the plain details do not (improve 11.3): the live children
/// that wait on someone, and a repository whose notifications are muted
/// (`[notify] mute_repos`).
pub fn state_facts(v: &SessionView, mute_repos: &[String]) -> Vec<(String, String)> {
    let mut rows = vec![];
    match v.facts.blocked_children {
        0 => {}
        1 => rows.push(("Blocks".into(), "1 session that waits".into())),
        n => rows.push(("Blocks".into(), format!("{n} sessions that wait"))),
    }
    let repo = v.facts.repo.as_deref().unwrap_or_default();
    if !repo.is_empty() && mute_repos.iter().any(|m| m.eq_ignore_ascii_case(repo)) {
        rows.push(("Notifications".into(), "muted for this repository".into()));
    }
    rows
}

fn facts_block(
    rows: Vec<(String, String)>,
    watched: bool,
    page: usize,
    per: usize,
) -> Option<Block> {
    if rows.is_empty() {
        return None;
    }
    let pages = rows.len().div_ceil(per);
    let page = page.min(pages - 1);
    let rows: Vec<(String, String)> = rows.into_iter().skip(page * per).take(per).collect();
    Some(Block::Facts {
        head: String::new(),
        note: None,
        sources: (rows.iter())
            .map(|r| reach::fact_source(&r.0, watched))
            .collect(),
        rows,
        page,
        pages,
    })
}

fn changed_block(l: &Lists, beside_recap: bool) -> Option<Block> {
    if l.files.is_empty() && l.load == Load::Idle {
        return None;
    }
    let (add, del) = l.add_del.unwrap_or_else(|| {
        (
            l.files.iter().map(|f| f.1).sum(),
            l.files.iter().map(|f| f.2).sum(),
        )
    });
    Some(Block::Changed {
        rows: l.files.iter().take(CHANGED_ROWS).cloned().collect(),
        total: l.files_total.unwrap_or(l.files.len() as u32),
        add,
        del,
        load: l.load.clone(),
        beside_recap,
        head: String::new(),
        row_px: 0,
        fills: false,
    })
}

/// The mark of the tag of a queue item in Up next.
pub(super) fn item_mark(k: ItemKind) -> Option<Mark> {
    match k {
        ItemKind::Ask => Some(Mark::Blocked),
        ItemKind::Stuck => Some(Mark::Stuck),
        _ => None,
    }
}

fn up_next(items: &[QueueItem], at: Option<usize>, now: i64, rows: usize) -> Option<Block> {
    let rows: Vec<UpNextRow> = (items.iter())
        .skip(at.map_or(0, |i| i + 1))
        .take(rows)
        .map(|i| UpNextRow {
            tag: kind_tag(i.kind),
            title: i.title.clone(),
            wait: age::wait_text(i.since, now, i.wait_at_least),
            detail: String::new(),
            mark: item_mark(i.kind),
        })
        .collect();
    (!rows.is_empty()).then_some(Block::UpNext(rows))
}

/// The card of a hosted ask whose screen Neil could not read (§17 row 18, hosted).
pub const UNREADABLE_CARD: &str = "It waits for you. Neil could not read what it asks: the \
     screen is of a claude version Neil does not know. The terminal shows it.";

/// The session waits and Neil could not read its screen (`unknown_screen`).
fn unreadable(v: Option<&SessionView>) -> bool {
    v.is_some_and(|v| rail::ScreenHint::of(&v.facts.state) == rail::ScreenHint::Unreadable)
}

/// Why a stuck session is stuck, in words: the cause the board read wrote, else Neil's
/// rule, else its state.
fn stuck_reason(st: &UiState, id: &SessionId, v: Option<&SessionView>, item: &QueueItem) -> String {
    if item.derived {
        return "No event for longer than the stuck limit.".into();
    }
    if let Some(c) = st
        .rail
        .get(id)
        .map(|f| f.cause.trim())
        .filter(|c| !c.is_empty())
    {
        return c.to_string();
    }
    match v {
        Some(v) if v.facts.status == "failed" => "Its process failed.".into(),
        Some(v) => format!("It is {}.", crate::view::state_label(&v.facts.state)),
        None => "Neil cannot read its state.".into(),
    }
}

fn evidence(src: &PaneSrc, red: &Redactor) -> Vec<String> {
    let Some(c) = src.detail.and_then(brief::checks) else {
        return vec![];
    };
    (c.failed.iter())
        .chain(c.lines.iter())
        .take(EVIDENCE_LINES)
        .map(|l| red.redact(l))
        .collect()
}

fn handled_card(h: &super::HandledAct, now: i64) -> HandledCard {
    let (head, word, sent) = match h.act {
        ActKind::Answered(k) => ("You answered", "answered", Some(key_word(k))),
        ActKind::Replied => ("You replied", "replied", None),
        ActKind::Opened => ("You opened it", "opened", None),
        ActKind::Snoozed => ("You snoozed it", "snoozed", None),
        ActKind::Pinned => ("You pinned it", "pinned", None),
        ActKind::Muted => ("You muted it", "muted", None),
        ActKind::Archived => ("You archived it", "archived", None),
        ActKind::Noted => ("You wrote a note", "noted", None),
        ActKind::Started => ("You started a session on it", "started", None),
        ActKind::ClosedPane => ("You closed its pane", "closed", None),
        ActKind::Kept => ("You kept it", "kept", None),
        ActKind::Discarded => ("You discarded it", "discarded", None),
    };
    HandledCard {
        head,
        age: format!("{word} {} ago", age::age_text(h.at.max(1), now)),
        sent,
    }
}

/// The words of the action that opens a field.
fn field_title(u: FieldUse) -> &'static str {
    match u {
        FieldUse::Reply => act::REPLY.label,
        FieldUse::FollowUp => act::FOLLOW_UP.label,
        FieldUse::Result => act::RESULT.label,
        FieldUse::StartSession => act::START_SESSION_ON.label,
        FieldUse::BrowserCheck => act::BROWSER_CHECK.label,
        FieldUse::Note => act::NOTE.label,
    }
}

fn boxed_word(o: &ObjectRef) -> Option<&'static str> {
    match o {
        ObjectRef::Pr(_) => Some("PULL REQUEST"),
        ObjectRef::Run(_) => Some("WORKFLOW RUN"),
        ObjectRef::ConfigChange(_) => Some("CONFIG CHANGE"),
        ObjectRef::NeilItem(_) => Some("NEIL"),
        ObjectRef::Session(_) | ObjectRef::Lens(_) => None,
    }
}

fn head(
    st: &UiState,
    p: &Pane,
    v: Option<&SessionView>,
    at: Option<usize>,
    watched: bool,
    compact: bool,
    now: i64,
) -> PaneHead {
    let items = &st.stage.queue.items;
    let item = at.map(|i| &items[i]);
    let mut notes = Vec::new();
    let mut boxed = boxed_word(&p.object);
    let mut tone = if boxed.is_some() {
        HeadTone::Neutral
    } else {
        HeadTone::Session
    };
    let mut mark = None;
    if let ObjectRef::Session(id) = &p.object {
        // The rail's mark; else the item's; else the bucket of the session as it is now (a
        // session that is no queue item, opened from a lens: a quiet ring for an unknown
        // state, §7.6).
        mark = (st.rail.get(id).map(|f| f.mark))
            .or(item.map(|i| match i.kind {
                ItemKind::Stuck => Mark::Stuck,
                _ => Mark::Blocked,
            }))
            .or_else(|| v.map(|v| rail::mark_of(rail::bucket(v, now))));
        if item.is_some_and(|i| i.kind == ItemKind::Stuck) {
            (boxed, tone) = (Some("STUCK"), HeadTone::Warn);
        }
        notes.extend(handoff::head_note(st, id));
        if st.stage_vm.away.get(id) == Some(&handoff::Away::Answered) {
            notes.push(handoff::ANSWERED_AWAY.into());
        }
        let cloud = st.source_as_of.cloud;
        if watched && let Some(t) = cloud.filter(|t| now - t > STALE_SECS) {
            notes.push(format!("cloud state {} old", age::age_text(t, now)));
        }
    }
    if let Some(h) = &p.handled {
        (boxed, tone) = (Some("HANDLED"), HeadTone::Green);
        notes.insert(0, handled_card(h, now).age);
    }
    if st.stage.queue.only_skipped && item.is_some() {
        notes.push("skipped once · nothing else waits, so it is here again".into());
    }
    let title = match (v, item) {
        (Some(v), _) => rail::clean_title(&v.title),
        (None, Some(i)) => i.title.clone(),
        (None, None) => match &p.object {
            ObjectRef::Session(id) => id.to_string(),
            ObjectRef::Pr(s)
            | ObjectRef::Run(s)
            | ObjectRef::ConfigChange(s)
            | ObjectRef::NeilItem(s) => s.clone(),
            ObjectRef::Lens(_) => String::new(),
        },
    };
    // A cloud session shows `acme/api`, as claude.ai names it; a hosted one the short name.
    let repo = (v
        .and_then(|v| v.facts.repo.as_deref())
        .map(|r| if watched { r } else { rail::short_repo(r) }))
    .map(str::to_string)
    .or(item.map(|i| i.repo.clone()))
    .unwrap_or_default();
    let profile = (v.map(|v| v.profile.as_str()))
        .or(item.map(|i| i.profile.as_str()))
        .filter(|p| !p.is_empty())
        .map_or_else(String::new, |p| crate::profiles::label_of(st, p));
    PaneHead {
        position: match at {
            // §17 row 9: two Neil items say `1 of 2 Neil items`.
            Some(i) => crate::stage::other_items::neil_position(items, i)
                .unwrap_or_else(|| format!("{} of {}", i + 1, items.len())),
            None => (st.stage_vm.focus + 1).to_string(),
        },
        mark,
        boxed,
        tone,
        title,
        cloud: watched,
        github_only: watched && v.is_some_and(|v| v.cloud_session_id.is_none()),
        runs_on: "",
        repo,
        profile,
        pr: v.and_then(|v| v.prs.first()).map(|p| p.number),
        // §7.2: a watched ask says `waiting ≥ 2d`; the `w` view keeps the shared words.
        because: item.map_or_else(String::new, |i| {
            let b = dot::head(i, items, now);
            let stuck = v
                .filter(|_| watched)
                .and_then(|v| cloud_pane::stuck_because(i, v, now));
            if watched && compact {
                // Room: the head of a compact watched pane ends with the pull request.
                String::new()
            } else if let Some(b) = stuck {
                b
            } else if watched && i.kind == ItemKind::Ask && b.contains("oldest ask (") {
                b.replacen("oldest ask (", "oldest ask (waiting ", 1)
            } else {
                b
            }
        }),
        notes,
    }
}

/// The width of the side column of the watch pane (§4.2); `None`: compact.
fn right_of_watch(width_px: f32, multi: bool) -> Option<u32> {
    let room = if multi {
        width_px >= super::fit::FOCUS_SIDE_MIN_PANE_PX
    } else {
        StageClass::of(width_px).right_col().is_some()
    };
    room.then_some(watch_pane::SIDE_PX)
}

/// The head of the watch pane (§7.3): the pane number, the mark, the title, `CLOUD`, the
/// repository, the profile and where it runs. Why it is here and the age of the cloud are
/// the strip's and the state block's.
fn watch_head(h: &mut PaneHead, focus: usize) {
    h.position = (focus + 1).to_string();
    h.because.clear();
    h.boxed = None;
    h.tone = HeadTone::Session;
    h.pr = None;
    h.notes.retain(|n| !n.starts_with("cloud state "));
    h.runs_on = watch_pane::RUNS_ON;
}

/// The pane in focus as a view-model. `None`: no pane, or a lens (phase 10). With the
/// short pane of a visit open (§8.3) it is the pane under it, and the short pane, which
/// has the keys, is `PaneVm::inset`.
fn pane_vm(
    st: &UiState,
    ctx: &ReduceCtx,
    src: &PaneSrc,
    width_px: f32,
    now: i64,
) -> Option<PaneVm> {
    let vm = &st.stage_vm;
    let Some(over) = &vm.inset else {
        return pane_vm_of(st, vm.pane()?, true, ctx, src, width_px, now);
    };
    let mut under = pane_vm_of(st, vm.stage_pane()?, false, ctx, src, width_px, now)?;
    // The window loaded `src` for the session under the short pane, not for the visit.
    let none = PaneSrc::default();
    under.inset = pane_vm_of(st, over, true, ctx, &none, width_px, now).map(Box::new);
    Some(under)
}

/// Pane `p` as a view-model. `keys`: it is the pane that has the keys (`StageVm::pane`);
/// the pane under the short pane of a visit is not, and has no action row, no `.` list,
/// no confirm and no why view.
fn pane_vm_of(
    st: &UiState,
    p: &Pane,
    keys: bool,
    ctx: &ReduceCtx,
    src: &PaneSrc,
    width_px: f32,
    now: i64,
) -> Option<PaneVm> {
    if matches!(p.object, ObjectRef::Lens(_)) {
        return None;
    }
    // §8.3: the short pane of a visit.
    let visit = super::visit::vm(st, p, width_px);
    let inset = visit
        .as_ref()
        .is_some_and(|v| v.place == super::visit::Place::Short);
    let class = StageClass::of(width_px);
    let focus_stage = st.stage_vm.kind == super::StageKind::Focus;
    let multi = st.stage_vm.panes.len() > 1;
    let right = super::fit::facts_col(width_px, focus_stage, multi).filter(|_| p.facts);
    let compact = right.is_none();
    // A pane of the stage that is not the pane in focus: no live terminal, no strip.
    let background = !keys && !(st.stage_vm.stage_pane()).is_some_and(|f| std::ptr::eq(f, p));
    let short = width_px < SHORT_PANE_PX;
    let small = compact || short;
    let items = &st.stage.queue.items;
    let at = items.iter().position(|i| p.object.is_item(&i.key));
    let item = at.map(|i| &items[i]);
    let locked = p.input.locked.as_ref();
    let mut view = None;
    let mut has_card = false;
    if let ObjectRef::Session(id) = &p.object {
        view = (ctx.view)(id);
    }
    // §7.2: the watched layout; every word is made in `cloud_pane`. On a Focus stage it is
    // the watch pane (§7.3, `watch_pane`).
    let watched_layout = cloud_pane::applies(st, view.as_ref(), &p.object);
    let watch = watch_pane::applies(st, p, view.as_ref());
    let right = if watch {
        right_of_watch(width_px, multi)
    } else {
        right
    };
    let compact = right.is_none();
    // §6.4: the wide Triage has a third column for up next and the fleet, on the one pane
    // of a hosted or watched session that is not the watch pane (Focus).
    let wide = (super::wide::applies(class) && !compact && !watch && st.stage_vm.panes.len() == 1)
        .then(|| super::wide::column(&st.stage.queue, at, now));
    let wide_px = if wide.is_some() {
        super::fit::UP_NEXT_COL as f32
    } else {
        0.0
    };
    let mut strip = None;
    let mut watched = None;
    let mut state = None;
    let mut behind: Vec<&'static str> = Vec::new();
    let mut facts_pager: Option<(usize, usize)> = None;
    let win_h = if st.win_h > 0.0 { st.win_h } else { 900.0 };
    let body = body_px(win_h, focus_stage);
    let mut blocks: Vec<Placed> = match view.as_ref().filter(|_| watched_layout) {
        Some(v) if watch => {
            let src = cloud_pane::Src {
                st,
                ctx,
                pane: p,
                src,
                view: v,
                item,
                at,
                room: cloud_pane::Room {
                    width: width_px,
                    height: if st.win_h > 0.0 { st.win_h } else { 900.0 },
                    right,
                },
                now,
            };
            let h = head(st, p, view.as_ref(), at, true, compact, now);
            let title = h.title.clone();
            let l = watch_pane::layout(&src, h.mark, &title);
            watched = Some(l.strip);
            state = Some(l.state);
            l.blocks
        }
        Some(v) => cloud_pane::blocks(&cloud_pane::Src {
            st,
            ctx,
            pane: p,
            src,
            view: v,
            item,
            at,
            room: cloud_pane::Room {
                width: width_px,
                height: if st.win_h > 0.0 { st.win_h } else { 900.0 },
                right,
            },
            now,
        }),
        None => Vec::new(),
    };
    // §8.2: every session pane in Focus has the strip, in focus or not (it is always
    // there, so the grid never changes); a hosted one gets it here. A watch pane has its
    // own rows in the same machine.
    if strip.is_none()
        && st.stage_vm.kind == super::StageKind::Focus
        && matches!(p.object, ObjectRef::Session(_))
        && !p.visit
    {
        let src = super::strip::Src {
            watched: watched.as_ref(),
            st,
            scope: super::scope(st, ctx),
            pane: p,
            work_dir: view.as_ref().and_then(|v| v.work_dir.as_deref()),
            width_px,
            now,
            utc_offset: ctx.cfg.notify.quiet.utc_offset_minutes.unwrap_or(0) * 60,
            queued: queued(view.as_ref()),
        };
        // A hosted pane out of the focus has its idle line, no chip: arrivals and visits
        // are named where the keys are.
        strip = Some(if background && watched.is_none() {
            super::strip::idle_only(&src)
        } else {
            super::strip::vm(&src)
        });
    }
    let mut put = |col: Col, b: Option<Block>| blocks.extend(b.map(|block| Placed { col, block }));
    let side = if compact { Col::Main } else { Col::Right };
    if watched_layout && view.is_some() {
        if let Some(h) = &p.handled {
            // §6.5 rule 3: the handled card takes the place of the away card.
            blocks.retain(|b| {
                !matches!(
                    b.block,
                    Block::Away(_) | Block::Reason(_) | Block::NoLink(_) | Block::Stuck(_)
                )
            });
            blocks.push(Placed {
                col: side,
                block: Block::Handled(handled_card(h, now)),
            });
        }
        // §4.4, watched compact: the away card and Activity (3 rows) keep their room; the
        // facts row, the last message and the recap yield from the end.
        if small && !watch && !inset {
            behind = yield_blocks(&mut blocks, body);
        }
    } else if let ObjectRef::Session(id) = &p.object {
        let v = view.as_ref();
        let hosted = v.is_some_and(|v| reach::reach(v, false).hosted());
        let red = Redactor::default();
        let card_px = right.map_or(width_px, |w| w as f32);
        // The card: handled, else the decision, else the reason of a stuck session.
        let card = if let Some(h) = &p.handled {
            Some(Block::Handled(handled_card(h, now)))
        } else if let Some(c) = decision_card(st, p, id, item, small, card_px, &red, ctx, now) {
            has_card = true;
            Some(Block::Decision(c))
        } else if item.is_some_and(|i| i.kind == ItemKind::Ask) && unreadable(v) {
            // §17 row 18 for a hosted session: it waits, and its screen could not be read.
            // No question text and no answer keys (I10, §6 rule 3); the terminal shows it.
            let scope = super::pane_scope(st, p, ctx);
            let keys = (object_chips(st, p, scope, ctx).into_iter())
                .filter(|c| [act::TERMINAL_VIEW.name, act::TYPE_IN_IT.name].contains(&c.action))
                .collect();
            Some(Block::Reason(ReasonCard {
                ask: true,
                reason: UNREADABLE_CARD.into(),
                evidence: vec![],
                keys,
            }))
        } else {
            item.filter(|i| i.kind == ItemKind::Stuck).map(|i| {
                let scope = super::pane_scope(st, p, ctx);
                let mut keys = object_chips(st, p, scope, ctx);
                keys.truncate(3);
                Block::Reason(ReasonCard {
                    ask: false,
                    reason: stuck_reason(st, id, v, i),
                    evidence: evidence(src, &red),
                    keys,
                })
            })
        };
        let recap_lines: Vec<String> = (src.lists.map(|l| l.recap.clone()))
            .filter(|r| !r.is_empty())
            .or_else(|| src.detail.map(|d| brief::recap_of(&d.events)))
            .unwrap_or_default();
        let lines = if short {
            TERMINAL_LINES_SHORT
        } else if inset {
            super::visit::SHORT_LINES
        } else if compact {
            // §4.4 compact: the card keeps its room; the lines take 5 to 12 of the rest.
            compact_lines(body, card.as_ref())
        } else {
            TERMINAL_LINES
        };
        // §6.1 (backlog B5): in the two-column pane the terminal lines take the height
        // the recap leaves, as many as fit.
        let lines = if small {
            lines
        } else {
            let recap_n = recap_lines.len().min(RECAP_LINES);
            let main_px = width_px - right.unwrap_or(0) as f32 - wide_px;
            let beside = recap_n > 0 && main_px >= CHANGED_BESIDE_PX;
            let changed_n = src.lists.map_or(0, |l| l.files.len().min(CHANGED_ROWS));
            super::wide::term_lines_in(win_h, recap_n, changed_n, beside)
        };
        // B50: a pane out of the focus fills its lines from the tail of the history the
        // snapshot brought (scrollback then the screen), not the screen alone.
        let tail = src.snaps.filter(|_| background).and_then(|s| s.tail(id));
        let term_lines = match tail {
            Some(t) => lines_of(t, lines, &red),
            None => terminal_lines(id, lines, &red, ctx),
        };
        // `t`, and a terminal that has the keyboard: the terminal itself (§8.1).
        let focused = matches!(&st.mode, crate::Mode::Terminal { id: f } if f == id);
        let live = hosted && (p.term || (focused && !background));
        // B17/B22: a pane out of the focus with no line to show (an empty screen, or a
        // terminal this process cannot read, so no snapshot ever comes) would be an empty
        // box: it says so in one line and the Facts take the room.
        let blank = background && live && term_lines.is_empty();
        let term = if hosted && queued(v) {
            Some(Block::Terminal(vec![queued_words(ctx.cfg)]))
        } else if blank {
            Some(Block::Terminal(vec![EMPTY_SCREEN.to_string()]))
        } else if live && background {
            // §8: only the terminal of the pane in focus is live; this is its snapshot.
            let mut t = live_term(st, id, v, term_lines);
            t.focused = false;
            t.tabs.iter_mut().for_each(|tab| tab.chord = None);
            t.scrolled = scrolled_words(p.snap_back());
            t.find = None;
            Some(Block::Snapshot(t))
        } else if live {
            Some(Block::Live(live_term(st, id, v, term_lines)))
        } else {
            Some(term_lines)
                .filter(|l| !l.is_empty())
                .map(Block::Terminal)
        };
        let recap = (!recap_lines.is_empty())
            .then(|| Block::Recap(recap_lines.iter().take(RECAP_LINES).cloned().collect()));
        let main_px = width_px - right.unwrap_or(0) as f32 - wide_px;
        let beside = !compact && recap.is_some() && main_px >= CHANGED_BESIDE_PX;
        let changed = src.lists.and_then(|l| changed_block(l, beside));
        let per = if small {
            FACTS_ROWS_COMPACT
        } else {
            FACTS_ROWS
        };
        let fact_rows = v.map(|v| facts(v, src, hosted, ctx)).unwrap_or_default();
        let facts = facts_block(fact_rows.clone(), !hosted, p.facts_page, per);
        let aside_rows = super::handoff::set_aside(st).len();
        let next =
            up_next(items, at, now, up_next_rows(aside_rows)).filter(|_| p.handled.is_none());
        // §7.4: while items are opened the right column has Set aside, on any pane.
        let aside = cloud_pane::set_aside(st, ctx, now);
        if live && (short || compact) {
            // The terminal has the room of the pane; the card stays over it.
            put(Col::Main, card);
            put(Col::Main, term);
            if blank {
                // The room of the lines: every fact row on one page.
                let all = fact_rows.len().max(1);
                put(Col::Main, facts_block(fact_rows.clone(), !hosted, 0, all));
            }
        } else if live {
            put(side, card);
            put(Col::Main, term);
            put(side, facts);
            put(side, changed.filter(|_| !beside));
            put(side, next);
            put(side, aside);
        } else if short || compact {
            // §4.4: the short pane has three terminal lines, then the card at full width;
            // compact: card, terminal lines, facts row, recap. What does not fit the height
            // yields from the end and is behind `]`, never cut.
            let first = if short {
                [term, card.clone()]
            } else {
                [card.clone(), term]
            };
            let tail = [facts.clone(), recap.clone(), changed.clone(), next.clone()];
            let mut fitted: Vec<Placed> = (first.into_iter().chain(tail).flatten())
                .map(|block| Placed {
                    col: Col::Main,
                    block,
                })
                .collect();
            if !inset {
                behind = yield_blocks(&mut fitted, body);
            }
            if behind.contains(&"facts") && p.handled.is_none() {
                // Facts moved behind `]`: page 0 has the card and the lines, page n the
                // facts in the place of the lines, then what else fits.
                let total = fact_rows.len().div_ceil(per).max(1) + 1;
                let at = p.facts_page.min(total - 1);
                facts_pager = Some((at, total));
                if at > 0 {
                    let mut f = facts_block(fact_rows.clone(), !hosted, at - 1, per);
                    if let Some(Block::Facts { page, pages, .. }) = f.as_mut() {
                        (*page, *pages) = (at, total);
                    }
                    let used: f32 = (card.iter().chain(&f)).map(block_px).sum();
                    let mut keep: Vec<Placed> = (recap.clone().into_iter())
                        .chain(changed.clone())
                        .chain(next.clone())
                        .map(|block| Placed {
                            col: Col::Main,
                            block,
                        })
                        .collect();
                    behind = yield_blocks(&mut keep, (body - used).max(0.0));
                    behind.insert(0, "terminal lines");
                    fitted = (card.clone().into_iter().chain(f))
                        .map(|block| Placed {
                            col: Col::Main,
                            block,
                        })
                        .chain(keep)
                        .collect();
                }
            }
            blocks.extend(fitted);
        } else {
            // §4.4, right column: decision card · Facts · Changed · Up next. The main
            // column (§6.1): the recap, Changed beside it, the terminal lines.
            // Beside the recap, Changed follows it directly (the GUI pairs them in one row).
            let (beside_changed, side_changed) = match beside {
                true => (changed, None),
                false => (None, changed),
            };
            put(side, card.clone());
            put(Col::Main, recap);
            put(Col::Main, beside_changed);
            put(Col::Main, term);
            // The right column keeps the height of the body: the card first, then Facts
            // (six rows, three when room is short; `]` pages the rest), then Changed, Up
            // next and Set aside yield whole from the end.
            let next = next.filter(|_| wide.is_none());
            let rest = |f: &Option<Block>| {
                [
                    card.clone(),
                    f.clone(),
                    side_changed.clone(),
                    next.clone(),
                    aside.clone(),
                ]
            };
            let px = |v: &[Option<Block>]| v.iter().flatten().map(block_px).sum::<f32>();
            let mut facts = facts;
            if px(&rest(&facts)) > body && p.handled.is_none() && !fact_rows.is_empty() {
                facts = facts_block(fact_rows.clone(), !hosted, p.facts_page, FACTS_ROWS_COMPACT);
            }
            let used = px(&[card.clone(), facts.clone()]);
            let mut tail: Vec<Placed> = [side_changed.clone(), next.clone(), aside.clone()]
                .into_iter()
                .flatten()
                .map(|block| Placed { col: side, block })
                .collect();
            if !inset {
                behind = yield_blocks(&mut tail, (body - used).max(0.0));
            }
            put(side, facts);
            blocks.extend(tail);
        }
    } else {
        put(side, up_next(items, at, now, UP_NEXT_ROWS));
    }
    if wide.is_some() {
        // The third column shows the next items: the right column keeps Facts.
        blocks.retain(|b| !matches!(b.block, Block::UpNext(_)));
    }
    let v = view.as_ref();
    let watched = v.is_some_and(|v| reach::reach(v, false).watched());
    let lock = locked.map(|keys| {
        let typed = keys.first().map_or_else(String::new, KeyChord::label);
        LockCard {
            text: format!("Keys are off. You typed `{typed}`. Nothing was sent."),
            in_card: has_card,
        }
    });
    // §9.7: on a pane with a card the lock takes the place of the card's status line.
    if let Some(l) = lock.as_ref().filter(|l| l.in_card) {
        for b in blocks.iter_mut() {
            if let Block::Decision(d) = &mut b.block {
                d.status_text.clone_from(&l.text);
            }
        }
    }
    if lock.is_some() {
        lock_caps_off(&mut blocks, &mut strip);
    }
    let field = p.input.field.as_ref().map(|f| FieldVm {
        what: f.what,
        title: field_title(f.what),
        text: f.buf.text.clone(),
        cursor: f.buf.cursor,
        multiline: f.buf.multiline,
        hint: field_chips(Scope::Field(f.what.kind())),
    });
    let dot = (keys && st.stage_vm.layer == Some(Layer::DotList)).then(|| DotList {
        rows: (super::dot_rows(st, ctx).into_iter().enumerate())
            .map(|(i, r)| DotRowVm {
                chip: chip(vec![r.chord], r.action),
                chosen: st.stage_vm.dot_row == Some(i),
            })
            .collect(),
        note: dot::note(st, ctx),
    });
    let facts_at = facts_pager.or_else(|| {
        (blocks.iter()).find_map(|b| match &b.block {
            Block::Facts { page, pages, .. } => Some((*page, *pages)),
            _ => None,
        })
    });
    let mine = (st.stage_vm.pane()).is_some_and(|q| q.object == p.object);
    let mut pane_head = head(st, p, v, at, watched, compact, now);
    if watch {
        watch_head(&mut pane_head, st.stage_vm.focus);
    }
    // §8.3: the short pane shows the card and the lines of the item (a hosted ask: six
    // terminal lines and the decision card; a watched ask: the away card and four
    // Activity rows; other kinds: the card), in one column.
    if inset {
        blocks.retain_mut(|b| {
            b.col = Col::Main;
            match &mut b.block {
                Block::Activity(a) => {
                    a.rows.truncate(super::visit::SHORT_ACTIVITY_ROWS);
                    a.fills = false;
                    true
                }
                Block::Decision(_)
                | Block::Reason(_)
                | Block::Handled(_)
                | Block::Terminal(_)
                | Block::Away(_)
                | Block::NoLink(_)
                | Block::Stuck(_) => true,
                _ => false,
            }
        });
    }
    // B18: stacked, the blocks are one column over 340 px. What does not fit yields whole
    // from the end (the card stays): the terminal lines go to what is left, or all of
    // them, and Activity keeps the rows that fit. The hint names what went.
    if inset && short {
        let h = visit
            .as_ref()
            .map_or(super::visit::SHORT_STACKED_PX, |v| v.height_px as f32);
        let note = visit.as_ref().is_some_and(|v| v.note.is_some());
        let room = h
            - super::visit::SHORT_CHROME_PX
            - if note {
                super::visit::SHORT_NOTE_PX
            } else {
                0.0
            };
        yield_short(&mut blocks, room, &mut behind);
    }
    Some(PaneVm {
        object: p.object.clone(),
        focus_head: focus_stage,
        head: pane_head,
        compact: compact || inset,
        right_px: if inset { 0 } else { right.unwrap_or(0) },
        short,
        blocks,
        behind,
        wide,
        lock,
        field,
        why: if keys { dot::why(st, ctx) } else { None },
        dot,
        confirm: if keys {
            super::confirm_text(st, ctx)
        } else {
            None
        },
        strip,
        state,
        note: p.input.note,
        actions: if keys {
            action_row(st, p, ctx, width_px, facts_at, watch.then_some(!compact))
        } else {
            ActionRow {
                quiet: Some(QUIET_ROW),
                ..ActionRow::default()
            }
        },
        visit,
        inset: None,
        // Both read the pane that has the keys: in a visit that is the short pane (§8.3),
        // never the pane under it.
        pr: (super::pr_pane::vm(st)).filter(|_| mine),
        other: (super::other_pane::vm(st, ctx, now)).filter(|_| mine),
    })
}

/// §9.7: a locked pane draws exactly three caps, the ones of its action row. The options,
/// cards and strip lose theirs; a click on a button still presses its chord (the pointer
/// works in a locked pane, §12).
fn lock_caps_off(blocks: &mut [Placed], strip: &mut Option<StripVm>) {
    let off = |c: &mut Chip| c.cap.clear();
    for b in blocks {
        match &mut b.block {
            Block::Decision(d) => {
                d.options.iter_mut().for_each(|o| o.cap.clear());
                d.status_keys.iter_mut().for_each(off);
            }
            Block::Reason(r) => r.keys.iter_mut().for_each(off),
            Block::Away(a) => {
                off(&mut a.open);
                a.attach.iter_mut().for_each(off);
            }
            Block::NoLink(n) => n.pr.iter_mut().for_each(off),
            Block::Stuck(c) => c.buttons.iter_mut().for_each(|b| off(&mut b.chip)),
            Block::TypeInto(t) => {
                off(&mut t.open);
                t.attach.iter_mut().for_each(off);
            }
            _ => {}
        }
    }
    strip
        .iter_mut()
        .for_each(|s| s.chips.iter_mut().for_each(off));
}

/// [`screen`] with what the window loaded for the session of the pane in focus (recap,
/// Changed, the check evidence).
pub fn screen_with(
    st: &UiState,
    ctx: &ReduceCtx,
    src: &PaneSrc,
    width_px: f32,
    now: i64,
) -> Option<StageScreen> {
    if let Some(l) = super::lens::lens_in_focus(st) {
        let compact = StageClass::of(width_px).right_col().is_none();
        // With a lens in focus the caller's detail is of the session of its selected row.
        let peek = super::peek::PeekSrc {
            detail: src.detail,
            lists: src.lists,
            checks_error: None,
        };
        return Some(StageScreen::Lens(Box::new(super::lens::lens_vm_with(
            st, l, ctx, now, compact, &peek,
        ))));
    }
    if st.stage_vm.pane().is_some() {
        return pane_vm(st, ctx, src, width_px, now).map(|vm| StageScreen::Pane(Box::new(vm)));
    }
    clear::clear_screen_at(st, now, width_px).map(|c| StageScreen::Clear(Box::new(c)))
}

/// One pane of the stage body: what it shows, whether it has the focus, and its width.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneScreen {
    /// The object of the pane: what the window keys the one `Pane` component by.
    pub key: String,
    pub screen: StageScreen,
    /// The pane in focus of a stage with several panes has the 2 px `--acc` border (§4.2).
    pub focused: bool,
    /// The width of the pane in px (§4.1).
    pub px: u32,
}

/// What the window keys a pane by: its object.
fn key_of(o: &ObjectRef) -> String {
    match o {
        ObjectRef::Session(id) => format!("s:{id}"),
        ObjectRef::Lens(l) => format!("l:{}", super::lens::title(*l)),
        ObjectRef::Pr(s) => format!("p:{s}"),
        ObjectRef::Run(s) => format!("r:{s}"),
        ObjectRef::ConfigChange(s) => format!("c:{s}"),
        ObjectRef::NeilItem(s) => format!("n:{s}"),
    }
}

/// The panes of the stage as view-models (§4.1, §8): one screen for each pane of
/// `StageVm::panes`, each at its own width (fractions 1; ½ + ½; ⅓ + ⅓ + ⅓ of `width_px`
/// without the 1 px dividers, [`super::panes::widths`]). The pane in focus is
/// [`screen_with`] at its width, with the loaded detail; every other pane has no loaded
/// detail, no action row and no live terminal (the terminal of the pane in focus is the
/// only live one, §8): a session pane out of the focus reads its screen from
/// [`PaneSrc::snaps`], and `ctx.screen` is never asked for it. A stage with one pane, or none, is exactly [`screen_with`] at
/// `width_px` (empty when that has no screen). Never more than one screen is the clear
/// screen.
pub fn screens_with(
    st: &UiState,
    ctx: &ReduceCtx,
    src: &PaneSrc,
    width_px: f32,
    now: i64,
) -> Vec<PaneScreen> {
    let vm = &st.stage_vm;
    let n = vm.panes.len();
    if n < 2 {
        let key = vm.pane().map(|p| key_of(&p.object)).unwrap_or_default();
        return (screen_with(st, ctx, src, width_px, now).into_iter())
            .map(|screen| PaneScreen {
                key: key.clone(),
                screen,
                focused: true,
                px: width_px.round() as u32,
            })
            .collect();
    }
    let focus = vm.focus.min(n - 1);
    let widths = super::panes::widths(width_px, n);
    let mut out = Vec::with_capacity(n);
    for (i, (p, w)) in vm.panes.iter().zip(widths).enumerate() {
        let screen = if i == focus {
            screen_with(st, ctx, src, w, now)
        } else if let ObjectRef::Lens(l) = p.object {
            let compact = StageClass::of(w).right_col().is_none();
            let peek = super::peek::PeekSrc::default();
            Some(StageScreen::Lens(Box::new(super::lens::lens_vm_with(
                st, l, ctx, now, compact, &peek,
            ))))
        } else {
            // §8: a pane out of the focus reads the snapshot the window keeps for its
            // session, never the terminal: no read per render.
            let snap = |id: &SessionId| src.snaps.and_then(|s| s.text(id));
            let bg = ReduceCtx {
                cfg: ctx.cfg,
                guard: ctx.guard,
                has_decision: ctx.has_decision,
                view: ctx.view,
                screen: &snap,
                now: ctx.now,
            };
            // B50: only the snapshots, for the tail of a pane that draws lines.
            let bg_src = PaneSrc {
                snaps: src.snaps,
                ..PaneSrc::default()
            };
            pane_vm_of(st, p, false, &bg, &bg_src, w, now).map(|v| StageScreen::Pane(Box::new(v)))
        };
        out.extend(screen.map(|screen| PaneScreen {
            key: key_of(&p.object),
            screen,
            focused: i == focus,
            px: w.round() as u32,
        }));
    }
    out
}

/// What the stage body shows: the pane in focus, or the stage without an item (§17 rows
/// 1 to 7). `None`: a lens has the pane (phase 10), or the queue has items and none is
/// on the stage yet. `width_px` is the width of the pane (logical px at 100 % zoom);
/// `now` is the age clock (`UiState::stage_clock`), so a text changes with the clock's
/// step and never per frame. The caller runs it when the state changed.
pub fn screen(st: &UiState, ctx: &ReduceCtx, width_px: f32, now: i64) -> Option<StageScreen> {
    screen_with(st, ctx, &PaneSrc::default(), width_px, now)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::stage::{
        Field, HandledAct, StageKind,
        queue::{self, ItemKey},
        reach::SourceAsOf,
    };
    use neil_core::{Light, config::Config};
    use neil_rules::SessionFacts;
    use std::sync::OnceLock;

    const NOW: i64 = 2_000_000_000;
    pub(crate) const YES_NO: &str = "Drop the legacy token table? (y/n)\n";
    const NUMBERED: &str = "Which palette?\n❯ 1. Reuse the theme colours\n  2. Dedicated chart palette, 8 hues\n  3. Greys only\n";

    fn cfg() -> &'static Config {
        static C: OnceLock<Config> = OnceLock::new();
        C.get_or_init(|| {
            neil_core::config::load_str(include_str!("../../../../examples/neil.toml")).unwrap()
        })
    }

    fn view(id: &str, light: Light, state: &str, age: i64) -> SessionView {
        SessionView {
            facts: SessionFacts {
                id: id.parse().unwrap(),
                repo: Some("acme/api".into()),
                status: "running".into(),
                state: state.into(),
                light,
                age_secs: 125,
                unread: 0,
                context: None,
                blocked_children: 0,
            },
            parent: None,
            title: format!("title of {id}"),
            overlay: Default::default(),
            prs: vec![],
            archived: false,
            attention: vec![],
            profile: "default".into(),
            cloud_session_id: None,
            location: Default::default(),
            agent: Default::default(),
            discovered: false,
            subagents: vec![],
            branch: Some("fix/tokens".into()),
            status_child: false,
            last_change: NOW - age,
            last_seen: None,
            work_dir: None,
            checkout: None,
            clone_plan: None,
        }
    }

    pub(crate) struct World {
        pub(crate) st: UiState,
        views: Vec<SessionView>,
        screens: Vec<(SessionId, String)>,
    }

    impl World {
        /// Hosted sessions that ask, the oldest first; each with its screen.
        pub(crate) fn asks(screens: &[&str]) -> World {
            let ids = ["a", "b", "c", "d"];
            let views: Vec<SessionView> = (screens.iter().enumerate())
                .map(|(i, _)| view(ids[i], Light::Red, "needs_me", 5000 - 1000 * i as i64))
                .collect();
            let screens = (views.iter().zip(screens))
                .map(|(v, s)| (v.facts.id.clone(), s.to_string()))
                .collect();
            World::of(views, screens)
        }

        fn of(views: Vec<SessionView>, screens: Vec<(SessionId, String)>) -> World {
            let mut st = UiState {
                source_as_of: SourceAsOf {
                    cloud: Some(NOW),
                    github: Some(NOW),
                },
                stage_clock: NOW,
                ..Default::default()
            };
            queue::refresh(&mut st, &views, NOW);
            let mut w = World { st, views, screens };
            let first = w.st.stage.queue.items.first();
            if let Some(ObjectRef::Session(id)) = first.and_then(|i| ObjectRef::of_item(&i.key)) {
                w.show(&id);
            }
            w
        }

        fn show(&mut self, id: &SessionId) {
            let pane = Pane::new(ObjectRef::Session(id.clone()), StageKind::Triage);
            self.st.stage_vm.panes = vec![pane];
            self.st.stage_vm.focus = 0;
        }

        fn id(&self, i: usize) -> SessionId {
            self.views[i].facts.id.clone()
        }

        pub(crate) fn pane(&mut self) -> &mut Pane {
            &mut self.st.stage_vm.panes[0]
        }

        fn with<R>(&self, f: impl FnOnce(&UiState, &ReduceCtx) -> R) -> R {
            let screen = |id: &SessionId| {
                (self.screens.iter())
                    .find(|s| &s.0 == id)
                    .map(|s| s.1.clone())
            };
            let ctx = ReduceCtx {
                cfg: cfg(),
                guard: &|_| None,
                has_decision: &|id| {
                    screen(id)
                        .and_then(|s| crate::decision::extract(&s))
                        .is_some_and(|d| d.pending)
                },
                view: &|id| self.views.iter().find(|v| &v.facts.id == id).cloned(),
                screen: &screen,
                now: NOW,
            };
            f(&self.st, &ctx)
        }

        fn vm_at(&self, width: f32) -> PaneVm {
            match self.with(|st, ctx| screen(st, ctx, width, NOW)) {
                Some(StageScreen::Pane(p)) => *p,
                other => panic!("no pane: {other:?}"),
            }
        }

        pub(crate) fn vm(&self) -> PaneVm {
            self.vm_at(10_000.0)
        }
    }

    /// §16: a chip reads `key, action`.
    #[test]
    fn a_chip_reads_key_then_action() {
        let mut c = Chip {
            chords: vec![],
            cap: "Ctrl+Enter".into(),
            label: "send".into(),
            action: "send",
            role: ChipRole::Act,
            primary: true,
            inert: false,
        };
        assert_eq!(c.aria(), "Ctrl+Enter, send");
        c.cap.clear();
        assert_eq!(c.aria(), "send");
    }

    fn names(r: &ActionRow) -> Vec<&'static str> {
        r.chips.iter().map(|c| c.action).collect()
    }

    fn caps(r: &ActionRow) -> Vec<&str> {
        r.chips.iter().map(|c| c.cap.as_str()).collect()
    }

    fn decision_of(vm: &PaneVm) -> &DecisionCard {
        (vm.blocks.iter())
            .find_map(|b| match &b.block {
                Block::Decision(d) => Some(d),
                _ => None,
            })
            .expect("a decision card")
    }

    #[test]
    fn chip_order_of_a_yes_no_ask() {
        let w = World::asks(&[YES_NO]);
        let vm = w.vm();
        let n = names(&vm.actions);
        // §6.1: y n · i reply · Down next · snooze · pin · mute · session keys · `.` ·
        // `,`; `Enter send` only after a selection (§18, B26).
        let want = [
            "answer_select",
            "reply",
            "next_item",
            "snooze",
            "pin",
            "mute",
        ];
        assert_eq!(&n[..want.len()], want, "{n:?}");
        assert_eq!(&n[n.len() - 2..], ["all_actions", "menu"]);
        assert!(n.iter().position(|a| *a == "terminal_view") > Some(5));
        let c = &vm.actions.chips;
        assert_eq!((c[0].cap.as_str(), c[0].label.as_str()), ("y n", "select"));
        assert!(c[0].primary && c.iter().filter(|c| c.primary).count() == 1);
        // Nothing selected: no `Enter send` chip, and no chip is inert.
        assert!(!n.contains(&"answer_enter") && c.iter().all(|c| !c.inert));
        assert_eq!(vm.actions.dropped, 0);
        // Words and chords are the registry's.
        let scope = w.with(crate::stage::scope);
        for chip in c {
            for chord in &chip.chords {
                let a = scope.resolve(chord).expect("the key acts in the scope");
                assert_eq!((a.name, a.label), (chip.action, chip.label.as_str()));
            }
        }
    }

    #[test]
    fn a_selection_arms_enter() {
        let mut w = World::asks(&[YES_NO]);
        w.pane().input.selection = Some(AnswerKey::Yes);
        let vm = w.vm();
        assert!(vm.actions.chips.iter().all(|c| !c.inert));
        assert!(names(&vm.actions).contains(&"answer_enter"));
        let d = decision_of(&vm);
        assert!(d.options[0].selected && !d.options[1].selected);
        assert!(matches!(d.status, Card::WillSend { .. }));
    }

    /// §11: inside the cancel window the card says what leaves and when, with the two
    /// keys of the window; the action row starts with them and has no answer key.
    #[test]
    fn the_cancel_window_draws_its_line_and_its_two_keys() {
        let mut w = World::asks(&[YES_NO]);
        let id = match &w.pane().object {
            ObjectRef::Session(id) => id.clone(),
            o => panic!("{o:?}"),
        };
        let ask = w.with(|_, ctx| answer::ask_id(&answer::decision(&id, ctx).unwrap()));
        w.st.stage_vm.pending_send = Some(crate::stage::send_delay::Pending {
            id,
            ask,
            key: AnswerKey::Yes,
            at: 14 * 3600 + 2 * 60 + 9,
            due_ms: i64::MAX,
        });
        let vm = w.vm();
        let d = decision_of(&vm);
        assert!(matches!(d.status, Card::SendingAt { .. }), "{:?}", d.status);
        assert!(
            d.status_text.starts_with("Sending y · Yes to "),
            "{}",
            d.status_text
        );
        let zone = cfg().notify.quiet.utc_offset_minutes.unwrap_or(0) * 60;
        let at = crate::stage::send_delay::clock(14 * 3600 + 2 * 60 + 9, zone);
        assert!(
            d.status_text.ends_with(&format!(" at {at}")),
            "{}",
            d.status_text
        );
        assert!(d.options[0].selected && !d.options[1].selected);
        let caps: Vec<_> = (d.status_keys.iter())
            .map(|c| (c.cap.as_str(), c.label.as_str(), c.inert))
            .collect();
        assert_eq!(
            caps,
            [("Esc", "cancel", false), ("Enter", "send now", false)]
        );
        let n = names(&vm.actions);
        assert_eq!(&n[..2], ["cancel_send", "send_now"], "{n:?}");
        assert!(!n.contains(&"answer_select") && !n.contains(&"answer_enter"));
        // Every chip is a key that acts in the scope that has the keyboard.
        let scope = w.with(crate::stage::scope);
        for chip in vm.actions.chips.iter().chain(&d.status_keys) {
            for chord in &chip.chords {
                let a = scope.resolve(chord).expect("the key acts in the scope");
                assert_eq!((a.name, a.label), (chip.action, chip.label.as_str()));
            }
        }
        // With the window over, the card has no key caps of its own.
        w.st.stage_vm.pending_send = None;
        assert!(decision_of(&w.vm()).status_keys.is_empty());
    }

    #[test]
    fn drop_math() {
        let w = World::asks(&[YES_NO]);
        let full = w.vm().actions;
        let acts = full.chips.len() - 2;
        let mut last = 0;
        for width in [1400.0, 1000.0, 700.0, 560.0] {
            let row = w.vm_at(width).actions;
            let kept = row.chips.len() - 2;
            assert_eq!(kept + row.dropped, acts, "at {width}");
            assert!(row.dropped > 0 && row.dropped >= last, "at {width}");
            last = row.dropped;
            assert!(row_px(&row.chips) <= width, "at {width}");
            // Whole chips go from the end of the rank order.
            assert_eq!(row.chips[..kept], full.chips[..kept]);
            let dot = &row.chips[kept];
            assert_eq!(dot.role, ChipRole::AllActions);
            assert_eq!(dot.label, format!("all actions (+{})", row.dropped));
            assert_eq!(row.chips[kept + 1].role, ChipRole::Menu);
        }
        // The short pane: five chips and `all actions (+n)`.
        let short = w.vm_at(559.0).actions;
        assert!(short.chips.len() <= SHORT_PANE_CHIPS + 2);
    }

    #[test]
    fn dot_and_menu_are_never_dropped() {
        let w = World::asks(&[YES_NO]);
        let acts = w.vm().actions.chips.len() - 2;
        for width in [0.0, 40.0, 120.0] {
            let row = w.vm_at(width).actions;
            assert_eq!(caps(&row), [".", ","], "at {width}");
            assert_eq!(row.dropped, acts);
            assert_eq!(row.chips[0].label, format!("all actions (+{acts})"));
        }
        // Synthetic: no `.` in the scope, the count is still kept.
        let c = chip_of(Scope::Normal, &"ctrl+k".parse().unwrap()).unwrap();
        let row = fit_row(vec![c.clone(), c.clone()], None, None, 10.0);
        assert_eq!((row.chips.len(), row.dropped), (0, 2));
        let row = fit_row(vec![c.clone(), c], None, None, 10_000.0);
        assert_eq!((row.chips.len(), row.dropped), (2, 0));
    }

    #[test]
    fn card_options_are_the_real_answer_set() {
        let w = World::asks(&[NUMBERED, YES_NO]);
        let d = w.with(|_, ctx| answer::decision(&w.id(0), ctx)).unwrap();
        assert!(d.anchored && d.options.len() == 3);
        let vm = w.vm();
        let card = decision_of(&vm);
        assert_eq!(card.head, "DECISION");
        assert_eq!(card.question, ["Which palette?"]);
        let got: Vec<(Option<AnswerKey>, String)> = (card.options.iter())
            .map(|o| (o.key, format!("{}. {}", o.cap, o.label)))
            .collect();
        let want: Vec<(Option<AnswerKey>, String)> = (d.options.iter())
            .map(|o| (Some(AnswerKey::Option(o.number)), o.label.clone()))
            .collect();
        assert_eq!(got, want);
        assert_eq!(card.status, Card::Nothing);
        assert!(card.more.is_none() && card.question_cut.is_none());
        // Digits for the options there are, and no `y` `n`.
        let c = &vm.actions.chips[0];
        assert_eq!((c.cap.as_str(), c.chords.len()), ("1–3", 3));
        assert!(caps(&vm.actions).iter().all(|c| !c.contains('y')));
        // A yes/no ask: `y` `n`, never digits.
        let mut w = w;
        let b = w.id(1);
        w.show(&b);
        let vm = w.vm();
        let caps: Vec<&str> = (decision_of(&vm).options.iter())
            .map(|o| o.cap.as_str())
            .collect();
        assert_eq!(caps, ["y", "n"]);
    }

    #[test]
    fn a_long_question_is_cut_at_three_lines() {
        let long = "Should the migration drop the legacy token table now ".repeat(12);
        let w = World::asks(&[&format!("{long}? (y/n)\n")]);
        let vm = w.vm();
        let d = decision_of(&vm);
        assert_eq!(d.question.len(), 3);
        assert!(d.question[2].ends_with(" …"));
        assert!(d.question_cut.as_deref().unwrap().contains("3 lines"));
        // Compact: two lines. With a selection: all of it.
        assert_eq!(decision_of(&w.vm_at(800.0)).question.len(), 2);
        let mut w = w;
        w.pane().input.selection = Some(AnswerKey::No);
        let vm = w.vm();
        let d = decision_of(&vm);
        assert!(d.question.len() > 3 && d.question_cut.is_none());
    }

    #[test]
    fn the_lock_draws_three_caps() {
        let mut w = World::asks(&[YES_NO]);
        w.pane().input.locked = Some(vec![KeyChord::plain("r")]);
        let vm = w.vm();
        assert_eq!(caps(&vm.actions), ["Esc", "Ctrl+Z", "Ctrl+Shift+Space"]);
        assert!(decision_of(&vm).status_text.starts_with("Keys are off"));
        let lock = vm.lock.unwrap();
        assert!(lock.in_card);
        assert_eq!(lock.text, "Keys are off. You typed `r`. Nothing was sent.");
    }

    #[test]
    fn a_field_has_its_own_keys() {
        let mut w = World::asks(&[YES_NO]);
        let mut buf = crate::lineedit::LineEdit::new(true);
        buf.set_text("use the new table");
        w.pane().input.field = Some(Field {
            what: FieldUse::Reply,
            buf,
        });
        let vm = w.vm();
        assert_eq!(
            names(&vm.actions),
            ["field_send", "field_newline", "back"],
            "no answer key, no `.`, no `,`"
        );
        assert_eq!(caps(&vm.actions), ["Ctrl+Enter", "Enter", "Esc"]);
        let f = vm.field.unwrap();
        assert_eq!((f.title, f.text.as_str()), ("reply", "use the new table"));
        assert_eq!(f.hint, vm.actions.chips);
        // The note is saved by `Enter`.
        w.pane().input.field.as_mut().unwrap().what = FieldUse::Note;
        assert_eq!(names(&w.vm().actions), ["note_save", "back"]);
    }

    #[test]
    fn a_confirm_and_the_dot_list() {
        let mut w = World::asks(&[YES_NO]);
        w.pane().input.confirm = Some(crate::stage::Confirm::Archive);
        let vm = w.vm();
        assert_eq!(names(&vm.actions), ["confirm_accept", "confirm_cancel"]);
        assert_eq!(caps(&vm.actions), ["Ctrl+Enter", "Esc"]);
        assert!(vm.confirm.unwrap().starts_with("Archive title of a"));
        w.pane().input.confirm = None;
        w.st.stage_vm.layer = Some(Layer::DotList);
        w.st.stage_vm.dot_row = Some(1);
        let vm = w.vm();
        let dot = vm.dot.unwrap();
        assert!(dot.rows.len() > 3 && dot.rows[1].chosen);
        assert_eq!(dot.rows.iter().filter(|r| r.chosen).count(), 1);
        // No answer key and no `Enter send` in the list.
        assert!(
            dot.rows
                .iter()
                .all(|r| !r.chip.action.starts_with("answer"))
        );
        // Not armed: no `Enter` chip (§18, B26).
        assert_eq!(names(&vm.actions), ["dot_up", "dot_down", "back"]);
    }

    #[test]
    fn the_handled_state_holds_no_answer_text() {
        let mut w = World::asks(&[NUMBERED]);
        let id = w.id(0);
        // The answer left: the screen moved on.
        w.screens[0].1 = "working on it\n".into();
        w.pane().handled = Some(HandledAct {
            key: ItemKey::new(ItemKind::Ask, id.as_str()),
            act: ActKind::Answered(AnswerKey::Option(2)),
            at: NOW - 14,
        });
        let vm = w.vm();
        assert_eq!(
            (vm.head.boxed, vm.head.tone),
            (Some("HANDLED"), HeadTone::Green)
        );
        assert_eq!(vm.head.notes[0], "answered 14s ago");
        let card = (vm.blocks.iter())
            .find_map(|b| match &b.block {
                Block::Handled(h) => Some(h),
                _ => None,
            })
            .unwrap();
        assert_eq!(card.head, "You answered");
        assert_eq!(card.sent.as_deref(), Some("option 2"));
        assert!(
            !vm.blocks
                .iter()
                .any(|b| matches!(b.block, Block::Decision(_)))
        );
        let all = format!("{vm:?}");
        assert!(
            !all.contains("Dedicated") && !all.contains("palette"),
            "{all}"
        );
        // §6.5 rule 3: `i` `t` `Down`; answer keys are off.
        let n = names(&vm.actions);
        assert_eq!(
            n,
            ["reply", "terminal_view", "next_item", "all_actions", "menu"]
        );
    }

    #[test]
    fn another_item_of_the_same_kind_is_another_vm() {
        let mut w = World::asks(&[YES_NO, YES_NO]);
        let a = w.vm();
        let again = w.vm();
        assert_eq!(a, again, "the same state gives the same value");
        let b = w.id(1);
        w.show(&b);
        let b = w.vm();
        assert_ne!(a, b);
        assert_ne!(a.object, b.object);
        assert_ne!(a.head, b.head);
        assert_eq!(a.actions, b.actions, "one chip list per kind and state");
        assert_eq!(a.head.position, "1 of 2");
        assert_eq!(b.head.position, "2 of 2");
        assert!(a.head.because.starts_with("here because: oldest ask"));
        assert!(b.head.because.starts_with("here because: ask, waited"));
        assert_eq!((a.head.repo.as_str(), a.head.cloud), ("api", false));
    }

    #[test]
    fn triage_draws_terminal_lines_not_the_live_grid() {
        let w = World::asks(&[YES_NO, YES_NO]);
        let vm = w.vm();
        assert!(
            vm.blocks
                .iter()
                .any(|b| matches!(b.block, Block::Terminal(_)))
        );
        assert!(!vm.blocks.iter().any(|b| matches!(b.block, Block::Live(_))));
    }

    #[test]
    fn up_next_wait_is_the_items_own_age_on_the_pane_clock() {
        let w = World::asks(&[YES_NO, YES_NO]);
        let vm = w.vm_at(1500.0);
        let rows = vm
            .blocks
            .iter()
            .find_map(|b| match &b.block {
                Block::UpNext(r) => Some(r.clone()),
                _ => None,
            })
            .unwrap();
        let items = &w.st.stage.queue.items;
        let want = age::wait_text(items[1].since, NOW, items[1].wait_at_least);
        assert_eq!(rows[0].wait, want);
    }

    #[test]
    fn up_next_wait_of_unknown_age_is_empty_never_0s() {
        let mut w = World::asks(&[YES_NO, YES_NO, YES_NO]);
        let mut q = (*w.st.stage.queue).clone();
        for (i, since) in [(1, 0), (2, NOW)] {
            q.items[i].since = since;
            q.items[i].wait_at_least = true;
        }
        w.st.stage.queue = std::sync::Arc::new(q);
        let vm = w.vm_at(1500.0);
        let rows = vm
            .blocks
            .iter()
            .find_map(|b| match &b.block {
                Block::UpNext(r) => Some(r.clone()),
                _ => None,
            })
            .unwrap();
        assert!(rows.len() >= 2);
        for r in &rows {
            assert!(r.wait.is_empty(), "{:?}", r.wait);
        }
    }

    #[test]
    fn rows_are_bounded() {
        let mut long: String = (0..80).map(|i| format!("line {i}\n")).collect();
        long.push_str(YES_NO);
        let mut w = World::asks(&[&long, YES_NO, YES_NO, YES_NO]);
        let term = |vm: &PaneVm| {
            (vm.blocks.iter())
                .find_map(|b| match &b.block {
                    Block::Terminal(l) => Some(l.clone()),
                    _ => None,
                })
                .unwrap()
        };
        let vm = w.vm_at(1500.0);
        let lines = term(&vm);
        // §6.1, B5: the main column's lines fill the height (900 px unsized), never fewer
        // than TERMINAL_LINES, never more than the node budget allows.
        assert_eq!(lines.len(), super::super::wide::term_lines(900.0, 0, 0));
        assert!(lines.len() > TERMINAL_LINES);
        assert_eq!(
            lines.last().unwrap(),
            YES_NO.trim_end(),
            "ends with the question"
        );
        const { assert!(TERMINAL_LINES >= TERMINAL_LINES_MIN) };
        assert_eq!(term(&w.vm_at(500.0)).len(), TERMINAL_LINES_SHORT);
        let facts = |vm: &PaneVm| {
            (vm.blocks.iter())
                .find_map(|b| match &b.block {
                    Block::Facts {
                        rows, page, pages, ..
                    } => Some((rows.len(), *page, *pages)),
                    _ => None,
                })
                .unwrap()
        };
        let (rows, page, pages) = facts(&vm);
        assert!(rows <= FACTS_ROWS && page == 0 && pages >= 2);
        // §7.1: one source per row, parallel to the rows; a hosted session's are Neil's.
        for b in &vm.blocks {
            if let Block::Facts { rows, sources, .. } = &b.block {
                assert_eq!(rows.len(), sources.len());
                assert!(sources.iter().all(|s| *s == RowSource::Neil), "{sources:?}");
            }
        }
        // `]` pages; a page beyond the last is the last.
        w.pane().facts_page = 99;
        let (rows, page, pages2) = facts(&w.vm());
        assert!((1..=FACTS_ROWS).contains(&rows) && page == pages - 1 && pages2 == pages);
        assert!(facts(&w.vm_at(800.0)).0 <= FACTS_ROWS_COMPACT);
        let next = (vm.blocks.iter())
            .find_map(|b| match &b.block {
                Block::UpNext(r) => Some(r.len()),
                _ => None,
            })
            .unwrap();
        assert_eq!(next, UP_NEXT_ROWS);
        // §4.4: the card is first; compact puts all in one column.
        assert!(matches!(vm.blocks[0].block, Block::Decision(_)));
        assert_eq!(vm.blocks[0].col, Col::Right);
        let compact = w.vm_at(800.0);
        assert!(compact.compact && compact.blocks.iter().all(|b| b.col == Col::Main));
        assert!(matches!(compact.blocks[0].block, Block::Decision(_)));
        assert!(matches!(compact.blocks[1].block, Block::Terminal(_)));
    }

    /// Ten hosted asks over three repositories (`acme/api` ×5, `acme/web` ×3, `acme/ops` ×2),
    /// the oldest first.
    fn fleet_world() -> World {
        let ids = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
        let repos = [
            "acme/api", "acme/web", "acme/api", "acme/ops", "acme/api", "acme/web", "acme/api",
            "acme/ops", "acme/api", "acme/web",
        ];
        let views: Vec<SessionView> = ids
            .iter()
            .zip(repos)
            .enumerate()
            .map(|(i, (id, repo))| {
                let mut v = view(id, Light::Red, "needs_me", 9000 - 100 * i as i64);
                v.facts.repo = Some(repo.into());
                v
            })
            .collect();
        let screens = (views.iter())
            .map(|v| (v.facts.id.clone(), YES_NO.to_string()))
            .collect();
        World::of(views, screens)
    }

    /// §6.4: at 1600 and up the third column holds the next seven items, read only, not
    /// the item on the stage; the right column no longer has Up next.
    #[test]
    fn the_wide_column_has_the_next_seven_items_and_not_the_one_on_the_stage() {
        let w = fleet_world();
        let vm = w.vm_at(1600.0);
        let wide = vm.wide.as_ref().expect("the third column at 1600");
        assert_eq!(wide.up_next.len(), 7);
        let items = &w.st.stage.queue.items;
        assert_eq!(items.len(), 10);
        let titles: Vec<&str> = wide.up_next.iter().map(|r| r.title.as_str()).collect();
        let want: Vec<&str> = items[1..8].iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, want);
        assert!(!titles.contains(&items[0].title.as_str()));
        assert!(
            wide.up_next
                .iter()
                .all(|r| r.tag == "ask" && r.detail.is_empty())
        );
        assert!(
            !vm.blocks
                .iter()
                .any(|b| matches!(b.block, Block::UpNext(_)))
        );
        // Fewer than eight items: the rest of the queue, never padded.
        let mut w = fleet_world();
        w.pane().object = ObjectRef::Session(w.id(7));
        let at =
            w.st.stage
                .queue
                .items
                .iter()
                .position(|i| i.key.id == "h")
                .unwrap();
        let rest = w.st.stage.queue.items.len() - at - 1;
        assert_eq!(w.vm_at(1600.0).wide.unwrap().up_next.len(), rest);
    }

    /// §6.4, §3.1: one row per repository, the counts of the queue's own count function.
    #[test]
    fn the_fleet_has_a_row_per_repository_with_the_counts_of_each_state() {
        let mut w = fleet_world();
        // One session of acme/web is quiet, not asking.
        w.views[1].facts.light = Light::Green;
        w.views[1].facts.state = "idle".into();
        let views = w.views.clone();
        crate::stage::queue::refresh(&mut w.st, &views, NOW);
        let vm = w.vm_at(1920.0);
        let wide = vm.wide.expect("wide");
        assert_eq!(wide.words, ["asks", "stuck", "review", "moving", "quiet"]);
        let rows: Vec<(&str, usize, usize)> = wide
            .fleet
            .iter()
            .map(|r| (r.repo.as_str(), r.counts[0], r.counts.iter().sum::<usize>()))
            .collect();
        assert_eq!(
            rows,
            [("acme/api", 5, 5), ("acme/web", 2, 3), ("acme/ops", 2, 2)],
            "{:?}",
            wide.fleet
        );
        // The rows add up to the queue's count of sessions (§3.1: one count function).
        let all: usize = wide
            .fleet
            .iter()
            .map(|r| r.counts.iter().sum::<usize>())
            .sum();
        assert_eq!(all, w.st.stage.queue.counts.sessions);
        assert_eq!(wide.more, 0);
    }

    /// Below 1600 nothing changes: no third column, Up next stays in the right column.
    #[test]
    fn below_1600_there_is_no_third_column() {
        let w = fleet_world();
        for width in [1599.0, 1440.0, 1100.0, 800.0] {
            let vm = w.vm_at(width);
            assert!(vm.wide.is_none(), "{width}");
            assert!(
                vm.blocks
                    .iter()
                    .any(|b| matches!(b.block, Block::UpNext(_))),
                "{width}"
            );
        }
    }

    /// I10: the column holds kinds, titles, waits and counts, never a question.
    #[test]
    fn the_wide_column_never_holds_question_text() {
        let w = fleet_world();
        let wide = w.vm_at(1700.0).wide.unwrap();
        let text = format!("{wide:?}");
        assert!(!text.contains("Proceed"), "{text}");
        assert!(!text.contains("(y/n)"), "{text}");
    }

    /// §6.1 (B5): the main column's lines fill the height of the window: a taller window
    /// shows more lines, a recap leaves fewer, and the count is bounded.
    #[test]
    fn the_main_columns_terminal_lines_fill_the_free_height() {
        let mut long: String = (0..200).map(|i| format!("line {i}\n")).collect();
        long.push_str(YES_NO);
        let mut w = World::asks(&[&long]);
        let term = |w: &mut World, h: f32| {
            w.st.win_h = h;
            (w.vm_at(1440.0).blocks.iter())
                .find_map(|b| match &b.block {
                    Block::Terminal(l) => Some(l.len()),
                    _ => None,
                })
                .unwrap()
        };
        let (small, big, huge) = (
            term(&mut w, 700.0),
            term(&mut w, 1100.0),
            term(&mut w, 1_000_000.0),
        );
        assert!(small >= TERMINAL_LINES && small < big, "{small} {big}");
        assert_eq!(huge, super::super::wide::TERMINAL_LINES_MAX);
        // 1,500 nodes: a window of lines stays a small part of it.
        assert!(huge * 2 <= 150);
    }

    /// §6.1, §17 row 9: with two Neil items the head of each says `1 of 2 Neil items`;
    /// every other item, and a Neil item alone, has its place in the queue.
    #[test]
    fn two_neil_items_say_which_of_them() {
        let mut w = World::of(vec![], vec![]);
        w.st.stage.told.restart = Some(NOW - 600);
        w.st.stage.told.config = Some(NOW - 60);
        w.st.resumable = vec![("s-left".parse().unwrap(), "Left over".into())];
        assert!(crate::stage::other_items::feed(&mut w.st, NOW));
        queue::refresh(&mut w.st, &[], NOW);
        let head = |w: &mut World, o: ObjectRef| {
            w.st.stage_vm.panes = vec![Pane::new(o, StageKind::Triage)];
            w.st.stage_vm.focus = 0;
            w.vm().head
        };
        let first = head(&mut w, ObjectRef::NeilItem("restart".into()));
        assert_eq!(first.position, "1 of 2 Neil items");
        assert_eq!((first.boxed, first.tone), (Some("NEIL"), HeadTone::Neutral));
        assert_eq!(first.title, "Restart to apply the config");
        let second = head(&mut w, ObjectRef::NeilItem("resume".into()));
        assert_eq!(second.position, "2 of 2 Neil items");
        let config = head(&mut w, ObjectRef::ConfigChange("config".into()));
        assert_eq!(config.position, "3 of 3");
        assert_eq!(config.boxed, Some("CONFIG CHANGE"));
        // One Neil item: its place in the queue, as every item.
        w.st.resumable.clear();
        assert!(crate::stage::other_items::feed(&mut w.st, NOW));
        queue::refresh(&mut w.st, &[], NOW);
        let alone = head(&mut w, ObjectRef::NeilItem("restart".into()));
        assert_eq!(alone.position, "1 of 2");
    }

    /// §6 rule 4: every kind that is no session has the raised neutral head with the kind
    /// as the inverse boxed word, and no mark; `here because:` says why in words.
    #[test]
    fn a_pull_request_has_the_neutral_kind_head() {
        use crate::stage::pr_items::PrWhy;
        let mut w = World::of(vec![], vec![]);
        let ext = |kind, id: &str, pr| queue::ExtItem {
            kind,
            id: id.into(),
            since: NOW - 7200,
            pinned: false,
            profile: "default".into(),
            title: format!("Demo item {id}"),
            repo: "acme/api".into(),
            pr,
            why: None,
        };
        w.st.stage.extra = vec![
            ext(ItemKind::Pr, "acme/api#7", Some(PrWhy::Approve)),
            ext(ItemKind::Run, "nightly", None),
            ext(ItemKind::Config, "config-0", None),
            ext(ItemKind::Neil, "restart", None),
        ];
        queue::refresh(&mut w.st, &[], NOW);
        for (object, word) in [
            (ObjectRef::Pr("acme/api#7".into()), "PULL REQUEST"),
            (ObjectRef::Run("nightly".into()), "WORKFLOW RUN"),
            (ObjectRef::ConfigChange("config-0".into()), "CONFIG CHANGE"),
            (ObjectRef::NeilItem("restart".into()), "NEIL"),
        ] {
            w.st.stage_vm.panes = vec![Pane::new(object.clone(), StageKind::Triage)];
            w.st.stage_vm.focus = 0;
            let head = w.vm().head;
            assert_eq!((head.boxed, head.tone), (Some(word), HeadTone::Neutral));
            assert_eq!(head.mark, None, "{word}: only a session has a mark");
            assert!(!head.cloud && head.pr.is_none());
            assert!(
                head.because.starts_with("here because: "),
                "{}",
                head.because
            );
            assert!(head.title.starts_with("Demo item "), "{}", head.title);
        }
        w.st.stage_vm.panes = vec![Pane::new(
            ObjectRef::Pr("acme/api#7".into()),
            StageKind::Triage,
        )];
        let head = w.vm().head;
        assert_eq!(head.because, "here because: oldest pull request (2h 0m)");
        assert_eq!(
            (head.position.as_str(), head.repo.as_str()),
            ("2 of 4", "acme/api")
        );
        // A pull request has no answer key: no chip of the row answers.
        let n = names(&w.vm().actions);
        for a in ["answer_select", "answer_enter", "reply"] {
            assert!(!n.contains(&a), "{a} on a pull request: {n:?}");
        }
    }

    #[test]
    fn a_stuck_session_has_a_reason_card_and_no_answer_key() {
        let v = view("s", Light::Yellow, "stalled", 4000);
        let id = v.facts.id.clone();
        let w = World::of(vec![v], vec![(id, "error: test failed\n".into())]);
        let vm = w.vm();
        assert_eq!(
            (vm.head.boxed, vm.head.tone),
            (Some("STUCK"), HeadTone::Warn)
        );
        assert_eq!(vm.head.mark, Some(Mark::Stuck));
        let card = (vm.blocks.iter())
            .find_map(|b| match &b.block {
                Block::Reason(r) => Some(r),
                _ => None,
            })
            .unwrap();
        assert!(!card.reason.is_empty());
        assert_eq!(card.keys[0].action, "terminal_view");
        let n = names(&vm.actions);
        assert!(!n.iter().any(|a| a.starts_with("answer")), "{n:?}");
        assert!(n.contains(&"next_item"));
        assert!(vm.lock.is_none());
    }

    /// Improve 11.3: an ask whose screen Neil could not read (`unknown_screen`) waits in
    /// the queue with the ask's card: no question text, no answer key, the terminal keys.
    #[test]
    fn an_unknown_screen_is_an_ask_with_the_terminal_keys_and_no_question() {
        let v = view("u", Light::Red, "unknown_screen", 3000);
        let id = v.facts.id.clone();
        let w = World::of(vec![v], vec![(id, "  ⎿ Running hook…\n".into())]);
        assert_eq!(
            w.st.stage.queue.counts.asks, 1,
            "needs-you: counted as an ask"
        );
        let vm = w.vm();
        assert_eq!(vm.head.mark, Some(Mark::Blocked));
        let card = (vm.blocks.iter())
            .find_map(|b| match &b.block {
                Block::Reason(r) => Some(r),
                _ => None,
            })
            .expect("the card says why there is no question");
        assert!(card.ask);
        assert_eq!(card.reason, UNREADABLE_CARD);
        assert!(card.evidence.is_empty());
        let keys: Vec<&str> = card.keys.iter().map(|c| c.action).collect();
        assert!(keys.contains(&"terminal_view"), "{keys:?}");
        assert!(
            !vm.blocks
                .iter()
                .any(|b| matches!(b.block, Block::Decision(_)))
        );
        let n = names(&vm.actions);
        assert!(!n.iter().any(|a| a.starts_with("answer")), "{n:?}");
        // The State fact in the stage's words.
        let facts = (vm.blocks.iter())
            .find_map(|b| match &b.block {
                Block::Facts { rows, .. } => Some(rows.clone()),
                _ => None,
            })
            .unwrap();
        assert!(
            facts
                .iter()
                .any(|r| r.0 == "State" && r.1.contains("could not read")),
            "{facts:?}"
        );
    }

    /// Improve 11.3: `maybe_waiting` is a hint in the facts, never a queue item.
    #[test]
    fn maybe_waiting_is_a_fact_and_no_item() {
        let mut v = view("m", Light::Blue, "maybe_waiting", 30);
        v.facts.blocked_children = 2;
        let w = World::of(vec![v.clone()], vec![]);
        assert!(w.st.stage.queue.items.is_empty());
        assert_eq!(w.st.stage.queue.counts.total, 0);
        let rows = w.with(|_, c| facts(&v, &PaneSrc::default(), true, c));
        let state = rows.iter().position(|r| r.0 == "State").unwrap();
        assert!(rows[state].1.starts_with("may be waiting"), "{rows:?}");
        assert_eq!(
            rows[state + 1],
            ("Blocks".into(), "2 sessions that wait".into()),
            "under the state, on the first page"
        );
    }

    #[test]
    fn the_only_item_skipped_has_no_down_chip() {
        let mut w = World::asks(&[YES_NO]);
        let key = w.st.stage.queue.items[0].key.clone();
        w.st.stage.skipped = vec![key];
        let views = w.views.clone();
        queue::refresh(&mut w.st, &views, NOW);
        assert!(w.st.stage.queue.only_skipped);
        let vm = w.vm();
        assert!(!names(&vm.actions).contains(&"next_item"));
        assert!(names(&vm.actions).contains(&"snooze"));
        assert!(vm.head.notes.iter().any(|n| n.starts_with("skipped once")));
    }

    #[test]
    fn card_notes_are_on_the_card() {
        let mut w = World::asks(&[YES_NO]);
        w.pane().input.note = Some(CardNote::NotSent);
        let vm = w.vm();
        assert_eq!(vm.note, Some(CardNote::NotSent));
        assert_eq!(decision_of(&vm).status, Card::NotSent);
        assert!(decision_of(&vm).status_text.starts_with("Not sent"));
        // Answered elsewhere: no question is left, the card still says so.
        w.screens[0].1 = "working\n".into();
        w.pane().input.note = Some(CardNote::AnsweredElsewhere);
        let vm = w.vm();
        let d = decision_of(&vm);
        assert_eq!(d.status, Card::AnsweredElsewhere);
        assert!(d.options.is_empty() && d.question.is_empty());
        assert!(!names(&vm.actions).contains(&"answer_select"));
    }

    #[test]
    fn the_stage_without_an_item_is_clear() {
        let w = World::of(vec![view("m", Light::Green, "working", 10)], vec![]);
        let Some(StageScreen::Clear(c)) = w.with(|st, ctx| screen(st, ctx, 1400.0, NOW)) else {
            panic!("not clear");
        };
        assert_eq!(c.text, "Nothing needs you.");
        assert!(c.digest.is_empty());
        assert_eq!(c.moving_rows.len(), 1);
        assert_eq!(c.moving_rows[0].1, 1);
        let start: Vec<(&str, &str)> = (c.start.iter())
            .map(|c| (c.cap.as_str(), c.action))
            .collect();
        assert_eq!(start, [("Ctrl+K", "new_session")]);
        assert_eq!(c.start[0].label, act::NEW_SESSION.label);
    }

    fn live_of(vm: &PaneVm) -> Option<&LiveTerm> {
        vm.blocks.iter().find_map(|b| match &b.block {
            Block::Live(t) => Some(t),
            _ => None,
        })
    }

    /// §8.1: `t` puts the session's terminal in the place of the lines and gives no
    /// keyboard; a terminal that has the keyboard is shown and marked. The block names the
    /// session and its tabs, never a screen (I14).
    #[test]
    fn t_shows_the_terminal_without_the_keyboard() {
        let mut w = World::asks(&[YES_NO]);
        let id = w.id(0);
        assert!(live_of(&w.vm()).is_none(), "Triage starts with the lines");
        w.pane().term = true;
        let vm = w.vm();
        let t = live_of(&vm).expect("the terminal");
        assert_eq!((&t.id, t.focused, &t.ended), (&id, false, &None));
        let tabs: Vec<_> = t.tabs.iter().map(|t| (t.label.as_str(), t.shown)).collect();
        assert_eq!(tabs, [("agent", true)]);
        assert!(
            !vm.blocks
                .iter()
                .any(|b| matches!(b.block, Block::Terminal(_)))
        );
        assert!(decision_of(&vm).status_text.len() > 1, "the card stays");
        // Terminal focus shows it whatever `t` said.
        w.pane().term = false;
        w.st.mode = crate::Mode::Terminal { id: id.clone() };
        assert!(live_of(&w.vm()).is_some_and(|t| t.focused));
        // Focus panes show the terminal from the start (§8).
        assert!(Pane::new(ObjectRef::Session(id), StageKind::Focus).term);
    }

    /// A session that waits in Neil's queue (more sessions run than
    /// `global.max_concurrent_sessions`, e.g. a new local session alongside a cloud one)
    /// has no process yet: its pane says it waits, draws no terminal and offers no key
    /// that types into one. Before, it drew an empty "live" terminal, offered `Alt+Enter
    /// type in it`, and every typed key was refused ("Keys are off").
    #[test]
    fn a_queued_session_says_it_waits_and_offers_no_terminal() {
        let mut v = view("q", Light::Green, "pending", 10);
        v.facts.status = "queued".into();
        let mut w = World::of(vec![v], vec![]);
        let id = w.id(0);
        w.show(&id);
        w.pane().term = true;
        let vm = w.vm();
        assert!(
            live_of(&vm).is_none(),
            "no terminal before the process starts"
        );
        let lines = (vm.blocks.iter())
            .find_map(|b| match &b.block {
                Block::Terminal(l) => Some(l.clone()),
                _ => None,
            })
            .expect("the waiting line");
        assert_eq!(lines, [queued_words(cfg())]);
        assert!(lines[0].contains("at most 4 sessions"), "{lines:?}");
        let n = names(&vm.actions);
        assert!(!n.contains(&act::TYPE_IN_IT.name), "{n:?}");
        assert!(!n.contains(&act::TERMINAL_VIEW.name), "{n:?}");
        w.st.stage_vm.kind = StageKind::Focus;
        let strip = w.vm().strip.expect("the strip of a Focus pane");
        assert!(strip.text.ends_with("waits to start"), "{}", strip.text);
        assert!(!strip.text.contains("live"), "{}", strip.text);
        // Started: the terminal is back.
        w.views[0].facts.status = "running".into();
        assert!(live_of(&w.vm()).is_some());
    }

    /// §17 row 24: a shell that ended says so over its last screen; the tabs press the
    /// shell chords.
    #[test]
    fn an_ended_terminal_says_it_takes_no_keys() {
        use crate::shells::TermTab;
        let mut w = World::asks(&[YES_NO]);
        let id = w.id(0);
        let v = w.views[0].clone();
        crate::shells::open(&mut w.st, &v, String::new());
        w.st.mode = crate::Mode::Normal;
        let Some(n) = w.st.shells.active(&id) else {
            panic!("no shell tab");
        };
        assert_eq!(w.st.shells.selected(&id), TermTab::Shell(n));
        w.pane().term = true;
        let t = live_of(&w.vm()).cloned().unwrap();
        assert_eq!(t.ended, None);
        let tabs: Vec<_> = (t.tabs.iter())
            .map(|t| {
                (
                    t.label.clone(),
                    t.shown,
                    t.chord.as_ref().map(KeyChord::label),
                )
            })
            .collect();
        let alt = |k: &str| Some(format!("Alt+{k}"));
        assert_eq!(
            tabs,
            [
                ("agent".to_string(), false, alt(&n.to_string())),
                (format!("shell {n}"), true, None),
                ("history".to_string(), false, alt("H")),
            ]
        );
        w.st.shells.get_mut(&id, n).unwrap().ended = true;
        let t = live_of(&w.vm()).cloned().unwrap();
        assert_eq!(t.ended.as_deref(), Some(TERMINAL_ENDED));
        // It takes no keys: neither `Alt+Enter` nor a click gives it the keyboard.
        let gave = {
            let (views, st) = (w.views.clone(), &mut w.st);
            let ctx = ReduceCtx {
                cfg: cfg(),
                guard: &|_| None,
                has_decision: &|_| true,
                view: &|id| views.iter().find(|v| &v.facts.id == id).cloned(),
                screen: &|_| None,
                now: NOW,
            };
            crate::stage::give_terminal(st, &ctx)
        };
        assert!(!gave && matches!(w.st.mode, crate::Mode::Normal));
    }

    /// I14: the room of the terminal comes from the window and the facts column only.
    #[test]
    fn the_terminal_room_follows_the_window_and_the_facts_column() {
        let (w, h) = term_room(1600.0, 900.0, false);
        let (wf, hf) = term_room(1600.0, 900.0, true);
        assert!(wf < w && hf == h, "{wf} {w}");
        let (rows, cols) = crate::view::grid_of(w, h);
        assert!(rows >= 30 && cols >= 150, "{rows}x{cols}");
        assert_eq!(crate::view::grid_of(10.0, 10.0), (8, 20), "clamped");
    }

    /// Regression: the grid counted the facts column as 400 px, but `.stage-side` is
    /// content-box (padding 16 + 20, border 1): a shell or local claude in a 1400 px
    /// window got 118 columns where 113 fit, and its last columns were cut off.
    #[test]
    fn the_terminal_room_leaves_the_facts_columns_padding_and_border() {
        let (w, _) = term_room(1400.0, 900.0, true);
        // main column 1400 - 437 = 963; its padding 40, the block border 2, the
        // terminal padding 32.
        assert_eq!(w, 889.0);
        assert_eq!(crate::view::grid_of(w, 700.0).1, 113);
        let css = include_str!("../../assets/neil.css");
        let rule = (css.lines())
            .find(|l| l.starts_with(".stage-side {"))
            .expect(".stage-side rule");
        assert!(
            rule.contains("padding: 14px 20px 14px 16px")
                && rule.contains("border-left: 1px")
                && !rule.contains("box-sizing"),
            "SIDE_CHROME_PX no longer matches .stage-side: {rule}"
        );
    }
}
