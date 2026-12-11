//! The strip of a session pane in Focus (stage-spec §8.2; PLAN phase 12).
//!
//! Task 12.1 wrote this interface and the tests that stand on it
//! (`tests/stage_safety.rs`: `strip_rename_holds_its_chords`,
//! `strip_rename_holds_look_too`, `the_strip_draws_no_chip_that_goes_to_the_pty` and its
//! `_hosted` part). The behaviour comes with the task named:
//!
//! - **12.3** the strip view-model ([`vm`], [`StripVm`]): the states of §8.2 and their
//!   order, the chips by the focus the pane has, drop order, `+n more`, put off, `changed`
//!   with its hold, the commit-chord notice; and the band of the menu ([`band`], §9.6).
//!   The drawn strip is `pane::PaneVm::strip`: [`vm`] for a hosted pane in Focus, the
//!   watch pane's own rows (`watch_pane`) for a watched one until task 13.4. What the
//!   strip remembers between two events is [`StripState`] (`StageVm::strip`), brought up
//!   to the queue by [`sync`]; `Ctrl+Shift+N` (`not_now`, [`key`]) puts
//!   [`StripState::named`] into `UiState::stage.put_off` unless [`chords_held`].
//! - **12.5** visits: `Ctrl+Shift+L` (`look`) opens [`StripState::named`] as a visit
//!   (`StageVm::visit`, `super::visit`), unless [`chords_held`]. A visit that closes
//!   writes [`StripState::outcome`]; after an act in it the strip names the next arrival
//!   ([`pass`]), which is no rename, and an item that leaves the queue while its visit is
//!   open renames nothing either. A strip chord the hold drops does not end `changed`
//!   ([`StripState::ended`]): the strip keeps saying why the chord did nothing.
//!
//! Rules the tests hold the two tasks to (§8.2, §11 "Hold on the strip's chords", R6):
//!
//! - The strip names one item: an ask, a stuck session or a Neil item that arrived while
//!   the pane was in Focus, the oldest first; never one that is put off or on the stage.
//! - From no item to an item is no rename: the chords did nothing before, so nothing is
//!   held. `Ctrl+Shift+N` moves the name to the next arrival by the person's own act: no
//!   rename either.
//! - A rename is the strip changing the item it names by itself (the named item left the
//!   queue, another one waits). Then both strip chords are dropped for [`HOLD_MS`] of the
//!   reducer's clock, in terminal focus and with the keys at Neil; a dropped chord is not
//!   queued and does not restart the hold (§11 restarts only the hold of a focus gain).
//!   [`StripState::changed`] stays until the next key-down, whatever the key is.
//! - In terminal focus the strip draws reserved chords only ([`TERMINAL_CHIPS`]).
//!
//! Decisions of task 12.3 where §8.2 is silent:
//!
//! - "Arrived while the pane was in Focus" is not kept as a list: every ask, stuck session
//!   and Neil item of the queue that is not put off and not in a pane is an arrival. A
//!   Focus stage that starts over a queue names its oldest item at once (no rename).
//! - The oldest is the longest wait (`QueueItem::since`), not the queue rank. The strip
//!   keeps its item while that item is a candidate, also when an older one comes in.
//! - A rename is only "the named item left the queue". An item the person took away (put
//!   off, opened in a pane) is the person's act and holds nothing.
//! - The commit-chord notice is first in the order: it answers the key just pressed and
//!   ends with the next key.
//! - With nothing named and items put off, `Ctrl+Shift+N` moves the put-off item the
//!   strip shows behind the others, so the strip shows the next one (the chip of §8.2
//!   "put off" must act, §8.2 rule 1). `put_off` loses an item only when it left the
//!   queue with no filter and no hand-off hiding it.
//! - `stuck` says a reason class from the queue only (`no event for …`, `failed on
//!   claude.ai`, `stalled`): the rail's cause text can carry words of the session (I10).
//! - `opened` and `answered there` are the newest hand-off of the last 10 minutes.
//!   `stale` shows only while a watched session exists.
//! - `scrolled back` has no chip yet: no scope binds `End` in a session pane.
//! - `sent, returned` and `not sent` are drawn from [`StripState::outcome`], which the
//!   visits of task 12.5 write ([`Outcome`]); `open below` and `sent, shown below` from
//!   the short pane of the visit (`StageVm::inset`).
//! - [`Src`] has no terminal text and no `ReduceCtx`: the strip cannot read a question.
use super::keys::{Scope, StageAction, act};
use super::line::STALE_SECS;
use super::pane::{Chip, chip_for};
use super::queue::{ItemKey, ItemKind, OPENED_SECS, QueueItem};
use super::{AnswerKey, ObjectRef, Pane, StageKind, age};
use crate::UiState;
use crate::rail::Mark;

/// The hold on the strip's chords after a rename (§11): the one hold length.
pub const HOLD_MS: i64 = super::HOLD_MS;

/// What an act in a visit left on the strip (§8.2 rows "sent, returned" and "not sent"),
/// until the next key-down. Written by the visits of task 12.5.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The answer was delivered and the keyboard is back in the terminal.
    Sent {
        key: ItemKey,
        /// The key that was sent, never the option's text.
        answer: Option<AnswerKey>,
    },
    /// Nothing was delivered. `reason`: a fixed phrase of Neil.
    NotSent { key: ItemKey, reason: &'static str },
}

/// When the strip went idle and what the queue counted then: the right end of the idle
/// strip (`nothing new since 14:02`, `since 14:02: +1 PR · +1 run`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Quiet {
    /// Unix seconds (the clock of the board read).
    pub since: i64,
    pub prs: usize,
    pub runs: usize,
    pub config: usize,
}

/// What the strip remembers between two events. Written only on a change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StripState {
    /// The item the strip names; `None`: the strip is idle (or names what is put off).
    pub named: Option<ItemKey>,
    /// The strip renamed its item by itself: the item it named before. The strip shows
    /// `changed` until the next key-down.
    pub changed: Option<ItemKey>,
    /// `Ctrl+Shift+L` and `Ctrl+Shift+N` are dropped until this time of the reducer's
    /// clock (`now_ms`). `None`: no hold runs.
    pub held_until: Option<i64>,
    /// `Some` while the strip names nothing.
    pub quiet: Option<Quiet>,
    /// Until the next key-down.
    pub outcome: Option<Outcome>,
    /// What `changed` was when the key-down that is handled now ended it. A strip chord
    /// that the hold drops puts it back ([`key`]); a look that opens a visit reads it for
    /// the note of R6 (`visit::RENAMED_NOTE`).
    pub ended: Option<ItemKey>,
    /// An answer left from a visit that closed before the backend reported: the report
    /// writes [`Self::outcome`] (`visit::report`).
    pub pending: Option<ItemKey>,
}

