//! The watch pane: Focus on a watched session (stage-spec §7.3, §4.2, §4.4, §8.2; PLAN
//! task 8.6). What Neil knows of a session that runs on claude.ai, read in one place with
//! the age of every source, and one clear way to the page where it can be driven.
//!
//! Feature-free and pure. [`layout`] makes the parts of [`super::pane::PaneVm`] for a
//! watched session on a Focus stage: the strip ([`StripVm`]), the state block
//! ([`StateBlockVm`]) and the blocks. Every word is made here or in
//! [`super::cloud_pane`]; the GUI (`gui/stage_watched.rs`) only maps them. It has no tab
//! strip, no grid and no cursor, and nothing on it says "terminal", "tail" or "live"; none
//! of its keys is an answer key or a send route (§7.5, I19).
//!
//! | Width | Parts |
//! |-------|-------|
//! | compact (< 900) | strip · state block · Activity (at least 4 rows) · Checks as one summary row |
//! | else | strip · state block · main: What it did · Activity · Changed · side (270): Checks by name · Facts · State today · To type into it |
//!
//! Readings (the spec names the parts; these are the rules on today's data):
//! - **The side column yields State today first** (§4.4), then Facts, then Checks: the
//!   blocks keep their order and a block that does not fit the height is not drawn. When the session asks, the away card
//!   is the first block of the column and the others yield to it; "To type into it" is then
//!   left out, since the card has the same two keys.
//! - **Facts hold what no other part says** (§7.3 "each fact stands once"): Branch, PR,
//!   Diff, Origin and the line of what claude.ai does not report. State, Since and Last
//!   event are in the state block, Checks in its own block. `[` `]` have a cap only when
//!   the facts have more than one page.
//! - **State today** is the time Neil's own status events put in each state since the start
//!   of the local day, or since its first event when that is later ([`spans`]). A state
//!   that is none of working, waiting or idle (failed, unknown) takes no row; Neil does not
//!   know what it was doing then. It is the record of what Neil saw, not of what happened:
//!   the head says so.
//! - **The compact Checks row has no `PgDn` cap**: nothing would page it by name, and a key
//!   that cannot act is not drawn (§2.1).
//! - **The strip names the item** for an ask or a stuck session, and says so with the same
//!   words in every width; at 760 the title is cut by the strip's own box.
//! - **The cloud reason of a stale strip** is the reason the last failed read gave
//!   (`UiState::source_why_cloud`, already redacted by the source); without one the strip
//!   says no reason.
use super::{
    Pane,
    activity::{self, checks_vm, time_text},
    age,
    cloud_pane::{self, Src},
    keys::act,
    line::{POLL_SECS, STALE_SECS},
    pane::{Block, Chip, Col, Placed, object_chips},
    queue::ItemKind,
    reach,
    watched::{self, WatchedRead},
};
use crate::{UiState, rail::Mark, views::ledger::limits::clock};
use neil_core::Event;

/// The width of the side column (px; §4.2).
pub const SIDE_PX: u32 = 270;
/// Activity rows at least, in a compact pane (§4.4).
pub const ACTIVITY_ROWS_COMPACT: usize = 4;
/// Activity rows at least, in the main column.
pub const ACTIVITY_ROWS_MIN: usize = 3;
/// Rows of Changed at most in the main column (§7.3: "Changed" is the last block of main).
pub const CHANGED_ROWS_MAX: usize = 4;
/// The pane head's last word: where the session runs.
pub const RUNS_ON: &str = "runs on claude.ai";
/// The head of the side block with the ways to the place where it can be driven.
pub const TYPE_INTO_HEAD: &str = "To type into it";
/// Its line while attach is not offered yet (§7.3).
pub const ATTACH_LATER: &str = "Attach here is offered when it stops.";
/// Enterprise C2: attach is off for the login, the session has a checkout here: the route
/// that stays (`work on it here…` has no chord; it is found by name).
pub const ATTACH_OFF_TELEPORT: &str = "Attach here is not available for this login. To continue it on this machine: `,` then work on it here…";
/// The words of the page chip (§7.3).
pub const OPEN_WORDS: &str = "open on claude.ai";

// Measures (px) of the parts; those of `neil.css` and §4.2.
const LINE_H: f32 = 32.0;
const HEAD_H: f32 = 28.0;
const STRIP_H: f32 = 26.0;
const STATE_H: f32 = 52.0;
const ACTION_ROW_H: f32 = 36.0;
/// Padding of the main area, top and bottom.
const BODY_PAD: f32 = 28.0;
/// Everything of the pane but its body: the Line, the head, the strip, the state block, the
/// action row and the padding.
const FRAME_H: f32 = LINE_H + HEAD_H + STRIP_H + STATE_H + ACTION_ROW_H + BODY_PAD;
const BLOCK_CHROME: f32 = 38.0;
const FOOT_ROW: f32 = 22.0;
const ROW_H: f32 = 24.0;
const TALL_ROW_H: f32 = 30.0;
const ROW_GAP: f32 = 2.0;
const GAP: f32 = 12.0;
/// The room of a fact's value in the side (px): the column less the padding of the column
/// and of the block, the key (52) and the gap (`neil.css`: `.stage-side.watch`).
const FACT_VALUE_PX: f32 = SIDE_PX as f32 - 26.0 - 30.0 - 52.0 - 10.0;
const TYPE_INTO_H: f32 = 100.0;
const CHECKS_SUMMARY_H: f32 = BLOCK_CHROME + 30.0;

// ---------------------------------------------------------------------------------------
// The strip
// ---------------------------------------------------------------------------------------

pub use super::strip::{StripTone, StripVm, Watched};

fn relabel(chips: &[Chip], action: &str, label: &str) -> Option<Chip> {
    (chips.iter().find(|c| c.action == action)).map(|c| Chip {
        label: label.to_string(),
        primary: false,
        ..c.clone()
    })
}

/// The cloud and GitHub ages of the idle strip. An age that is unknown is left out; the
/// words never say `0s` for an unknown one.
fn ages_text(s: &Src, linked: bool) -> String {
    let as_of = s.st.source_as_of;
    let mut parts: Vec<String> = Vec::new();
    for (name, at, on) in [
        ("cloud", as_of.cloud, linked),
        ("github", as_of.github, true),
    ] {
        let a = at.map(|t| age::age_text(t, s.now)).unwrap_or_default();
        if on && !a.is_empty() {
            parts.push(format!("{name} {a} ago"));
        }
    }
    parts.push(format!("checks every {POLL_SECS}s"));
    parts.join(" · ")
}

