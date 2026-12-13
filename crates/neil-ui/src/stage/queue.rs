//! The queue (stage-spec.md §3) and the one count function (§3.1, I16): one ordered list of
//! everything that waits for the person, across all profiles.
//!
//! Pure and feature-free: no I/O, no clock. [`build`] runs on a data change only (a board
//! read, an act of the person on the queue), never per frame; [`refresh`] writes
//! `UiState::stage.queue` only when the value changed. A [`Queue`] holds no "now": an item
//! stores `since`, and the reader makes the age text from the age clock (`stage::age`).
//!
//! Readings (the spec names the rules; these are the rules on today's data):
//! - **Session kinds** come from the rail's bucket (`rail::Fact`): `Needs` is an **ask**
//!   (question, permission, run-locally request), `Stuck` is **stuck** (stalled, failed, CI
//!   failed). A watched session that the rail lists as moving and whose last event is older
//!   than the stuck limit is **stuck** too (`derived`: "the reason says Neil derived it").
//!   The limit is `QueueInput::stuck_after`; the config key `ui.stuck_after_h` sets it
//!   (`StageData::stuck_after_secs`; [`STUCK_AFTER_SECS`], 2 h, unless set).
//! - **Snoozed and muted** come from the rail's `hushed` (muted, or snoozed at the board
//!   read): out of the queue.
//! - **Opened** is Neil's own state (`StageData::opened`: session → opened at), not a field
//!   of the view. An ask opened less than [`OPENED_SECS`] ago is out of the queue and out
//!   of the total, counted as `opened`. After that, or when it stopped asking, the entry
//!   has no effect, and `stage::handoff::settle` takes it out ([`refresh`] runs it).
//! - **The wait** counts from the rail's `since`: for an ask the time in `inbox_waits`
//!   (the time of Neil's own event that first recorded the waiting state; for a watched
//!   session that is its `session.cloud_status` event), else the last change. For a watched
//!   ask it is a lower bound (`wait_at_least`, drawn `≥`).
//! - **Ended**: a hosted session whose process ended (status not `queued`, `spawning`,
//!   `running`; `failed` is its own stuck reason and stays). It is an item only when a pull
//!   request is open or checks finished. The status of a watched session is the status of
//!   Neil's launcher, not of the session, so the rule is not applied to it.
//! - **Counts** (§3.1): a session is counted once. A session of the `Needs` or `Stuck`
//!   bucket that is not an item (snoozed, muted, ended) is counted as quiet, so
//!   `asks + stuck + moving + review + quiet + opened = sessions` always holds. Archived
//!   sessions are in no count.
//! - **Filters** define a population: with a profile, only that profile's sessions and
//!   items; with `here`, only sessions with `answer = here` and every non-session item.
//!   `Queue::counts` is over the population (its `total` is the filtered `m`),
//!   `Queue::all` is without a filter, `Queue::hidden` is the difference of the totals.
//! - **Pinned**: "in the same class" is the class of the rank rule: Neil items, and all
//!   others. A pinned ask ranks before every unpinned item that is not a Neil item.
//! - **Non-session kinds** (Neil item, pull request, run, config change) come from outside
//!   as [`ExtItem`]. Pull requests are fed from the loaded `pr_watch` rows
//!   (`stage::pr_items`, phase 14.2); runs, config changes and Neil items from the state
//!   (`stage::other_items`, phase 14.4); every count is of what the queue holds. Their
//!   pin, mute and snooze are Neil's own (`stage::item_overlay`, task 14.5): a snoozed or
//!   muted one is not given to [`build`], so it is in no item and in no count (a session
//!   that is out is counted as quiet; these kinds have no count but the queue's).
//! - `AskKind::RunLocally` is not a `SessionView` fact: [`of`] marks an ask whose session has an
//!   unskipped request in `cloud_loop.found` (task 14.6).
use crate::{
    model::UiState,
    rail::{Bucket, Fact, Facts},
    stage::{
        other_items::Why,
        pr_items::PrWhy,
        reach::{self, Answer, Reach, ReachMap},
    },
};
use neil_board::SessionView;
use neil_core::{Light, SessionId};
use std::{collections::BTreeMap, sync::Arc};

/// An opened item is out of the queue this long (§7.4, §11).
pub const OPENED_SECS: i64 = 600;
/// The stuck limit unless set (§2.2): no event on a running watched session.
pub const STUCK_AFTER_SECS: i64 = 2 * 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemKind {
    Neil,
    Ask,
    Stuck,
    Pr,
    Run,
    Config,
}

impl ItemKind {
    /// Weight of §3. A Neil item is class 0: first, by age.
    pub fn weight(self) -> i64 {
        match self {
            ItemKind::Neil => 0,
            ItemKind::Ask => 4,
            ItemKind::Stuck => 2,
            ItemKind::Pr | ItemKind::Run | ItemKind::Config => 1,
        }
    }

    /// The item is a session.
    pub fn session(self) -> bool {
        matches!(self, ItemKind::Ask | ItemKind::Stuck)
    }
}

/// What an ask waits for, where it can be derived.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AskKind {
    Question,
    Permission,
    RunLocally,
}

/// `(kind, id)`: the id of the session, or of the outside item.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemKey {
    pub kind: ItemKind,
    pub id: String,
}