/// The actions whose chips a strip may draw while a terminal has the keyboard (§8.2,
/// column "Chips, terminal focus"): `look`, `not now`, the menu and `leave`. Each is one
/// of the reserved chords of §12.2 with an action, so none is written to the PTY.
pub const TERMINAL_CHIPS: [&StageAction; 4] =
    [&act::LOOK, &act::NOT_NOW, &act::MENU, &act::LEAVE_TERMINAL];

/// Whether the strip's two chords are held now (I6, R6).
pub fn chords_held(st: &UiState, now_ms: i64) -> bool {
    st.stage_vm.strip.held_until.is_some_and(|t| now_ms < t)
}

/// Whether an item of this kind takes the strip (§8.2: "Only asks, stuck and Neil items").
fn takes_strip(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Ask | ItemKind::Stuck | ItemKind::Neil)
}

/// Whether a pane that is no visit shows the item.
fn in_a_pane(st: &UiState, key: &ItemKey) -> bool {
    (st.stage_vm.panes.iter()).any(|p| !p.visit && p.object.is_item(key))
}

/// Whether the strip may name the item: its kind takes the strip, it is not put off and
/// not in a pane.
fn candidate(st: &UiState, i: &QueueItem) -> bool {
    takes_strip(i.kind) && !st.stage.put_off.contains(&i.key) && !in_a_pane(st, &i.key)
}

/// How many items the strip may name. From the printed counts (§3.1), less the items
/// put off and in a pane: no pass over the queue for each item.
fn arrivals(st: &UiState) -> usize {
    let q = &st.stage.queue;
    let all = q.counts.neil + q.counts.asks + q.counts.stuck;
    let off = put_off(st).filter(|i| takes_strip(i.kind)).count();
    let shown = (st.stage_vm.panes.iter().filter(|p| !p.visit))
        .filter_map(|p| q.items.iter().find(|i| p.object.is_item(&i.key)))
        .filter(|i| takes_strip(i.kind) && !st.stage.put_off.contains(&i.key))
        .count();
    all.saturating_sub(off + shown)
}

/// The oldest item the strip may name: the longest wait; a tie keeps the queue order.
fn oldest(st: &UiState) -> Option<&QueueItem> {
    let items = st.stage.queue.items.iter();
    (items.filter(|i| candidate(st, i))).min_by_key(|i| i.since)
}

/// Whether a session pane of a Focus stage is there: the stage has a strip.
fn has_strip(st: &UiState) -> bool {
    st.stage_vm.kind == StageKind::Focus
        && (st.stage_vm.panes.iter()).any(|p| matches!(p.object, ObjectRef::Session(_)))
}

/// Whether a visit is open on the item: when it leaves the queue then, the person is
/// looking at it (and most often answered it there), so the strip naming the next item
/// is no rename (R6 is about the strip changing "by itself" under the hand).
fn taken(st: &UiState, key: &ItemKey) -> bool {
    st.stage_vm.visit().is_some_and(|p| p.object.is_item(key))
}

/// A visit closed after an act on `key` (an answer, a hand-off, a housekeeping act): the
/// strip names the next arrival now, by the person's own act, like `Ctrl+Shift+N` without
/// the put-off. So the item leaving the queue at the next board read renames nothing.
pub(super) fn pass(st: &mut UiState, key: &ItemKey) {
    let same = |k: &ItemKey| {
        (k.kind == key.kind || (k.kind.session() && key.kind.session())) && k.id == key.id
    };
    if !st.stage_vm.strip.named.as_ref().is_some_and(same) {
        return;
    }
    let items = st.stage.queue.items.iter();
    let next = (items.filter(|i| candidate(st, i) && !same(&i.key)))
        .min_by_key(|i| i.since)
        .map(|i| i.key.clone());
    st.stage_vm.strip.named = next;
}

/// Brings [`StripState`] up to the queue of the last board read: the item named, a rename
/// with its hold, the end of a hold. The reducer calls it once per event, before the
/// event acts; it writes only on a change and builds no text.
pub fn sync(st: &mut UiState, now_ms: i64) {
    if st.stage_vm.strip.held_until.is_some_and(|t| now_ms >= t) {
        st.stage_vm.strip.held_until = None;
    }
    if !has_strip(st) {
        if st.stage_vm.strip.named.is_some() || st.stage_vm.strip.quiet.is_some() {
            let s = &mut st.stage_vm.strip;
            (s.named, s.changed, s.quiet) = (None, None, None);
        }
        return;
    }
    let items = &st.stage.queue.items;
    // An item that left the queue is put off no more. A filter and a hand-off hide an
    // item without ending its wait: nothing is dropped while one of them is on.
    let hides = st.stage.queue.hidden > 0 || !st.stage.opened.is_empty();
    if !hides && (st.stage.put_off.iter()).any(|k| !items.iter().any(|i| &i.key == k)) {
        let kept = (st.stage.put_off.iter())
            .filter(|k| items.iter().any(|i| &i.key == *k))
            .cloned()
            .collect();
        st.stage.put_off = kept;
    }
    let items = &st.stage.queue.items;
    let named = st.stage_vm.strip.named.as_ref();
    let keeps = named.is_some_and(|k| items.iter().any(|i| &i.key == k && candidate(st, i)));
    if !keeps {
        let next = oldest(st).map(|i| i.key.clone());
        // A rename (R6): the item it named left the queue and another one waits.
        let left = named.is_some_and(|k| !items.iter().any(|i| &i.key == k) && !taken(st, k));
        if next.is_some() || named.is_some() {
            let s = &mut st.stage_vm.strip;
            let before = std::mem::replace(&mut s.named, next);
            if left && s.named.is_some() {
                s.changed = before;
                s.held_until = Some(now_ms + HOLD_MS);
            } else if s.named.is_none() {
                s.changed = None;
            }
        }
    }
    let q = &st.stage.queue;
    match (st.stage_vm.strip.named.is_some(), st.stage_vm.strip.quiet) {
        (true, Some(_)) => st.stage_vm.strip.quiet = None,
        (false, None) => {
            st.stage_vm.strip.quiet = Some(Quiet {
                since: st.stage_clock,
                prs: q.all.prs,
                runs: q.all.runs,
                config: q.all.config,
            })
        }
        _ => {}
    }
}

/// A key-down that is no repeat, or a click on a chip: `changed` and the outcome of a
/// visit end with it, whatever it is (§8.2 "until the next key"). The hold stays.
pub(super) fn key_down(st: &mut UiState) {
    let s = &mut st.stage_vm.strip;
    if s.changed.is_some() || s.ended.is_some() {
        s.ended = s.changed.take();
    }
    if s.outcome.is_some() {
        s.outcome = None;
    }
}

/// The put-off items that still wait, in the order they were put off.
fn put_off(st: &UiState) -> impl Iterator<Item = &QueueItem> {
    let items = &st.stage.queue.items;
    (st.stage.put_off.iter()).filter_map(|k| items.iter().find(|i| &i.key == k))
}

