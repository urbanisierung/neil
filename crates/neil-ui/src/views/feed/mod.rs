//! Feed view (plan 3 §3.4): the events subscriptions recorded, newest first, with an unread
//! mark kept as a watermark (`feed.read_upto`, an event id, in `ui_kv`).
//!
//! Everything shown here was redacted when it was written. Event text is untrusted: it is
//! rendered as plain text (control characters dropped) and never becomes an action. The one
//! thing `enter` / `o` open is the event's own source, rebuilt from its validated `repo` and
//! `number` (a [`PrLink`]), never from a string of the payload.
use super::list::{self, Row};
use super::{DetailLine, LineStyle};
use crate::actions::{Cmd, ReduceCtx};
use crate::keymap::{Action, KeyChord, Keymap};
use crate::model::{PrLink, Toast, UiState};
use crate::registry::{ActionSpec, Scope, ViewId};
use crate::view::{EmptyState, Hint};

pub const VIEW: ViewId = ViewId::Feed;

/// `ui_kv` key of the read watermark (an event id).
pub const READ_KEY: &str = "feed.read_upto";

/// This view's actions (D15), carried by `Action::Feed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Mark the row and everything older as read.
    MarkRead,
    /// Mark every event as read.
    MarkAllRead,
    /// Pause / resume the row's subscription.
    TogglePause,
    /// Start a session about the row's repository and pull request.
    StartSession,
    /// Add a subscription (Settings).
    AddSub,
}

/// This view's action specs; the registry appends them to its table. A chord here is in
/// `Scope::View(VIEW)` and may not shadow a global one.
pub const SPECS: &[ActionSpec] = &[
    crate::action_spec!(
        Action::Feed(Act::MarkRead),
        "feed.mark_read",
        "mark read (this and older)",
        &["space"],
        Scope::View(VIEW),
        false,
        Some("Feed"),
        None,
        Some("acts on the selected row")
    ),
    crate::action_spec!(
        Action::Feed(Act::MarkAllRead),
        "feed.mark_all_read",
        "mark all read",
        &["shift+space"],
        Scope::View(VIEW),
        true,
        Some("Feed"),
        None,
        None
    ),
    crate::action_spec!(
        Action::Feed(Act::TogglePause),
        "feed.toggle_pause",
        "pause / resume the subscription",
        &["m"],
        Scope::View(VIEW),
        false,
        Some("Feed"),
        None,
        Some("acts on the selected row; the palette lists each subscription")
    ),
    crate::action_spec!(
        Action::Feed(Act::StartSession),
        "feed.start_session",
        "start a session about this",
        &["s"],
        Scope::View(VIEW),
        false,
        Some("Feed"),
        None,
        Some("acts on the selected row")
    ),
    crate::action_spec!(
        Action::Feed(Act::AddSub),
        "feed.add_subscription",
        "add a subscription (Settings)",
        &["a"],
        Scope::View(VIEW),
        true,
        Some("Feed"),
        None,
        None
    ),
];

/// One recorded event, as the app loads it (newest first in [`Data::events`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Event {
    /// `session_events.id`; also the unit of the watermark.
    pub id: i64,
    /// Unix seconds.
    pub ts: i64,
    /// `gh.review`, `claude.message`, `sub.failed`, ...
    pub kind: String,
    /// The subscription's name.
    pub sub: String,
    /// One line: `review #482`, `ci failed`.
    pub title: String,
    /// Untrusted body text, plain (may hold URLs and markup: shown as written).
    pub detail: String,
    /// The pull request / issue the event is about; the only thing `enter` opens.
    pub repo: Option<String>,
    pub number: Option<u64>,
    /// A plugin event's `https` link (its declared `url_field`), checked by the app. Shown
    /// as text in the detail; neil does not open it.
    pub link: Option<String>,
}

/// One subscription, as the app loads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubInfo {
    pub id: String,
    /// `github` | `claude` | `plugin`.
    pub kind: String,
    pub paused: bool,
    /// Unix seconds of the last check.
    pub last_run: Option<i64>,
    /// Redacted when it was stored.
    pub last_error: String,
    pub runs_today: u32,
    /// `max_runs_per_day` of a claude subscription.
    pub runs_max: Option<u32>,
    /// Spend today, in cents (`usd_actual` of its runs).
    pub spend_cents: Option<u64>,
}

