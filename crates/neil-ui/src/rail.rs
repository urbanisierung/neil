//! The round-3 rail (docs/design/ui-redesign/round-3.md §3.2, D3-D7, D14, D15, D18): one
//! line per session, NEEDS YOU and STUCK sections on top, a ready line, groups with a quiet
//! fold, a last line. Pure: [`facts`] runs in the board read (blocking thread), [`shape`]
//! turns the tree rows of [`crate::view::fleet_rows_with`] into the rail. Without facts
//! (tests, first frame) the tree rows pass through unchanged.
use crate::view::FleetRow;
use neil_board::SessionView;
use neil_core::{Light, Location, SessionId};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A session counts as moving while its last change is younger than this (D4; the spec's
/// `max(15 min, 3 × poll interval)` with the poll interval inside 5 min).
pub const MOVING_SECS: i64 = 15 * 60;
/// "Seen": selected this long with the window focused (D18).
pub const SEEN_MS: u64 = 1500;
/// Rail row heights (logical px).
pub const ROW_PX: f32 = 24.0;
pub const ATT_PX: f32 = 40.0;
pub const LAST_PX: f32 = 22.0;
/// Share of the rail the attention sections may take (D14).
pub const ATTENTION_SHARE: f32 = 0.6;

/// Where a session is listed (once).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Bucket {
    Needs,
    Stuck,
    Ready,
    Moving,
    #[default]
    Quiet,
}

/// The row mark (D4): change, not capability.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mark {
    /// Red square: waits for you.
    Blocked,
    /// Yellow square: stuck.
    Stuck,
    /// Blue dot: ready for review.
    Ready,
    /// Green dot: changed within [`MOVING_SECS`].
    Flowing,
    /// Ring: no change for longer.
    #[default]
    Rest,
}

impl Mark {
    pub fn class(self) -> &'static str {
        match self {
            Mark::Blocked => "m-blocked",
            Mark::Stuck => "m-stuck",
            Mark::Ready => "m-ready",
            Mark::Flowing => "m-flow",
            Mark::Rest => "m-rest",
        }
    }
}

/// Check square at the right of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Check {
    Ok,
    Failed,
    Running,
}

impl Check {
    pub fn class(self) -> &'static str {
        match self {
            Check::Ok => "ck-ok",
            Check::Failed => "ck-failed",
            Check::Running => "ck-running",
        }
    }
}

/// Section of the attention part of the rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    Needs,
    Stuck,
}

/// A rail stop that is not a session (§4: `j` / `k` stop on these too). Selecting one
/// shows the table (WP7).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stop {
    Head(Section),
    More(Section),
    Ready,
    /// Quiet fold of a group (group key).
    Fold(String),
    /// Group head (group key).
    Group(String),
}

/// What the rail knows of one session, computed in the board read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fact {
    pub bucket: Bucket,
    pub mark: Mark,
    /// Newest change (unix s; 0 = unknown).
    pub last_change: i64,
    /// Last seen (stored or in memory).
    pub seen: Option<i64>,
    /// Age anchor (D5): since it asked for a waiting row, else the last change.
    pub since: i64,
    /// Short repo ("api" of "acme/api").
    pub repo: String,
    /// The repository as the session gives it ("acme/api"); empty with none. The Sessions
    /// lens names its groups by it (stage-spec §9.3).
    pub repo_full: String,
    /// What a section row's sub-line says after the repo (D7).
    pub cause: String,
    pub check: Option<Check>,
    pub pinned: bool,
    pub discovered: bool,
    pub local: bool,
    /// First PR number.
    pub pr: Option<u64>,
    pub branch: Option<String>,
    pub title: String,
    pub archived: bool,
    /// A waiting session that needs a permission, not an answer (§3.3 bucket table).
    pub permission: bool,
    /// Muted, or snoozed at the board read.
    pub hushed: bool,
    /// Its process ended (status not running).
    pub ended: bool,
    /// Unix time of the last terminal output of a session that stalled: the stall fact
    /// (`vt.stall`, [`stalled_output_at`]); 0 = not known or not stalled. `last_change` is
    /// the newest event of any kind (a note, a pin, the stall event itself), so "no output
    /// for N" is counted from here ([`mark_stalls`]).
    pub output_at: i64,
    /// What Neil read of the screen, when the state says it could not read it well
    /// (improve 11.3): the stage names it in its own words.
    pub screen: ScreenHint,
    /// Live children that wait on someone (`SessionFacts::blocked_children`).
    pub blocks: u32,
}

/// A screen state that the stage names in its own words (stage-spec §6.1, §17; improve
/// 11.3). From the session's state, in the board read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScreenHint {
    #[default]
    Read,
    /// `unknown_screen`: a hook said a prompt is up and Neil read none off the screen (a
    /// claude version it does not know). It needs the person.
    Unreadable,
    /// `maybe_waiting`: a quiet screen with the cursor showing. A low-confidence hint, gone
    /// with the next output; it needs no one and is in no count.
    MaybeWaiting,
}

impl ScreenHint {
    pub fn of(state: &str) -> ScreenHint {
        match state {
            "unknown_screen" => ScreenHint::Unreadable,
            "maybe_waiting" => ScreenHint::MaybeWaiting,
            _ => ScreenHint::Read,
        }
    }
}