/// `Ctrl+Shift+L` (§12.2): the item a look opens. It is the item the strip names, else
/// the put-off item the strip shows. `None` for every other action, while the strip's
/// chords are held, and when the strip names no item and none is put off (the chord does
/// nothing then).
pub(super) fn look(st: &UiState, action: &StageAction, now_ms: i64) -> Option<ItemKey> {
    if *action != act::LOOK || chords_held(st, now_ms) {
        return None;
    }
    let named = st.stage_vm.strip.named.clone();
    named.or_else(|| put_off(st).next().map(|i| i.key.clone()))
}

/// `Ctrl+Shift+N` (§12.2): the item the strip names is put off, at once, and the strip
/// names the next arrival (no rename: it is the person's act). With nothing named the
/// put-off item the strip shows goes behind the other put-off ones. Dropped while the
/// strip's chords are held. Returns whether the action was the strip's.
///
/// `Ctrl+Shift+L` is the visits' ([`look`], `super::visit`); here it is only consumed: in
/// the hold, and when there is no item to look at.
pub(super) fn key(st: &mut UiState, action: &StageAction, now_ms: i64) -> bool {
    if *action != act::NOT_NOW && *action != act::LOOK {
        return false;
    }
    if chords_held(st, now_ms) {
        // A dropped strip chord is no key for `changed`: the strip keeps saying why the
        // chord did nothing, and the look after the hold still gets its note (R6).
        let s = &mut st.stage_vm.strip;
        if s.ended.is_some() {
            s.changed = s.ended.take();
        }
        return true;
    }
    if *action == act::LOOK {
        return true;
    }
    if let Some(key) = st.stage_vm.strip.named.take() {
        if !st.stage.put_off.contains(&key) {
            st.stage.put_off.push(key);
        }
        st.stage_vm.strip.named = oldest(st).map(|i| i.key.clone());
    } else if st.stage.put_off.len() > 1 {
        let shown = put_off(st).next().map(|i| i.key.clone());
        let Some(shown) = shown else {
            return true;
        };
        st.stage.put_off.retain(|k| *k != shown);
        st.stage.put_off.push(shown);
    }
    true
}

// ---------------------------------------------------------------------------------------
// The view-model
// ---------------------------------------------------------------------------------------

/// How loud the strip is (§8.2: one state at a time).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StripTone {
    /// Idle, put off, scrolled back, no link: plain, faint.
    #[default]
    Plain,
    /// An ask, `changed`, open below, not sent: red.
    Ask,
    /// Stuck: yellow.
    Stuck,
    /// The cloud was not checked for long: yellow.
    Stale,
    /// A Neil item: a neutral boundary.
    Neil,
    /// Sent, answered there: green.
    Sent,
    /// The commit chord in a terminal: warn.
    Warn,
    /// Opened on claude.ai: accent.
    Accent,
}

/// The strip under the pane head (§8.2): 26 high, always there in Focus. It has no field
/// for a question, an option or a command (I10).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StripVm {
    pub tone: StripTone,
    /// The boxed word: `ask`, `stuck`, `Neil`, `stale`.
    pub boxed: Option<&'static str>,
    /// The mark that goes with the boxed word.
    pub mark: Option<Mark>,
    /// The name of the item (an ask, a stuck session, a Neil item).
    pub title: String,
    /// The item's whole title (`title` may be cut to the room) and its repository, for the
    /// label (§16). Empty when the strip names no item.
    pub name: String,
    pub repo: String,
    /// The words: `cloud 12s ago · github 41s ago · checks every 60s`.
    pub text: String,
    /// The right end of the idle strip: `nothing new since 14:02`.
    pub right: String,
    /// The keys that act now, right end; a click presses the first chord.
    pub chips: Vec<Chip>,
}

impl StripVm {
    /// The role of the strip (§16): `alert` for a new ask, `status` otherwise.
    pub fn role(&self) -> &'static str {
        if self.boxed == Some("ask") && !self.name.is_empty() {
            "alert"
        } else {
            "status"
        }
    }

    /// The `aria-label` of the strip: it changes with its state (§8.2, §16). An item it names
    /// reads `New ask: Typed error codes, acme/api`: the kind, the title, the repository,
    /// never the question (I10).
    pub fn label(&self) -> String {
        if !self.name.is_empty() {
            let lead = match self.boxed {
                Some("ask") => "New ask",
                Some("stuck") => "Stuck",
                Some("Neil") => "Neil item",
                _ => "Status",
            };
            let repo = if self.repo.is_empty() {
                String::new()
            } else {
                format!(", {}", self.repo)
            };
            return format!("{lead}: {}{repo}", self.name);
        }
        let mut parts: Vec<&str> = Vec::new();
        parts.extend(self.boxed);
        for p in [&self.title, &self.text, &self.right] {
            if !p.is_empty() {
                parts.push(p);
            }
        }
        format!("status: {}", parts.join(" · "))
    }

    /// Every string the strip draws (the I10 test reads them all).
    pub fn texts(&self) -> Vec<String> {
        let mut v = vec![self.title.clone(), self.text.clone(), self.right.clone()];
        v.extend(self.boxed.map(str::to_string));
        v.extend(
            self.chips
                .iter()
                .flat_map(|c| [c.cap.clone(), c.label.clone()]),
        );
        v
    }
}

/// The rows a watched pane (the watch pane, §7.3) brings to the one strip machine: what is
/// the pane's own session (ask, stuck, cloud not checked, no link, idle with ages). They are
/// made in `watch_pane`, which has the reducer's context to know which key acts now; the
/// machine ([`vm`]) gives them their place in the order of §8.2. A watch pane has no
/// terminal focus: its chips are the ones of the keys with Neil.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Watched {
    /// `watch pane, this session asks` or `quiet too long`: the pane's own item. It sits
    /// in the place of the new ask and the new stuck, after the arrivals elsewhere.
    pub own: Option<StripVm>,
    /// `cloud not checked`; `None` with no link (the cloud is not read for it).
    pub stale: Option<StripVm>,
    /// `idle, watched` or `no link`: the idle strip of the pane.
    pub idle: StripVm,
    /// The session has a claude.ai link. Without one the idle strip has no right end.
    pub linked: bool,
}

/// What [`vm`] reads. No terminal text and no way to it.
pub struct Src<'a> {
    pub st: &'a UiState,
    /// The scope that has the keyboard: every chip resolves in it.
    pub scope: Scope,
    /// The pane the strip is in.
    pub pane: &'a Pane,
    /// The working directory of the pane's session, for the idle strip.
    pub work_dir: Option<&'a str>,
    /// The width of the pane.
    pub width_px: f32,
    /// The age clock (unix s).
    pub now: i64,
    /// Seconds east of UTC, for the clock times.
    pub utc_offset: i32,
    /// `Some`: the pane is a watch pane; its own rows take the place of the hosted ones.
    pub watched: Option<&'a Watched>,
    /// The pane's session waits in Neil's queue: no terminal yet, nothing is live.
    pub queued: bool,
}