/// The rows of the pane's own strip (§8.2 rows "idle, watched", "watch pane, this session
/// asks", "watch pane, quiet too long", "cloud not checked", "no link"). They are given to
/// the one strip machine ([`super::strip::vm`]), which puts them in the order of §8.2 with
/// the arrivals elsewhere. Several rows of the pane: ask, stuck (`own`), stale, idle; a
/// session with no link has no own row and no stale row, only its plain idle row.
fn watched_rows(s: &Src, read: &WatchedRead, chips: &[Chip], title: &str) -> Watched {
    let linked = s.view.cloud_session_id.is_some();
    let plain = |text: String, chips: Vec<Chip>| StripVm {
        text,
        chips,
        ..StripVm::default()
    };
    if !linked {
        let push = cloud_pane::last_push(s.src)
            .map(|t| age::age_text(t, s.now))
            .filter(|a| !a.is_empty());
        let mut text = "found on GitHub only · no claude.ai link".to_string();
        if let Some(a) = push {
            text.push_str(&format!(" · last push {a} ago"));
        }
        return Watched {
            idle: plain(text, vec![]),
            linked,
            ..Watched::default()
        };
    }
    let check = || {
        relabel(chips, act::CHECK_NOW.name, "check now")
            .into_iter()
            .collect::<Vec<_>>()
    };
    let own = if read.ask.is_some() {
        Some(StripVm {
            tone: StripTone::Ask,
            boxed: Some("ask"),
            mark: Some(Mark::Blocked),
            title: title.to_string(),
            name: title.to_string(),
            text: "answer on claude.ai".to_string(),
            chips: [
                relabel(chips, act::AWAY_OPEN.name, "open"),
                relabel(chips, act::SNOOZE.name, "snooze"),
            ]
            .into_iter()
            .flatten()
            .collect(),
            ..StripVm::default()
        })
    } else {
        stuck_text(s, read).map(|text| StripVm {
            tone: StripTone::Stuck,
            boxed: Some("stuck"),
            mark: Some(Mark::Stuck),
            title: title.to_string(),
            name: title.to_string(),
            text,
            chips: relabel(chips, act::OPEN_CLAUDE.name, OPEN_WORDS)
                .into_iter()
                .collect(),
            ..StripVm::default()
        })
    };
    let stale =
        s.st.source_as_of
            .cloud
            .filter(|t| s.now - t > STALE_SECS)
            .map(|t| {
                let age = age::age_text(t, s.now);
                let mut text = format!("cloud states are {age} old");
                if let Some(why) = s.st.source_why_cloud.as_deref().filter(|w| !w.is_empty()) {
                    text.push_str(&format!(" · {}", watched::cut(why, 60)));
                }
                StripVm {
                    tone: StripTone::Stale,
                    boxed: Some("stale"),
                    text,
                    chips: check(),
                    ..StripVm::default()
                }
            });
    Watched {
        own,
        stale,
        idle: plain(ages_text(s, linked), check()),
        linked,
    }
}

/// What the stuck strip says: `running, no event for 2h 10m`, `failed on claude.ai`,
/// `checks failed on its PR`. `None`: the session is not stuck.
fn stuck_text(s: &Src, read: &WatchedRead) -> Option<String> {
    let item = s.item.filter(|i| i.kind == ItemKind::Stuck);
    if read.failure.is_some() || s.view.facts.state == "cloud_failed" && item.is_some() {
        return Some("failed on claude.ai".to_string());
    }
    let i = item?;
    if i.derived {
        let silent = age::age_text(i.since, s.now);
        return Some(if silent.is_empty() {
            "running, no event for a long time".to_string()
        } else {
            format!("running, no event for {silent}")
        });
    }
    s.view
        .prs
        .iter()
        .any(|p| p.light == neil_core::Light::Red)
        .then(|| "checks failed on its PR".to_string())
}

// ---------------------------------------------------------------------------------------
// The state block
// ---------------------------------------------------------------------------------------

/// The colour of the state word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateTone {
    /// Working: green.
    Moving,
    /// Waiting for you: red.
    Asks,
    /// Failed: yellow.
    Warn,
    /// Idle, Done, Unknown: plain.
    Plain,
}

/// The state block (52 high): mark · the state word in 20 px · when it began and when the
/// last event came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateBlockVm {
    pub mark: Option<Mark>,
    /// `Working`, `Waiting for you`, `Idle`, `Failed`, `Done`, `Unknown state`.
    pub word: &'static str,
    pub tone: StateTone,
    /// `running for 41m · since Thu 15:39 · last event 38s ago`.
    pub info: String,
}

fn state_of(s: &Src, archived: bool) -> (&'static str, StateTone, &'static str) {
    if archived {
        return ("Done", StateTone::Plain, "done");
    }
    if s.view.cloud_session_id.is_none() {
        return ("Unknown state", StateTone::Plain, "");
    }
    match s.view.facts.state.as_str() {
        "cloud_busy" | "cloud_active" | "cloud_running" => {
            ("Working", StateTone::Moving, "running")
        }
        "cloud_waiting" => ("Waiting for you", StateTone::Asks, "waiting"),
        "cloud_idle" | "cloud_quiet" | "cloud_stale" => ("Idle", StateTone::Plain, "idle"),
        "cloud_failed" => ("Failed", StateTone::Warn, "failed"),
        "cloud_done" | "cloud_pr" => ("Done", StateTone::Plain, "done"),
        _ => ("Unknown state", StateTone::Plain, ""),
    }
}

pub(super) fn state_block(s: &Src, mark: Option<Mark>) -> StateBlockVm {
    let time = |t: i64| time_text(t, cloud_pane::offset(s.ctx));
    let events = s.src.detail.map(|d| d.events.as_slice());
    let archived =
        events.is_some_and(|e| activity::archived_on_cloud(s.view, e) != activity::Archived::No);
    let (word, tone, verb) = state_of(s, archived);
    let linked = s.view.cloud_session_id.is_some();
    let mut parts: Vec<String> = Vec::new();
    if linked {
        // Exact when a status event of the run says it; else a lower bound.
        let exact = events.and_then(|e| crate::inbox::cloud_state_since(e, &s.view.facts.state));
        let since = exact
            .or(s.item.map(|i| i.since))
            .filter(|t| *t > 0)
            .or(Some(s.view.last_change).filter(|t| *t > 0));
        let wait = since
            .map(|t| age::wait_text(t, s.now, exact.is_none()))
            .unwrap_or_default();
        match (verb, wait.is_empty()) {
            ("", _) => {}
            ("running" | "waiting" | "idle", false) => parts.push(format!("{verb} for {wait}")),
            (v, _) => parts.push(v.to_string()),
        }
        if let Some(t) = since {
            parts.push(format!("since {}", time(t)));
        }
        let last = events.and_then(|e| {
            (e.iter().rev())
                .find(|e| {
                    matches!(
                        e.kind.as_str(),
                        "session.cloud_status" | "session.cloud_activity"
                    )
                })
                .map(|e| e.ts.unix_timestamp())
        });
        if let Some(a) = last
            .map(|t| age::age_text(t, s.now))
            .filter(|a| !a.is_empty())
        {
            parts.push(format!("last event {a} ago"));
        }
    } else {
        parts.push("GitHub reports no state for it".to_string());
    }
    StateBlockVm {
        mark,
        word,
        tone,
        info: parts.join(" · "),
    }
}

// ---------------------------------------------------------------------------------------
// State today
// ---------------------------------------------------------------------------------------

/// The three states State today counts (§7.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Spent {
    Working,
    Waiting,
    Idle,
}

impl Spent {
    pub const ALL: [Spent; 3] = [Spent::Working, Spent::Waiting, Spent::Idle];

    /// The state of a status event. `None`: no row of State today (failed, unknown, …).
    pub fn of(state: &str) -> Option<Spent> {
        match state {
            "cloud_busy" | "cloud_active" | "cloud_running" => Some(Spent::Working),
            "cloud_waiting" => Some(Spent::Waiting),
            "cloud_idle" | "cloud_quiet" | "cloud_stale" | "cloud_done" | "cloud_pr" => {
                Some(Spent::Idle)
            }
            _ => None,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Spent::Working => "Working",
            Spent::Waiting => "Waiting for you",
            Spent::Idle => "Idle",
        }
    }

    fn at(self) -> usize {
        self as usize
    }
}

