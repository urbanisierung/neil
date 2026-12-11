//! `LineVm`: the Line view-model (stage-spec.md §5). The Line is the one fixed row of the
//! stage layout, left to right: the `Neil ▾` button, the mode word, the total with the
//! oldest wait, the kinds (asks and stuck with marks, then boxed PR, run, config), `[opened]`,
//! the fleet (moving, review, quiet), the profiles, the source age, the chips that exist only
//! while true, `next`, and usage.
//!
//! Pure and feature-free. `LineVm` is `PartialEq`: the GUI writes its signal only when the
//! value changed (PLAN.md rule 5). It is built from stored data only: the queue
//! (`UiState::stage.queue`, written on a data change), the one age clock
//! (`UiState::stage_clock`) and the source times. It reads no clock, so it changes only when
//! one of those values changes.
//!
//! Counts (§3.1, I16): every number printed here is read from [`Queue`] (`counts`, `all`,
//! `hidden*`, `by_profile`), which `stage::queue::counts` computes; there is no second count.
//!
//! Redaction rule (I10): the Line is always visible, so it never holds question, option,
//! command or last-message text. A `next` entry is kind tag · title · repo · `cloud` · wait.
//!
//! Readings (the spec names the rules; these are the rules on today's data):
//! - **Targets**: [`LineTarget`] names what a click does. The Queue lens, the Handled list,
//!   the profile list and the filter field have no action yet; the GUI maps them to the nearest
//!   existing action (or nothing) until the phases that add them.
//! - **Neil items** are drawn only while there are some (`stage::other_items` feeds them,
//!   phase 14.4), first: `Neil 2`; the other kinds are drawn at zero, dim.
//! - **Classes**: `next` lists one entry below the wide class and two from it; the profiles
//!   show from the wide class (1600) only. Narrow and compact start with one entry; the
//!   overflow takes it when the room is short.
//! - **Source age** (`cloud 12s`) goes with `fleet`, as it is not in the drop order of §5.
//! - **Stale** is older than three polls ([`STALE_SECS`]).
//! - **Mode word**: a stage with no item is `Clear`, `Filtered` (a filter is on and hides
//!   items) or `Stale` (every source that has a good check is stale); `Stale` wins. Phase 6.5
//!   finishes the three.
use crate::{
    model::{Mode, UiState},
    registry::ViewId,
    stage::{
        age::{age_text, wait_text},
        fit::StageClass,
        queue::{ItemKey, ItemKind, Queue},
    },
};
use neil_core::sync_status::Tone as SourceTone;

/// What the stage shows (the mode word when no input mode is on). Later phases pass the
/// stage's own kind; [`line_vm`] derives it from the view when given `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageKind {
    Triage,
    /// The stage has no item: `Clear`, `Filtered` or `Stale`.
    Clear,
    Focus,
    /// A lens, by name.
    Lens(String),
}

/// How loud a part of the Line is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Plain,
    /// A zero count, an old value.
    Dim,
    /// Amber: usage from 75 %, a stale source.
    Warn,
    /// Red: usage from 90 %, a failing source.
    Hot,
}

/// What a click on a segment does. The GUI maps it to an `Action`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineTarget {
    /// The `Neil ▾` menu.
    Menu,
    /// The Queue lens.
    Queue,
    /// The Queue lens, the Handled list.
    Handled,
    /// The Sessions lens.
    Sessions,
    /// The profile list.
    Profiles,
    /// The filter.
    Filter,
    /// The Ledger lens.
    Ledger,
    /// Put that item on the stage.
    Item(ItemKey),
    /// The setup checklist.
    Setup,
    /// The integrations hub.
    Integrations,
    /// The Settings lens.
    Settings,
}

/// A poll of a source takes this long (stage-spec §7.1).
pub const POLL_SECS: i64 = 60;
/// A source older than three polls is stale.
pub const STALE_SECS: i64 = 3 * POLL_SECS;
/// The Line shows the short `+12` instead of `+12: 9 PR 2 run 1 config` under this width.
pub const SHORT_PLUS_PX: f32 = 700.0;
/// Entries `next` lists at the wide class; one below it.
pub const NEXT_MAX: usize = 2;
/// Characters of a `next` title and of a filter text before the cut.
const TITLE_MAX: usize = 28;
const FILTER_MAX: usize = 24;

/// The tag of a kind: `Neil`, `ask`, `stuck`, `PR`, `run`, `config`.
pub fn kind_tag(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Neil => "Neil",
        ItemKind::Ask => "ask",
        ItemKind::Stuck => "stuck",
        ItemKind::Pr => "PR",
        ItemKind::Run => "run",
        ItemKind::Config => "config",
    }
}

pub(super) fn group_digits(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// One kind of the queue on the Line. A zero stays and is `dim`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindSeg {
    pub kind: ItemKind,
    pub n: usize,
    /// Asks with `answer = here`, only when it differs from `n` (§3.1).
    pub here: Option<usize>,
    pub dim: bool,
}