const BLOCKED: Option<Mark> = Some(Mark::Blocked);

/// The boxed word, its mark and the tone of an item that takes the strip.
fn kind_look(kind: ItemKind) -> (&'static str, Option<Mark>, StripTone) {
    match kind {
        ItemKind::Stuck => ("stuck", Some(Mark::Stuck), StripTone::Stuck),
        ItemKind::Neil => ("Neil", None, StripTone::Neil),
        _ => ("ask", BLOCKED, StripTone::Ask),
    }
}

/// The title of an item: the queue's, else the rail's for a session that left the queue.
fn title_of(st: &UiState, key: &ItemKey) -> String {
    if let Some(i) = st.stage.queue.items.iter().find(|i| &i.key == key) {
        return i.title.clone();
    }
    let session = matches!(key.kind, ItemKind::Ask | ItemKind::Stuck);
    (st.rail.iter().filter(|_| session))
        .find(|(id, _)| id.as_str() == key.id)
        .map(|(_, f)| crate::rail::clean_title(&f.title))
        .unwrap_or_default()
}

/// The chip of a reserved chord ([`TERMINAL_CHIPS`]) in `scope`: the chord is the one of
/// terminal focus, read from the registry once; the scope must bind it to the action.
fn reserved_chip(scope: Scope, a: &StageAction) -> Option<Chip> {
    static CHORDS: std::sync::OnceLock<Vec<(&'static str, crate::KeyChord)>> =
        std::sync::OnceLock::new();
    let chords = CHORDS.get_or_init(|| {
        let all = Scope::Terminal.bindings();
        (TERMINAL_CHIPS.iter())
            .filter_map(|a| {
                let b = all.iter().find(|b| b.action.is_some_and(|x| x == *a))?;
                Some((a.name, b.chord.clone()))
            })
            .collect()
    });
    let (_, chord) = chords.iter().find(|(name, _)| *name == a.name)?;
    super::pane::chip_of(scope, chord).filter(|c| c.action == a.name)
}

fn chip(s: &Src, a: &'static StageAction, label: &str) -> Option<Chip> {
    let reserved = TERMINAL_CHIPS.contains(&a);
    let mut c = if reserved {
        reserved_chip(s.scope, a)
    } else {
        chip_for(s.scope, a)
    }?;
    if !label.is_empty() {
        c.label = label.to_string();
    }
    Some(c)
}

/// `Ctrl+Shift+L look` · `Ctrl+Shift+N not now`, as far as the scope binds them.
fn two(s: &Src) -> Vec<Chip> {
    [chip(s, &act::LOOK, ""), chip(s, &act::NOT_NOW, "")]
        .into_iter()
        .flatten()
        .collect()
}

fn one(c: Option<Chip>) -> Vec<Chip> {
    c.into_iter().collect()
}

/// Estimated width of one character of strip text (12 px Inter; drawn about 5.7).
const CHAR_PX: f32 = 6.0;

/// Estimated width of strip text.
fn px(t: &str) -> f32 {
    t.chars().count() as f32 * CHAR_PX
}

/// The reason class of a stuck item, from the queue only.
fn stuck_class(i: &QueueItem, now: i64) -> String {
    if i.derived {
        let a = age::age_text(i.since, now);
        if a.is_empty() {
            "running, no event for a long time".into()
        } else {
            format!("running, no event for {a}")
        }
    } else if i.watched {
        "failed on claude.ai".into()
    } else {
        "stalled".into()
    }
}

/// The row of an item the strip names (§8.2 "new ask", "new stuck", "Neil item"), fitted
/// to the room. Drop order: repo → profile → `+n more` to `+n` → the title cut with
/// " …". Never: the boxed kind, the age, the chords.
fn item_row(s: &Src, i: &QueueItem, more: usize, chips: Vec<Chip>) -> StripVm {
    let (boxed, mark, tone) = kind_look(i.kind);
    let age = age::wait_text(i.since, s.now, i.wait_at_least);
    let lead = if i.kind == ItemKind::Stuck {
        stuck_class(i, s.now)
    } else if i.watched {
        "cloud".to_string()
    } else {
        String::new()
    };
    // The padding, the boxed word with its mark, the gaps, the chips.
    // B23: the chips' own width, not an action row's (whose padding is the strip's 32).
    let fixed = 32.0 + px(boxed) + 34.0 + 30.0 + super::pane::chips_px(&chips);
    let room = s.width_px - fixed;
    let join = |title: &str, repo: bool, profile: bool, long: bool| -> (String, f32) {
        let more = match (more, long) {
            (0, _) => String::new(),
            (n, true) => format!("+{n} more"),
            (n, false) => format!("+{n}"),
        };
        let parts = [
            lead.as_str(),
            if repo { i.repo.as_str() } else { "" },
            if profile { i.profile.as_str() } else { "" },
            age.as_str(),
            more.as_str(),
        ];
        let text = (parts.into_iter().filter(|p| !p.is_empty()))
            .collect::<Vec<_>>()
            .join(" · ");
        let w = px(title) * 1.08 + px(&text);
        (text, w)
    };
    let mut title = i.title.clone();
    let mut text = String::new();
    let mut fits = false;
    for (repo, profile, long) in [
        (true, true, true),
        (false, true, true),
        (false, false, true),
        (false, false, false),
    ] {
        let (t, w) = join(&title, repo, profile, long);
        text = t;
        if w <= room {
            fits = true;
            break;
        }
    }
    if !fits {
        let keep = ((room - px(&text)) / (CHAR_PX * 1.08)).floor().max(4.0) as usize;
        if title.chars().count() > keep {
            title = title.chars().take(keep.saturating_sub(2)).collect();
            title.truncate(title.trim_end().len());
            title.push_str(" …");
        }
    }
    StripVm {
        tone,
        boxed: Some(boxed),
        mark,
        title,
        name: i.title.clone(),
        repo: i.repo.clone(),
        text,
        chips,
        ..StripVm::default()
    }
}

fn answer_word(k: Option<AnswerKey>) -> String {
    k.map(|k| format!("{} ", super::pane::key_word(k)))
        .unwrap_or_default()
}

fn plain(text: String, chips: Vec<Chip>) -> StripVm {
    StripVm {
        text,
        chips,
        ..StripVm::default()
    }
}

/// The idle strip of a hosted pane: tab · directory · grid size · `live`; right:
/// `nothing new since {time}`, or the quiet arrivals since then.
/// The strip of a hosted pane out of the focus: its idle line only. What arrives, a
/// visit, a send or a put off is named on the strip of the pane in focus, where the keys
/// are; a pane out of the focus never names an item (and draws no chip).
pub fn idle_only(s: &Src) -> StripVm {
    let mut v = idle(s);
    v.chips.clear();
    v
}

fn idle(s: &Src) -> StripVm {
    use crate::shells::TermTab;
    let st = s.st;
    let mut parts: Vec<String> = Vec::new();
    if let ObjectRef::Session(id) = &s.pane.object {
        parts.push(match st.shells.selected(id) {
            TermTab::Agent => "agent".into(),
            TermTab::Shell(n) => format!("shell {n}"),
            TermTab::History => "history".into(),
        });
    }
    if let Some(d) = s.work_dir.filter(|d| !d.is_empty()) {
        let d = d.trim_end_matches(['/', '\\']);
        parts.push(d.rsplit(['/', '\\']).next().unwrap_or(d).to_string());
    }
    if s.queued {
        parts.push("waits to start".into());
    } else if s.pane.term {
        if st.win_w > 0.0 && st.win_h > 0.0 {
            let (w, h) = super::pane::term_room_of(st, st.win_w, st.win_h);
            let (rows, cols) = crate::view::grid_of(w, h);
            parts.push(format!("{cols}×{rows}"));
        }
        parts.push("live".into());
    }
    StripVm {
        text: parts.join(" · "),
        right: quiet_right(s),
        ..StripVm::default()
    }
}

/// The right end of an idle strip: `nothing new since 14:02`, or what the quiet arrivals
/// (PR, run, config) added since then.
fn quiet_right(s: &Src) -> String {
    let st = s.st;
    let Some(q) = st.stage_vm.strip.quiet else {
        return String::new();
    };
    let all = &st.stage.queue.all;
    let time = crate::views::ledger::limits::clock(q.since, s.utc_offset);
    let new: Vec<String> = [
        (all.prs.saturating_sub(q.prs), "PR"),
        (all.runs.saturating_sub(q.runs), "run"),
        (all.config.saturating_sub(q.config), "config change"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, w)| format!("+{n} {w}"))
    .collect();
    if new.is_empty() {
        format!("nothing new since {time}")
    } else {
        format!("since {time}: {}", new.join(" · "))
    }
}

/// The strip of a hosted session pane in Focus (§8.2). One state at a time; the order
/// when several apply: the commit-chord notice, open below, not sent, changed, new ask,
/// new stuck, Neil item, sent, still waits, opened, answered there, stale, put off,
/// scrolled back, idle.
pub fn vm(s: &Src) -> StripVm {
    let st = s.st;
    let strip = &st.stage_vm.strip;
    let items = &st.stage.queue.items;
    let in_terminal = s.scope == Scope::Terminal;
    let red = |title: String, text: String, chips: Vec<Chip>| StripVm {
        tone: StripTone::Ask,
        title,
        text,
        chips,
        ..StripVm::default()
    };
    // The commit chord in a terminal, until the next key.
    if st.stage_vm.commit_held && in_terminal {
        return StripVm {
            tone: StripTone::Warn,
            text: format!(
                "not sent  {} commits outside the terminal · you are in a terminal",
                super::keys::commit::words()
            ),
            chips: one(chip(s, &act::LEAVE_TERMINAL, "leave")),
            ..StripVm::default()
        };
    }
    // Open below, and sent, shown below: the short pane of the visit has the keys.
    if let Some(v) = &st.stage_vm.inset {
        let item = items.iter().find(|i| v.object.is_item(&i.key));
        let key = item.map(|i| i.key.clone()).or_else(|| match &v.object {
            ObjectRef::Session(id) => Some(super::answer::ask_key(id)),
            _ => None,
        });
        let esc = || {
            if in_terminal {
                vec![]
            } else {
                one(chip(s, &act::VISIT_BACK, "back to the terminal"))
            }
        };
        if let Some(key) = key {
            let title = title_of(st, &key);
            if let Some(sent) = st.stage_vm.sent.get(&key).filter(|x| x.delivered) {
                return StripVm {
                    tone: StripTone::Sent,
                    text: format!(
                        "sent  {}to {title} · delivered · shown below",
                        answer_word(sent.key)
                    ),
                    chips: esc(),
                    ..StripVm::default()
                };
            }
            let (boxed, mark, _) = kind_look(key.kind);
            return StripVm {
                boxed: Some(boxed),
                mark,
                ..red(
                    title,
                    "open below · the terminal keeps running".into(),
                    esc(),
                )
            };
        }
    }
    if let Some(Outcome::NotSent { key, reason }) = &strip.outcome {
        let title = title_of(st, key);
        let look = one(chip(s, &act::LOOK, ""));
        let text = format!("not sent · {title} · {reason} · nothing was delivered");
        return red(String::new(), text, look);
    }
    let named = (strip.named.as_ref()).and_then(|k| items.iter().find(|i| &i.key == k));
    if let Some(i) = named {
        let more = arrivals(st).saturating_sub(1);
        // Changed: the new item, what happened to the old one, the hold.
        if let Some(old) = &strip.changed {
            let mut row = item_row(s, i, 0, two(s));
            let old = title_of(st, old);
            row.text = if old.is_empty() {
                "changed: the item before was answered elsewhere".into()
            } else {
                format!("changed: {old} was answered elsewhere")
            };
            if strip.held_until.is_some() {
                row.text.push_str(" · chords are off for a moment");
            }
            row.tone = StripTone::Ask;
            // Not a new ask: the label reads the words of the state (§16).
            row.name.clear();
            return row;
        }
        // Still waits: an opened item that came back names itself with what happened.
        let back = (st.stage.returned.iter()).find(|(id, _)| id.as_str() == i.key.id);
        if let Some((_, at)) = back.filter(|_| i.kind == ItemKind::Ask) {
            let mut row = item_row(s, i, 0, one(chip(s, &act::LOOK, "")));
            let ago = age::age_text(*at, s.now);
            row.text = if ago.is_empty() {
                "opened · still waits · back in the queue".into()
            } else {
                format!("opened {ago} ago · still waits · back in the queue")
            };
            row.name.clear();
            return row;
        }
        return item_row(s, i, more, two(s));
    }
    if let Some(Outcome::Sent { key, answer }) = &strip.outcome {
        let title = title_of(st, key);
        return StripVm {
            tone: StripTone::Sent,
            text: format!(
                "sent  {}to {title} · delivered · you are back in the terminal",
                answer_word(*answer)
            ),
            chips: if in_terminal {
                one(chip(s, &act::MENU, "menu"))
            } else {
                vec![]
            },
            ..StripVm::default()
        };
    }
    // A watch pane: its own session asks, or is quiet too long.
    if let Some(own) = s.watched.and_then(|w| w.own.clone()) {
        return own;
    }
    let waits = put_off(st).next();
    // Opened: the newest hand-off, while it is set aside.
    if let Some((id, _)) = st.stage.opened.iter().max_by_key(|(_, at)| **at) {
        let title = title_of(st, &super::answer::ask_key(id));
        let chips = if in_terminal {
            one(chip(s, &act::LOOK, "").filter(|_| waits.is_some()))
        } else {
            one(chip(s, &act::UNDO, "put back").filter(|_| !st.stage_vm.undo.is_empty()))
        };
        let mins = OPENED_SECS / 60;
        return StripVm {
            tone: StripTone::Accent,
            text: format!("opened  {title} on claude.ai · set aside {mins} min"),
            chips,
            ..StripVm::default()
        };
    }
    // Answered there: the newest hand-off a check saw moving, for as long as `opened`.
    let moved = (st.stage.moved.iter())
        .filter(|(_, m)| s.now - m.at() <= OPENED_SECS)
        .max_by_key(|(_, m)| m.at());
    if let Some((id, m)) = moved {
        let title = title_of(st, &super::answer::ask_key(id));
        let seen = crate::views::ledger::limits::clock(m.at(), s.utc_offset);
        return StripVm {
            tone: StripTone::Sent,
            text: format!("moving again  {title} · answered on claude.ai · seen {seen}"),
            ..StripVm::default()
        };
    }
    // Cloud not checked. A watch pane says it from its own read (no link: not at all).
    if let Some(w) = s.watched {
        if let Some(stale) = w.stale.clone() {
            return stale;
        }
    } else if let Some(t) = (st.source_as_of.cloud)
        .filter(|t| s.now - t > STALE_SECS)
        .filter(|_| st.stage.queue.watched > 0)
    {
        let mut text = format!("cloud states are {} old", age::age_text(t, s.now));
        if let Some(why) = st.source_why_cloud.as_deref().filter(|w| !w.is_empty()) {
            // Neil's own words of why the check failed, on one line of the strip.
            let short: String = why.chars().take(60).collect();
            text.push_str(&format!(" · {short}"));
        }
        return StripVm {
            tone: StripTone::Stale,
            boxed: Some("stale"),
            text,
            chips: if in_terminal {
                vec![]
            } else {
                one(chip(s, &act::CHECK_NOW, "check now"))
            },
            ..StripVm::default()
        };
    }
    // Put off: how many, and the one `look` opens.
    if let Some(i) = waits {
        let n = put_off(st).count();
        let first = put_off(st).all(|x| x.since >= i.since);
        let (boxed, _, _) = kind_look(i.kind);
        let age = age::wait_text(i.since, s.now, i.wait_at_least);
        let word = if first { "oldest" } else { "next" };
        return plain(
            format!("{n} put off · {word}: [{boxed}] {} · {age}", i.title),
            two(s),
        );
    }
    if st.term_back > 0 && s.pane.term {
        let n = st.term_back;
        // `End to the end` while the keys are with Neil (B53); in terminal focus `End` is
        // the PTY's, so the chip resolves to nothing there.
        let end = one(chip(s, &act::TERM_LIVE, "to the end"));
        return plain(format!("scrolled back {n} lines · answers are off"), end);
    }
    if let Some(w) = s.watched {
        let right = if w.linked {
            quiet_right(s)
        } else {
            String::new()
        };
        return StripVm {
            right,
            ..w.idle.clone()
        };
    }
    idle(s)
}

/// The band of the menu (§9.6): the item the strip names, with the strip's two chords
/// as the panel binds them. `None`: the strip names no item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Band {
    pub tone: StripTone,
    pub boxed: &'static str,
    pub mark: Option<Mark>,
    pub title: String,
    /// `cloud · acme/api · 4m · +2 more`.
    pub text: String,
    /// `Ctrl+Shift+L look` · `Ctrl+Shift+N not now`.
    pub chips: Vec<Chip>,
}