/// Which sessions the ACTIVE section lists (`[rail]` config; docs/design/sidebar-relevance.md).
/// The rest sits in collapsed, counted groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Relevance {
    /// A session changed this recently (s) stays active; 0 = only running ones.
    pub recent_secs: i64,
    /// Pinned sessions always stay active.
    pub pinned: bool,
    /// Muted or snoozed sessions may be active.
    pub muted: bool,
    /// The collapsed groups are flat status groups instead of repo / user groups
    /// ([`GroupBy::Status`]). Set from the UI state, not from the config file.
    pub by_status: bool,
}

/// How the groups under ACTIVE are split (`rail.group_by`; the sidebar switch).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroupBy {
    #[default]
    Repo,
    Status,
}

impl GroupBy {
    pub fn of(s: &str) -> Self {
        if s == "status" {
            Self::Status
        } else {
            Self::Repo
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Repo => Self::Status,
            Self::Status => Self::Repo,
        }
    }
    pub fn word(self) -> &'static str {
        match self {
            Self::Repo => "repo",
            Self::Status => "status",
        }
    }
}

/// A session with no change for this long counts as stale in the status groups.
pub const STALE_SECS: i64 = 7 * 24 * 3600;

/// Status groups of the status mode, in display order.
pub const STATUS_GROUPS: [(&str, &str); 5] = [
    ("status:idle", "Idle"),
    ("status:done", "Done"),
    ("status:stale", "Stale"),
    ("status:archived", "Archived"),
    ("status:muted", "Muted"),
];

/// Index into [`STATUS_GROUPS`] of a session outside ACTIVE and the attention sections.
pub fn status_idx(f: &Fact, now: i64) -> usize {
    if f.archived {
        3
    } else if f.hushed {
        4
    } else if f.ended {
        1
    } else if f.last_change > 0 && now - f.last_change >= STALE_SECS {
        2
    } else {
        0
    }
}

/// The repo as a short tag after a title in the status groups (10 chars at most).
fn repo_tag(repo: &str) -> String {
    if repo.chars().count() <= 10 {
        return repo.into();
    }
    let mut t: String = repo.chars().take(9).collect();
    t.push('…');
    t
}

/// Group key of a session in the status mode.
pub fn status_key(f: &Fact, now: i64) -> &'static str {
    STATUS_GROUPS[status_idx(f, now)].0
}

impl Default for Relevance {
    fn default() -> Self {
        Self {
            recent_secs: 2 * 3600,
            pinned: true,
            muted: false,
            by_status: false,
        }
    }
}

impl Relevance {
    /// From `[rail]`; `None` when `relevance = false` (groups open, the older rail).
    pub fn of(c: &neil_core::config::RailCfg) -> Option<Self> {
        c.relevance.then(|| Self {
            recent_secs: i64::from(c.recent_mins) * 60,
            pinned: c.pinned_active,
            muted: c.muted_active,
            by_status: GroupBy::of(&c.group_by) == GroupBy::Status,
        })
    }
}

/// A session for the ACTIVE section: running or changed within the window, or pinned; never
/// archived; muted and snoozed ones only when the config says so. Needs-you, stuck and ready
/// sessions have their own lines and are not asked. Evaluated against the board read's time,
/// so a session leaves ACTIVE with a board read, never with a timer.
pub fn active(f: &Fact, rel: &Relevance, now: i64) -> bool {
    if f.archived {
        return false;
    }
    if f.pinned && rel.pinned {
        return true;
    }
    if f.hushed && !rel.muted {
        return false;
    }
    f.bucket == Bucket::Moving
        || (rel.recent_secs > 0 && f.last_change > 0 && now - f.last_change < rel.recent_secs)
}