/// What the app loads for this view (`hub::feed::load`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    /// Newest first.
    pub events: Vec<Event>,
    pub subs: Vec<SubInfo>,
    /// The stored watermark (`feed.read_upto`); 0 when none.
    pub read_upto: i64,
    /// Unix seconds now, and the local offset from UTC: day groups and `HH:MM` are local.
    pub now: i64,
    pub utc_offset: i64,
    /// Charts of this view (`crate::chart`), built and downsampled by the loader off the UI thread.
    pub charts: Vec<crate::chart::Chart>,
    /// The newest workflow runs (Updates drawer, inspector), newest first.
    pub runs: Vec<crate::updates::RunResult>,
    /// Workflow read watermark (`updates.wf_read_upto` in `ui_kv`).
    pub wf_read_upto: i64,
    /// Runs of the claude login's scheduled tasks (Updates drawer, `routines`).
    pub routines: crate::routines::Data,
}

/// What this view keeps for the life of the process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub list: list::ListState,
    /// The watermark as set here since the last load (the stored one may lag).
    pub read_upto: Option<i64>,
}

/// How many list modes `v` cycles through: by time, by subscription, unread only.
pub const MODES: usize = 3;
const MODE_NAMES: [&str; MODES] = ["by time", "by subscription", "unread only"];

fn data(ui: &UiState) -> &Data {
    &ui.hub.data.feed
}

/// The watermark in force: the larger of what was stored and what was set here.
pub fn watermark(ui: &UiState) -> i64 {
    ui.hub
        .feed
        .read_upto
        .unwrap_or(0)
        .max(data(ui).read_upto)
        .max(0)
}

pub fn is_unread(ui: &UiState, e: &Event) -> bool {
    e.id > watermark(ui)
}

pub fn unread(ui: &UiState) -> usize {
    data(ui).events.iter().filter(|e| is_unread(ui, e)).count()
}

fn clock(d: &Data, ts: i64) -> String {
    let s = ts.saturating_add(d.utc_offset).rem_euclid(86_400);
    format!("{:02}:{:02}", s / 3600, s % 3600 / 60)
}

/// Local calendar day number of a timestamp.
fn day(d: &Data, ts: i64) -> i64 {
    ts.saturating_add(d.utc_offset).div_euclid(86_400)
}

/// Year, month, day of a day number counted from 1970-01-01 (proleptic Gregorian).
fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn day_label(d: &Data, ts: i64) -> String {
    match day(d, d.now) - day(d, ts) {
        0 => "TODAY".into(),
        1 => "YESTERDAY".into(),
        _ => {
            let (y, m, dd) = civil(day(d, ts));
            format!("{y:04}-{m:02}-{dd:02}")
        }
    }
}

/// Text from outside, shown as plain text: control characters (escape sequences, bells)
/// are dropped; line breaks stay line breaks.
fn plain(s: &str) -> String {
    s.chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect()
}

fn one_line(s: &str) -> String {
    plain(s).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn event_row(ui: &UiState, e: &Event, group: Option<&String>) -> Row {
    let d = data(ui);
    let mark = if is_unread(ui, e) { "●" } else { " " };
    Row {
        key: format!("e{}", e.id),
        text: format!(
            "{mark} {} {}  {}",
            clock(d, e.ts),
            one_line(&e.sub),
            one_line(&e.title)
        ),
        detail: one_line(&e.kind),
        group: group.cloned(),
        header: false,
        session: None,
    }
}

fn header(key: String, text: String, detail: String) -> Row {
    Row {
        key,
        text,
        detail,
        group: None,
        header: true,
        session: None,
    }
}

/// The rows of the current list mode.
pub fn rows(ui: &UiState) -> Vec<Row> {
    let d = data(ui);
    let mode = ui.hub.feed.list.mode % MODES;
    let mut out = vec![];
    if mode == 1 {
        let mut names: Vec<&str> = d.subs.iter().map(|s| s.id.as_str()).collect();
        names.extend(d.events.iter().map(|e| e.sub.as_str()));
        names.sort_unstable();
        names.dedup();
        for n in names {
            let sub = d.subs.iter().find(|s| s.id == n);
            let evs: Vec<&Event> = d.events.iter().filter(|e| e.sub == n).collect();
            let n_unread = evs.iter().filter(|e| is_unread(ui, e)).count();
            let mut h = one_line(n);
            if n_unread > 0 {
                h.push_str(&format!(" ({n_unread})"));
            }
            let note = match sub {
                Some(s) if !s.last_error.is_empty() => {
                    format!("error: {}", one_line(&s.last_error))
                }
                Some(s) if s.paused => "paused".into(),
                _ => String::new(),
            };
            let key = format!("s:{n}");
            out.push(header(key.clone(), h, note));
            out.extend(evs.iter().map(|e| event_row(ui, e, Some(&key))));
        }
        return out;
    }
    let mut last: Option<String> = None;
    for e in d.events.iter().filter(|e| mode == 0 || is_unread(ui, e)) {
        let label = day_label(d, e.ts);
        let key = format!("d:{label}");
        if last.as_deref() != Some(&label) {
            out.push(header(key.clone(), label.clone(), String::new()));
            last = Some(label);
        }
        out.push(event_row(ui, e, Some(&key)));
    }
    out
}

fn selected(ui: &UiState) -> Option<Row> {
    list::selected(&rows(ui), &ui.hub.feed.list)
}

fn event_of<'a>(ui: &'a UiState, r: &Row) -> Option<&'a Event> {
    let id: i64 = r.key.strip_prefix('e')?.parse().ok()?;
    data(ui).events.iter().find(|e| e.id == id)
}