impl ItemKey {
    pub fn new(kind: ItemKind, id: impl Into<String>) -> Self {
        ItemKey {
            kind,
            id: id.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueItem {
    pub key: ItemKey,
    pub kind: ItemKind,
    /// For an ask.
    pub ask: Option<AskKind>,
    /// Unix seconds the wait counts from.
    pub since: i64,
    /// A watched ask: the wait is a lower bound, drawn with `≥`.
    pub wait_at_least: bool,
    pub pinned: bool,
    /// `Down` moved it to the end of the queue.
    pub skipped: bool,
    /// Stuck by Neil's own rule (a watched session with no event beyond the limit).
    pub derived: bool,
    pub profile: String,
    /// It can be acted on in Neil: `answer = here`, and every non-session kind.
    pub here: bool,
    /// A watched session (no terminal stream).
    pub watched: bool,
    pub title: String,
    /// "owner/name", or empty.
    pub repo: String,
    /// For a pull request: why it waits (`stage::pr_items`); `None` when not known.
    pub pr: Option<PrWhy>,
    /// For a run, a config change and a Neil item: why it waits (`stage::other_items`);
    /// `None` when not known.
    pub why: Option<Why>,
}

impl QueueItem {
    /// Seconds it waits at `now`.
    pub fn wait(&self, now: i64) -> i64 {
        (now - self.since).max(0)
    }

    /// `wait_seconds × weight` (§3).
    pub fn rank(&self, now: i64) -> i64 {
        self.wait(now).saturating_mul(self.kind.weight())
    }
}

/// Why a session needs the person, from a fixed list (§9.3 "Reason"): the words of a
/// needs-you row of the Sessions lens, of its peek and of the stuck list. Never the
/// question, an option or a command (I10): a reason holds a kind, a pull-request number
/// and a time, no text of the session.
///
/// Reading: `conflict with main` is in the list, and nothing of the board read says it
/// today (the rail has the state of the checks, not of the merge), so [`reason`] never
/// gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reason {
    Question,
    Permission,
    RunLocally,
    /// It waits, and Neil could not read its screen (`unknown_screen`, a claude version
    /// Neil does not know): the terminal shows what it asks (§17 row 18, hosted).
    Unreadable,
    /// The checks of this pull request failed.
    CiFailed(u64),
    /// No output (hosted) or no event (watched) since this time (unix s).
    Stalled {
        since: i64,
    },
    Failed,
    Conflict,
    /// Opened on claude.ai at this time (unix s), and it still asks.
    Opened {
        at: i64,
    },
}

/// The reason of a session that asks or is stuck. `ask`: what the queue item says it
/// asks for; `opened`: when the person opened it (it is then no queue item).
pub fn reason(f: &Fact, ask: Option<AskKind>, opened: Option<i64>) -> Reason {
    if let Some(at) = opened {
        return Reason::Opened { at };
    }
    if f.bucket == Bucket::Needs
        && f.screen == crate::rail::ScreenHint::Unreadable
        && ask != Some(AskKind::RunLocally)
    {
        return Reason::Unreadable;
    }
    match (f.bucket, ask) {
        (_, Some(AskKind::RunLocally)) => Reason::RunLocally,
        (_, Some(AskKind::Permission)) => Reason::Permission,
        (_, Some(AskKind::Question)) => Reason::Question,
        (Bucket::Needs, None) if f.permission => Reason::Permission,
        (Bucket::Needs, None) => Reason::Question,
        _ => match (f.check, f.pr) {
            (Some(crate::rail::Check::Failed), Some(n)) => Reason::CiFailed(n),
            _ if f.cause == "failed" => Reason::Failed,
            // The last output when the stall fact has it; else the last event.
            _ => Reason::Stalled {
                since: match f.output_at {
                    0 => f.last_change,
                    t => t,
                },
            },
        },
    }
}

impl Reason {
    /// The reason is an ask (not stuck, not opened).
    pub fn asks(self) -> bool {
        matches!(
            self,
            Reason::Question | Reason::Permission | Reason::RunLocally | Reason::Unreadable
        )
    }

    /// The words of the reason line (§9.3): `asks a question`, `needs a permission · on
    /// claude.ai`, `CI failed · #479`, `stalled · no output for 1h`, watched `no event for
    /// 3h`, `opened 4m ago · still waits`. `now`: the age clock.
    pub fn words(self, watched: bool, now: i64) -> String {
        use crate::stage::age::age_short;
        let away = |w: &str| match watched {
            true => format!("{w} · on claude.ai"),
            false => w.to_string(),
        };
        match self {
            Reason::Question => away("asks a question"),
            Reason::Permission => away("needs a permission"),
            Reason::RunLocally => away("asks to run a command locally"),
            Reason::Unreadable => away("Neil could not read its screen"),
            Reason::CiFailed(n) => format!("CI failed · #{n}"),
            Reason::Failed => "failed".into(),
            Reason::Conflict => "conflict with main".into(),
            Reason::Stalled { since } => match (age_short(since, now), watched) {
                (a, _) if a.is_empty() => "stalled".into(),
                (a, true) => format!("no event for {a}"),
                (a, false) => format!("stalled · no output for {a}"),
            },
            Reason::Opened { at } => format!("opened {} ago · still waits", age_short(at, now)),
        }
    }

    /// The reason as a sentence of the peek (§9.3 "Peek"): "Asks a question."
    pub fn sentence(self, watched: bool, now: i64) -> String {
        use crate::stage::age::age_short;
        match self {
            Reason::Question => "Asks a question.".into(),
            Reason::Permission => "Needs a permission.".into(),
            Reason::RunLocally => "Asks to run a command locally.".into(),
            Reason::Unreadable => "It waits for you. Neil could not read its screen.".into(),
            Reason::CiFailed(n) => format!("CI failed on #{n}."),
            Reason::Failed => "Failed.".into(),
            Reason::Conflict => "Conflict with main.".into(),
            Reason::Stalled { since } => match (age_short(since, now), watched) {
                (a, _) if a.is_empty() => "Stalled.".into(),
                (a, true) => format!("No event for {a}."),
                (a, false) => format!("Stalled. No output for {a}."),
            },
            Reason::Opened { at } => {
                format!("Opened {} ago. It still waits.", age_short(at, now))
            }
        }
    }
}

impl ItemKind {
    /// The word of the kind in a row of the Queue lens (§3 "Mark or word"): `ask`,
    /// `stuck`, `PR`, `run`, `config`, `Neil`.
    pub fn word(self) -> &'static str {
        match self {
            ItemKind::Neil => "Neil",
            ItemKind::Ask => "ask",
            ItemKind::Stuck => "stuck",
            ItemKind::Pr => "PR",
            ItemKind::Run => "run",
            ItemKind::Config => "config",
        }
    }
}

/// `s` in the Queue lens (§9.2): the order of the rows. The position of a row is always its
/// place in the queue (rank order), whatever the sort.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum QueueSort {
    /// The queue order of §3: `wait × weight`.
    #[default]
    Rank,
    /// The longest wait first.
    Age,
    /// By kind (Neil, ask, stuck, PR, run, config), in rank order within a kind.
    Kind,
}