/// Stable 64-bit key of a group key (FNV-1a): the remembered open groups are stored as these
/// numbers, never as text (`prefs.rs`).
pub fn key_hash(k: &str) -> u64 {
    k.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Marks the waiting sessions whose prompt is a permission (see `needs::is_permission`):
/// their sub-line says so and the bucket table counts them apart.
pub fn mark_permissions(facts: &mut Facts, perms: &std::collections::BTreeSet<SessionId>) {
    for (id, f) in facts.iter_mut() {
        f.permission = f.bucket == Bucket::Needs && perms.contains(id);
        if f.permission {
            f.cause = "needs a permission".into();
        }
    }
}

/// The time of the last terminal output of a session whose terminal stalled, from its
/// events (oldest first): the newest `vt.stall` says for how many seconds there was no
/// output when it was recorded. `None`: no stall fact, or output after it (`vt.resumed`,
/// `vt.activity`).
pub fn stalled_output_at(events: &[neil_core::Event]) -> Option<i64> {
    let e = (events.iter().rev())
        .find(|e| matches!(e.kind.as_str(), "vt.stall" | "vt.resumed" | "vt.activity"))?;
    let secs = e.data["secs"].as_i64().unwrap_or(0).max(0);
    (e.kind == "vt.stall").then(|| e.ts.unix_timestamp() - secs)
}

/// Set [`Fact::output_at`] of the stuck sessions in `stalls` ([`stalled_output_at`]).
pub fn mark_stalls(facts: &mut Facts, stalls: &BTreeMap<SessionId, i64>) {
    for (id, f) in facts.iter_mut() {
        f.output_at = match f.bucket {
            Bucket::Stuck => stalls.get(id).copied().unwrap_or(0),
            _ => 0,
        };
    }
}

pub type Facts = HashMap<SessionId, Fact>;

/// Age text (D5): "now" under a minute, then minutes, hours, days. No seconds in the rail.
pub fn age(now: i64, since: i64) -> String {
    if since <= 0 {
        return String::new();
    }
    let s = now.saturating_sub(since).max(0) as u64;
    if s < 60 {
        "now".into()
    } else {
        crate::model::fmt_age(s)
    }
}

/// Last part of `owner/repo`.
pub fn short_repo(repo: &str) -> &str {
    repo.rsplit('/').next().unwrap_or(repo)
}

/// Clean a rail title (round 1 §4.2 item 3): strip a branch prefix (`claude/…`), turn a bare
/// branch slug into words, strip a conventional-commit prefix (`feat(cloud): `).
pub fn clean_title(t: &str) -> String {
    let mut s = t.trim();
    // "claude/fix-retry" or "feature/x": a branch, not a sentence.
    if !s.contains(' ')
        && let Some((head, rest)) = s.split_once('/')
        && !head.is_empty()
        && !rest.is_empty()
        && head
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        s = rest;
    }
    // Conventional-commit prefix: `type(scope)!: `.
    if let Some((head, rest)) = s.split_once(": ") {
        let kind = head.split('(').next().unwrap_or(head).trim_end_matches('!');
        let scope_ok = head
            .find('(')
            .is_none_or(|i| head[i..].trim_end_matches('!').ends_with(')'));
        if !kind.is_empty()
            && kind.len() <= 10
            && kind.bytes().all(|b| b.is_ascii_lowercase())
            && scope_ok
            && !rest.trim().is_empty()
        {
            s = rest.trim();
        }
    }
    if !s.contains(' ') && s.contains(['-', '_']) && !s.contains('.') {
        let words = s.replace(['-', '_'], " ");
        let mut c = words.chars();
        return match c.next() {
            Some(f) => f.to_uppercase().chain(c).collect(),
            None => String::new(),
        };
    }
    s.to_string()
}

fn failing_pr(v: &SessionView) -> Option<u64> {
    v.prs
        .iter()
        .find(|p| p.light == Light::Red)
        .map(|p| p.number)
}

/// Bucket of a session (where the rail lists it).
pub fn bucket(v: &SessionView, now: i64) -> Bucket {
    let st = v.facts.state.as_str();
    if v.facts.light == Light::Yellow
        || st == "cloud_failed"
        || (v.facts.status == "failed")
        || failing_pr(v).is_some()
    {
        return Bucket::Stuck;
    }
    if v.facts.light == Light::Red {
        return Bucket::Needs;
    }
    if st == "cloud_pr" || v.prs.iter().any(|p| p.light == Light::Blue) {
        return Bucket::Ready;
    }
    if matches!(v.facts.light, Light::Green | Light::Pending)
        || (v.last_change > 0 && now - v.last_change < MOVING_SECS)
    {
        return Bucket::Moving;
    }
    Bucket::Quiet
}

/// The mark of a bucket.
pub fn mark_of(b: Bucket) -> Mark {
    match b {
        Bucket::Needs => Mark::Blocked,
        Bucket::Stuck => Mark::Stuck,
        Bucket::Ready => Mark::Ready,
        Bucket::Moving => Mark::Flowing,
        Bucket::Quiet => Mark::Rest,
    }
}

/// Facts for every session: one pass, no I/O. `waits`: since when a waiting session waits;
/// `seen`: "seen" times kept in memory (newer than the stored ones until the next sync).
pub fn facts(
    views: &[SessionView],
    waits: &BTreeMap<SessionId, i64>,
    seen: &BTreeMap<SessionId, i64>,
    now: i64,
) -> Facts {
    views
        .iter()
        .map(|v| {
            let b = bucket(v, now);
            let mark = mark_of(b);
            let local = v.location == Location::Local;
            let since = match b {
                Bucket::Needs => waits.get(&v.facts.id).copied().unwrap_or(v.last_change),
                _ => v.last_change,
            };
            let cause = match b {
                Bucket::Needs => match v.facts.state.as_str() {
                    "needs_me" => "waits for an answer".to_string(),
                    "cloud_waiting" => "waits for you".to_string(),
                    s => crate::view::state_label(s),
                },
                Bucket::Stuck => match failing_pr(v) {
                    Some(n) => format!("CI failed · #{n}"),
                    None if v.facts.state == "cloud_failed" || v.facts.status == "failed" => {
                        "failed".into()
                    }
                    None => match age(now, v.last_change).as_str() {
                        "" | "now" => crate::view::state_label(&v.facts.state),
                        a => format!("no output for {a}"),
                    },
                },
                _ => String::new(),
            };
            let check = v.prs.first().and_then(|p| match p.light {
                Light::Green | Light::Blue => Some(Check::Ok),
                Light::Red => Some(Check::Failed),
                Light::Pending | Light::Yellow => Some(Check::Running),
                _ => None,
            });
            let stored = v.last_seen;
            let mem = seen.get(&v.facts.id).copied();
            let f = Fact {
                bucket: b,
                mark,
                last_change: v.last_change,
                seen: stored.max(mem),
                since,
                repo: v.facts.repo.as_deref().map(short_repo).unwrap_or("").into(),
                repo_full: v.facts.repo.clone().unwrap_or_default(),
                cause,
                check,
                pinned: v.overlay.pinned,
                discovered: v.discovered,
                local,
                pr: v.prs.first().map(|p| p.number),
                branch: v.branch.clone(),
                title: clean_title(&v.title),
                archived: v.archived,
                permission: false,
                hushed: v.overlay.muted || v.overlay.snooze_until.is_some_and(|t| t > now),
                ended: v.facts.status != "running",
                output_at: 0,
                screen: ScreenHint::of(&v.facts.state),
                blocks: v.facts.blocked_children,
            };
            (v.facts.id.clone(), f)
        })
        .collect()
}

