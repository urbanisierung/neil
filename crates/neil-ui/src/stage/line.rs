//! `LineVm`: the Line view-model (round3.md §2.3, round2.md §1.1). The Line is the one fixed
//! row of the stage layout: mode word, fleet counts, profiles, the next queue items, usage
//! and a few chips that exist only while true.
//!
//! Pure and feature-free. `LineVm` is `PartialEq`: the GUI writes its signal only when the
//! value changed (PLAN.md rule 5). Ages are computed against the last board read
//! (`UiState::rail_now`), so the value changes at most with a board read, a key or a
//! source-age tick.
//!
//! Redaction rule (round3.md §10): the Line is always visible, so it never holds question
//! text or command text. A `next` item is title · short repo · wait, nothing else.
use crate::{
    model::{Mode, UiState},
    rail::Bucket,
    registry::ViewId,
    view::char_em,
};
use neil_core::{SessionId, sync_status::Tone as SourceTone};

/// What the stage shows (the mode word when no input mode is on). Later phases pass the
/// stage's own kind; phase 1 passes `None` to [`line_vm`], which derives it from the view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageKind {
    Triage,
    /// The queue is empty.
    Ready,
    Focus,
    /// A lens, by name (shown in capitals).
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CountKind {
    /// Filled red square.
    Needs,
    /// Hollow yellow square.
    Stuck,
    Moving,
    Quiet,
}

impl CountKind {
    /// The word after the number (`4 need you`).
    pub fn word(self) -> &'static str {
        match self {
            CountKind::Needs => "need you",
            CountKind::Stuck => "stuck",
            CountKind::Moving => "moving",
            CountKind::Quiet => "quiet",
        }
    }
}

/// One fleet count. A zero count stays (stable frame) and is `dim`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count {
    pub kind: CountKind,
    pub n: usize,
    pub dim: bool,
}

impl Count {
    fn new(kind: CountKind, n: usize) -> Self {
        Count {
            kind,
            n,
            dim: n == 0,
        }
    }

    /// `1,725`.
    pub fn number(&self) -> String {
        group_digits(self.n)
    }
}

/// A profile on the Line: its label and how many of its sessions wait.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileSeg {
    pub name: String,
    pub label: String,
    pub waiting: usize,
    /// New sessions run under it.
    pub active: bool,
}

/// One `next` item: title · short repo · wait. Never the question (redaction rule).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextItem {
    pub id: SessionId,
    pub title: String,
    /// Short repo (`api` of `acme/api`); may be empty.
    pub repo: String,
    /// `4m`, `now`; empty when unknown.
    pub wait: String,
}

impl NextItem {
    /// `Bump dependencies · web · 1m`.
    pub fn text(&self) -> String {
        [&self.title, &self.repo, &self.wait]
            .into_iter()
            .filter(|s| !s.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" · ")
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

/// An extra chip; exists only while its condition is true.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub text: String,
    pub tone: Tone,
}

/// The Line, left to right. What [`fit_line`] returns holds only what is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineVm {
    /// `TRIAGE`, `FOCUS`, `TERMINAL`, `INPUT`, `COMMAND`, `HELP`, `READY` or a lens name.
    pub mode: String,
    /// Needs-you and stuck first (never dropped), then moving and quiet.
    pub counts: Vec<Count>,
    /// The counts carry their words (`4 need you`); without, the marks alone tell them apart.
    pub count_words: bool,
    /// Empty with one profile. Active profile first.
    pub profiles: Vec<ProfileSeg>,
    /// At most [`NEXT_MAX`] items.
    pub next: Vec<NextItem>,
    /// `+n`: waiting items not listed in `next`.
    pub next_more: usize,
    /// `5h`, then `7d`. Empty when usage is unknown (never shown as zero).
    pub usage: Vec<UsageSeg>,
    pub chips: Vec<Chip>,
}