impl QueueSort {
    pub fn next(self) -> Self {
        match self {
            QueueSort::Rank => QueueSort::Age,
            QueueSort::Age => QueueSort::Kind,
            QueueSort::Kind => QueueSort::Rank,
        }
    }

    /// The words of the head: `by rank (wait × weight)`, `by age`, `by kind`.
    pub fn word(self) -> &'static str {
        match self {
            QueueSort::Rank => "by rank (wait × weight)",
            QueueSort::Age => "by age",
            QueueSort::Kind => "by kind",
        }
    }
}

/// The indexes of `items` (in queue order) in the order of `by`. Stable: rows that are
/// equal in the sort key stay in rank order, so a row whose age text ticked never moves.
pub fn sorted(items: &[QueueItem], by: QueueSort) -> Vec<usize> {
    let mut at: Vec<usize> = (0..items.len()).collect();
    match by {
        QueueSort::Rank => {}
        // An unknown start (`since <= 0`) is last.
        QueueSort::Age => neil_core::sort::by_key(&mut at, |i| {
            let s = items[*i].since;
            (s <= 0, s)
        }),
        QueueSort::Kind => neil_core::sort::by_key(&mut at, |i| items[*i].kind),
    }
    at
}

/// The filter of the Queue lens, read from its text (§9.2, §3 "Filters"). The words are
/// read by [`crate::rail_search::words`]. `here`: only items that can be acted on in
/// Neil. `asks` `stuck` `prs` `runs` `config` `neil` keep those kinds (two of them keep
/// both). Every other word must be found in the title, repository or profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemFilter {
    pub here: bool,
    /// A bit for each [`ItemKind`] kept; 0: every kind.
    kinds: u8,
    rest: Vec<String>,
}

impl ItemFilter {
    pub fn of(text: &str) -> Self {
        let mut f = ItemFilter::default();
        for w in crate::rail_search::words(text) {
            let kind = match w.as_str() {
                "here" => {
                    f.here = true;
                    continue;
                }
                "ask" | "asks" => Some(ItemKind::Ask),
                "stuck" => Some(ItemKind::Stuck),
                "pr" | "prs" => Some(ItemKind::Pr),
                "run" | "runs" => Some(ItemKind::Run),
                "config" => Some(ItemKind::Config),
                "neil" => Some(ItemKind::Neil),
                _ => None,
            };
            match kind {
                Some(k) => f.kinds |= 1 << k as u8,
                None => f.rest.push(w),
            }
        }
        f
    }

    /// Whether the item passes every word but `here`.
    pub fn keeps_but_here(&self, i: &QueueItem) -> bool {
        (self.kinds == 0 || self.kinds & (1 << i.kind as u8) != 0)
            && self.rest.iter().all(|w| {
                [&i.title, &i.repo, &i.profile]
                    .iter()
                    .any(|t| t.to_lowercase().contains(w.as_str()))
            })
    }

    pub fn keeps(&self, i: &QueueItem) -> bool {
        (!self.here || i.here) && self.keeps_but_here(i)
    }

    /// No word at all.
    pub fn is_empty(&self) -> bool {
        !self.here && self.kinds == 0 && self.rest.is_empty()
    }
}