/// Fold rule (WP4): quiet, not pinned, and unchanged since seen. A session quiet when it was
/// discovered and never seen starts folded.
pub fn folds(f: &Fact) -> bool {
    f.bucket == Bucket::Quiet
        && !f.pinned
        && match f.seen {
            Some(s) => f.last_change <= s,
            None => f.discovered,
        }
}

/// Unread dot (D6): changed since you looked.
pub fn unread(f: &Fact) -> bool {
    f.seen.is_some_and(|s| f.last_change > s)
}

/// D18: a session counts as seen once it stayed selected [`SEEN_MS`] with the window
/// focused. Fed by the shell; returns the session once when it becomes seen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeenClock {
    cur: Option<(SessionId, u64)>,
    done: bool,
}

impl SeenClock {
    pub fn tick(
        &mut self,
        sel: Option<&SessionId>,
        focused: bool,
        now_ms: u64,
    ) -> Option<SessionId> {
        let Some(sel) = sel.filter(|_| focused) else {
            self.cur = None;
            return None;
        };
        match &self.cur {
            Some((id, _)) if id == sel => {}
            _ => {
                self.cur = Some((sel.clone(), now_ms));
                self.done = false;
            }
        }
        let (id, t0) = self.cur.as_ref()?;
        if !self.done && now_ms.saturating_sub(*t0) >= SEEN_MS {
            self.done = true;
            return Some(id.clone());
        }
        None
    }

    /// Milliseconds until the running selection counts as seen (0: nothing pending), for
    /// the shell's next wake-up.
    pub fn left_ms(&self, now_ms: u64) -> u32 {
        match &self.cur {
            Some((_, t0)) if !self.done => {
                SEEN_MS.saturating_sub(now_ms.saturating_sub(*t0)).max(1) as u32
            }
            _ => 0,
        }
    }
}

/// Inputs of [`shape`] besides the tree rows.
pub struct Cx<'a> {
    pub facts: &'a Facts,
    pub now: i64,
    pub selected: Option<&'a SessionId>,
    pub stop: Option<&'a Stop>,
    /// Groups whose quiet fold `l` opened for this run.
    pub open: &'a BTreeSet<String>,
    pub marked: &'a BTreeSet<SessionId>,
    /// Rail height (logical px); 0 = unknown (no budget, nothing closes).
    pub avail: f32,
    /// ACTIVE section and collapsed groups; `None` = groups open with quiet folds.
    pub rel: Option<Relevance>,
    /// Groups the user opened ([`key_hash`] of the key); with `rel`, every other group is
    /// collapsed.
    pub kept: &'a BTreeSet<u64>,
    /// Order by name (rows keep their place) instead of by recency.
    pub stable: bool,
}

/// What the attention budget gives each section (D14): rows shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub needs: usize,
    pub stuck: usize,
}

fn section_px(shown: usize, total: usize) -> f32 {
    if total == 0 {
        return 0.0;
    }
    ROW_PX + shown as f32 * ATT_PX + if shown < total { ROW_PX } else { 0.0 }
}

fn fit_rows(px: f32, total: usize) -> usize {
    if total == 0 || section_px(total, total) <= px {
        return total;
    }
    (((px - 2.0 * ROW_PX) / ATT_PX).floor().max(1.0) as usize).min(total)
}

/// D14: NEEDS YOU and STUCK together get at most 60 % of the rail; NEEDS YOU up to two
/// thirds of that while something is stuck; what one section leaves goes to the other.
pub fn budget(avail: f32, needs: usize, stuck: usize) -> Budget {
    if avail <= 0.0 {
        return Budget { needs, stuck };
    }
    let att = avail * ATTENTION_SHARE;
    let ncap = if stuck > 0 { att * 2.0 / 3.0 } else { att };
    let mut n = fit_rows(ncap, needs);
    let s = fit_rows(att - section_px(n, needs), stuck);
    if n < needs {
        n = fit_rows(att - section_px(s, stuck), needs);
    }
    Budget { needs: n, stuck: s }
}

fn line(kind: crate::view::RowKind, title: String, stop: Option<Stop>, sel: bool) -> FleetRow {
    FleetRow {
        kind,
        title,
        selected: sel,
        stop,
        shaped: true,
        ..FleetRow::blank()
    }
}