impl KindSeg {
    /// Asks and stuck have a mark; Neil items and the boxed kinds have none.
    pub fn marked(&self) -> bool {
        matches!(self.kind, ItemKind::Ask | ItemKind::Stuck)
    }

    /// PR, run and config are drawn as a boxed word before the number.
    pub fn boxed(&self) -> bool {
        matches!(self.kind, ItemKind::Pr | ItemKind::Run | ItemKind::Config)
    }

    /// `1,725`.
    pub fn number(&self) -> String {
        group_digits(self.n)
    }

    /// The word after the number: `asks`, `stuck`; `1 ask`, never `1 asks`. Empty for the
    /// kinds that have their tag in front.
    pub fn word(&self) -> &'static str {
        match self.kind {
            ItemKind::Ask if self.n == 1 => "ask",
            ItemKind::Ask => "asks",
            ItemKind::Stuck => "stuck",
            _ => "",
        }
    }

    /// `(10 here)`, or `(10)` without the words. Empty when `here` is hidden.
    pub fn here_text(&self, words: bool) -> String {
        match (self.here, words) {
            (Some(h), true) => format!("({} here)", group_digits(h)),
            (Some(h), false) => format!("({})", group_digits(h)),
            (None, _) => String::new(),
        }
    }

    /// The segment as text: `40 asks (10 here)`, `23 stuck`, `PR 9`, `Neil 2`.
    pub fn text(&self, words: bool) -> String {
        let mut s = match self.kind {
            ItemKind::Neil | ItemKind::Pr | ItemKind::Run | ItemKind::Config => {
                format!("{} {}", kind_tag(self.kind), self.number())
            }
            _ if words => format!("{} {}", self.number(), self.word()),
            _ => self.number(),
        };
        let here = self.here_text(words);
        if !here.is_empty() {
            s.push(' ');
            s.push_str(&here);
        }
        s
    }

    pub fn target(&self) -> LineTarget {
        LineTarget::Queue
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FleetKind {
    Moving,
    Review,
    Quiet,
}

impl FleetKind {
    pub fn word(self) -> &'static str {
        match self {
            FleetKind::Moving => "moving",
            FleetKind::Review => "review",
            FleetKind::Quiet => "quiet",
        }
    }
}

/// Moving, review or quiet. A zero stays and is `dim`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FleetSeg {
    pub kind: FleetKind,
    pub n: usize,
    pub dim: bool,
}

impl FleetSeg {
    pub fn number(&self) -> String {
        group_digits(self.n)
    }

    /// `208 moving`, or `208` without the words.
    pub fn text(&self, words: bool) -> String {
        if words {
            format!("{} {}", self.number(), self.kind.word())
        } else {
            self.number()
        }
    }

    pub fn target(&self) -> LineTarget {
        LineTarget::Sessions
    }
}

/// The three boxed kinds, collapsed: `+12: 9 PR 2 run 1 config`, or `+12` under 700 px.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoreKinds {
    pub n: usize,
    pub prs: usize,
    pub runs: usize,
    pub config: usize,
    pub short: bool,
}

impl MoreKinds {
    pub fn text(&self) -> String {
        if self.short {
            format!("+{}", group_digits(self.n))
        } else {
            format!(
                "+{}: {} PR {} run {} config",
                group_digits(self.n),
                group_digits(self.prs),
                group_digits(self.runs),
                group_digits(self.config)
            )
        }
    }

    pub fn target(&self) -> LineTarget {
        LineTarget::Queue
    }
}

/// A profile on the Line: its label and how many queue items are its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileSeg {
    pub name: String,
    pub label: String,
    pub n: usize,
    /// New sessions run under it.
    pub active: bool,
}

impl ProfileSeg {
    /// `Work 61`.
    pub fn text(&self) -> String {
        format!("{} {}", self.label, group_digits(self.n))
    }
}

/// One `next` entry: kind tag · title · repo · `cloud` · wait. Never the question (I10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextItem {
    pub key: ItemKey,
    pub kind: ItemKind,
    pub title: String,
    /// Short repo (`api` of `acme/api`); empty when unknown or dropped.
    pub repo: String,
    /// A watched session: `cloud` is printed.
    pub watched: bool,
    /// `4m`, `≥ 1d` (a watched ask's wait is a lower bound); empty when unknown.
    pub wait: String,
}

impl NextItem {
    /// The boxed word in front.
    pub fn tag(&self) -> &'static str {
        kind_tag(self.kind)
    }

    /// `Bump dependencies · web · cloud · ≥ 1d`.
    pub fn text(&self) -> String {
        let mut parts = vec![self.title.as_str(), self.repo.as_str()];
        if self.watched {
            parts.push("cloud");
        }
        parts.push(self.wait.as_str());
        parts
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub fn target(&self) -> LineTarget {
        LineTarget::Item(self.key.clone())
    }
}

/// One usage window: `5h 62%`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageSeg {
    /// `5h` or `7d`.
    pub label: String,
    /// Rounded percent, as the server reports it.
    pub pct: u16,
    pub tone: Tone,
}

/// The chip while desktop notifications are muted (the palette toggle, until restart).
pub const NOTIFY_MUTED: &str = "notifications: muted";