/// The `why here` of a row (§9.2): `ask, waited 19h, weight 4×`. A Neil item is class 0:
/// `Neil, waited 3h, first`. The wait is a plain age (no `≥`). A pinned
/// item ranks before the unpinned of its class, a skipped one is last.
pub fn why_here(i: &QueueItem, now: i64) -> String {
    use crate::stage::age::wait_short;
    let mut v = vec![i.kind.word().to_string()];
    let wait = wait_short(i.since, now);
    if !wait.is_empty() {
        v.push(format!("waited {wait}"));
    }
    v.push(match i.kind {
        ItemKind::Neil => "first".into(),
        k => format!("weight {}×", k.weight()),
    });
    if i.pinned {
        v.push("pinned".into());
    }
    if i.skipped {
        v.push("skipped, last".into());
    }
    v.join(", ")
}

/// The `what it needs` of a row: a session's reason from the fixed list ([`Reason`], never
/// the question; I10), else a fixed word of the kind; a pull request says which of the three
/// of §3 it is (`ready to approve`, `to review`, `yours, ready to merge`); a run, a config
/// change and a Neil item say their reason (`other_items::Why`). `f`: the rail's fact of
/// the session.
pub fn needs_words(i: &QueueItem, f: Option<&Fact>, now: i64) -> String {
    match (i.kind, f) {
        (ItemKind::Ask | ItemKind::Stuck, Some(f)) => reason(f, i.ask, None).words(i.watched, now),
        (ItemKind::Ask, None) => "asks a question".into(),
        (ItemKind::Stuck, None) => "stuck".into(),
        (ItemKind::Pr, _) => i.pr.map_or("review and approve", PrWhy::words).into(),
        (ItemKind::Run, _) => i.why.map_or("failed or wants review", Why::words).into(),
        (ItemKind::Config, _) => i.why.map_or("config change by Claude", Why::words).into(),
        (ItemKind::Neil, _) => i.why.map_or("needs you in Neil", Why::words).into(),
    }
}

/// The act word of a Handled row (§6.5 rule 5): what was done, never what was said. An
/// answer is its key (`sent y`, `sent option 2`), never its label.
pub fn handled_word(act: crate::stage::ActKind) -> String {
    use crate::stage::{ActKind, AnswerKey};
    match act {
        ActKind::Answered(AnswerKey::Yes) => "sent y".into(),
        ActKind::Answered(AnswerKey::No) => "sent n".into(),
        ActKind::Answered(AnswerKey::Option(n)) => format!("sent option {n}"),
        ActKind::Replied => "replied".into(),
        ActKind::Opened => "opened".into(),
        ActKind::Snoozed => "snoozed".into(),
        ActKind::Pinned => "pinned".into(),
        ActKind::Muted => "muted".into(),
        ActKind::Archived => "archived".into(),
        ActKind::Noted => "noted".into(),
        ActKind::Started => "started".into(),
        ActKind::ClosedPane => "pane closed".into(),
        ActKind::Kept => "kept".into(),
        ActKind::Discarded => "discarded".into(),
    }
}

/// What undoes a Handled row (§6.5 rule 5), in words. `zone`: seconds east of UTC, for
/// `returns at` (§7.4: `opened · ask · {title} · {age} · returns at {time}`). `Ctrl+Z`
/// names an act that is one of the eight it still holds.
pub fn handled_note(st: &UiState, h: &crate::stage::HandledAct, zone: i32) -> String {
    use crate::stage::ActKind;
    let undo = (st.stage_vm.undo.iter())
        .any(|u| u.act == h.act && (u.key == h.key || u.more.contains(&h.key)));
    let by_undo = |words: &str, otherwise: &str| match undo {
        true => format!("{words} · Ctrl+Z restores it"),
        false => otherwise.to_string(),
    };
    match h.act {
        ActKind::Answered(_) | ActKind::Replied => "cannot be taken back · Enter opens it".into(),
        ActKind::Opened => {
            let id: Option<SessionId> = h.key.id.parse().ok();
            let at = id.as_ref().and_then(|id| st.stage.opened.get(id).copied());
            match (at, id.is_some_and(|id| st.stage.moved.contains_key(&id))) {
                (Some(at), _) => {
                    let t = crate::views::ledger::limits::clock(at + OPENED_SECS, zone);
                    match undo {
                        true => format!("returns at {t} · Ctrl+Z puts it back"),
                        false => format!("returns at {t}"),
                    }
                }
                (None, true) => "it moved again".into(),
                (None, false) => "back in the queue".into(),
            }
        }
        ActKind::Snoozed => by_undo("wakes by itself", "wakes by itself"),
        ActKind::Pinned => by_undo("stays pinned", "stays pinned"),
        ActKind::Muted => by_undo("back when its state changes", "back when its state changes"),
        ActKind::Archived => by_undo("in Archived", "in Archived"),
        ActKind::Noted | ActKind::Started | ActKind::ClosedPane | ActKind::Discarded => {
            "Enter opens it".into()
        }
        ActKind::Kept => by_undo("kept as it is", "kept as it is"),
    }
}

/// A queue item that is not a session: a Neil item, a pull request, a workflow run, a
/// config change. An entry with a session kind is not taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtItem {
    pub kind: ItemKind,
    pub id: String,
    /// Unix seconds the wait counts from.
    pub since: i64,
    pub pinned: bool,
    pub profile: String,
    pub title: String,
    pub repo: String,
    /// For a pull request: to approve, to review, or mine and ready (`stage::pr_items`).
    pub pr: Option<PrWhy>,
    /// For a run, a config change and a Neil item: the reason (`stage::other_items`).
    pub why: Option<Why>,
}