/// The time in each state, from Neil's own status events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spans {
    /// The start of the record: the start of the local day, or the first status event when
    /// that came later (unix seconds).
    pub since: i64,
    /// Seconds in [`Spent::ALL`] order.
    pub secs: [i64; 3],
}

impl Spans {
    pub fn total(&self) -> i64 {
        self.secs.iter().sum()
    }

    pub fn of(&self, s: Spent) -> i64 {
        self.secs[s.at()]
    }
}

/// The time the session was in each state today, as Neil's `session.cloud_status` events
/// say (module doc). A state lasts until the next event, the last one until `now`. `None`:
/// Neil has no status event for the session. `offset_s`: seconds east of UTC of the zone.
pub fn spans(events: &[Event], now: i64, offset_s: i32) -> Option<Spans> {
    let day = now - (now + i64::from(offset_s)).rem_euclid(86_400);
    let marks: Vec<(i64, Option<Spent>)> = (events.iter())
        .filter(|e| e.kind == "session.cloud_status")
        .filter_map(|e| {
            let st = e.data["state"].as_str()?;
            Some((e.ts.unix_timestamp(), Spent::of(st)))
        })
        .collect();
    let first = marks.first()?.0;
    let since = first.max(day);
    let mut secs = [0i64; 3];
    for (i, (at, kind)) in marks.iter().enumerate() {
        let to = marks.get(i + 1).map_or(now, |n| n.0).min(now);
        let from = (*at).max(since);
        if let (Some(k), true) = (kind, to > from) {
            secs[k.at()] += to - from;
        }
    }
    Some(Spans { since, secs })
}

/// A duration in the words of a row: `3h 12m`, `24m`, `under 1m`.
pub fn duration_text(secs: i64) -> String {
    match secs {
        i64::MIN..=59 => "under 1m".to_string(),
        60..=3599 => format!("{}m", secs / 60),
        _ => format!("{}h {}m", secs / 3600, secs % 3600 / 60),
    }
}

/// One part of the bar of State today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarPart {
    pub kind: Spent,
    /// Share of the bar, in thousandths.
    pub permille: u16,
}

/// One row of State today.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TodayRow {
    pub kind: Spent,
    pub word: &'static str,
    /// `3h 12m`.
    pub time: String,
}

/// The block State today (§7.1, §7.3): a bar and a row per state with time in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateTodayVm {
    /// `from Neil's record · since 06:00`.
    pub head: String,
    pub bar: Vec<BarPart>,
    pub rows: Vec<TodayRow>,
    /// The line that stands where the rows would be, when none has time.
    pub empty: Option<&'static str>,
}

/// The line of a record with no working, waiting or idle time.
pub const TODAY_EMPTY: &str = "Neil has no time in these states yet.";

/// State today for the events of one session. `None`: Neil has no status event for it.
pub fn state_today(events: &[Event], now: i64, offset_s: i32) -> Option<StateTodayVm> {
    let sp = spans(events, now, offset_s)?;
    let total = sp.total();
    let head = format!("from Neil's record · since {}", clock(sp.since, offset_s));
    if total <= 0 {
        return Some(StateTodayVm {
            head,
            bar: vec![],
            rows: vec![],
            empty: Some(TODAY_EMPTY),
        });
    }
    let mut bar = Vec::new();
    let mut rows = Vec::new();
    for k in Spent::ALL {
        let secs = sp.of(k);
        if secs <= 0 {
            continue;
        }
        bar.push(BarPart {
            kind: k,
            permille: (secs * 1000 / total).clamp(1, 1000) as u16,
        });
        rows.push(TodayRow {
            kind: k,
            word: k.word(),
            time: duration_text(secs),
        });
    }
    Some(StateTodayVm {
        head,
        bar,
        rows,
        empty: None,
    })
}

// ---------------------------------------------------------------------------------------
// To type into it
// ---------------------------------------------------------------------------------------

/// The block "To type into it" (§7.3): the page, attach when offered, else what is true.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeIntoVm {
    /// `Alt+Enter` and its words.
    pub open: Chip,
    /// `Shift+D`: only when attach is offered and the key acts.
    pub attach: Option<Chip>,
    /// [`ATTACH_LATER`], or [`cloud_pane::ATTACH_OFF`]; none when `attach` is there.
    pub note: Option<&'static str>,
}

fn type_into(s: &Src, chips: &[Chip]) -> Option<TypeIntoVm> {
    let open = relabel(chips, act::OPEN_CLAUDE.name, OPEN_WORDS)?;
    let attach = relabel(chips, act::ATTACH.name, "attach here…");
    let r = reach::reach(s.view, s.st.attach_unavailable.contains(&s.view.profile));
    let note = match (&attach, r.attach) {
        (Some(_), _) => None,
        (None, reach::Attach::WhenStopped) => Some(ATTACH_LATER),
        (None, reach::Attach::Off) if s.view.work_dir.is_some() && !s.view.archived => {
            Some(ATTACH_OFF_TELEPORT)
        }
        (None, reach::Attach::Off) => Some(cloud_pane::ATTACH_OFF),
        (None, reach::Attach::Offered) => None,
    };
    Some(TypeIntoVm { open, attach, note })
}

// ---------------------------------------------------------------------------------------
// The layout
// ---------------------------------------------------------------------------------------

/// What [`layout`] makes for the pane.
pub struct Layout {
    pub strip: Watched,
    pub state: StateBlockVm,
    pub blocks: Vec<Placed>,
}

/// The order of the action row. Out of it stay: the open of the ask (`Enter`, in the strip
/// and the card), a facts page key without a second page, and attach where the side has it.
const ROW_ORDER: [&str; 15] = [
    "open_claude",
    "start_session_on",
    "check_now",
    "next_item",
    "snooze",
    "pin",
    "mute",
    "archive",
    "note",
    "why",
    "facts_prev",
    "facts_next",
    "attach",
    "related_beside",
    "away_open",
];

/// The chips of the action row of the watch pane in the spec's order (§7.3): `Alt+Enter`,
/// `r`, `Down`, the three queue keys, `a`. `Enter` (the ask's open) is in the strip and
/// the card, so the row has its own `Alt+Enter` only. (The facts page keys are dropped by
/// the caller, which knows the page.)
pub fn order_row(chips: &mut Vec<Chip>, side: bool) {
    chips.retain(|c| {
        c.action != act::AWAY_OPEN.name
            // The side column has the chip of attach (or the card has); only a compact pane
            // keeps it in the row.
            && (!side || c.action != act::ATTACH.name)
    });
    let pos = |c: &Chip| {
        (ROW_ORDER.iter())
            .position(|n| *n == c.action)
            .unwrap_or(ROW_ORDER.len())
    };
    neil_core::sort::by_key(&mut *chips, pos);
    for c in chips.iter_mut().filter(|c| c.action == "start_session_on") {
        c.label = cloud_pane::START_PR_LABEL.into();
    }
    // The spec writes the arrows as words (`Shift+Right`).
    for c in chips.iter_mut() {
        c.cap = c.cap.replace('→', "Right").replace('←', "Left");
    }
    for c in chips.iter_mut() {
        c.primary = false;
    }
    if let Some(first) = chips.first_mut() {
        first.primary = true;
    }
}