/// A chip; exists only while its condition is true.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub text: String,
    pub tone: Tone,
    pub target: Option<LineTarget>,
}

/// The Line, left to right. What [`fit_line`] returns holds only what is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineVm {
    /// `Triage`, `Focus`, a lens name, `Terminal`, `Answer`, `Input`, `Find`, `Help`,
    /// `Clear`, `Filtered` or `Stale`.
    pub mode: String,
    /// The queue length (opened items are not in it).
    pub total: usize,
    /// The longest wait, with `≥ ` when that item is a watched ask; empty without an item.
    pub oldest: String,
    /// Neil items (when there are some), asks, stuck, then PR, run, config.
    pub kinds: Vec<KindSeg>,
    /// The boxed kinds after they were dropped.
    pub more_kinds: Option<MoreKinds>,
    /// The counts carry their words (`40 asks (10 here)`); without, `40 (10)`.
    pub words: bool,
    /// `[opened] n`; hidden at zero.
    pub opened: usize,
    /// Moving, review, quiet; empty after the fleet was dropped.
    pub fleet: Vec<FleetSeg>,
    /// Empty with one profile, below the wide class and after they were dropped.
    pub profiles: Vec<ProfileSeg>,
    /// `cloud 12s` while a session is watched and the check is not stale.
    pub source: Option<String>,
    pub chips: Vec<Chip>,
    /// At most [`NEXT_MAX`] entries.
    pub next: Vec<NextItem>,
    /// `+n` after `next`: total − `on_stage` − entries shown (§3.1). 0 without `next`.
    pub next_more: usize,
    /// Queue items on the stage: 0 or 1.
    pub on_stage: usize,
    /// `5h`, then `7d`. Empty when usage is unknown (never shown as zero).
    pub usage: Vec<UsageSeg>,
}

impl LineVm {
    /// `75 waiting · oldest ≥ 2d`.
    pub fn total_text(&self) -> String {
        let n = group_digits(self.total);
        if self.oldest.is_empty() {
            format!("{n} waiting")
        } else {
            format!("{n} waiting · oldest {}", self.oldest)
        }
    }

    pub fn total_target(&self) -> LineTarget {
        LineTarget::Queue
    }

    pub fn opened_target(&self) -> LineTarget {
        LineTarget::Handled
    }

    pub fn profiles_target(&self) -> LineTarget {
        LineTarget::Profiles
    }

    pub fn usage_target(&self) -> LineTarget {
        LineTarget::Ledger
    }

    pub fn menu_target(&self) -> LineTarget {
        LineTarget::Menu
    }

    fn more(&self) -> usize {
        self.total
            .saturating_sub(self.on_stage)
            .saturating_sub(self.next.len())
    }
}

// ---- building ----

/// The one clock of the Line: `stage_clock`; before its first tick the last board read.
fn clock(st: &UiState) -> i64 {
    if st.stage_clock > 0 {
        st.stage_clock
    } else {
        st.rail_now
    }
}

/// A source is stale when its last good check is older than three polls.
fn stale(as_of: Option<i64>, now: i64) -> bool {
    as_of.is_some_and(|t| now - t > STALE_SECS)
}

/// The mode word. An input mode wins over the stage kind.
fn mode_word(st: &UiState, stage: &StageKind, now: i64) -> String {
    if st.help {
        return "Help".into();
    }
    match &st.mode {
        Mode::Terminal { .. } => "Terminal".into(),
        Mode::Palette | Mode::Search => "Find".into(),
        Mode::LineInput { .. } => "Answer".into(),
        Mode::Wizard
        | Mode::Filter
        | Mode::Note { .. }
        | Mode::Snooze { .. }
        | Mode::Narro { .. }
        | Mode::CloudSend { .. }
        | Mode::AnuCompose { .. }
        | Mode::ViewEdit
        | Mode::Diary { .. }
        | Mode::GroupName { .. } => "Input".into(),
        Mode::Normal
        | Mode::Confirm(_)
        | Mode::Notices
        | Mode::Inbox
        | Mode::AnuPreview { .. }
        | Mode::MoveTo { .. } => match stage {
            // §2: the keys go to the visit.
            _ if st.view == ViewId::Sessions && crate::stage::visit::has_keys(st) => {
                "Answer".into()
            }
            StageKind::Triage => "Triage".into(),
            StageKind::Clear => clear_word(st, now).into(),
            StageKind::Focus => "Focus".into(),
            StageKind::Lens(name) => name.clone(),
        },
    }
}

/// The stage without an item: the word of [`clear_vm`], the one computation (§17, I17).
/// `Clear` when the queue has an item after all.
fn clear_word(st: &UiState, now: i64) -> &'static str {
    crate::stage::clear::clear_vm(st, now).map_or("Clear", |v| v.state.word())
}