/// Everything the queue is computed from.
pub struct QueueInput<'a> {
    pub views: &'a [SessionView],
    /// The rail's facts of the same board read: bucket, `since`, pinned, hushed, permission.
    pub rail: &'a Facts,
    /// Parallel to `views` (`reach_all`).
    pub reach: &'a ReachMap,
    pub extra: &'a [ExtItem],
    /// Session → opened at (unix s).
    pub opened: &'a BTreeMap<SessionId, i64>,
    /// Items moved to the end with `Down`; their order here does not matter.
    pub skipped: &'a [ItemKey],
    /// The profile filter.
    pub profile: Option<&'a str>,
    /// The `here` filter.
    pub here_only: bool,
    /// The stuck limit in seconds ([`STUCK_AFTER_SECS`]).
    pub stuck_after: i64,
    pub now: i64,
}

/// Every printed count (§3.1). `total` = the queue length; opened items are not in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Counts {
    pub neil: usize,
    pub asks: usize,
    /// Asks with `answer = here`.
    pub asks_here: usize,
    pub stuck: usize,
    pub prs: usize,
    pub runs: usize,
    pub config: usize,
    pub moving: usize,
    pub review: usize,
    pub quiet: usize,
    pub opened: usize,
    /// asks + stuck + moving + review + quiet + opened.
    pub sessions: usize,
    /// neil + asks + stuck + prs + runs + config.
    pub total: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Queue {
    /// In queue order, after the filters.
    pub items: Vec<QueueItem>,
    /// Over what the filters keep; `counts.total == items.len()`.
    pub counts: Counts,
    /// Without a filter.
    pub all: Counts,
    /// Queue items the filters hide: `all.total - counts.total` = `hidden_profile +
    /// hidden_here`.
    pub hidden: usize,
    /// Queue items outside the profile filter (the Line chip `profile filter: Work · 14
    /// hidden`).
    pub hidden_profile: usize,
    /// Unix seconds the longest wait among the items the profile filter hides counts from
    /// (the `Oldest 1d` of the all-clear card, §17 row 2); `None` when it hides none.
    pub hidden_profile_since: Option<i64>,
    /// Queue items inside the profile filter that the `here` filter hides (`48 away hidden`).
    pub hidden_here: usize,
    /// Queue items per profile, without a filter (the Line's `Work 61 · Personal 14`).
    pub by_profile: Vec<(String, usize)>,
    /// Sessions that are watched (not archived), without a filter: the Line shows the cloud
    /// source age while there is one.
    pub watched: usize,
    /// The only item was skipped: it is back at once ("skipped once · nothing else waits").
    pub only_skipped: bool,
    /// The sessions the filters keep, counted by repository with the same count function
    /// ([`Counts`], §3.1): the fleet table of the wide Triage (§6.4). Most asks and stuck
    /// first, then by name; a session with no repository is under the empty name.
    pub fleet: Vec<(String, Counts)>,
}

/// The queue part of `UiState`: Neil's own state of the queue, and the queue.
#[derive(Clone, Debug, Default)]
pub struct StageData {
    /// Watched asks whose page Neil opened: session → opened at (unix s).
    pub opened: BTreeMap<SessionId, i64>,
    /// Opened items that still waited after [`OPENED_SECS`]: back in the queue, with a
    /// head note (`stage::handoff`). Session → opened at.
    pub returned: BTreeMap<SessionId, i64>,
    /// Opened items that a check saw moving (`stage::handoff`).
    pub moved: BTreeMap<SessionId, crate::stage::handoff::Moved>,
    /// Items moved to the end with `Down`.
    pub skipped: Vec<ItemKey>,
    /// Items the strip stops naming. No rank and no count depends on it.
    pub put_off: Vec<ItemKey>,
    /// The profile filter.
    pub profile: Option<String>,
    /// The `here` filter.
    pub here_only: bool,
    /// The Queue lens filter changed `here_only`: the event asks for a board read.
    pub here_dirty: bool,
    /// The Queue lens word set `here_only` (the menu did not): only it clears it.
    pub here_by_lens: bool,
    /// `ui.stuck_after_h`; `None`: the default ([`STUCK_AFTER_SECS`]).
    pub stuck_after_h: Option<u32>,
    /// `ui.stale_days`; `None`: [`DEFAULT_STALE_DAYS`]. Read by the stale fold (task 10.4).
    pub stale_days: Option<u32>,
    /// Neil items, pull requests, runs and config changes (fed from phase 14 on).
    pub extra: Vec<ExtItem>,
    /// Pin, mute and snooze of the items of `extra` (`stage::item_overlay`, task 14.5):
    /// the queue takes `extra` through it ([`of`]).
    pub items: crate::stage::item_overlay::ItemOverlays,
    /// Items whose activity row is snoozed in the store (`row_overlay`, any instance),
    /// read with the board (`HubHooks::rows`); ids lower case. Out of the queue as a
    /// snooze of [`Self::items`] is.
    pub row_snoozed: std::collections::BTreeSet<ItemKey>,
    /// What the shell told of the config (`stage::other_items`): a restart is needed, a
    /// change by Claude waits.
    pub told: crate::stage::other_items::Told,
    /// The diff of the change by Claude the shell read off the UI thread (`stage::other_pane`).
    pub config_diff: Option<crate::stage::other_pane::DiffRead>,
    /// Written by [`refresh`] only when the value changed.
    pub queue: Arc<Queue>,
    /// The all-clear stage was in front of the person (§17): the queue was empty after a
    /// board read and nothing was on the stage. An item that arrives then takes the stage
    /// with the hold of §11 (I6); the first start of the window does not (`stage::event`).
    pub clear_seen: bool,
    /// The OS notifications shown while the window had no focus (PLAN 11.4): the count the
    /// all-clear digest says (§17 row 1). Written by [`crate::stage::clear::DigestClock`].
    pub missed: usize,
    /// The title keys of the sessions as numbers (§9.3 "Cost"): brought up to `st.rail`
    /// when a lens makes its rows after a board read (`stage::lens`), never for a frame.
    pub titles: Arc<crate::stage::title_key::KeyTable>,
}