/// The facts of the side: what no other part of the pane says.
///
/// A value is wrapped at words into the room the side leaves it ([`FACT_VALUE_PX`]), two
/// lines at most with " …" at the cut; the lines are joined by `\n`.
fn side_facts(rows: Vec<(String, String)>) -> Vec<(String, String)> {
    rows.into_iter()
        .filter(|r| {
            matches!(
                r.0.as_str(),
                "Branch" | "PR" | "Diff" | "Origin" | "Last push"
            )
        })
        .map(|(k, v)| {
            if k == "Diff" {
                return (k, v);
            }
            let lines = match super::pane::wrap(&v, FACT_VALUE_PX, 12.0, Some(2)).0 {
                l if l
                    .iter()
                    .all(|x| super::pane::text_px(x, 12.0) <= FACT_VALUE_PX) =>
                {
                    l
                }
                // One word wider than the room: cut it.
                _ => vec![super::pane::cut_line(&v, FACT_VALUE_PX, 12.0)],
            };
            (k, lines.join("\n"))
        })
        .collect()
}

fn blocks_height(b: &Block) -> f32 {
    match b {
        Block::Checks(c) => BLOCK_CHROME + c.rows.len() as f32 * (TALL_ROW_H + ROW_GAP) + 4.0,
        Block::Facts { rows, note, .. } => {
            let lines: usize = rows.iter().map(|r| r.1.split('\n').count()).sum();
            BLOCK_CHROME
                + 14.0 * lines as f32
                + 12.0 * rows.len() as f32
                + if note.is_some() { 40.0 } else { 0.0 }
        }
        Block::StateToday(t) => {
            BLOCK_CHROME
                + if t.empty.is_some() {
                    24.0
                } else {
                    22.0 + 26.0 * t.rows.len() as f32
                }
        }
        Block::TypeInto(_) => TYPE_INTO_H,
        _ => 120.0,
    }
}

/// How soon a block of the side yields (§4.4: later blocks yield first). The ways to the
/// page (the card, "To type into it") never yield; State today goes first, then Facts, then
/// Checks.
fn yield_rank(b: &Block) -> Option<u8> {
    match b {
        Block::StateToday(_) => Some(0),
        Block::Facts { .. } => Some(1),
        Block::Checks(_) => Some(2),
        _ => None,
    }
}

fn side_height(b: &Block) -> f32 {
    match b {
        Block::Away(_) | Block::NoLink(_) | Block::Stuck(_) => cloud_pane::card_height(Some(b)),
        other => blocks_height(other),
    }
}

/// The part of the side column that fits `avail` px: blocks keep their order; while they do
/// not fit, the block with the lowest [`yield_rank`] is left out.
fn fit_side(mut blocks: Vec<Block>, avail: f32) -> Vec<Block> {
    let total = |v: &[Block]| v.iter().map(|b| side_height(b) + GAP).sum::<f32>();
    while total(&blocks) > avail {
        let Some(i) = (blocks.iter().enumerate())
            .filter_map(|(i, b)| yield_rank(b).map(|r| (r, i)))
            .min()
            .map(|(_, i)| i)
        else {
            break;
        };
        blocks.remove(i);
    }
    blocks
}

/// The paragraph height of What it did in the main column (px).
fn recap_height(v: &cloud_pane::SaidVm, col: f32) -> f32 {
    cloud_pane::said_height(&v.paras, col)
}

/// The parts of the watch pane for the session of `s` (module doc).
pub fn layout(s: &Src, mark: Option<Mark>, title: &str) -> Layout {
    let time = |t: i64| time_text(t, cloud_pane::offset(s.ctx));
    let room = s.room;
    let compact = room.right.is_none();
    let read = watched::watched_read(&s.view.facts.state, s.src);
    let linked = s.view.cloud_session_id.is_some();
    let as_of = s.st.source_as_of;
    let scope = super::pane_scope(s.st, s.pane, s.ctx);
    let chips = object_chips(s.st, s.pane, scope, s.ctx);

    // §8.2: a strip chip resolves to an enabled command in the scope that has the
    // keyboard. With the pane locked, or a confirm, a field or a layer over it, the keys
    // of the object do not act, so the strip draws none of them.
    let keys_here = super::scope(s.st, s.ctx) == scope;
    let strip = watched_rows(s, &read, if keys_here { &chips } else { &[] }, title);
    let state = state_block(s, mark);

    let rows = activity::session_rows(s.st, s.view, s.src);
    let checks = s.src.detail.and_then(|d| checks_vm(d, as_of, s.now));
    let avail = (room.height - FRAME_H).max(0.0);

    let mut out: Vec<Placed> = Vec::new();
    let mut put = |col: Col, b: Block| out.push(Placed { col, block: b });

    if compact {
        // §4.4: state block · Activity (at least 4 rows) · Checks as one summary row.
        let checks_h = checks.as_ref().map_or(0.0, |_| CHECKS_SUMMARY_H + GAP);
        let per = per_rows(avail - checks_h, 0.0, ACTIVITY_ROWS_COMPACT);
        put(Col::Main, cloud_pane::activity_block(s, &rows, per, false));
        if let Some(c) = checks.as_ref() {
            let mut b = cloud_pane::checks_block(c, &time);
            if let Block::Checks(cb) = &mut b {
                cb.rows.clear();
            }
            put(Col::Main, b);
        }
        return Layout {
            strip,
            state,
            blocks: out,
        };
    }

    // Main: What it did · Activity · Changed.
    let col1 = room.width - SIDE_PX as f32;
    let recap = if linked {
        read.recap
            .as_ref()
            .map(|r| cloud_pane::said_recap(r, &time))
    } else {
        cloud_pane::said_github(s, &time)
    };
    let recap_h = recap.as_ref().map_or(0.0, |v| recap_height(v, col1) + GAP);
    let changed = changed_block(s);
    let changed_h = changed.as_ref().map_or(0.0, |b| match b {
        Block::Changed { rows, row_px, .. } => {
            BLOCK_CHROME + rows.len() as f32 * (*row_px as f32 + ROW_GAP) + GAP
        }
        _ => 0.0,
    });
    let per = per_rows(avail, recap_h + changed_h, ACTIVITY_ROWS_MIN);
    if let Some(r) = recap {
        put(Col::Main, Block::Said(r));
    }
    put(Col::Main, cloud_pane::activity_block(s, &rows, per, true));
    if let Some(c) = changed {
        put(Col::Main, c);
    }

    // Side (270): the card of an ask, Checks · Facts · State today · To type into it.
    let card = cloud_pane::card(s, &read, &time);
    let facts_rows = {
        let all = cloud_pane::fact_rows(s, checks.as_ref());
        side_facts(all)
    };
    let facts = cloud_pane::facts_block(s, facts_rows, cloud_pane::FACTS_ROWS_WATCHED);
    let today = s
        .src
        .detail
        .and_then(|d| state_today(&d.events, s.now, cloud_pane::offset(s.ctx)));
    let asks = matches!(card, Some(Block::Away(_)));
    let mut side: Vec<Block> = Vec::new();
    side.extend(card);
    side.extend(checks.as_ref().map(|c| cloud_pane::checks_block(c, &time)));
    side.extend(facts);
    side.extend(today.map(Block::StateToday));
    if linked && !asks {
        side.extend(type_into(s, &chips).map(Block::TypeInto));
    }
    // Set aside (§7.4) stays on any pane while items are opened.
    let aside = cloud_pane::set_aside(s.st, s.ctx, s.now);
    let aside_h = aside.as_ref().map_or(0.0, |_| 120.0);
    for b in fit_side(side, (avail - aside_h - GAP).max(0.0)) {
        put(Col::Right, b);
    }
    if let Some(a) = aside {
        put(Col::Right, a);
    }
    Layout {
        strip,
        state,
        blocks: out,
    }
}