/// The subscription a row belongs to: an event's, or a group header's.
fn sub_of<'a>(ui: &'a UiState, r: &Row) -> Option<&'a str> {
    if let Some(e) = event_of(ui, r) {
        return Some(e.sub.as_str());
    }
    r.key.strip_prefix("s:").and_then(|k| {
        data(ui)
            .subs
            .iter()
            .map(|s| s.id.as_str())
            .chain(data(ui).events.iter().map(|e| e.sub.as_str()))
            .find(|s| *s == k)
    })
}

/// Where the event's own source is: its pull request / issue page.
fn source(e: &Event) -> Option<PrLink> {
    PrLink::new(e.repo.as_deref()?, e.number?)
}

fn mark(ui: &mut UiState, upto: i64) -> Vec<Cmd> {
    if upto <= watermark(ui) {
        return vec![];
    }
    ui.hub.feed.read_upto = Some(upto);
    vec![Cmd::HubKv(READ_KEY.into(), upto.to_string())]
}

/// `s`: the spawn wizard with the event's repository chosen and a plain note of the pull
/// request in the task (visible, editable). Nothing else of the payload travels.
fn start_session(ui: &mut UiState, ctx: &ReduceCtx, e: &Event) -> Vec<Cmd> {
    let Some(link) = source(e) else {
        ui.toast = Some(Toast::warn("This event has no repository to start from"));
        return vec![];
    };
    let Some(repo) = e.repo.clone() else {
        return vec![];
    };
    let Some(run) = crate::next_steps::prefilled_wizard(ctx.cfg, &repo, None) else {
        ui.toast = Some(Toast::warn(format!(
            "“{repo}” is not in the spawn wizard's list"
        )));
        return vec![];
    };
    let at_task = ctx
        .cfg
        .wizard
        .iter()
        .find(|w| w.id == run.id)
        .is_some_and(|w| {
            w.steps
                .get(run.step)
                .is_some_and(|s| s.ask == "task" && s.kind != "choice")
        });
    ui.wizard = Some(run);
    ui.input = Default::default();
    ui.follow_note.clear();
    if at_task {
        ui.follow_note = format!("Re {}: ", link.label());
        ui.input = ui.follow_note.as_str().into();
    }
    ui.choice = 0;
    ui.mode = crate::model::Mode::Wizard;
    vec![]
}