fn kinds(c: &crate::stage::queue::Counts) -> Vec<KindSeg> {
    let seg = |kind, n: usize, here| KindSeg {
        kind,
        n,
        here,
        dim: n == 0,
    };
    let mut v = vec![];
    if c.neil > 0 {
        v.push(seg(ItemKind::Neil, c.neil, None));
    }
    v.push(seg(
        ItemKind::Ask,
        c.asks,
        (c.asks_here != c.asks).then_some(c.asks_here),
    ));
    v.push(seg(ItemKind::Stuck, c.stuck, None));
    v.push(seg(ItemKind::Pr, c.prs, None));
    v.push(seg(ItemKind::Run, c.runs, None));
    v.push(seg(ItemKind::Config, c.config, None));
    v
}

fn fleet(c: &crate::stage::queue::Counts) -> Vec<FleetSeg> {
    [
        (FleetKind::Moving, c.moving),
        (FleetKind::Review, c.review),
        (FleetKind::Quiet, c.quiet),
    ]
    .into_iter()
    .map(|(kind, n)| FleetSeg {
        kind,
        n,
        dim: n == 0,
    })
    .collect()
}

/// The longest wait of the queue, as text.
fn oldest(q: &Queue, now: i64) -> String {
    // Reading: an item of unknown wait is skipped; the oldest is the oldest known wait.
    q.items
        .iter()
        .map(|i| (i.since, wait_text(i.since, now, i.wait_at_least)))
        .filter(|(_, t)| !t.is_empty())
        .min_by_key(|(since, _)| *since)
        .map(|(_, t)| t)
        .unwrap_or_default()
}

fn profiles(st: &UiState, q: &Queue) -> Vec<ProfileSeg> {
    if !crate::profiles::multi(st) {
        return vec![];
    }
    let mut v: Vec<ProfileSeg> = st
        .profiles
        .iter()
        .map(|p| ProfileSeg {
            name: p.name.clone(),
            label: p.label.clone(),
            n: q.by_profile
                .iter()
                .find(|(n, _)| *n == p.name)
                .map_or(0, |(_, n)| *n),
            active: p.name == st.profile,
        })
        .collect();
    // Stable: the active profile first, the others in display order.
    neil_core::sort::by_key(&mut *v, |p| !p.active);
    v
}

/// The first queue items that are not on the stage: kind tag, title, repo, `cloud`, wait.
fn next(q: &Queue, on_stage: Option<&ItemKey>, now: i64) -> Vec<NextItem> {
    q.items
        .iter()
        .filter(|i| on_stage != Some(&i.key))
        .take(NEXT_MAX)
        .map(|i| NextItem {
            key: i.key.clone(),
            kind: i.kind,
            title: crate::view::clip(&i.title, TITLE_MAX),
            repo: crate::rail::short_repo(&i.repo).to_string(),
            watched: i.watched,
            wait: wait_text(i.since, now, i.wait_at_least),
        })
        .collect()
}

/// `5h` and `7d` of [`crate::view::usage_limits`] (the usage pill's data), toned by the
/// Ledger's own levels: amber from 75 %, red from 90 % or `rejected`, dim when old.
fn usage(st: &UiState) -> Vec<UsageSeg> {
    use crate::views::ledger::limits::Level;
    let v = crate::view::usage_limits(st);
    ["5h", "7d"]
        .into_iter()
        .filter_map(|w| {
            let l = v.lines.iter().find(|l| l.label == w && l.pct.is_some())?;
            Some(UsageSeg {
                label: w.into(),
                pct: l.pct.unwrap_or(0.0).round().clamp(0.0, 999.0) as u16,
                tone: match l.level {
                    _ if v.stale => Tone::Dim,
                    Level::Hot => Tone::Hot,
                    Level::Warn => Tone::Warn,
                    Level::Grey => Tone::Dim,
                    Level::Quiet => Tone::Plain,
                },
            })
        })
        .collect()
}