impl StageData {
    /// Takes `ui.stuck_after_h` and `ui.stale_days` from the config.
    pub fn set_limits(&mut self, ui: &neil_core::config::UiCfg) {
        self.stuck_after_h = Some(ui.stuck_after_h);
        self.stale_days = Some(ui.stale_days);
    }

    /// The stuck limit in seconds: `ui.stuck_after_h`, else 2 h.
    pub fn stuck_after_secs(&self) -> i64 {
        self.stuck_after_h
            .map_or(STUCK_AFTER_SECS, |h| i64::from(h) * 3600)
    }

    /// `ui.stale_days`: the age in days from which a session is in the stale fold.
    pub fn stale_days(&self) -> u32 {
        self.stale_days
            .unwrap_or(neil_core::config::DEFAULT_STALE_DAYS)
    }

    /// Every filter of the queue off: the profile filter and `here`.
    pub fn filters_off(&mut self) {
        self.profile = None;
        self.here_only = false;
    }
}

/// Where one session is counted.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Ask,
    Stuck { derived: bool },
    Opened,
    Moving,
    Review,
    Quiet,
}

/// What the queue needs of the rail's fact; made from the view when the rail has none.
struct Sess {
    bucket: Bucket,
    since: i64,
    pinned: bool,
    hushed: bool,
    permission: bool,
}

fn sess(v: &SessionView, fact: Option<&Fact>, now: i64) -> Sess {
    match fact {
        Some(f) => Sess {
            bucket: f.bucket,
            since: f.since,
            pinned: f.pinned,
            hushed: f.hushed,
            permission: f.permission,
        },
        None => Sess {
            bucket: crate::rail::bucket(v, now),
            since: v.last_change,
            pinned: v.overlay.pinned,
            hushed: v.overlay.muted || v.overlay.snooze_until.is_some_and(|t| t > now),
            permission: false,
        },
    }
}

/// A hosted session whose process ended. `failed` is a stuck reason of its own.
fn ended(v: &SessionView, r: Reach) -> bool {
    r.hosted()
        && !matches!(
            v.facts.status.as_str(),
            "queued" | "spawning" | "running" | "failed"
        )
}

/// A pull request is open, or checks finished.
fn has_pr_news(v: &SessionView) -> bool {
    v.prs.iter().any(|p| {
        !matches!(p.stage.as_str(), "merged" | "closed")
            || matches!(p.light, Light::Red | Light::Green | Light::Blue)
    })
}

fn classify(v: &SessionView, s: &Sess, r: Reach, input: &QueueInput) -> Class {
    let now = input.now;
    let item = |v: &SessionView| !s.hushed && (!ended(v, r) || has_pr_news(v));
    match s.bucket {
        Bucket::Needs if item(v) => {
            let opened = !input.opened.is_empty()
                && (input.opened.get(&v.facts.id)).is_some_and(|at| now - at < OPENED_SECS);
            if opened { Class::Opened } else { Class::Ask }
        }
        Bucket::Stuck if item(v) => Class::Stuck { derived: false },
        Bucket::Needs | Bucket::Stuck | Bucket::Quiet => Class::Quiet,
        Bucket::Ready => Class::Review,
        Bucket::Moving => {
            let silent = r.watched()
                && !s.hushed
                && v.last_change > 0
                && now - v.last_change > input.stuck_after;
            if silent {
                Class::Stuck { derived: true }
            } else {
                Class::Moving
            }
        }
    }
}

impl Counts {
    fn session(&mut self, c: Class, here: bool) {
        self.sessions += 1;
        match c {
            Class::Ask => {
                self.asks += 1;
                self.asks_here += usize::from(here);
                self.total += 1;
            }
            Class::Stuck { .. } => {
                self.stuck += 1;
                self.total += 1;
            }
            Class::Opened => self.opened += 1,
            Class::Moving => self.moving += 1,
            Class::Review => self.review += 1,
            Class::Quiet => self.quiet += 1,
        }
    }