/// Counts for the last line and the tables.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    pub rows: Vec<FleetRow>,
    pub sessions: usize,
    pub folded: usize,
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The rail: sections, ready line, groups with folds, last line. Without facts the tree rows
/// come back unchanged.
pub fn shape(tree: Vec<FleetRow>, cx: &Cx) -> Vec<FleetRow> {
    shape_full(tree, cx).rows
}

/// [`shape`] with its counts.
pub fn shape_full(tree: Vec<FleetRow>, cx: &Cx) -> Shape {
    use crate::view::RowKind as K;
    if cx.facts.is_empty() {
        return Shape {
            rows: tree,
            ..Shape::default()
        };
    }
    /// A session row with its subagent leaves (relevance mode).
    type Unit = (FleetRow, Vec<FleetRow>);
    #[derive(Default)]
    struct G {
        head: FleetRow,
        rows: Vec<FleetRow>,
        folded: usize,
        newest: i64,
        moving: usize,
        quiet: usize,
        // relevance mode
        units: Vec<Unit>,
        open: bool,
        active: usize,
        idle: usize,
        done: usize,
        new: usize,
    }
    /// Where the last session row went: its leaves follow it.
    #[derive(Clone, Copy, PartialEq)]
    enum Dest {
        None,
        Active,
        Group,
    }
    let rel = cx.rel;
    let status = rel.is_some_and(|r| r.by_status);
    // Status mode: flat groups by status, units and counts per group.
    let mut st_units: [Vec<Unit>; 5] = Default::default();
    let mut st_n = [0usize; 5];
    let mut st_new = [0usize; 5];
    let mut cur_st = 0usize;
    let mut groups: Vec<G> = vec![];
    let (mut needs, mut stuck, mut ready): (Vec<FleetRow>, Vec<FleetRow>, Vec<i64>) =
        (vec![], vec![], vec![]);
    let mut active_units: Vec<Unit> = vec![];
    let mut dest = Dest::None;
    let mut sessions = 0usize;
    let mut skip_below: Option<u8> = None;
    for mut r in tree {
        if r.id.is_none() && r.leaf.is_none() {
            let open = rel.is_none() || cx.kept.contains(&key_hash(&r.key));
            groups.push(G {
                head: r,
                open,
                ..G::default()
            });
            skip_below = None;
            dest = Dest::None;
            continue;
        }
        let Some(g) = groups.last_mut() else { continue };
        if let Some(d) = skip_below {
            if r.depth > d {
                continue;
            }
            skip_below = None;
        }
        let Some(id) = r.id.as_ref() else {
            // subagent leaf: stays under its session
            r.shaped = true;
            if rel.is_some() {
                // only running subagents are relevant
                if r.leaf.as_ref().is_some_and(|l| !l.running) {
                    continue;
                }
                r.depth = 1;
                match dest {
                    Dest::Active => active_units.last_mut().map(|u| u.1.push(r)),
                    Dest::Group if status => st_units[cur_st].last_mut().map(|u| u.1.push(r)),
                    Dest::Group => g.units.last_mut().map(|u| u.1.push(r)),
                    Dest::None => None,
                };
            } else {
                g.rows.push(r);
            }
            continue;
        };
        sessions += 1;
        let Some(f) = cx.facts.get(id) else {
            r.shaped = true;
            if rel.is_some() {
                r.depth = 0;
                if status {
                    cur_st = 0;
                    st_n[0] += 1;
                    st_units[0].push((r, vec![]));
                } else {
                    g.units.push((r, vec![]));
                }
                dest = Dest::Group;
            } else {
                g.rows.push(r);
            }
            continue;
        };
        dest = Dest::None;
        let selected = cx.selected == Some(id);
        let keep = selected || cx.marked.contains(id);
        // Rows that end as a count (ready for review, folded) are settled before the row is
        // filled: most of a large fleet folds, and filling costs a title copy and an age
        // string per row (every frame).
        let attention = matches!(f.bucket, Bucket::Needs | Bucket::Stuck) && !f.archived;
        if f.bucket == Bucket::Ready && !f.archived && !keep {
            ready.push(f.since);
            continue;
        }
        // Relevance mode: a session outside ACTIVE in a closed group is only counted.
        let is_active =
            !attention && f.bucket != Bucket::Ready && rel.is_some_and(|rl| active(f, &rl, cx.now));
        if let Some(_rl) = rel
            && !attention
            && !is_active
            && f.bucket != Bucket::Ready
        {
            if status {
                let si = status_idx(f, cx.now);
                st_n[si] += 1;
                st_new[si] += usize::from(unread(f));
                cur_st = si;
                if !keep && !cx.kept.contains(&key_hash(STATUS_GROUPS[si].0)) {
                    continue;
                }
            } else {
                if f.ended {
                    g.done += 1;
                } else {
                    g.idle += 1;
                }
                g.new += usize::from(unread(f));
            }
            if !status && !keep && (!g.open || (!cx.open.contains(&g.head.key) && folds(f))) {
                if g.open {
                    g.folded += 1;
                    g.newest = g.newest.max(f.last_change);
                }
                continue;
            }
        } else if rel.is_none()
            && !attention
            && !keep
            && !cx.open.contains(&g.head.key)
            && folds(f)
            && !g.head.archived
        {
            g.folded += 1;
            g.newest = g.newest.max(f.last_change);
            // a folded parent takes its subtree into the fold
            if r.kids > 0 {
                skip_below = Some(r.depth);
                g.folded += r.kids;
                sessions += r.kids;
            }
            continue;
        }
        r.shaped = true;
        r.kind = K::Session;
        r.selected = selected;
        r.title.clone_from(&f.title);
        r.mark = f.mark;
        r.age = age(cx.now, f.since);
        r.dot = unread(f);
        r.check = f.check;
        match f.bucket {
            Bucket::Needs | Bucket::Stuck if !f.archived => {
                r.att = true;
                r.depth = 0;
                let mut sub = vec![];
                if !f.repo.is_empty() {
                    sub.push(f.repo.clone());
                }
                if f.local {
                    sub.push("local".into());
                }
                if !f.cause.is_empty() {
                    sub.push(f.cause.clone());
                }
                r.sub = sub.join(" · ");
                r.check = None;
                r.since = f.since;
                if f.bucket == Bucket::Needs {
                    needs.push(r);
                } else {
                    stuck.push(r);
                }
            }
            _ if rel.is_some() => {
                r.sub.clear();
                r.depth = 0;
                // sort key: pinned, moving, newest change
                r.since = f.last_change;
                r.pinned = f.pinned;
                if is_active {
                    g.active += 1;
                    active_units.push((r, vec![]));
                    dest = Dest::Active;
                } else if status {
                    // the repo, compactly, after the title
                    r.sub = repo_tag(&f.repo);
                    st_units[cur_st].push((r, vec![]));
                    dest = Dest::Group;
                } else {
                    g.units.push((r, vec![]));
                    dest = Dest::Group;
                }
            }
            b => {
                r.sub.clear();
                if b == Bucket::Moving {
                    g.moving += 1;
                } else {
                    g.quiet += 1;
                }
                g.rows.push(r);
            }
        }
    }
    let by_wait = |a: &FleetRow, b: &FleetRow| a.since.cmp(&b.since).then_with(|| a.id.cmp(&b.id));
    neil_core::sort::by(&mut *needs, by_wait);
    neil_core::sort::by(&mut *stuck, by_wait);
    let bud = budget(cx.avail, needs.len(), stuck.len());
    let mut out: Vec<FleetRow> = vec![];
    let sel_stop = |s: &Stop| cx.stop == Some(s);
    for (sec, list, shown, word) in [
        (Section::Needs, &mut needs, bud.needs, "NEEDS YOU"),
        (Section::Stuck, &mut stuck, bud.stuck, "STUCK"),
    ] {
        if list.is_empty() {
            continue;
        }
        let oldest = list.first().map(|r| r.since).unwrap_or(0);
        let mut head = line(
            K::Head,
            word.into(),
            Some(Stop::Head(sec)),
            sel_stop(&Stop::Head(sec)),
        );
        head.count = list.len();
        head.sub = match (sec, age(cx.now, oldest)) {
            (Section::Needs, a) if !a.is_empty() => format!("oldest {a}"),
            _ => String::new(),
        };
        out.push(head);
        // The selected row stays on screen: it takes the last shown place.
        if let Some(i) = list.iter().position(|r| r.selected)
            && i >= shown
            && shown > 0
        {
            list.swap(shown - 1, i);
        }
        let more = list.len().saturating_sub(shown);
        out.extend(list.drain(..shown.min(list.len())));
        if more > 0 {
            let what = if sec == Section::Needs {
                "wait for you"
            } else {
                "are stuck"
            };
            out.push(line(
                K::More,
                format!("+{more} more {what}"),
                Some(Stop::More(sec)),
                sel_stop(&Stop::More(sec)),
            ));
        }
    }
    if !ready.is_empty() {
        let oldest = ready.iter().copied().filter(|t| *t > 0).min().unwrap_or(0);
        let a = age(cx.now, oldest);
        let mut t = format!("{} ready for review", ready.len());
        if !a.is_empty() {
            t.push_str(&format!(" · oldest {a}"));
        }
        out.push(line(K::Ready, t, Some(Stop::Ready), sel_stop(&Stop::Ready)));
    }
    // Sort a unit list: by name when the order is stable, else pinned, running, newest.
    let sort_units = |v: &mut Vec<Unit>| {
        if cx.stable {
            neil_core::sort::by(&mut *v, |a, b| {
                a.0.title
                    .to_lowercase()
                    .cmp(&b.0.title.to_lowercase())
                    .then_with(|| a.0.id.cmp(&b.0.id))
            });
        } else {
            neil_core::sort::by(&mut *v, |a, b| {
                b.0.pinned
                    .cmp(&a.0.pinned)
                    .then_with(|| (b.0.mark == Mark::Flowing).cmp(&(a.0.mark == Mark::Flowing)))
                    .then_with(|| b.0.since.cmp(&a.0.since))
                    .then_with(|| a.0.id.cmp(&b.0.id))
            });
        }
    };
    let n_active = active_units.len();
    if rel.is_some() && n_active > 0 {
        let mut head = line(K::Head, "ACTIVE".into(), None, false);
        head.count = n_active;
        out.push(head);
        sort_units(&mut active_units);
        for (r, leaves) in active_units {
            out.push(r);
            out.extend(leaves);
        }
    }
    // Status mode: the repo / user groups are not listed; flat status groups come instead.
    if status {
        groups.clear();
        let mut tucked = 0;
        for (i, (key, word)) in STATUS_GROUPS.iter().enumerate() {
            let mut units = std::mem::take(&mut st_units[i]);
            if st_n[i] == 0 && units.is_empty() {
                continue;
            }
            tucked += st_n[i];
            let is_open = cx.kept.contains(&key_hash(key));
            let mut head = line(
                K::Group,
                (*word).into(),
                Some(Stop::Group((*key).into())),
                cx.stop == Some(&Stop::Group((*key).into())),
            );
            head.key = (*key).into();
            head.collapsed = !is_open;
            head.count = st_n[i];
            head.sub = if st_new[i] > 0 {
                format!("{} · {} new", st_n[i], st_new[i])
            } else {
                st_n[i].to_string()
            };
            out.push(head);
            sort_units(&mut units);
            for (r, leaves) in units {
                out.push(r);
                out.extend(leaves);
            }
        }
        let text = format!(
            "{} · {n_active} active · {tucked} in groups",
            plural(sessions, "session", "sessions"),
        );
        let mut last = line(K::Last, text, None, false);
        last.count = sessions;
        out.push(last);
        return Shape {
            rows: out,
            sessions,
            folded: 0,
        };
    }
    // Groups: drop the ones left empty (a user group stays: it is a drop target).
    groups.retain(|g| {
        !g.rows.is_empty()
            || !g.units.is_empty()
            || g.folded > 0
            || g.idle + g.done > 0
            || g.head.group.is_some()
    });
    let px = |g: &G, open: bool| {
        if !open || g.head.collapsed {
            ROW_PX
        } else {
            ROW_PX * (1 + g.rows.len() + usize::from(g.folded > 0)) as f32
        }
    };
    let used: f32 = out
        .iter()
        .map(|r| if r.att { ATT_PX } else { ROW_PX })
        .sum::<f32>()
        + LAST_PX;
    let mut open: Vec<bool> = groups
        .iter()
        .map(|g| {
            if rel.is_some() {
                g.open
            } else {
                !g.head.collapsed
            }
        })
        .collect();
    if cx.avail > 0.0 && rel.is_none() {
        let holds_sel = |g: &G| {
            g.rows.iter().any(|r| r.selected)
                || cx.stop.is_some_and(
                    |s| matches!(s, Stop::Fold(k) | Stop::Group(k) if *k == g.head.key),
                )
        };
        let mut total = used
            + groups
                .iter()
                .zip(&open)
                .map(|(g, o)| px(g, *o))
                .sum::<f32>();
        for i in (0..groups.len()).rev() {
            if total <= cx.avail {
                break;
            }
            if open[i] && !holds_sel(&groups[i]) {
                total -= px(&groups[i], true) - ROW_PX;
                open[i] = false;
            }
        }
    }
    let mut folded_total = 0;
    let mut tucked = 0;
    for (mut g, is_open) in groups.into_iter().zip(open) {
        folded_total += g.folded;
        let mut head = std::mem::take(&mut g.head);
        head.shaped = true;
        head.kind = K::Group;
        head.stop = Some(Stop::Group(head.key.clone()));
        head.collapsed = !is_open;
        let mut parts = vec![];
        if rel.is_some() {
            // Compact counts: what sits in the group, and how many of its sessions are
            // listed above (ACTIVE) instead.
            tucked += g.idle + g.done;
            head.selected = cx.stop == head.stop.as_ref();
            head.count = g.idle + g.done;
            for (n, w) in [
                (g.active, "active"),
                (g.idle, "idle"),
                (g.done, "done"),
                (g.new, "new"),
            ] {
                if n > 0 {
                    parts.push(format!("{n} {w}"));
                }
            }
        } else if is_open {
            head.selected = cx.stop == head.stop.as_ref();
            if g.moving > 0 {
                parts.push(format!("{} moving", g.moving));
            }
            if g.quiet > 0 {
                parts.push(format!("{} quiet", g.quiet));
            }
            if g.folded > 0 {
                parts.push(format!("{} folded", g.folded));
            }
        } else {
            head.selected = cx.stop == head.stop.as_ref() || g.rows.iter().any(|r| r.selected);
            let n = g.rows.iter().filter(|r| r.id.is_some()).count() + g.folded;
            parts.push(format!("{n} folded"));
        }
        head.sub = parts.join(" · ");
        let key = head.key.clone();
        out.push(head);
        if rel.is_some() {
            // A closed group still lists its selected or marked rows.
            sort_units(&mut g.units);
            for (r, leaves) in g.units {
                out.push(r);
                out.extend(leaves);
            }
            if !is_open {
                continue;
            }
        } else {
            if !is_open {
                continue;
            }
            out.extend(g.rows);
        }
        if g.folded > 0 {
            let a = age(cx.now, g.newest);
            let mut t = format!("{} quiet", g.folded);
            if !a.is_empty() {
                t.push_str(&format!(" · newest {a}"));
            }
            let stop = Stop::Fold(key);
            let sel = sel_stop(&stop);
            out.push(line(K::Fold, t, Some(stop), sel));
        }
    }
    let rows_n = out.len();
    let text = if rel.is_some() {
        format!(
            "{} · {n_active} active · {tucked} in groups",
            plural(sessions, "session", "sessions"),
        )
    } else {
        format!(
            "{} as {} · {folded_total} folded",
            plural(sessions, "session", "sessions"),
            plural(rows_n, "row", "rows")
        )
    };
    let mut last = line(K::Last, text, None, false);
    last.count = sessions;
    out.push(last);
    Shape {
        rows: out,
        sessions,
        folded: folded_total,
    }
}