/// The source age (`cloud 12s`) and the chips, in order: stale and failed sources, settings,
/// the profile filter, the `here` filter, the lens filter.
fn chips(st: &UiState, q: &Queue, now: i64) -> (Option<String>, Vec<Chip>) {
    let mut v: Vec<Chip> = vec![];
    let mut chip = |text: String, tone, target| v.push(Chip { text, tone, target });
    // `source_ages` texts are "cloud 7m" or "cloud: {error}"; the Line names the source only,
    // never the error text. A stale read is judged from the source times.
    let failed = |source: &str| {
        st.source_ages.iter().any(|(text, tone)| {
            *tone == SourceTone::Failed && text.split(':').next().unwrap_or(text).trim() == source
        })
    };
    let a = &st.source_as_of;
    let mut source = None;
    for (name, as_of) in [("cloud", a.cloud), ("github", a.github)] {
        if failed(name) {
            chip(format!("stale: {name} failed"), Tone::Hot, None);
        } else if let Some(t) = as_of.filter(|_| stale(as_of, now)) {
            chip(
                format!("stale: {name} {}", age_text(t, now)),
                Tone::Warn,
                None,
            );
        } else if let (Some(t), "cloud", true) = (as_of, name, q.watched > 0) {
            source = Some(format!("cloud {}", age_text(t, now)));
        }
    }
    // A failed source that has no good check yet.
    for (text, tone) in &st.source_ages {
        let name = text.split(':').next().unwrap_or(text).trim();
        if *tone == SourceTone::Failed && !matches!(name, "cloud" | "github") {
            chip(format!("stale: {name} failed"), Tone::Hot, None);
        }
    }
    // Setup, an integration or the config needs the person (the classic tab badge, in
    // words; r4 decision 1): a click opens what needs it.
    if let Some((text, leads)) = crate::views::settings::attention(st) {
        use crate::views::settings::Leads;
        let target = match leads {
            Leads::Setup => LineTarget::Setup,
            Leads::Integrations => LineTarget::Integrations,
            Leads::Settings => LineTarget::Settings,
        };
        chip(text, Tone::Warn, Some(target));
    }
    // Toasts are off until restart: said where status is, as long as it is true.
    if st.notify_muted {
        chip(NOTIFY_MUTED.into(), Tone::Plain, None);
    }
    if let Some(name) = st.stage.profile.as_deref() {
        let label = st
            .profiles
            .iter()
            .find(|p| p.name == name)
            .map_or(name, |p| p.label.as_str());
        chip(
            format!("profile filter: {label} · {} hidden", q.hidden_profile),
            Tone::Plain,
            Some(LineTarget::Filter),
        );
    }
    if st.stage.here_only {
        chip(
            format!("filter: here · {} away hidden", q.hidden_here),
            Tone::Plain,
            Some(LineTarget::Filter),
        );
    }
    // The filter of what is on screen: the stage lens in focus, else the fleet filter, or
    // the lens list's own.
    let in_focus = super::lens::lens_in_focus(st);
    let lens = in_focus
        .and_then(|l| super::lens::state(st, l))
        .map(|s| s.filter.text.as_str())
        .filter(|t| !t.trim().is_empty());
    // The word `here` of the Queue lens is the stage filter and has its own chip (§5): the
    // chip of the text keeps the other words only.
    let rest: String;
    let lens = match lens {
        Some(t) if in_focus == Some(super::LensId::Queue) && st.stage.here_only => {
            rest = (t.split_whitespace())
                .filter(|w| !w.eq_ignore_ascii_case("here") && !w.eq_ignore_ascii_case("is:here"))
                .collect::<Vec<_>>()
                .join(" ");
            Some(rest.as_str())
        }
        t => t,
    };
    let filter = match (lens, st.view) {
        (Some(t), _) => t,
        (None, ViewId::Sessions) => st.query.as_str(),
        (None, v) => crate::views::list_of(st, v).filter.as_str(),
    }
    .trim();
    if !filter.is_empty() {
        chip(
            format!("filter: {}", crate::view::clip(filter, FILTER_MAX)),
            Tone::Plain,
            Some(LineTarget::Filter),
        );
    }
    (source, v)
}

/// The queue item on the stage: the item of the pane in focus while the Sessions view is
/// shown (a lens or another view has no item on it). `next` skips it and `+n` leaves it
/// out (§3.1).
pub fn item_on_stage(st: &UiState) -> Option<ItemKey> {
    if st.view != ViewId::Sessions {
        return None;
    }
    let p = st.stage_vm.pane()?;
    (st.stage.queue.items.iter())
        .find(|i| p.object.is_item(&i.key))
        .map(|i| i.key.clone())
}

/// [`line_vm`] of the screen as it is: the stage kind from the view and the item that is on
/// the stage ([`item_on_stage`]). What the window draws.
pub fn line_of(st: &UiState) -> LineVm {
    // §8: a pane that was opened (from a lens, or by a split) is a Focus stage; the mode word
    // says so, whatever the pane shows.
    let focus = (st.view == ViewId::Sessions
        && st.stage_vm.kind == super::StageKind::Focus
        && super::lens::lens_in_focus(st).is_none()
        && st.stage_vm.pane().is_some())
    .then_some(StageKind::Focus);
    line_vm(st, focus, item_on_stage(st).as_ref())
}

/// The whole Line for the UI state, nothing dropped yet ([`fit_line`] does that).
/// `stage`: what the stage shows; `None` derives it: a lens in the pane in focus is that
/// lens by its name; else the Sessions view is Triage, or Clear while the queue is empty;
/// any other view is its lens. `on_stage`: the queue item on the
/// stage, which `next` does not list and `+n` does not count (§3.1).
pub fn line_vm(st: &UiState, stage: Option<StageKind>, on_stage: Option<&ItemKey>) -> LineVm {
    let q = &*st.stage.queue;
    let now = clock(st);
    let stage = stage.unwrap_or_else(|| match (crate::stage::lens::lens_in_focus(st), st.view) {
        // §2: the mode word is `Triage` · `Focus` · a lens name (mockups 12, 26).
        (Some(l), _) => StageKind::Lens(crate::stage::lens::title(l).into()),
        (None, ViewId::Sessions) if q.items.is_empty() => StageKind::Clear,
        (None, ViewId::Sessions) => StageKind::Triage,
        (None, v) => StageKind::Lens(v.label().into()),
    });
    let on_stage = on_stage.filter(|k| q.items.iter().any(|i| &i.key == *k));
    let next = next(q, on_stage, now);
    let (source, chips) = chips(st, q, now);
    let mut vm = LineVm {
        mode: mode_word(st, &stage, now),
        total: q.counts.total,
        oldest: oldest(q, now),
        kinds: kinds(&q.counts),
        more_kinds: None,
        words: true,
        opened: q.counts.opened,
        fleet: fleet(&q.counts),
        profiles: profiles(st, q),
        source,
        chips,
        next,
        next_more: 0,
        on_stage: usize::from(on_stage.is_some()),
        usage: usage(st),
    };
    vm.next_more = if vm.next.is_empty() { 0 } else { vm.more() };
    vm
}