    fn outside(&mut self, kind: ItemKind) {
        match kind {
            ItemKind::Neil => self.neil += 1,
            ItemKind::Pr => self.prs += 1,
            ItemKind::Run => self.runs += 1,
            ItemKind::Config => self.config += 1,
            ItemKind::Ask | ItemKind::Stuck => return,
        }
        self.total += 1;
    }
}

/// What the filters hide, per profile, and the watched sessions: read by [`build`] only.
#[derive(Default)]
struct Tally {
    watched: usize,
    hidden_profile: usize,
    hidden_profile_since: Option<i64>,
    hidden_here: usize,
    by_profile: BTreeMap<String, usize>,
    by_repo: BTreeMap<String, Counts>,
}

impl Tally {
    /// A queued item the profile filter hides, waiting since `since`.
    fn hide_profile(&mut self, since: i64) {
        self.hidden_profile += 1;
        self.hidden_profile_since = Some(self.hidden_profile_since.map_or(since, |t| t.min(since)));
    }

    /// A shown session of `repo`: one allocation per repository, not per session.
    fn repo(&mut self, repo: &str, class: Class, here: bool) {
        if let Some(c) = self.by_repo.get_mut(repo) {
            return c.session(class, here);
        }
        let mut c = Counts::default();
        c.session(class, here);
        self.by_repo.insert(repo.to_string(), c);
    }

    fn queued(&mut self, profile: &str) {
        match self.by_profile.get_mut(profile) {
            Some(n) => *n += 1,
            None => {
                self.by_profile.insert(profile.to_string(), 1);
            }
        }
    }
}

/// One pass over the sessions and the outside items: the counts with and without the
/// filters, and (with `collect`) the items the filters keep, not yet in order.
fn scan(input: &QueueInput, collect: bool) -> (Vec<QueueItem>, Counts, Counts, Tally) {
    debug_assert_eq!(input.views.len(), input.reach.len(), "reach per view");
    let (mut shown, mut all) = (Counts::default(), Counts::default());
    let mut tally = Tally::default();
    let mut items = Vec::new();
    let skipped = |key: &ItemKey| !input.skipped.is_empty() && input.skipped.contains(key);
    let in_profile = |p: &str| input.profile.is_none_or(|want| want == p);
    for (i, v) in input.views.iter().enumerate() {
        if v.archived {
            continue;
        }
        let r = (input.reach.get(i).copied()).unwrap_or_else(|| reach::reach(v, false));
        let here = r.answer == Answer::Here;
        tally.watched += usize::from(r.watched());
        let s = sess(v, input.rail.get(&v.facts.id), input.now);
        let class = classify(v, &s, r, input);
        all.session(class, here);
        let queued = matches!(class, Class::Ask | Class::Stuck { .. });
        if queued {
            tally.queued(&v.profile);
        }
        if !in_profile(&v.profile) {
            if queued {
                let derived = matches!(class, Class::Stuck { derived: true });
                tally.hide_profile(if derived { v.last_change } else { s.since });
            }
            continue;
        }
        if input.here_only && !here {
            tally.hidden_here += usize::from(queued);
            continue;
        }
        shown.session(class, here);
        tally.repo(v.facts.repo.as_deref().unwrap_or_default(), class, here);
        let (kind, derived) = match class {
            Class::Ask => (ItemKind::Ask, false),
            Class::Stuck { derived } => (ItemKind::Stuck, derived),
            _ => continue,
        };
        if !collect {
            continue;
        }
        let key = ItemKey::new(kind, v.facts.id.as_str());
        let ask = (kind == ItemKind::Ask).then_some(if s.permission {
            AskKind::Permission
        } else {
            AskKind::Question
        });
        items.push(QueueItem {
            skipped: skipped(&key),
            key,
            kind,
            ask,
            since: if derived { v.last_change } else { s.since },
            wait_at_least: kind == ItemKind::Ask && r.watched(),
            pinned: s.pinned,
            derived,
            profile: v.profile.clone(),
            here,
            watched: r.watched(),
            title: crate::rail::clean_title(&v.title),
            repo: v.facts.repo.clone().unwrap_or_default(),
            pr: None,
            why: None,
        });
    }
    for e in input.extra.iter().filter(|e| !e.kind.session()) {
        all.outside(e.kind);
        tally.queued(&e.profile);
        if !in_profile(&e.profile) {
            tally.hide_profile(e.since);
            continue;
        }
        shown.outside(e.kind);
        if !collect {
            continue;
        }
        let key = ItemKey::new(e.kind, e.id.as_str());
        items.push(QueueItem {
            skipped: skipped(&key),
            key,
            kind: e.kind,
            ask: None,
            since: e.since,
            wait_at_least: false,
            pinned: e.pinned,
            derived: false,
            profile: e.profile.clone(),
            here: true,
            watched: false,
            title: e.title.clone(),
            repo: e.repo.clone(),
            pr: e.pr.filter(|_| e.kind == ItemKind::Pr),
            why: e.why.filter(|w| w.kind() == e.kind),
        });
    }
    (items, shown, all, tally)
}