/// `None`: not this view's action (the shell goes on with it).
pub fn reduce(ui: &mut UiState, a: &Action, ctx: &ReduceCtx) -> Option<Vec<Cmd>> {
    let Action::Feed(act) = a else {
        return match a {
            // `enter` / `o` open the event's own source; on a header they keep the list's
            // meaning (fold / nothing).
            Action::AnswerEnter | Action::Submit | Action::OpenPr => {
                match selected(ui).filter(|r| !r.header) {
                    Some(r) => Some(match event_of(ui, &r).and_then(source) {
                        Some(l) => vec![Cmd::OpenPr(l)],
                        None => {
                            ui.toast = Some(match event_of(ui, &r).and_then(|e| e.link.clone()) {
                                Some(u) => Toast::ok(format!("Link: {u}")),
                                None => Toast::warn("This event has no link"),
                            });
                            vec![]
                        }
                    }),
                    None => super::list_reduce(ui, VIEW, &rows(ui), a, MODES),
                }
            }
            _ => super::list_reduce(ui, VIEW, &rows(ui), a, MODES),
        };
    };
    let row = selected(ui);
    Some(match act {
        Act::MarkRead => {
            let Some(r) = row else { return Some(vec![]) };
            let upto = match event_of(ui, &r) {
                Some(e) => e.id,
                // A group: up to its newest event.
                None => data(ui)
                    .events
                    .iter()
                    .filter(|e| {
                        let all = rows(ui);
                        all.iter().any(|x| {
                            x.group.as_deref() == Some(&r.key) && x.key == format!("e{}", e.id)
                        })
                    })
                    .map(|e| e.id)
                    .max()
                    .unwrap_or(0),
            };
            mark(ui, upto)
        }
        Act::MarkAllRead => {
            let top = data(ui).events.iter().map(|e| e.id).max().unwrap_or(0);
            mark(ui, top)
        }
        Act::TogglePause => {
            let Some(id) = row.as_ref().and_then(|r| sub_of(ui, r)).map(str::to_string) else {
                return Some(vec![]);
            };
            match data(ui).subs.iter().find(|s| s.id == id) {
                Some(s) => vec![Cmd::SubPause(id, !s.paused), Cmd::ReloadView(VIEW)],
                None => {
                    ui.toast = Some(Toast::warn(format!(
                        "Subscription {id} is no longer in the config"
                    )));
                    vec![]
                }
            }
        }
        Act::StartSession => match row.as_ref().and_then(|r| event_of(ui, r)).cloned() {
            Some(e) => start_session(ui, ctx, &e),
            None => {
                ui.toast = Some(Toast::warn("Select an event to start a session from"));
                vec![]
            }
        },
        Act::AddSub => {
            super::switch(ui, ViewId::Settings);
            ui.toast = Some(Toast::ok("Settings: add a subscription"));
            vec![]
        }
    })
}

/// A key while a field of this view is in edit; `true` when the edit ended.
pub fn edit_key(ui: &mut UiState, c: &KeyChord, typed: Option<&str>) -> bool {
    list::edit_key(&mut ui.hub.feed.list, c, typed)
}

/// The detail pane's header.
pub fn title(ui: &UiState) -> String {
    match selected(ui).and_then(|r| event_of(ui, &r).cloned()) {
        Some(e) => {
            let at = match (&e.repo, e.number) {
                (Some(r), Some(n)) => format!("  {}#{n}", one_line(r)),
                _ => String::new(),
            };
            format!("{}{at}", one_line(&e.kind))
        }
        None => {
            let n = unread(ui);
            let mode = MODE_NAMES[ui.hub.feed.list.mode % MODES];
            format!("Feed · {mode} · unread ({n})")
        }
    }
}

fn ago(d: &Data, ts: i64) -> String {
    format!(
        "{} ago",
        crate::model::fmt_age(u64::try_from(d.now.saturating_sub(ts)).unwrap_or(0))
    )
}

/// An event kind in words: `gh.ci_failed` → `CI failed`, `sub.recovered` → `subscription recovered`.
fn kind_words(kind: &str) -> String {
    let (ns, name) = kind.split_once('.').unwrap_or(("", kind));
    let name = one_line(name).replace('_', " ");
    let name = name.replace("ci ", "CI ").replace("pr ", "PR ");
    let name = if name == "ci" { "CI".into() } else { name };
    match ns {
        "sub" => format!("subscription {name}"),
        "claude" => format!("Claude {name}"),
        "gh" | "pr" if name.starts_with("PR ") => name,
        "gh" | "pr" => format!("GitHub {name}"),
        _ => name,
    }
}

pub fn detail(ui: &UiState) -> Vec<String> {
    lines(ui).iter().map(DetailLine::plain).collect()
}

pub fn lines(ui: &UiState) -> Vec<DetailLine> {
    let d = data(ui);
    let Some(e) = selected(ui).and_then(|r| event_of(ui, &r).cloned()) else {
        return vec![];
    };
    let mut v = vec![
        DetailLine::new(LineStyle::Title, one_line(&e.title)),
        DetailLine::new(
            LineStyle::Meta,
            format!(
                "{} {} · {}",
                day_label(d, e.ts),
                clock(d, e.ts),
                ago(d, e.ts)
            ),
        ),
        DetailLine::field("Event", kind_words(&e.kind)),
        DetailLine::field("Subscription", one_line(&e.sub)),
    ];
    if let Some(l) = source(&e) {
        v.push(DetailLine::field(
            "Source",
            l.url().trim_start_matches("https://").to_string(),
        ));
    }
    if let Some(u) = &e.link {
        v.push(DetailLine::field("Link", one_line(u)));
    }
    let body = plain(&e.detail);
    if !body.trim().is_empty() {
        v.push(DetailLine::new(LineStyle::Meta, "Message"));
        v.extend(
            body.trim()
                .lines()
                .map(|l| DetailLine::new(LineStyle::Plain, l.to_string())),
        );
    }
    v
}