// ---- fitting ----

/// What the Line gives up when narrow, in this order (§5). The menu button, the mode, the
/// total with the oldest, asks, stuck, `[opened]`, a stale chip and a filter chip are never
/// dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    /// The repo in `next`.
    NextRepo,
    /// All `next` entries but the first.
    NextExtra,
    Profiles,
    Usage7d,
    /// Moving, review, quiet, and the source age.
    Fleet,
    Next,
    Usage,
    /// PR, run and config become `+12: 9 PR 2 run 1 config`.
    BoxedKinds,
    /// The count words, and `(10 here)` becomes `(10)`. Last: the person reads counts as
    /// words, not bare marks (user decision, round 2).
    CountWords,
}

impl Drop {
    pub const ORDER: [Drop; 9] = [
        Drop::NextRepo,
        Drop::NextExtra,
        Drop::Profiles,
        Drop::Usage7d,
        Drop::Fleet,
        Drop::Next,
        Drop::Usage,
        Drop::BoxedKinds,
        Drop::CountWords,
    ];

    /// Take this segment out of `vm`. True when something changed.
    pub fn apply(self, vm: &mut LineVm) -> bool {
        let before = vm.clone();
        match self {
            Drop::NextRepo => vm.next.iter_mut().for_each(|n| n.repo.clear()),
            Drop::NextExtra => {
                vm.next.truncate(1);
                vm.next_more = if vm.next.is_empty() { 0 } else { vm.more() };
            }
            Drop::Profiles => vm.profiles.clear(),
            Drop::CountWords => vm.words = false,
            Drop::Usage7d => vm.usage.retain(|u| u.label != "7d"),
            Drop::Fleet => {
                vm.fleet.clear();
                vm.source = None;
            }
            Drop::Next => {
                vm.next.clear();
                vm.next_more = 0;
            }
            Drop::Usage => vm.usage.clear(),
            Drop::BoxedKinds => {
                let n = |k| vm.kinds.iter().find(|s| s.kind == k).map_or(0, |s| s.n);
                let (prs, runs, config) = (n(ItemKind::Pr), n(ItemKind::Run), n(ItemKind::Config));
                vm.kinds.retain(|k| !k.boxed());
                vm.more_kinds = (prs + runs + config > 0).then_some(MoreKinds {
                    n: prs + runs + config,
                    prs,
                    runs,
                    config,
                    short: false,
                });
            }
        }
        *vm != before
    }
}

/// Line measures (stage-spec §4.2), logical px at 100 % zoom.
const PAD_X: f32 = 24.0;
const GAP: f32 = 16.0;
const FONT: f32 = 12.0;
/// Kind tag: 11 px mono, 6 px padding each side, 1 px border.
const TAG_FONT: f32 = 11.0;
const TAG_PAD: f32 = 12.0 + 2.0;
/// The mode word is 64 px wide (§2).
const MODE_W: f32 = 64.0;
/// Mark (10 px) and its gap to the number.
const MARK: f32 = 10.0 + 6.0;
const CHIP_PAD: f32 = 8.0 * 2.0 + 2.0;
/// Estimates err on the wide side (as `hints.rs`).
const SLACK: f32 = 1.05;

/// `char_em`, but for the Line's own separators and marks, which are narrow (it counts
/// every non-ASCII character as a full em).
fn em(c: char) -> f32 {
    match c {
        '·' => 0.36,
        '›' => 0.5,
        '▾' => 0.6,
        '≥' => 0.6,
        c => crate::view::char_em(c),
    }
}

fn text_px(s: &str, font: f32) -> f32 {
    s.chars().map(em).sum::<f32>() * font * SLACK
}

fn tag_px(tag: &str) -> f32 {
    tag.chars().count() as f32 * TAG_FONT * 0.602 * SLACK + TAG_PAD
}