/// The order of §3: skipped items last; Neil items first, by age; pinned before unpinned;
/// then `wait × weight` descending; ties older first, then id.
fn order(items: &mut [QueueItem], now: i64) {
    neil_core::sort::by(&mut *items, |a, b| {
        let neil = |i: &QueueItem| i.kind != ItemKind::Neil;
        (a.skipped.cmp(&b.skipped))
            .then(neil(a).cmp(&neil(b)))
            .then(b.pinned.cmp(&a.pinned))
            .then(b.rank(now).cmp(&a.rank(now)))
            .then(a.since.cmp(&b.since))
            .then_with(|| a.key.id.cmp(&b.key.id))
            .then(a.kind.cmp(&b.kind))
    });
}

/// Repositories with their counts: most that needs the person first (asks + stuck), then
/// the larger fleet, then by name.
fn fleet_of(by_repo: BTreeMap<String, Counts>) -> Vec<(String, Counts)> {
    let mut v: Vec<(String, Counts)> = by_repo.into_iter().collect();
    neil_core::sort::by(&mut v, |a, b| {
        let need = |c: &Counts| c.asks + c.stuck;
        (need(&b.1).cmp(&need(&a.1)))
            .then(b.1.sessions.cmp(&a.1.sessions))
            .then_with(|| a.0.cmp(&b.0))
    });
    v
}

/// The one count function (§3.1, I16): everything that prints a count reads this, over
/// what the filters of `input` keep.
pub fn counts(input: &QueueInput) -> Counts {
    scan(input, false).1
}

/// The queue: items in order, and the counts of [`counts`].
pub fn build(input: &QueueInput) -> Queue {
    let (mut items, counts, all, tally) = scan(input, true);
    order(&mut items, input.now);
    Queue {
        only_skipped: items.len() == 1 && items[0].skipped,
        hidden: all.total - counts.total,
        hidden_profile: tally.hidden_profile,
        hidden_profile_since: tally.hidden_profile_since,
        hidden_here: tally.hidden_here,
        by_profile: tally.by_profile.into_iter().collect(),
        fleet: fleet_of(tally.by_repo),
        watched: tally.watched,
        items,
        counts,
        all,
    }
}

/// The queue of the state: `st.rail`, `st.attach_unavailable` and `st.stage` with the views
/// of the same board read. The outside items are taken through their overlay
/// (`stage::item_overlay::shown`): a snoozed or muted one is out, a pinned one is pinned.
pub fn of(st: &UiState, views: &[SessionView], now: i64) -> Queue {
    let reach = reach::reach_all(views, &st.attach_unavailable);
    let extra = crate::stage::item_overlay::shown(st, now);
    let mut q = build(&QueueInput {
        views,
        rail: &st.rail,
        reach: &reach,
        extra: &extra,
        opened: &st.stage.opened,
        skipped: &st.stage.skipped,
        profile: st.stage.profile.as_deref(),
        here_only: st.stage.here_only,
        stuck_after: st.stage.stuck_after_secs(),
        now,
    });
    mark_run_locally(st, &mut q);
    q
}

/// An ask whose session has a run-locally request the person has not skipped is a
/// run-locally ask (§6.1; `stage::commit::request`). The request is read off the UI thread
/// into `cloud_loop.found`, so the kind is a state fact, not a `SessionView` one; the item's
/// place and count are unchanged, only its reason and object kind.
fn mark_run_locally(st: &UiState, q: &mut Queue) {
    if st.cloud_loop.found.is_empty() {
        return;
    }
    for i in q.items.iter_mut().filter(|i| i.kind == ItemKind::Ask) {
        let Ok(id) = i.key.id.parse::<SessionId>() else {
            continue;
        };
        if crate::stage::commit::request(st, &id).is_some() {
            i.ask = Some(AskKind::RunLocally);
        }
    }
}

/// Recomputes the queue after a data change and writes it only when the value changed.
/// Returns whether it wrote. The opened state is brought up to `now` first (§7.4): an
/// item that still waits after 10 min is back, one that moved is done.
pub fn refresh(st: &mut UiState, views: &[SessionView], now: i64) -> bool {
    let view = |id: &SessionId| views.iter().find(|v| &v.facts.id == id).cloned();
    crate::stage::handoff::settle(st, &view, now);
    crate::stage::commit::attach_settle(st);
    if let Some(items) = crate::stage::item_overlay::settled(st, now) {
        st.stage.items = items;
    }
    let q = of(st, views, now);
    let changed = *st.stage.queue != q;
    if changed {
        st.stage.queue = Arc::new(q);
    }
    // The all-clear stage is in front of the person (task 6.5): an item that arrives
    // after this takes the stage with the hold of §11.
    if st.stage.queue.items.is_empty() && st.stage_vm.panes.is_empty() && st.rail_now > 0 {
        st.stage.clear_seen = true;
    }
    // A lens in front makes its rows once for this read, not for a key or a draw.
    crate::stage::lens::refresh(st);
    changed
}

/// The item whose detail the background runtime fetches next, so an advance shows content
/// (§3): the one after the item on the stage, the head after the last one, and the head
/// when the stage shows no queue item. `None`: nothing else waits.
pub fn prefetch_next(q: &Queue, on_stage: Option<&ItemKey>) -> Option<ItemKey> {
    let at = on_stage.and_then(|k| q.items.iter().position(|i| &i.key == k));
    let next = match at {
        Some(i) if q.items.len() > 1 => q.items.get(i + 1).or(q.items.first()),
        Some(_) => None,
        None => q.items.first(),
    };
    next.map(|i| i.key.clone())
}