/// Rows of Activity that the room leaves under `above` px of other blocks; at least `min`.
fn per_rows(avail: f32, above: f32, min: usize) -> usize {
    let rows = ((avail - above - BLOCK_CHROME - FOOT_ROW - 6.0) / ROW_H).floor();
    (rows.max(0.0) as usize).max(min)
}

/// Changed in the main column (§7.3): up to [`CHANGED_ROWS_MAX`] files at the height of a
/// list row. `None`: no file is loaded.
fn changed_block(s: &Src) -> Option<Block> {
    let l = s.src.lists?;
    if l.files.is_empty() {
        return None;
    }
    let total = l.files_total.unwrap_or(l.files.len() as u32);
    let (add, del) = l.add_del.unwrap_or_else(|| {
        (
            l.files.iter().map(|f| f.1).sum(),
            l.files.iter().map(|f| f.2).sum(),
        )
    });
    let n = l.files.len().min(CHANGED_ROWS_MAX);
    Some(Block::Changed {
        rows: l.files.iter().take(n).cloned().collect(),
        total,
        add,
        del,
        load: l.load.clone(),
        beside_recap: false,
        head: reach::changed_head(s.st.source_as_of, s.now, n, total as usize),
        row_px: ROW_H as u32,
        fills: false,
    })
}