/// One `j` / `k` stop of the rail, in display order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Session(SessionId),
    Stop(Stop),
}

/// The stops of shaped rows (sessions and the selectable lines).
pub fn entries(rows: &[FleetRow]) -> Vec<Entry> {
    rows.iter()
        .filter_map(|r| match (&r.id, &r.stop) {
            (Some(id), _) if r.leaf.is_none() => Some(Entry::Session(id.clone())),
            (None, Some(s)) => Some(Entry::Stop(s.clone())),
            _ => None,
        })
        .collect()
}

/// Sessions behind a stop, in rail order: what its table lists (WP7).
pub fn members(tree: &[FleetRow], cx: &Cx, stop: &Stop) -> Vec<SessionId> {
    let mut out = vec![];
    let mut key = String::new();
    for r in tree {
        if r.id.is_none() && r.leaf.is_none() {
            key = r.key.clone();
            continue;
        }
        let Some(id) = &r.id else { continue };
        let Some(f) = cx.facts.get(id) else { continue };
        let take = match stop {
            Stop::Head(Section::Needs) | Stop::More(Section::Needs) => {
                f.bucket == Bucket::Needs && !f.archived
            }
            Stop::Head(Section::Stuck) | Stop::More(Section::Stuck) => {
                f.bucket == Bucket::Stuck && !f.archived
            }
            Stop::Ready => f.bucket == Bucket::Ready && !f.archived,
            Stop::Fold(k) => *k == key && folds(f),
            Stop::Group(k) if k.starts_with("status:") => {
                !(matches!(f.bucket, Bucket::Needs | Bucket::Stuck | Bucket::Ready) && !f.archived)
                    && status_key(f, cx.now) == k
                    && !cx.rel.is_some_and(|rl| active(f, &rl, cx.now))
            }
            Stop::Group(k) => {
                *k == key && !(matches!(f.bucket, Bucket::Needs | Bucket::Stuck) && !f.archived)
            }
        };
        if take {
            out.push(id.clone());
        }
    }
    // Attention and ready tables: oldest first.
    if matches!(stop, Stop::Head(_) | Stop::More(_) | Stop::Ready) {
        neil_core::sort::by(&mut *out, |a, b| {
            let s = |i: &SessionId| cx.facts.get(i).map_or(0, |f| f.since);
            s(a).cmp(&s(b)).then_with(|| a.cmp(b))
        });
    }
    out
}