/// The width of the menu panel (`neil.css`, `.menu-panel`): the room of the band.
const BAND_PX: f32 = 760.0;

/// The band of the open menu, fitted to the panel by the strip's drop order. `now`: the
/// age clock.
pub fn band(st: &UiState, now: i64) -> Option<Band> {
    let named = st.stage_vm.strip.named.as_ref()?;
    let i = st.stage.queue.items.iter().find(|i| &i.key == named)?;
    let more = arrivals(st).saturating_sub(1);
    let chips: Vec<Chip> = [&act::LOOK, &act::NOT_NOW]
        .into_iter()
        .filter_map(|a| reserved_chip(Scope::Menu, a))
        .collect();
    let pane = Pane::new(ObjectRef::Lens(super::LensId::Queue), StageKind::Focus);
    let row = item_row(
        &Src {
            st,
            scope: Scope::Menu,
            pane: &pane,
            work_dir: None,
            width_px: BAND_PX,
            now,
            utc_offset: 0,
            watched: None,
            queued: false,
        },
        i,
        more,
        chips,
    );
    Some(Band {
        tone: row.tone,
        boxed: row.boxed.unwrap_or("ask"),
        mark: row.mark,
        title: row.title,
        text: row.text,
        chips: row.chips,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::SessionId;

    const NOW: i64 = 1_700_000_000;

    fn sid(s: &str) -> SessionId {
        s.parse().unwrap()
    }

    fn item(kind: ItemKind, id: &str, title: &str, waits: i64) -> QueueItem {
        QueueItem {
            key: ItemKey::new(kind, id),
            kind,
            ask: None,
            since: NOW - waits,
            wait_at_least: false,
            pinned: false,
            skipped: false,
            derived: false,
            profile: "Work".into(),
            here: true,
            watched: false,
            title: title.into(),
            repo: "acme/api".into(),
            pr: None,
            why: None,
        }
    }

    fn q(st: &mut UiState) -> &mut super::super::queue::Queue {
        std::sync::Arc::make_mut(&mut st.stage.queue)
    }

    /// The printed counts of the queue, as `queue::build` keeps them (I16).
    fn count(st: &mut UiState) {
        let q = q(st);
        let n = |k: ItemKind| q.items.iter().filter(|i| i.kind == k).count();
        let (neil, asks, stuck) = (n(ItemKind::Neil), n(ItemKind::Ask), n(ItemKind::Stuck));
        (q.counts.neil, q.counts.asks, q.counts.stuck) = (neil, asks, stuck);
    }

    /// A Focus stage on session `own` over a queue.
    fn world(items: Vec<QueueItem>) -> UiState {
        let mut st = UiState {
            stage_clock: NOW,
            ..UiState::default()
        };
        st.stage_vm.kind = StageKind::Focus;
        st.stage_vm.panes = vec![Pane::new(ObjectRef::Session(sid("own")), StageKind::Focus)];
        q(&mut st).items = items;
        count(&mut st);
        sync(&mut st, 0);
        st
    }

    fn draw(st: &UiState, scope: Scope, width_px: f32) -> StripVm {
        vm(&Src {
            st,
            scope,
            pane: &st.stage_vm.panes[0],
            work_dir: Some("/home/me/src/api/"),
            width_px,
            now: NOW,
            utc_offset: 0,
            watched: None,
            queued: false,
        })
    }

    fn caps(s: &StripVm) -> Vec<String> {
        (s.chips.iter())
            .map(|c| format!("{} {}", c.cap, c.label))
            .collect()
    }

    fn three() -> Vec<QueueItem> {
        vec![
            item(ItemKind::Ask, "a", "Rotate the auth tokens", 240),
            item(ItemKind::Stuck, "b", "Fix the flaky test", 600),
            item(ItemKind::Pr, "p", "A pull request", 900),
            item(ItemKind::Neil, "n", "Sign in again", 30),
        ]
    }

    #[test]
    fn the_oldest_arrival_is_named_and_the_rest_counted() {
        let st = world(three());
        // The PR is older, but only asks, stuck and Neil items take the strip.
        let named = st.stage_vm.strip.named.clone();
        assert_eq!(named, Some(ItemKey::new(ItemKind::Stuck, "b")));
        let s = draw(&st, Scope::Terminal, 1440.0);
        assert_eq!((s.tone, s.boxed), (StripTone::Stuck, Some("stuck")));
        assert_eq!(s.title, "Fix the flaky test");
        assert_eq!(s.text, "stalled · acme/api · Work · 10m · +2 more");
        assert_eq!(caps(&s), ["Alt+Shift+L look", "Alt+Shift+N not now"]);
        assert_eq!(s.label(), "Stuck: Fix the flaky test, acme/api");
        assert_eq!(s.role(), "status");
    }

    #[test]
    fn an_item_in_a_pane_or_put_off_is_not_named() {
        let mut st = world(vec![
            item(ItemKind::Ask, "own", "Mine", 900),
            item(ItemKind::Ask, "a", "Rotate the auth tokens", 240),
        ]);
        let a = ItemKey::new(ItemKind::Ask, "a");
        assert_eq!(st.stage_vm.strip.named, Some(a.clone()));
        let s = draw(&st, Scope::Terminal, 1440.0);
        assert_eq!((s.tone, s.boxed), (StripTone::Ask, Some("ask")));
        assert_eq!(s.text, "acme/api · Work · 4m");
        // §16: an ask is an alert, named by title and repository, never by its question.
        assert_eq!(s.role(), "alert");
        assert_eq!(s.label(), "New ask: Rotate the auth tokens, acme/api");
        // Not now: put off, nothing else waits. The strip says so and keeps both chips.
        assert!(key(&mut st, &act::NOT_NOW, 0));
        assert_eq!(st.stage.put_off, [a]);
        assert_eq!(st.stage_vm.strip.named, None);
        sync(&mut st, 1);
        assert_eq!(st.stage_vm.strip.named, None, "it never returns by itself");
        let s = draw(&st, Scope::Terminal, 1440.0);
        assert_eq!(s.tone, StripTone::Plain);
        assert_eq!(
            s.text,
            "1 put off · oldest: [ask] Rotate the auth tokens · 4m"
        );
        assert_eq!(s.chips.len(), 2);
        // It left the queue: it is put off no more, the strip is idle.
        q(&mut st).items.pop();
        count(&mut st);
        sync(&mut st, 2);
        assert!(st.stage.put_off.is_empty());
        assert_eq!(draw(&st, Scope::Terminal, 1440.0).chips, []);
    }

    /// §12.2: `Ctrl+Shift+L` looks at the item the strip names, else at the put-off item
    /// it shows; with neither, and in the hold, there is nothing to look at. The chord is
    /// the strip's in every case (it never falls through to the pane's keys).
    #[test]
    fn look_is_for_the_item_named_else_the_put_off_one_shown() {
        let (a, b) = (
            ItemKey::new(ItemKind::Ask, "a"),
            ItemKey::new(ItemKind::Ask, "b"),
        );
        let mut st = world(vec![]);
        assert_eq!(look(&st, &act::LOOK, 0), None, "nothing waits");
        assert!(key(&mut st, &act::LOOK, 0));
        let mut st = world(vec![
            item(ItemKind::Ask, "a", "First", 240),
            item(ItemKind::Ask, "b", "Second", 120),
        ]);
        assert_eq!(look(&st, &act::LOOK, 0), Some(a.clone()));
        assert_eq!(look(&st, &act::NOT_NOW, 0), None, "not the look chord");
        assert_eq!(look(&st, &act::MENU, 0), None);
        // A look puts nothing off and renames nothing.
        assert_eq!(st.stage_vm.strip.named, Some(a.clone()));
        assert!(st.stage.put_off.is_empty());
        key(&mut st, &act::NOT_NOW, 0);
        assert_eq!(look(&st, &act::LOOK, 0), Some(b.clone()));
        key(&mut st, &act::NOT_NOW, 0);
        assert_eq!(st.stage_vm.strip.named, None);
        assert_eq!(look(&st, &act::LOOK, 0), Some(a), "the put-off item shown");
        key(&mut st, &act::NOT_NOW, 0);
        assert_eq!(look(&st, &act::LOOK, 0), Some(b), "the next one shown");
        // In the hold after a rename the chord is dropped.
        st.stage_vm.strip.held_until = Some(800);
        assert!(chords_held(&st, 799));
        assert_eq!(look(&st, &act::LOOK, 799), None);
        assert!(key(&mut st, &act::LOOK, 799));
        assert!(look(&st, &act::LOOK, 800).is_some());
    }

    #[test]
    fn not_now_on_put_off_items_shows_the_next_one() {
        let mut st = world(vec![
            item(ItemKind::Ask, "a", "First", 240),
            item(ItemKind::Ask, "b", "Second", 120),
        ]);
        key(&mut st, &act::NOT_NOW, 0);
        key(&mut st, &act::NOT_NOW, 0);
        assert_eq!(st.stage.put_off.len(), 2);
        let s = draw(&st, Scope::Terminal, 1440.0);
        assert_eq!(s.text, "2 put off · oldest: [ask] First · 4m");
        key(&mut st, &act::NOT_NOW, 0);
        let s = draw(&st, Scope::Terminal, 1440.0);
        assert_eq!(s.text, "2 put off · next: [ask] Second · 2m");
    }

    #[test]
    fn narrow_drops_repo_profile_more_then_cuts_the_title() {
        let mut items = three();
        items[1].title = "Fix the flaky test of the importer on the second runner".into();
        let st = world(items);
        let mut seen = vec![];
        let mut last = String::new();
        for w in (300..=1440).rev().step_by(20) {
            let s = draw(&st, Scope::Terminal, w as f32);
            // Never: the boxed kind, the age, the chords.
            assert_eq!(s.boxed, Some("stuck"), "{w}");
            assert!(s.text.contains("10m"), "{w}: {}", s.text);
            assert_eq!(s.chips.len(), 2, "{w}");
            let step = (
                s.text.contains("acme/api"),
                s.text.contains("Work"),
                s.text.contains("+2 more"),
                s.text.ends_with("+2"),
                s.title.ends_with(" …"),
            );
            if seen.last() != Some(&step) {
                seen.push(step);
            }
            last = s.title;
        }
        assert_eq!(
            seen,
            [
                (true, true, true, false, false),
                (false, true, true, false, false),
                (false, false, true, false, false),
                (false, false, false, true, false),
                (false, false, false, true, true),
            ]
        );
        assert!(last.chars().count() >= 4, "{last:?}");
    }

    #[test]
    fn a_rename_shows_changed_and_holds() {
        let mut st = world(vec![
            item(ItemKind::Ask, "a", "First", 240),
            item(ItemKind::Ask, "b", "Second", 120),
        ]);
        q(&mut st).items.remove(0);
        count(&mut st);
        sync(&mut st, 5_000);
        let s = &st.stage_vm.strip;
        assert_eq!(s.named, Some(ItemKey::new(ItemKind::Ask, "b")));
        assert_eq!(s.changed, Some(ItemKey::new(ItemKind::Ask, "a")));
        assert_eq!(s.held_until, Some(5_000 + HOLD_MS));
        assert_eq!(super::super::next_clock(&st), Some(5_000 + HOLD_MS));
        let d = draw(&st, Scope::Terminal, 1440.0);
        assert_eq!((d.tone, d.title.as_str()), (StripTone::Ask, "Second"));
        // The old item left the queue and the rail: its title is not known here.
        assert_eq!(
            d.text,
            "changed: the item before was answered elsewhere · chords are off for a moment"
        );
        assert_eq!(d.chips.len(), 2);
        // Held: the chord is dropped. After the hold the words go, `changed` stays.
        key(&mut st, &act::NOT_NOW, 5_799);
        assert!(st.stage.put_off.is_empty());
        sync(&mut st, 5_800);
        assert_eq!(st.stage_vm.strip.held_until, None);
        let d = draw(&st, Scope::Terminal, 1440.0);
        assert_eq!(d.text, "changed: the item before was answered elsewhere");
        key_down(&mut st);
        assert_eq!(st.stage_vm.strip.changed, None);
        let d = draw(&st, Scope::Terminal, 1440.0);
        assert_eq!(d.text, "acme/api · Work · 2m");
    }

    #[test]
    fn idle_says_the_tab_the_directory_and_what_came_since() {
        let mut st = world(vec![]);
        assert_eq!(st.stage_vm.strip.named, None);
        let s = draw(&st, Scope::Terminal, 1440.0);
        assert_eq!((s.tone, s.boxed), (StripTone::Plain, None));
        assert_eq!(s.text, "agent · api · live");
        let time = crate::views::ledger::limits::clock(NOW, 0);
        assert_eq!(s.right, format!("nothing new since {time}"));
        assert_eq!(s.chips, []);
        // Quiet arrivals add to the right end; they do not take the strip.
        q(&mut st).items = vec![item(ItemKind::Pr, "p", "A pull request", 10)];
        q(&mut st).all.prs = 1;
        q(&mut st).all.runs = 2;
        sync(&mut st, 1);
        assert_eq!(st.stage_vm.strip.named, None);
        let s = draw(&st, Scope::Terminal, 1440.0);
        assert_eq!(s.right, format!("since {time}: +1 PR · +2 run"));
        // The commit chord in a terminal is first, and only there.
        st.stage_vm.commit_held = true;
        let s = draw(&st, Scope::Terminal, 1440.0);
        assert_eq!(s.tone, StripTone::Warn);
        assert!(
            s.text
                .starts_with("not sent  Ctrl+S commits outside the terminal")
        );
        assert_eq!(caps(&s), ["Alt+Shift+T leave"]);
        assert_eq!(draw(&st, Scope::Normal, 1440.0).tone, StripTone::Plain);
    }

    #[test]
    fn outcomes_of_a_visit_and_hand_offs() {
        let mut st = world(vec![]);
        let a = ItemKey::new(ItemKind::Ask, "a");
        st.stage_vm.strip.outcome = Some(Outcome::Sent {
            key: a.clone(),
            answer: Some(AnswerKey::Yes),
        });
        let s = draw(&st, Scope::Terminal, 1440.0);
        assert_eq!(s.tone, StripTone::Sent);
        assert!(s.text.starts_with("sent  y to "), "{}", s.text);
        assert!(s.text.ends_with("delivered · you are back in the terminal"));
        assert_eq!(caps(&s), ["F10 menu"]);
        st.stage_vm.strip.outcome = Some(Outcome::NotSent {
            key: a,
            reason: "the question changed",
        });
        let s = draw(&st, Scope::Terminal, 1440.0);
        assert_eq!(s.tone, StripTone::Ask);
        assert!(
            s.text
                .contains("the question changed · nothing was delivered")
        );
        assert_eq!(caps(&s), ["Alt+Shift+L look"]);
        key_down(&mut st);
        assert_eq!(st.stage_vm.strip.outcome, None);
        // Opened: the newest hand-off, while it is set aside.
        st.stage.opened.insert(sid("w"), NOW - 60);
        let s = draw(&st, Scope::Terminal, 1440.0);
        assert_eq!(s.tone, StripTone::Accent);
        assert!(
            s.text.ends_with("on claude.ai · set aside 10 min"),
            "{}",
            s.text
        );
        assert_eq!(s.chips, []);
    }

    #[test]
    fn the_band_is_the_named_item_with_the_two_chords() {
        let mut st = world(three());
        let b = band(&st, NOW).expect("the strip names an item");
        assert_eq!((b.boxed, b.title.as_str()), ("stuck", "Fix the flaky test"));
        // The panel is 760 wide: the repo is the first to go (the strip's drop order).
        assert_eq!(b.text, "stalled · Work · 10m · +2 more");
        let caps: Vec<_> = b.chips.iter().map(|c| c.cap.as_str()).collect();
        assert_eq!(caps, ["Alt+Shift+L", "Alt+Shift+N"]);
        for c in &b.chips {
            let a = Scope::Menu.resolve(&c.chords[0]).map(|a| a.name);
            assert_eq!(a, Some(c.action));
        }
        // No item named: no band, also with items put off.
        for _ in 0..3 {
            key(&mut st, &act::NOT_NOW, 0);
        }
        assert_eq!(st.stage.put_off.len(), 3);
        assert_eq!(band(&st, NOW), None);
    }

    #[test]
    fn no_strip_outside_focus() {
        let mut st = world(three());
        st.stage_vm.kind = StageKind::Triage;
        sync(&mut st, 1);
        assert_eq!(st.stage_vm.strip, StripState::default());
    }

    /// §8.2, B53: scrolled back, the strip offers `End` while the keys are with Neil; in
    /// terminal focus `End` is the PTY's and no chip is drawn.
    #[test]
    fn scrolled_back_offers_end_with_the_keys_at_neil() {
        let mut st = world(vec![]);
        st.term_back = 20;
        let s = draw(
            &st,
            Scope::Object(super::super::ObjectKind::HostedSession),
            900.0,
        );
        assert_eq!(s.text, "scrolled back 20 lines · answers are off");
        assert_eq!(caps(&s), vec!["End to the end".to_string()]);
        let t = draw(&st, Scope::Terminal, 900.0);
        assert_eq!(t.text, s.text);
        assert!(t.chips.is_empty());
    }
}