/// Whether the pane of `st` is a watch pane: a watched session on a Focus stage.
pub fn applies(st: &UiState, p: &Pane, v: Option<&neil_board::SessionView>) -> bool {
    st.stage_vm.kind == super::StageKind::Focus && cloud_pane::applies(st, v, &p.object)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KeyChord;
    use crate::stage::{
        cloud_pane::fixture::{NOW, REASON, Row, World, cfg, ev, row_world},
        pane::{ChipRole, PaneVm},
        queue,
    };
    use neil_core::Light;

    fn focus(w: &mut World) {
        w.focus();
    }

    /// The session works: running since 41 minutes, the last event 38 s ago.
    fn running(w: &mut World) {
        w.detail.events.push(ev(
            6,
            "session.cloud_status",
            NOW - 2460,
            serde_json::json!({"state": "cloud_busy", "detail": ""}),
        ));
        w.detail.events.push(ev(
            7,
            "session.cloud_activity",
            NOW - 38,
            serde_json::json!({"commits": 3, "branch": "claude/rotate-auth-tokens"}),
        ));
        let v = &mut w.views[0];
        v.facts.state = "cloud_busy".into();
        v.facts.light = Light::Green;
        v.last_change = NOW - 2460;
        queue::refresh(&mut w.st, &w.views, NOW);
    }

    fn col(vm: &PaneVm, c: Col) -> Vec<&'static str> {
        (vm.blocks.iter().filter(|b| b.col == c))
            .map(|b| match &b.block {
                Block::Said(s) => s.title,
                Block::Activity(_) => "activity",
                Block::Changed { .. } => "changed",
                Block::Checks(_) => "checks",
                Block::Facts { .. } => "facts",
                Block::StateToday(_) => "state today",
                Block::TypeInto(_) => "type into",
                Block::Away(_) => "away",
                Block::Stuck(_) => "stuck",
                Block::NoLink(_) => "no link",
                Block::Aside(_) => "aside",
                _ => "other",
            })
            .collect()
    }

    fn strip_of(vm: &PaneVm) -> &StripVm {
        vm.strip.as_ref().expect("the strip")
    }

    fn strip_caps(vm: &PaneVm) -> Vec<String> {
        strip_of(vm).chips.iter().map(|c| c.cap.clone()).collect()
    }

    /// A Focus stage on a watched session is the watch pane: strip, state block, no card
    /// of Triage; a Triage stage on the same session is not.
    #[test]
    fn a_focus_stage_shows_the_watch_pane_and_a_triage_stage_does_not() {
        let mut w = World::ask();
        let triage = w.vm_at(1440.0, 900.0);
        assert!(triage.strip.is_none() && triage.state.is_none());
        focus(&mut w);
        for (width, h) in [(1440.0, 900.0), (1024.0, 768.0), (760.0, 800.0)] {
            let vm = w.vm_at(width, h);
            assert!(vm.strip.is_some() && vm.state.is_some(), "{width}");
            assert_eq!(vm.head.position, "1", "the pane number, not `1 of 8`");
            assert!(vm.head.because.is_empty() && vm.head.boxed.is_none());
            assert!(vm.head.cloud);
            assert_eq!(vm.head.runs_on, RUNS_ON);
            assert_eq!(vm.compact, width < 900.0, "{width}");
            assert_eq!(vm.right_px, if width < 900.0 { 0 } else { SIDE_PX });
        }
    }

    /// §4.4, Watch pane, compact: state block · Activity (at least 4 rows) · Checks as one
    /// summary row; at every height and every width under 900 (zoom 200 % of 1440 is 720 x
    /// 450). The state block is the pane's own (52 px), never cut, and the rows are whole.
    #[test]
    fn the_watch_pane_compact_keeps_state_activity_and_one_checks_row_at_every_height() {
        let mut w = World::ask();
        focus(&mut w);
        for h in [900.0, 700.0, 560.0, 450.0, 380.0, 300.0] {
            for width in [380.0, 600.0, 720.0, 760.0, 899.0] {
                let vm = w.vm_at(width, h);
                assert!(vm.compact && vm.state.is_some(), "{width} x {h}");
                assert_eq!(col(&vm, Col::Main), ["activity", "checks"], "{width} x {h}");
                let rows = vm.blocks.iter().find_map(|b| match &b.block {
                    Block::Activity(a) => Some(a.rows.len()),
                    _ => None,
                });
                assert!(
                    rows >= Some(ACTIVITY_ROWS_COMPACT),
                    "{width} x {h}: {rows:?}"
                );
                let checks = vm.blocks.iter().find_map(|b| match &b.block {
                    Block::Checks(c) => Some((c.rows.len(), c.summary.clone())),
                    _ => None,
                });
                assert_eq!(checks, Some((0, "5 passed".to_string())), "{width} x {h}");
                // Activity says what is below it, and `PgDn` pages it, when rows do not fit.
                assert!(vm.behind.is_empty(), "{width} x {h}: {:?}", vm.behind);
            }
        }
    }

    /// §7.3 wide: main What it did · Activity · Changed; side Checks · Facts · State today ·
    /// To type into it. Compact: Activity (at least 4 rows) and one Checks summary row.
    #[test]
    fn the_parts_are_in_the_order_of_the_spec_at_each_width() {
        let mut w = World::ask();
        running(&mut w);
        focus(&mut w);
        let vm = w.vm_at(1440.0, 900.0);
        assert_eq!(
            col(&vm, Col::Main),
            ["What it did", "activity", "changed"],
            "no last message, no commits in the watch pane"
        );
        assert_eq!(
            col(&vm, Col::Right),
            ["checks", "facts", "state today", "type into"]
        );
        // Facts: what no other part says; the checks, state and last event are elsewhere.
        let rows: Vec<&str> = vm
            .blocks
            .iter()
            .find_map(|b| match &b.block {
                Block::Facts { rows, .. } => Some(rows.iter().map(|r| r.0.as_str()).collect()),
                _ => None,
            })
            .unwrap();
        assert_eq!(rows, ["Branch", "PR", "Diff", "Origin"]);
        // No `[` `]` on one page.
        assert!(
            vm.actions
                .chips
                .iter()
                .all(|c| !matches!(c.action, "facts_prev" | "facts_next"))
        );
        let c = w.vm_at(760.0, 800.0);
        assert_eq!(col(&c, Col::Main), ["activity", "checks"]);
        let rows = c.blocks.iter().find_map(|b| match &b.block {
            Block::Activity(a) => Some(a.rows.len()),
            _ => None,
        });
        assert!(rows >= Some(ACTIVITY_ROWS_COMPACT), "{rows:?}");
        let summary = c.blocks.iter().find_map(|b| match &b.block {
            Block::Checks(c) => Some((c.rows.len(), c.summary.clone())),
            _ => None,
        });
        assert_eq!(summary, Some((0, "5 passed".to_string())));
    }

    /// The state block and the idle strip (§7.3, §8.2): words and ages from the one clock.
    #[test]
    fn a_working_session_has_its_state_block_and_the_idle_strip() {
        let mut w = World::ask();
        running(&mut w);
        focus(&mut w);
        let vm = w.vm_at(1440.0, 900.0);
        let st = vm.state.as_ref().unwrap();
        assert_eq!((st.word, st.tone), ("Working", StateTone::Moving));
        let zone = cfg().notify.quiet.utc_offset_minutes.unwrap_or(0) * 60;
        let since = time_text(NOW - 2460, zone);
        assert_eq!(
            st.info,
            format!("running for 41m · since {since} · last event 38s ago")
        );
        let s = strip_of(&vm);
        assert_eq!((s.tone, s.boxed), (StripTone::Plain, None));
        assert_eq!(s.text, "cloud 12s ago · github 41s ago · checks every 60s");
        assert_eq!(strip_caps(&vm), ["r"]);
        assert_eq!(s.chips[0].label, "check now");
        assert_eq!(s.label(), format!("status: {}", s.text));
        // The row has `Alt+Enter` first, then `r`, `Down`, the queue keys, `a`.
        let caps: Vec<&str> = vm.actions.chips.iter().map(|c| c.cap.as_str()).collect();
        assert_eq!(
            &caps[..7],
            [
                "Alt+Enter",
                "r",
                "Down",
                "Shift+Down",
                "Shift+Up",
                "Shift+Right",
                "a"
            ],
            "{caps:?}"
        );
        assert!(!caps.contains(&"Enter"));
        // No time is `0s` when it is unknown.
        w.st.source_as_of.github = None;
        let text = w.vm_at(1440.0, 900.0).strip.unwrap().text;
        assert_eq!(text, "cloud 12s ago · checks every 60s");
    }

    /// §8.2 "watch pane, this session asks": boxed `ask`, the title, `answer on claude.ai`,
    /// `Enter open` and `Shift+Down snooze`; the away card is the first block of the side.
    #[test]
    fn an_ask_has_the_red_strip_and_the_away_card_over_the_side() {
        let mut w = World::ask();
        focus(&mut w);
        for (width, h) in [(1440.0, 900.0), (1024.0, 768.0), (760.0, 800.0)] {
            let vm = w.vm_at(width, h);
            let s = strip_of(&vm);
            assert_eq!((s.tone, s.boxed), (StripTone::Ask, Some("ask")), "{width}");
            assert_eq!(
                (s.title.as_str(), s.text.as_str()),
                ("Rotate auth tokens", "answer on claude.ai")
            );
            assert_eq!(strip_caps(&vm), ["Enter", "Shift+Down"]);
            let words: Vec<&str> = s.chips.iter().map(|c| c.label.as_str()).collect();
            assert_eq!(words, ["open", "snooze"]);
            assert_eq!(vm.state.as_ref().unwrap().word, "Waiting for you");
            if width >= 900.0 {
                assert_eq!(col(&vm, Col::Right)[0], "away", "{width}");
                assert!(!col(&vm, Col::Right).contains(&"type into"));
            }
        }
    }

    /// §8.2 "watch pane, quiet too long": boxed `stuck`, the title, the words and
    /// `Alt+Enter`.
    #[test]
    fn a_quiet_session_has_the_yellow_strip_with_alt_enter() {
        let mut w = row_world(Row::Silent);
        focus(&mut w);
        let i =
            w.st.stage
                .queue
                .items
                .iter()
                .find(|i| i.key.id == "auth")
                .unwrap();
        let silent = age::age_text(i.since, NOW);
        let vm = w.vm_at(1440.0, 900.0);
        let s = strip_of(&vm);
        assert_eq!((s.tone, s.boxed), (StripTone::Stuck, Some("stuck")));
        assert_eq!(s.text, format!("running, no event for {silent}"));
        assert_eq!(strip_caps(&vm), ["Alt+Enter"]);
        assert_eq!(s.chips[0].label, OPEN_WORDS);
        // A failed session says so.
        let w2 = row_world(Row::Failed);
        let mut w2 = w2;
        focus(&mut w2);
        let vm = w2.vm_at(1440.0, 900.0);
        assert_eq!(strip_of(&vm).text, "failed on claude.ai");
        assert_eq!(vm.state.as_ref().unwrap().word, "Failed");
        assert!(w2.detail.events.iter().any(|e| e.data["detail"] == REASON));
    }

    /// §8.2 "cloud not checked": `stale  cloud states are 6m old · {reason}` and `r`; the
    /// head has no second note of it.
    #[test]
    fn a_stale_cloud_has_the_yellow_strip_and_the_reason() {
        let mut w = World::ask();
        running(&mut w);
        focus(&mut w);
        w.st.source_as_of.cloud = Some(NOW - 360);
        let vm = w.vm_at(1440.0, 900.0);
        let s = strip_of(&vm);
        assert_eq!((s.tone, s.boxed), (StripTone::Stale, Some("stale")));
        assert_eq!(s.text, "cloud states are 6m old");
        assert!(vm.head.notes.iter().all(|n| !n.starts_with("cloud state ")));
        w.st.source_why_cloud = Some("not signed in".into());
        let s = w.vm_at(1440.0, 900.0).strip.unwrap();
        assert_eq!(s.text, "cloud states are 6m old · not signed in");
        assert_eq!(
            s.chips.iter().map(|c| c.cap.as_str()).collect::<Vec<_>>(),
            ["r"]
        );
    }

    /// §8.2 "no link": plain, no key; the strip names the last push. No page, no side
    /// block that types.
    #[test]
    fn a_session_with_no_link_has_the_plain_strip_and_no_page_key() {
        let mut w = World::ask();
        w.views[0].cloud_session_id = None;
        w.views[0].facts.state = "cloud_quiet".into();
        w.views[0].facts.light = Light::Blue;
        queue::refresh(&mut w.st, &w.views, NOW);
        focus(&mut w);
        let vm = w.vm_at(1440.0, 900.0);
        let s = strip_of(&vm);
        assert_eq!(s.tone, StripTone::Plain);
        assert!(
            s.text
                .starts_with("found on GitHub only · no claude.ai link"),
            "{}",
            s.text
        );
        assert!(s.chips.is_empty());
        assert_eq!(vm.state.as_ref().unwrap().word, "Unknown state");
        assert!(!col(&vm, Col::Right).contains(&"type into"));
        let caps: Vec<&str> = vm.actions.chips.iter().map(|c| c.cap.as_str()).collect();
        for no in ["Enter", "Alt+Enter", "Shift+D"] {
            assert!(!caps.contains(&no), "{no} in {caps:?}");
        }
        // Its pull request in a pane beside is the one way on from here.
        assert!(caps.contains(&"Shift+O"), "{caps:?}");
    }

    /// A new ask of another session that the pane does not show.
    fn arrival(kind: ItemKind, id: &str, title: &str, waits: i64) -> queue::QueueItem {
        queue::QueueItem {
            key: queue::ItemKey::new(kind, id),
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

    fn arrive(w: &mut World, items: Vec<queue::QueueItem>) {
        let q = std::sync::Arc::make_mut(&mut w.st.stage.queue);
        // The fixture has an ask of a second session ("dark"): the test names its own.
        q.items.retain(|i| i.key.id == "auth");
        q.items.extend(items);
        let n = |q: &queue::Queue, k| q.items.iter().filter(|i| i.kind == k).count();
        q.counts.asks = n(q, ItemKind::Ask);
        q.counts.stuck = n(q, ItemKind::Stuck);
        q.counts.neil = n(q, ItemKind::Neil);
        crate::stage::strip::sync(&mut w.st, 0);
    }

    /// §8.2: one machine for both panes. An arrival elsewhere takes the strip of the watch
    /// pane as it takes the hosted one's: boxed kind, title, age, `+n more`, and the two
    /// chords as chips (the watch pane has the keys with Neil, never a terminal).
    #[test]
    fn an_arrival_elsewhere_takes_the_watch_pane_strip() {
        let mut w = World::ask();
        running(&mut w);
        focus(&mut w);
        arrive(
            &mut w,
            vec![
                arrival(ItemKind::Ask, "other", "Pick the region", 240),
                arrival(ItemKind::Stuck, "late", "Fix the flaky test", 120),
            ],
        );
        let vm = w.vm_at(1440.0, 900.0);
        let s = strip_of(&vm);
        assert_eq!((s.tone, s.boxed), (StripTone::Ask, Some("ask")));
        assert_eq!(s.title, "Pick the region");
        assert!(
            s.text.contains("acme/api") && s.text.contains("+1 more"),
            "{}",
            s.text
        );
        let caps: Vec<String> = s
            .chips
            .iter()
            .map(|c| format!("{} {}", c.cap, c.label))
            .collect();
        assert_eq!(caps, ["Ctrl+Shift+L look", "Ctrl+Shift+N not now"]);
        assert_eq!(s.label(), "New ask: Pick the region, acme/api");
        assert_eq!(s.role(), "alert");
        // The pane's own state stays in the state block.
        assert_eq!(vm.state.as_ref().unwrap().word, "Working");
        // It never carries a question or an option (I10).
        for t in s.texts() {
            assert!(!t.contains('?'), "{t}");
        }
    }

    /// The arrival goes ahead of the pane's own ask in the order of §8.2 (new ask first);
    /// the own row comes back when nothing else is named, and is the same ask row.
    #[test]
    fn the_own_ask_row_waits_behind_the_arrivals_and_returns() {
        let mut w = World::ask();
        focus(&mut w);
        assert_eq!(
            strip_of(&w.vm_at(1440.0, 900.0)).text,
            "answer on claude.ai"
        );
        arrive(
            &mut w,
            vec![arrival(ItemKind::Neil, "n", "Sign in again", 30)],
        );
        let vm = w.vm_at(1440.0, 900.0);
        let s = strip_of(&vm);
        assert_eq!((s.boxed, s.title.as_str()), (Some("Neil"), "Sign in again"));
        // Not now: put off; the pane's own ask is the strip again, with its own keys.
        let mut st = std::mem::take(&mut w.st);
        assert!(crate::stage::strip::key(&mut st, &act::NOT_NOW, 0));
        w.st = st;
        let vm = w.vm_at(1440.0, 900.0);
        let s = strip_of(&vm);
        assert_eq!(
            (s.boxed, s.text.as_str()),
            (Some("ask"), "answer on claude.ai")
        );
        assert_eq!(strip_caps(&vm), ["Enter", "Shift+Down"]);
    }

    /// §8.2 order "stale, put off, ... idle": put off beats the idle ages, stale beats put
    /// off; the quiet arrivals of the Line end the idle strip on the right.
    #[test]
    fn put_off_and_stale_take_the_idle_place_in_the_order_of_the_spec() {
        let mut w = World::ask();
        running(&mut w);
        focus(&mut w);
        arrive(
            &mut w,
            vec![arrival(ItemKind::Ask, "other", "Pick the region", 240)],
        );
        let mut st = std::mem::take(&mut w.st);
        assert!(crate::stage::strip::key(&mut st, &act::NOT_NOW, 0));
        w.st = st;
        let s = strip_of(&w.vm_at(1440.0, 900.0)).clone();
        assert_eq!(s.tone, StripTone::Plain);
        assert_eq!(s.text, "1 put off · oldest: [ask] Pick the region · 4m");
        let caps: Vec<&str> = s.chips.iter().map(|c| c.cap.as_str()).collect();
        assert_eq!(caps, ["Ctrl+Shift+L", "Ctrl+Shift+N"]);
        w.st.source_as_of.cloud = Some(NOW - 360);
        let s = strip_of(&w.vm_at(1440.0, 900.0)).clone();
        assert_eq!((s.tone, s.boxed), (StripTone::Stale, Some("stale")));
        assert_eq!(s.text, "cloud states are 6m old");
    }

    /// The idle watched strip ends with the quiet arrivals, as the hosted one (§8.2).
    #[test]
    fn the_idle_watched_strip_says_what_the_quiet_arrivals_added() {
        let mut w = World::ask();
        running(&mut w);
        focus(&mut w);
        arrive(&mut w, vec![]);
        let right = strip_of(&w.vm_at(1440.0, 900.0)).right.clone();
        assert!(right.starts_with("nothing new since "), "{right}");
        std::sync::Arc::make_mut(&mut w.st.stage.queue).all.prs += 1;
        let right = strip_of(&w.vm_at(1440.0, 900.0)).right.clone();
        assert!(right.contains("+1 PR"), "{right}");
    }

    /// A pane with no keys at Neil (a confirm over it) draws no chip of the pane; the
    /// words stay. The own rows too (§8.2: a chip resolves in the scope with the keyboard).
    #[test]
    fn a_pane_without_the_keyboard_draws_no_own_chip() {
        let mut w = World::ask();
        focus(&mut w);
        w.st.stage_vm.panes[0].input.locked = Some(Default::default());
        let vm = w.vm_at(1440.0, 900.0);
        let s = strip_of(&vm);
        assert_eq!(s.text, "answer on claude.ai");
        assert!(
            s.chips
                .iter()
                .all(|c| c.cap != "Enter" && c.cap != "Shift+Down"),
            "{:?}",
            strip_caps(&vm)
        );
    }

    /// "To type into it" (§7.3): `Alt+Enter` open on claude.ai; `Shift+D` when offered; else
    /// "Attach here is offered when it stops."
    #[test]
    fn to_type_into_it_offers_the_page_and_attach_only_when_it_acts() {
        let into = |vm: &PaneVm| {
            vm.blocks.iter().find_map(|b| match &b.block {
                Block::TypeInto(t) => Some(t.clone()),
                _ => None,
            })
        };
        let mut w = World::ask();
        running(&mut w);
        focus(&mut w);
        // Neil's own process for it has not ended: attach comes when it stops.
        w.views[0].facts.status = "running".into();
        let t = into(&w.vm_at(1440.0, 900.0)).expect("the block");
        assert_eq!(
            (t.open.cap.as_str(), t.open.label.as_str()),
            ("Alt+Enter", OPEN_WORDS)
        );
        assert_eq!((t.attach.as_ref(), t.note), (None, Some(ATTACH_LATER)));
        // Offered: the chip, no note.
        w.views[0].facts.status = "exited".into();
        let t = into(&w.vm_at(1440.0, 900.0)).expect("the block");
        assert_eq!(t.attach.as_ref().map(|c| c.cap.as_str()), Some("Shift+D"));
        assert_eq!(t.note, None);
        // The login is marked unavailable: one dim line.
        w.st.attach_unavailable = vec!["default".to_string()].into_iter().collect();
        let t = into(&w.vm_at(1440.0, 900.0)).expect("the block");
        assert_eq!(
            (t.attach.as_ref(), t.note),
            (None, Some(cloud_pane::ATTACH_OFF))
        );
    }

    /// Every key the pane draws acts through the reducer: the strip, the action row and the
    /// side block; none is a send route or a key of §7.5.
    #[test]
    fn every_drawn_key_acts_and_none_is_forbidden() {
        for (what, mut w) in [
            ("ask", World::ask()),
            ("running", {
                let mut w = World::ask();
                running(&mut w);
                w
            }),
            ("stuck", row_world(Row::Silent)),
            ("failed", row_world(Row::Failed)),
            ("checks", row_world(Row::ChecksFailed)),
            ("unknown", row_world(Row::Unknown)),
        ] {
            focus(&mut w);
            for (width, h) in [(1440.0, 900.0), (760.0, 800.0)] {
                let vm = w.vm_at(width, h);
                let mut chips: Vec<Chip> = vm.actions.chips.clone();
                chips.extend(strip_of(&vm).chips.clone());
                for b in &vm.blocks {
                    match &b.block {
                        Block::TypeInto(t) => {
                            chips.push(t.open.clone());
                            chips.extend(t.attach.clone());
                        }
                        Block::Away(a) => {
                            chips.push(a.open.clone());
                            chips.extend(a.attach.clone());
                        }
                        Block::Stuck(c) => chips.extend(c.buttons.iter().map(|b| b.chip.clone())),
                        Block::NoLink(c) => chips.extend(c.pr.clone()),
                        _ => {}
                    }
                }
                assert!(!chips.is_empty(), "{what}");
                for c in &chips {
                    assert!(!c.inert, "{what}: {} is dim", c.cap);
                    assert!(
                        !matches!(
                            c.action,
                            "answer_select"
                                | "answer_enter"
                                | "reply"
                                | "follow_up"
                                | "terminal_view"
                                | "type_in_it"
                                | "terminate"
                                | "browser_check"
                        ),
                        "{what}: {}",
                        c.action
                    );
                    if c.role != ChipRole::Act {
                        continue;
                    }
                    let chord: &KeyChord = c.chords.first().expect("a chord");
                    // A fresh world per key: a key may change what the next one means.
                    let mut fresh = rebuild(what);
                    focus(&mut fresh);
                    let _ = fresh.vm_at(width, h);
                    assert!(
                        fresh.acts(chord),
                        "{what} at {width}: a dead key {} ({})",
                        c.cap,
                        c.label
                    );
                }
            }
        }
    }

    fn rebuild(what: &str) -> World {
        match what {
            "running" => {
                let mut w = World::ask();
                running(&mut w);
                w
            }
            "stuck" => row_world(Row::Silent),
            "failed" => row_world(Row::Failed),
            "checks" => row_world(Row::ChecksFailed),
            "unknown" => row_world(Row::Unknown),
            _ => World::ask(),
        }
    }

    // --- State today -----------------------------------------------------------------------

    fn status(at: i64, state: &str) -> Event {
        ev(
            1,
            "session.cloud_status",
            at,
            serde_json::json!({"state": state}),
        )
    }

    /// The day starts at 06:00 of the zone; the record is Neil's: each state lasts to the
    /// next event, the last one to now.
    #[test]
    fn state_today_counts_the_time_between_neils_own_status_events() {
        let day = NOW - NOW.rem_euclid(86_400);
        let now = day + 12 * 3600;
        let events = [
            status(day + 6 * 3600, "cloud_busy"),
            status(day + 9 * 3600 + 12 * 60, "cloud_waiting"),
            status(day + 9 * 3600 + 36 * 60, "cloud_busy"),
            status(day + 10 * 3600, "cloud_idle"),
        ];
        let t = state_today(&events, now, 0).unwrap();
        assert_eq!(t.head, "from Neil's record · since 06:00");
        let rows: Vec<(&str, &str)> = t.rows.iter().map(|r| (r.word, r.time.as_str())).collect();
        assert_eq!(
            rows,
            [
                ("Working", "3h 36m"),
                ("Waiting for you", "24m"),
                ("Idle", "2h 0m")
            ]
        );
        assert!((t.bar.iter().map(|p| p.permille).sum::<u16>()).abs_diff(1000) <= 3);
        assert_eq!(t.bar[0].kind, Spent::Working);
        assert!(t.empty.is_none());
    }

    #[test]
    fn state_today_starts_at_midnight_when_the_record_is_older() {
        let day = NOW - NOW.rem_euclid(86_400);
        let now = day + 2 * 3600;
        // Idle since yesterday evening: today counts from 00:00; the zone moves the day.
        let events = [status(day - 5 * 3600, "cloud_idle")];
        let t = state_today(&events, now, 0).unwrap();
        assert_eq!(t.head, "from Neil's record · since 00:00");
        assert_eq!(t.rows.len(), 1);
        assert_eq!(t.rows[0].time, "2h 0m");
        // Two hours east: the local day began at 22:00 UTC, so 4 h are counted.
        let t = state_today(&events, now, 2 * 3600).unwrap();
        assert_eq!(t.rows[0].time, "4h 0m");
        assert_eq!(t.head, "from Neil's record · since 00:00");
    }

    #[test]
    fn state_today_has_no_row_for_what_it_cannot_class_and_none_without_a_record() {
        let day = NOW - NOW.rem_euclid(86_400);
        let now = day + 3600;
        assert!(state_today(&[], now, 0).is_none());
        let t = state_today(&[status(day + 600, "cloud_failed")], now, 0).unwrap();
        assert!(t.rows.is_empty() && t.bar.is_empty());
        assert_eq!(t.empty, Some(TODAY_EMPTY));
        // Under a minute is said, never `0m`.
        let t = state_today(&[status(now - 20, "cloud_busy")], now, 0).unwrap();
        assert_eq!(t.rows[0].time, "under 1m");
        // Other events are no status.
        let other = ev(2, "pr.pushed", day + 100, serde_json::json!({}));
        assert!(state_today(&[other], now, 0).is_none());
    }

    #[test]
    fn durations_have_the_words_of_the_rows() {
        assert_eq!(duration_text(59), "under 1m");
        assert_eq!(duration_text(24 * 60), "24m");
        assert_eq!(duration_text(3600), "1h 0m");
        assert_eq!(duration_text(3 * 3600 + 12 * 60 + 59), "3h 12m");
    }

    #[test]
    fn the_block_is_written_with_the_session_events() {
        let mut w = World::ask();
        running(&mut w);
        focus(&mut w);
        let vm = w.vm_at(1440.0, 900.0);
        let t = vm
            .blocks
            .iter()
            .find_map(|b| match &b.block {
                Block::StateToday(t) => Some(t),
                _ => None,
            })
            .expect("State today");
        assert!(
            t.head.starts_with("from Neil's record · since "),
            "{}",
            t.head
        );
        assert!(!t.rows.is_empty());
    }
}