/// Round 3 WP10: what changed since you last looked, once per start: sessions you have seen
/// whose newest change is later, by bucket. `None` when nothing changed.
pub fn since_left(facts: &Facts) -> Option<String> {
    let mut n = [0usize; 4];
    for f in facts.values().filter(|f| !f.archived) {
        let Some(seen) = f.seen else { continue };
        if f.last_change <= seen {
            continue;
        }
        n[match f.bucket {
            Bucket::Needs => 0,
            Bucket::Stuck => 1,
            Bucket::Ready => 2,
            Bucket::Moving | Bucket::Quiet => 3,
        }] += 1;
    }
    let parts: Vec<String> = [
        (n[0], "asks you", "ask you"),
        (n[1], "is stuck", "are stuck"),
        (n[2], "is ready for review", "are ready for review"),
        (n[3], "changed", "changed"),
    ]
    .into_iter()
    .filter(|(c, ..)| *c > 0)
    .map(|(c, one, many)| format!("{c} {}", if c == 1 { one } else { many }))
    .collect();
    (!parts.is_empty()).then(|| format!("Since you left: {}", parts.join(" · ")))
}

/// `g` (§4): next that needs you, then stuck; cycles.
pub fn next_attention(
    needs_me: &[SessionId],
    facts: &Facts,
    after: Option<&SessionId>,
) -> Option<SessionId> {
    let mut stuck: Vec<(&SessionId, i64)> = facts
        .iter()
        .filter(|(id, f)| f.bucket == Bucket::Stuck && !f.archived && !needs_me.contains(id))
        .map(|(id, f)| (id, f.since))
        .collect();
    neil_core::sort::by(&mut *stuck, |a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(b.0)));
    let all: Vec<&SessionId> = needs_me
        .iter()
        .chain(stuck.into_iter().map(|s| s.0))
        .collect();
    if all.is_empty() {
        return None;
    }
    let i = after.and_then(|a| all.iter().position(|x| *x == a));
    Some(match i {
        Some(i) => all[(i + 1) % all.len()].clone(),
        None => all[0].clone(),
    })
}

/// Light of a mark, for code that still speaks in lights (a11y, tests).
pub fn mark_light(m: Mark) -> Light {
    match m {
        Mark::Blocked => Light::Red,
        Mark::Stuck => Light::Yellow,
        Mark::Ready => Light::Blue,
        Mark::Flowing => Light::Green,
        Mark::Rest => Light::Grey,
    }
}

#[cfg(test)]
mod tests;