pub fn inspector(ui: &UiState) -> Vec<(String, String)> {
    let d = data(ui);
    let Some(r) = selected(ui) else {
        return vec![];
    };
    let mut v = vec![];
    if let Some(e) = event_of(ui, &r) {
        v.push(("EVENT".into(), one_line(&e.kind)));
        v.push((
            "at".into(),
            format!("{} · {}", clock(d, e.ts), ago(d, e.ts)),
        ));
        v.push((
            "read".into(),
            if is_unread(ui, e) { "unread" } else { "read" }.into(),
        ));
    }
    if let Some(s) = sub_of(ui, &r).and_then(|id| d.subs.iter().find(|s| s.id == id)) {
        let state = if !s.last_error.is_empty() {
            "error"
        } else if s.paused {
            "paused"
        } else {
            "running"
        };
        v.push(("SUB".into(), one_line(&s.id)));
        v.push(("kind".into(), one_line(&s.kind)));
        v.push(("state".into(), state.into()));
        v.push((
            "last".into(),
            match s.last_run {
                Some(t) => format!(
                    "{} {}",
                    clock(d, t),
                    if s.last_error.is_empty() {
                        "ok"
                    } else {
                        "error"
                    }
                ),
                None => "never".into(),
            },
        ));
        v.push((
            "runs".into(),
            match s.runs_max {
                Some(m) => format!("{} / {m} today", s.runs_today),
                None => format!("{} today", s.runs_today),
            },
        ));
        if let Some(c) = s.spend_cents {
            v.push(("spend".into(), format!("${}.{:02} today", c / 100, c % 100)));
        }
        if !s.last_error.is_empty() {
            v.push(("error".into(), one_line(&s.last_error)));
        }
    }
    v
}

/// One line for the first subscription in error (its redacted `last_error`).
pub fn error(ui: &UiState) -> Option<String> {
    data(ui)
        .subs
        .iter()
        .find(|s| !s.last_error.is_empty())
        .map(|s| format!("{}: {}", one_line(&s.id), one_line(&s.last_error)))
}

pub fn empty(ui: &UiState, km: &Keymap) -> EmptyState {
    let d = data(ui);
    let body = if d.subs.is_empty() && d.events.is_empty() {
        "No subscriptions. `a` adds one.".to_string()
    } else if ui.hub.feed.list.mode % MODES == 2 && !d.events.is_empty() {
        "Nothing unread. `v` changes the list.".to_string()
    } else {
        match d.subs.iter().filter_map(|s| s.last_run).max() {
            Some(t) => format!("No events yet. Last check {}.", clock(d, t)),
            None => "No events yet.".to_string(),
        }
    };
    EmptyState {
        title: "No events".into(),
        body,
        hints: km
            .key_for(&Action::Feed(Act::AddSub))
            .map(|keys| Hint {
                keys,
                label: "add a subscription".into(),
            })
            .into_iter()
            .collect(),
    }
}

pub fn footer(_ui: &UiState, km: &Keymap) -> Vec<Hint> {
    let mut hints = super::list_hints(km, "open source");
    for (a, label) in [
        (Act::MarkRead, "read"),
        (Act::MarkAllRead, "all read"),
        (Act::TogglePause, "pause"),
        (Act::StartSession, "session"),
        (Act::AddSub, "add"),
    ] {
        if let Some(keys) = km.key_for(&Action::Feed(a)) {
            hints.push(Hint {
                keys,
                label: label.into(),
            });
        }
    }
    super::footer_with(km, hints)
}

/// The unread count, when there is one.
pub fn badge(ui: &UiState) -> Option<String> {
    let n = unread(ui);
    (n > 0).then(|| n.to_string())
}

/// Extra palette entries of this view (listed in every view). Pausing a subscription is
/// already there (`Subscription: pause <id>`).
pub fn palette(_ui: &UiState) -> Vec<(String, Action)> {
    vec![
        ("Feed: mark all read".into(), Action::Feed(Act::MarkAllRead)),
        ("Feed: add a subscription".into(), Action::Feed(Act::AddSub)),
    ]
}