/// Items `next` lists before `+n`.
pub const NEXT_MAX: usize = 3;
/// Characters of a `next` title and of a filter text before the cut.
const TITLE_MAX: usize = 28;
const FILTER_MAX: usize = 24;

fn group_digits(n: usize) -> String {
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

/// The mode word. An input mode wins over the stage kind.
fn mode_word(st: &UiState, stage: &StageKind) -> String {
    if st.help {
        return "HELP".into();
    }
    match &st.mode {
        Mode::Terminal { .. } => "TERMINAL".into(),
        Mode::Palette => "COMMAND".into(),
        Mode::LineInput { .. }
        | Mode::Wizard
        | Mode::Filter
        | Mode::Note { .. }
        | Mode::Snooze { .. }
        | Mode::Narro { .. }
        | Mode::Search
        | Mode::AnuCompose { .. }
        | Mode::ViewEdit
        | Mode::Diary { .. }
        | Mode::GroupName { .. } => "INPUT".into(),
        Mode::Normal
        | Mode::Confirm(_)
        | Mode::Notices
        | Mode::Inbox
        | Mode::AnuPreview { .. }
        | Mode::MoveTo { .. } => match stage {
            StageKind::Triage => "TRIAGE".into(),
            StageKind::Ready => "READY".into(),
            StageKind::Focus => "FOCUS".into(),
            StageKind::Lens(name) => name.to_uppercase(),
        },
    }
}

/// Needs-you, stuck, moving, quiet from the rail facts of the last board read (archived
/// sessions are in none; a session ready for review counts as moving). Before the first
/// facts, only needs-you is known (from the board).
fn counts(st: &UiState) -> [usize; 4] {
    if st.rail.is_empty() {
        return [st.all.needs_me.len(), 0, 0, 0];
    }
    let mut c = [0usize; 4];
    for f in st.rail.values().filter(|f| !f.archived) {
        c[match f.bucket {
            Bucket::Needs => 0,
            Bucket::Stuck => 1,
            Bucket::Ready | Bucket::Moving => 2,
            Bucket::Quiet => 3,
        }] += 1;
    }
    c
}

fn profiles(st: &UiState) -> Vec<ProfileSeg> {
    if !crate::profiles::multi(st) {
        return vec![];
    }
    let mut v: Vec<ProfileSeg> = st
        .profiles
        .iter()
        .map(|p| ProfileSeg {
            name: p.name.clone(),
            label: p.label.clone(),
            waiting: st
                .waiting_by_profile
                .iter()
                .find(|(n, _)| *n == p.name)
                .map_or(0, |(_, n)| *n),
            active: p.name == st.profile,
        })
        .collect();
    // Stable: the active profile first, the others in display order.
    v.sort_by_key(|p| !p.active);
    v
}

/// The first items of the inbox order (longest waiting first), from the rail facts: title,
/// short repo and wait only.
fn next(st: &UiState) -> (Vec<NextItem>, usize) {
    let order = crate::inbox::order(st);
    let items = order
        .iter()
        .take(NEXT_MAX)
        .map(|id| {
            let f = st.rail.get(id);
            let since = st
                .inbox_waits
                .get(id)
                .copied()
                .or_else(|| f.map(|f| f.since))
                .unwrap_or(0);
            let title = match f {
                Some(f) => f.title.clone(),
                None => st
                    .board
                    .find(id)
                    .map(|n| crate::rail::clean_title(&n.title))
                    .unwrap_or_default(),
            };
            let repo = match f {
                Some(f) => f.repo.clone(),
                None => st
                    .board
                    .find(id)
                    .and_then(|n| n.repo.as_deref())
                    .map(crate::rail::short_repo)
                    .unwrap_or("")
                    .to_string(),
            };
            NextItem {
                id: id.clone(),
                title: crate::view::clip(&title, TITLE_MAX),
                repo,
                wait: crate::rail::age(st.rail_now, since),
            }
        })
        .collect();
    (items, order.len().saturating_sub(NEXT_MAX))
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

fn chips(st: &UiState) -> Vec<Chip> {
    let mut v = vec![];
    let mut chip = |text: String, tone| v.push(Chip { text, tone });
    if crate::views::settings::changes(st) > 0 {
        chip("settings: unsaved".into(), Tone::Warn);
    }
    if st.profile_only && crate::profiles::multi(st) {
        chip(
            format!("profile filter: {}", crate::profiles::active_label(st)),
            Tone::Plain,
        );
    }
    // The filter of what is on screen: the fleet filter, or the lens list's own.
    let filter = match st.view {
        ViewId::Sessions => st.query.as_str(),
        v => crate::views::list_of(st, v).filter.as_str(),
    }
    .trim();
    if !filter.is_empty() {
        chip(
            format!("filter: {}", crate::view::clip(filter, FILTER_MAX)),
            Tone::Plain,
        );
    }
    // `source_ages` texts are "cloud 7m" or "cloud: {error}"; the Line names the source and
    // its age only, never the error text.
    for (text, tone) in &st.source_ages {
        match tone {
            SourceTone::Quiet => {}
            SourceTone::Stale => chip(format!("stale: {text}"), Tone::Warn),
            SourceTone::Failed => {
                let source = text.split(':').next().unwrap_or(text).trim();
                chip(format!("stale: {source} failed"), Tone::Hot);
            }
        }
    }
    v
}

/// The whole Line for the UI state, nothing dropped yet ([`fit_line`] does that).
/// `stage`: what the stage shows; `None` (phase 1) derives it: the Sessions view is Triage,
/// or Ready while nothing needs you and nothing is stuck; any other view is its lens.
pub fn line_vm(st: &UiState, stage: Option<StageKind>) -> LineVm {
    let c = counts(st);
    let stage = stage.unwrap_or_else(|| match st.view {
        ViewId::Sessions if c[0] + c[1] == 0 => StageKind::Ready,
        ViewId::Sessions => StageKind::Triage,
        v => StageKind::Lens(v.label().into()),
    });
    let (next, next_more) = next(st);
    LineVm {
        mode: mode_word(st, &stage),
        counts: vec![
            Count::new(CountKind::Needs, c[0]),
            Count::new(CountKind::Stuck, c[1]),
            Count::new(CountKind::Moving, c[2]),
            Count::new(CountKind::Quiet, c[3]),
        ],
        count_words: true,
        profiles: profiles(st),
        next,
        next_more,
        usage: usage(st),
        chips: chips(st),
    }
}

// ---- fitting ----

/// What the Line gives up when narrow, in this order (round2.md §1.1). The mode word,
/// needs-you and stuck are never dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    Next,
    Quiet,
    Moving,
    CountWords,
    Usage7d,
    OtherProfiles,
}

impl Drop {
    pub const ORDER: [Drop; 6] = [
        Drop::Next,
        Drop::Quiet,
        Drop::Moving,
        Drop::CountWords,
        Drop::Usage7d,
        Drop::OtherProfiles,
    ];

    /// Take this segment out of `vm`.
    pub fn apply(self, vm: &mut LineVm) {
        match self {
            Drop::Next => {
                vm.next.clear();
                vm.next_more = 0;
            }
            Drop::Quiet => vm.counts.retain(|c| c.kind != CountKind::Quiet),
            Drop::Moving => vm.counts.retain(|c| c.kind != CountKind::Moving),
            Drop::CountWords => vm.count_words = false,
            Drop::Usage7d => vm.usage.retain(|u| u.label != "7d"),
            Drop::OtherProfiles => vm.profiles.retain(|p| p.active),
        }
    }
}

/// Line measures (round3.md §2.2; mockups/round2/stage.css `.line`), logical px at 100 % zoom.
const PAD_X: f32 = 8.0 + 12.0;
const GAP: f32 = 16.0;
const FONT: f32 = 12.0;
const BADGE_FONT: f32 = 10.0;
/// Mark (8 px square or dot) and its gap to the number.
const MARK: f32 = 8.0 + 6.0;
const CHIP_PAD: f32 = 10.0 * 2.0 + 2.0;
/// Estimates err on the wide side (as `hints.rs`).
const SLACK: f32 = 1.05;

/// `char_em`, but for the Line's own separators and marks, which are narrow (it counts
/// every non-ASCII character as a full em).
fn em(c: char) -> f32 {
    match c {
        '·' => 0.36,
        '›' => 0.5,
        '▾' => 0.6,
        c => char_em(c),
    }
}

fn text_px(s: &str, font: f32) -> f32 {
    s.chars().map(em).sum::<f32>() * font * SLACK
}

/// Estimated width of the Line as `vm` holds it: blitz clips what overflows mid-word, so
/// whole segments go instead ([`fit_line`]).
pub fn line_px(vm: &LineVm) -> f32 {
    // `Neil ▾` button, then the mode badge (bold mono, +0.06 em tracking, 8 px side padding).
    let mut segs = vec![
        9.0 * 2.0 + 2.0 + text_px("Neil ▾", FONT),
        16.0 + vm.mode.chars().count() as f32 * BADGE_FONT * (0.602 + 0.06) * SLACK,
    ];
    for c in &vm.counts {
        let words = if vm.count_words {
            text_px(" ", FONT) + text_px(c.kind.word(), FONT)
        } else {
            0.0
        };
        segs.push(MARK + text_px(&c.number(), FONT) + words);
    }
    if !vm.profiles.is_empty() {
        let mut w = text_px(" · ", FONT) * (vm.profiles.len() - 1) as f32;
        for p in &vm.profiles {
            w += text_px(&p.label, FONT);
            if p.waiting > 0 {
                w += 6.0 + MARK + text_px(&group_digits(p.waiting), FONT);
            }
        }
        segs.push(w);
    }
    if !vm.next.is_empty() {
        let mut w = text_px("next", FONT);
        for n in &vm.next {
            w += text_px(" › ", FONT) + text_px(&n.text(), FONT);
        }
        if vm.next_more > 0 {
            w += text_px(" › +", FONT) + text_px(&group_digits(vm.next_more), FONT);
        }
        segs.push(w);
    }
    if !vm.usage.is_empty() {
        let mut w = text_px(" · ", FONT) * (vm.usage.len() - 1) as f32;
        for u in &vm.usage {
            w += text_px(&u.label, FONT) + text_px(" 100%", FONT);
        }
        segs.push(w);
    }
    for c in &vm.chips {
        segs.push(CHIP_PAD + text_px(&c.text, FONT));
    }
    PAD_X + segs.iter().sum::<f32>() + GAP * (segs.len() - 1) as f32
}

/// Fit the Line into a window `width_px` wide (logical px at 100 % zoom). First `next`
/// lists fewer items (the rest counts into `+n`), down to one; then whole segments go in
/// [`Drop::ORDER`] until the estimate fits. What cannot be dropped stays even when nothing
/// fits.
pub fn fit_line(mut vm: LineVm, width_px: f32) -> LineVm {
    while vm.next.len() > 1 && line_px(&vm) > width_px {
        vm.next.pop();
        vm.next_more += 1;
    }
    for d in Drop::ORDER {
        if line_px(&vm) <= width_px {
            break;
        }
        d.apply(&mut vm);
    }
    vm
}

/// What a screen reader hears for the Line: the mode word and the counts in words, zero
/// counts included (`TRIAGE: 4 need you, 2 stuck, 12 moving, 0 quiet`). Never question text.
pub fn aria_label(vm: &LineVm) -> String {
    let counts = vm
        .counts
        .iter()
        .map(|c| format!("{} {}", c.number(), c.kind.word()))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{}: {counts}", vm.mode)
}