/// Estimated width of the Line as `vm` holds it: blitz clips what overflows mid-word, so
/// whole segments go instead ([`fit_line`]).
pub fn line_px(vm: &LineVm) -> f32 {
    let mut segs = vec![
        9.0 * 2.0 + 2.0 + text_px("Neil ▾", FONT),
        MODE_W.max(text_px(&vm.mode, FONT) * 1.1),
        text_px(&vm.total_text(), FONT),
    ];
    for k in &vm.kinds {
        segs.push(if k.boxed() {
            tag_px(kind_tag(k.kind)) + 6.0 + text_px(&k.number(), FONT)
        } else if k.marked() {
            MARK + text_px(&k.text(vm.words), FONT)
        } else {
            text_px(&k.text(vm.words), FONT)
        });
    }
    if let Some(m) = &vm.more_kinds {
        segs.push(text_px(&m.text(), FONT));
    }
    if vm.opened > 0 {
        segs.push(tag_px("opened") + 6.0 + text_px(&group_digits(vm.opened), FONT));
    }
    for f in &vm.fleet {
        segs.push(MARK + text_px(&f.text(vm.words), FONT));
    }
    if !vm.profiles.is_empty() {
        let mut w = text_px(" · ", FONT) * (vm.profiles.len() - 1) as f32;
        for p in &vm.profiles {
            w += text_px(&p.text(), FONT);
        }
        segs.push(w);
    }
    if let Some(s) = &vm.source {
        segs.push(text_px(s, FONT));
    }
    for c in &vm.chips {
        segs.push(CHIP_PAD + text_px(&c.text, FONT));
    }
    if !vm.next.is_empty() {
        let mut w = text_px("next", FONT);
        for n in &vm.next {
            w += GAP + tag_px(n.tag()) + 6.0 + text_px(&n.text(), FONT);
        }
        if vm.next_more > 0 {
            w += text_px(" › +", FONT) + text_px(&group_digits(vm.next_more), FONT);
        }
        segs.push(w);
    }
    if !vm.usage.is_empty() {
        let mut w = 20.0 + text_px(" · ", FONT) * (vm.usage.len() - 1) as f32;
        for u in &vm.usage {
            w += text_px(&u.label, FONT) + text_px(" 100%", FONT);
        }
        segs.push(w);
    }
    PAD_X + segs.iter().sum::<f32>() + GAP * (segs.len() - 1) as f32
}

/// Fit the Line into a window `width_px` wide (logical px at 100 % zoom): the class of the
/// width decides what starts shown (profiles and a second `next` entry only at the wide
/// class), then whole segments go in [`Drop::ORDER`] until the estimate fits. What cannot be
/// dropped stays even when nothing fits. Collapsed boxed kinds are `+12` alone under
/// [`SHORT_PLUS_PX`].
pub fn fit_line(vm: LineVm, width_px: f32) -> LineVm {
    fit_for(vm, width_px, StageClass::of(width_px))
}

/// [`fit_line`] with the width class given (tests and callers that know it).
pub fn fit_for(mut vm: LineVm, width_px: f32, class: StageClass) -> LineVm {
    let wide = class == StageClass::Wide;
    if !wide {
        vm.profiles.clear();
    }
    let cap = if wide { NEXT_MAX } else { 1 };
    if vm.next.len() > cap {
        vm.next.truncate(cap);
        vm.next_more = vm.more();
    }
    for d in Drop::ORDER {
        if line_px(&vm) <= width_px {
            break;
        }
        d.apply(&mut vm);
    }
    if width_px < SHORT_PLUS_PX
        && let Some(m) = vm.more_kinds.as_mut()
    {
        m.short = true;
    }
    vm
}

/// `2d` as `2 days`, `5m` as `5 minutes`: one unit, in words (§16).
fn age_words(age: &str) -> String {
    let age = age.trim_start_matches('≥').trim();
    let unit = |n: &str, one: &str| format!("{n} {one}{}", if n == "1" { "" } else { "s" });
    let first = age.split_whitespace().next().unwrap_or("");
    if !first.starts_with(|c: char| c.is_ascii_digit()) {
        return String::new();
    }
    match first.char_indices().last() {
        Some((i, 'd')) => unit(&first[..i], "day"),
        Some((i, 'h')) => unit(&first[..i], "hour"),
        Some((i, 'm')) => unit(&first[..i], "minute"),
        _ => String::new(),
    }
}

/// What a screen reader hears for the Line (§16): the mode, the waiting count with the
/// oldest wait in days or hours, every kind in words, and, while a source is stale, how old
/// its states are: `Triage. 75 waiting, oldest 2 days. 40 asks, 10 here, 23 stuck, 9 pull
/// requests, 2 runs, 1 config change.` A minute or a second is no change to it: the oldest
/// wait under an hour reads `under an hour`, so the text, and the attribute written from
/// it, changes only when a count, the day or the hour does (PLAN.md rule 5). Never question
/// text (I10). It reads the same at every width: dropped kinds are in `more_kinds`.
pub fn aria_label(vm: &LineVm) -> String {
    let n = group_digits;
    let plural =
        |k: usize, one: &str, many: &str| format!("{} {}", n(k), if k == 1 { one } else { many });
    let mut total = format!("{} waiting", n(vm.total));
    if !vm.oldest.is_empty() {
        let at_least = if vm.oldest.starts_with('≥') {
            "at least "
        } else {
            ""
        };
        let words = age_words(&vm.oldest);
        let words = if words.ends_with("minutes") || words.ends_with("minute") || words.is_empty() {
            "under an hour".to_string()
        } else {
            words
        };
        total.push_str(&format!(", oldest {at_least}{words}"));
    }
    let find = |kind: ItemKind| vm.kinds.iter().find(|k| k.kind == kind);
    let more = vm.more_kinds.as_ref();
    let mut kinds: Vec<String> = vec![];
    if let Some(k) = find(ItemKind::Neil) {
        kinds.push(plural(k.n, "Neil item", "Neil items"));
    }
    if let Some(k) = find(ItemKind::Ask) {
        kinds.push(plural(k.n, "ask", "asks"));
        kinds.extend(k.here.map(|h| format!("{} here", n(h))));
    }
    if let Some(k) = find(ItemKind::Stuck) {
        kinds.push(format!("{} stuck", n(k.n)));
    }
    let boxed = |kind: ItemKind, from_more: Option<usize>| find(kind).map(|k| k.n).or(from_more);
    if let Some(c) = boxed(ItemKind::Pr, more.map(|m| m.prs)) {
        kinds.push(plural(c, "pull request", "pull requests"));
    }
    if let Some(c) = boxed(ItemKind::Run, more.map(|m| m.runs)) {
        kinds.push(plural(c, "run", "runs"));
    }
    if let Some(c) = boxed(ItemKind::Config, more.map(|m| m.config)) {
        kinds.push(plural(c, "config change", "config changes"));
    }
    let mut label = format!("{}. {total}.", vm.mode);
    if !kinds.is_empty() {
        label.push_str(&format!(" {}.", kinds.join(", ")));
    }
    if vm.opened > 0 {
        label.push_str(&format!(" {} opened.", n(vm.opened)));
    }
    if !vm.fleet.is_empty() {
        let fleet: Vec<String> = (vm.fleet.iter())
            .map(|f| format!("{} {}", f.number(), f.kind.word()))
            .collect();
        label.push_str(&format!(" {}.", fleet.join(", ")));
    }
    // A stale source chip reads `stale: cloud 7m`; a failed one has no age.
    for c in &vm.chips {
        let Some((name, age)) = c
            .text
            .strip_prefix("stale: ")
            .and_then(|t| t.split_once(' '))
        else {
            continue;
        };
        let words = age_words(age);
        if !words.is_empty() {
            label.push_str(&format!(" {name} states are {words} old."));
        }
    }
    label
}

#[cfg(test)]
mod label_tests {
    use super::*;

    fn seg(kind: ItemKind, n: usize, here: Option<usize>) -> KindSeg {
        KindSeg {
            kind,
            n,
            here,
            dim: false,
        }
    }

    fn vm() -> LineVm {
        LineVm {
            mode: "Triage".into(),
            total: 75,
            oldest: "≥ 2d".into(),
            kinds: vec![
                seg(ItemKind::Ask, 40, Some(10)),
                seg(ItemKind::Stuck, 23, None),
                seg(ItemKind::Pr, 9, None),
                seg(ItemKind::Run, 2, None),
                seg(ItemKind::Config, 1, None),
            ],
            more_kinds: None,
            words: true,
            opened: 0,
            fleet: vec![],
            profiles: vec![],
            source: None,
            chips: vec![],
            next: vec![],
            next_more: 0,
            on_stage: 0,
            usage: vec![],
        }
    }

    /// §16: the Line says every count in words.
    #[test]
    fn the_line_label_says_the_counts_in_words() {
        let mut v = vm();
        v.oldest = "2d".into();
        assert_eq!(
            aria_label(&v),
            "Triage. 75 waiting, oldest 2 days. 40 asks, 10 here, 23 stuck, 9 pull requests, \
             2 runs, 1 config change."
        );
        v.oldest = "≥ 1d".into();
        assert!(aria_label(&v).contains("oldest at least 1 day."));
        // Dropped kinds read the same.
        v.kinds.truncate(2);
        v.more_kinds = Some(MoreKinds {
            n: 12,
            prs: 9,
            runs: 2,
            config: 1,
            short: true,
        });
        assert!(aria_label(&v).ends_with("23 stuck, 9 pull requests, 2 runs, 1 config change."));
    }

    /// §16: written when a count changes, not when an age ticks.
    #[test]
    fn the_line_label_does_not_change_when_an_age_ticks() {
        let mut v = vm();
        let first = {
            v.oldest = "5m".into();
            aria_label(&v)
        };
        assert!(first.contains("oldest under an hour."));
        for age in ["6m", "59m", "12s"] {
            v.oldest = age.into();
            assert_eq!(aria_label(&v), first, "{age}");
        }
        v.oldest = "2h 10m".into();
        let hours = aria_label(&v);
        v.oldest = "2h 40m".into();
        assert_eq!(aria_label(&v), hours);
        assert!(hours.contains("oldest 2 hours."));
        v.total = 76;
        assert_ne!(aria_label(&v), hours);
    }

    #[test]
    fn a_stale_source_adds_how_old_its_states_are() {
        let mut v = vm();
        v.chips.push(Chip {
            text: "stale: cloud 6m".into(),
            tone: Tone::Warn,
            target: None,
        });
        assert!(aria_label(&v).ends_with(" cloud states are 6 minutes old."));
        v.chips[0].text = "stale: github failed".into();
        assert!(aria_label(&v).ends_with("1 config change."));
    }
}
