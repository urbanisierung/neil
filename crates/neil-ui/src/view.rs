//! Feature-free screen view-model: everything the GUI shell renders is computed here.
use crate::{
    actions::Cmd,
    decision,
    keymap::{Action, Keymap},
    model::{ConfirmKind, Mode, PrInfo, SessionDetail, Toast, UiState, Why, fmt_age},
    palette::{self, PaletteItem},
};
use neil_board::{Board, BoardFilter, SessionView, TreeNode};
use neil_core::{Event, Light, Location, SessionId, config::Config};
use neil_orchestrator::OverlayEdit;
use neil_runner::Redactor;
use std::collections::BTreeSet;

/// One line of the fleet rail (group header or session).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetRow {
    /// `None` = group header (not selectable).
    pub id: Option<SessionId>,
    pub depth: u8,
    pub title: String,
    pub light: Light,
    pub state: String,
    pub unread: u32,
    /// Sessions under a group header.
    pub count: usize,
    pub selected: bool,
    pub pinned: bool,
    /// Secondary line (state · age · PR); filled by [`annotate_rows`].
    pub sub: String,
    /// Group key (headers only).
    pub key: String,
    /// Folded group header: its sessions are not listed.
    pub collapsed: bool,
    /// Sessions needing you under a group header (shown while it is folded).
    pub needs: usize,
    /// The row just changed place because its light changed.
    pub moved: bool,
    /// Personal overlay marks: `pinned`, `muted`, `snoozed`, `note`.
    pub marks: Vec<&'static str>,
    /// Sessions below this one in the tree.
    pub kids: usize,
    /// Its child sessions are folded away.
    pub folded: bool,
    /// Marked for a bulk action.
    pub marked: bool,
    /// Archived (the row, or the drawer's header).
    pub archived: bool,
    /// `local` / `cloud` badge: session rows only, and only while the fleet has a local
    /// session ([`crate::render::mixed_fleet`]). Never the working directory.
    pub location: Option<Location>,
    /// Agent badge: only for a session that does not run claude (claude-only fleets look as
    /// before).
    pub agent: Option<neil_core::Agent>,
    /// Adopted by cloud discovery (quiet `discovered` marker).
    pub discovered: bool,
    /// Discovered child: its parent is inferred (same branch), not real.
    pub inferred: bool,
    /// Discovered child linked by its parent's status ref (a true child).
    pub linked: bool,
    /// A subagent leaf row (no session: not selectable, no actions).
    pub leaf: Option<Leaf>,
    /// User group id (headers of user groups only).
    pub group: Option<i64>,
    /// State counts of the group (headers only; zero elsewhere).
    pub stats: neil_board::GroupStats,
    /// Part of the drag in progress (class `dragging`).
    pub dragging: bool,
    /// Drop indicator of the drag in progress: `""`, `drop-into` or `drop-before`.
    pub drop: &'static str,
    /// LLM usage counts of the last 24 h (local transcripts; not auth tokens). Filled by
    /// [`annotate_tokens`] for the visible window only.
    pub tokens: u64,
    /// 24 hourly buckets, zeros filled; `None` without usage.
    pub spark: Option<Spark>,
    /// Round-3 rail ([`crate::rail`]): what the line is.
    pub kind: RowKind,
    /// A selectable line that is not a session (section head, more, ready, fold, group).
    pub stop: Option<crate::rail::Stop>,
    pub mark: crate::rail::Mark,
    /// Age column (D5): "now", "4m", "2h".
    pub age: String,
    /// Unread dot (D6).
    pub dot: bool,
    pub check: Option<crate::rail::Check>,
    /// Attention row (40 px, sub-line).
    pub att: bool,
    /// Built by [`crate::rail::shape`] (round-3 rail).
    pub shaped: bool,
    /// Age anchor of an attention row (sort key).
    pub since: i64,
}

/// Kind of a rail line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowKind {
    #[default]
    Session,
    Group,
    Leaf,
    /// NEEDS YOU / STUCK head.
    Head,
    /// "+N more" line.
    More,
    /// "45 ready for review" line.
    Ready,
    /// Quiet fold of a group.
    Fold,
    /// "63 sessions as 15 rows · 47 folded".
    Last,
}

impl Default for FleetRow {
    fn default() -> Self {
        Self::blank()
    }
}

impl FleetRow {
    /// An empty line (every field at its neutral value).
    pub fn blank() -> Self {
        FleetRow {
            id: None,
            depth: 0,
            title: String::new(),
            light: Light::Unknown,
            state: String::new(),
            unread: 0,
            count: 0,
            selected: false,
            pinned: false,
            sub: String::new(),
            key: String::new(),
            collapsed: false,
            needs: 0,
            moved: false,
            marks: vec![],
            kids: 0,
            folded: false,
            marked: false,
            archived: false,
            location: None,
            agent: None,
            discovered: false,
            inferred: false,
            linked: false,
            leaf: None,
            group: None,
            stats: neil_board::GroupStats::default(),
            dragging: false,
            drop: "",
            tokens: 0,
            spark: None,
            kind: RowKind::Session,
            stop: None,
            mark: crate::rail::Mark::Rest,
            age: String::new(),
            dot: false,
            check: None,
            att: false,
            shaped: false,
            since: 0,
        }
    }
}

/// Hourly usage points (x = hour index, y = tokens). Never NaN, so equality is total.
#[derive(Clone, Debug, PartialEq)]
pub struct Spark(pub std::sync::Arc<[(f64, f64)]>);
impl Eq for Spark {}

/// Hourly usage per session as 24 buckets ending at the hour of `now`.
fn buckets(h: &[(i64, u64)], now: i64, into: &mut [u64; 24]) {
    let last = now.div_euclid(3600);
    for &(hour, t) in h {
        let back = last - hour.div_euclid(3600);
        if (0..24).contains(&back) {
            into[(23 - back) as usize] += t;
        }
    }
}

/// Fill the token sum and sparkline of the visible rows: a session's own, a group
/// header's over all its sessions (subtrees included). Cost follows the window, not the
/// fleet.
pub fn annotate_tokens(
    rows: &mut [FleetRow],
    board: &Board,
    tokens: &std::collections::HashMap<SessionId, Vec<(i64, u64)>>,
    now: i64,
) {
    if tokens.is_empty() {
        return;
    }
    fn walk(
        n: &TreeNode,
        t: &std::collections::HashMap<SessionId, Vec<(i64, u64)>>,
        now: i64,
        into: &mut [u64; 24],
    ) {
        if let Some(h) = t.get(&n.id) {
            buckets(h, now, into);
        }
        n.children.iter().for_each(|c| walk(c, t, now, into));
    }
    for r in rows.iter_mut() {
        let mut b = [0u64; 24];
        if let Some(id) = &r.id {
            if let Some(h) = tokens.get(id) {
                buckets(h, now, &mut b);
            }
        } else if r.leaf.is_none()
            && let Some(g) = board.groups.iter().find(|g| g.key == r.key)
        {
            g.roots.iter().for_each(|n| walk(n, tokens, now, &mut b));
        }
        r.tokens = b.iter().sum();
        r.spark = (r.tokens > 0).then(|| {
            Spark(
                b.iter()
                    .enumerate()
                    .map(|(i, v)| (i as f64, *v as f64))
                    .collect(),
            )
        });
    }
}

/// What a subagent leaf row shows: type as the label, `running` or done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leaf {
    pub id: String,
    /// The session it runs under: a drag that starts on the leaf moves this session.
    pub owner: SessionId,
    pub running: bool,
}

pub(crate) fn holds(n: &TreeNode, id: &SessionId) -> bool {
    &n.id == id || n.children.iter().any(|c| holds(c, id))
}

fn count(n: &TreeNode) -> usize {
    1 + n.children.iter().map(count).sum::<usize>()
}

fn needs(n: &TreeNode) -> usize {
    (n.state == "needs_me") as usize + n.children.iter().map(needs).sum::<usize>()
}

/// Whether a session row has room for its sparkline: the title keeps at least 110 px.
pub fn spark_fits(r: &FleetRow, compact: bool) -> bool {
    let mut c = r.clone();
    c.spark = None;
    !compact && title_px(&c, false) - 38.0 >= 110.0
}

/// A subagent under its session: light (green running, grey done), its type as label.
fn leaf_row(a: &neil_board::SubagentView, owner: &SessionId, depth: u8) -> FleetRow {
    FleetRow {
        id: None,
        depth,
        title: a.kind.clone(),
        light: if a.running { Light::Green } else { Light::Grey },
        state: if a.running { "running" } else { "done" }.into(),
        unread: 0,
        count: 0,
        selected: false,
        pinned: false,
        sub: String::new(),
        key: String::new(),
        collapsed: false,
        needs: 0,
        moved: false,
        marks: vec![],
        kids: 0,
        folded: false,
        marked: false,
        archived: false,
        location: None,
        agent: None,
        discovered: false,
        inferred: false,
        linked: false,
        kind: RowKind::Leaf,
        leaf: Some(Leaf {
            id: a.id.clone(),
            owner: owner.clone(),
            running: a.running,
        }),
        group: None,
        stats: neil_board::GroupStats::default(),
        dragging: false,
        drop: "",
        tokens: 0,
        spark: None,
        ..FleetRow::blank()
    }
}

pub fn fleet_rows(b: &Board, selected: Option<&SessionId>) -> Vec<FleetRow> {
    fleet_rows_in(b, selected, &BTreeSet::new())
}

/// Fleet rows with folded groups reduced to their header.
pub fn fleet_rows_in(
    b: &Board,
    selected: Option<&SessionId>,
    collapsed: &BTreeSet<String>,
) -> Vec<FleetRow> {
    fleet_rows_with(b, selected, collapsed, &BTreeSet::new())
}

/// The rail for the whole UI state: folded groups and subtrees, marks, archived drawer.
pub fn fleet_rows_for(st: &UiState) -> Vec<FleetRow> {
    // With the relevance rail a collapsed group still sends its active sessions up to ACTIVE:
    // the rail closes groups itself ([`crate::rail::Cx::kept`]).
    let none = BTreeSet::new();
    let collapsed = if st.relevance.is_some() && !st.rail.is_empty() {
        &none
    } else {
        &st.collapsed
    };
    let mut rows = fleet_rows_with(&st.board, st.selected.as_ref(), collapsed, &st.folded);
    for r in rows.iter_mut() {
        if let Some(id) = &r.id {
            r.marked = st.marked.contains(id);
            r.archived = st.archived.contains(id);
        }
    }
    crate::groups::mark_rows(st, &mut rows);
    crate::rail::shape(rows, &rail_cx(st))
}

/// Inputs of the round-3 rail from the UI state.
pub fn rail_cx(st: &UiState) -> crate::rail::Cx<'_> {
    crate::rail::Cx {
        facts: &st.rail,
        now: st.rail_now,
        selected: st.selected.as_ref(),
        stop: st.rail_stop_active(),
        open: &st.rail_open,
        marked: &st.marked,
        avail: st.rail_px,
        rel: st.relevance.map(|r| crate::rail::Relevance {
            by_status: st.group_by == crate::rail::GroupBy::Status,
            ..r
        }),
        kept: &st.rail_kept,
        stable: st.stable,
    }
}

/// `j` / `k` stops of the rail in display order (sessions and, on the round-3 rail, the
/// selectable lines).
pub fn rail_entries(st: &UiState) -> Vec<crate::rail::Entry> {
    if st.rail.is_empty() {
        return visible_ids(st)
            .into_iter()
            .map(crate::rail::Entry::Session)
            .collect();
    }
    crate::rail::entries(&fleet_rows_for(st))
}

/// Fleet rows with folded groups reduced to their header and folded sessions to their
/// own row (which then says how many sessions hang below it).
pub fn fleet_rows_with(
    b: &Board,
    selected: Option<&SessionId>,
    collapsed: &BTreeSet<String>,
    folded: &BTreeSet<SessionId>,
) -> Vec<FleetRow> {
    struct Cx<'a> {
        sel: Option<&'a SessionId>,
        folded: &'a BTreeSet<SessionId>,
        badge: bool,
    }
    fn go(n: &TreeNode, depth: u8, cx: &Cx, out: &mut Vec<FleetRow>) {
        let is_folded = !n.children.is_empty() && cx.folded.contains(&n.id);
        out.push(FleetRow {
            id: Some(n.id.clone()),
            depth,
            title: n.title.clone(),
            // A folded parent stands in for its subtree: it shows the worst light below.
            light: if is_folded { n.light } else { n.own_light },
            state: n.state.clone(),
            unread: n.unread,
            count: 0,
            selected: cx.sel == Some(&n.id),
            pinned: n.pinned,
            sub: String::new(),
            key: String::new(),
            collapsed: false,
            needs: if is_folded {
                n.children.iter().map(needs).sum()
            } else {
                0
            },
            moved: false,
            marks: vec![],
            kids: count(n) - 1,
            folded: is_folded,
            marked: false,
            archived: false,
            location: cx.badge.then_some(n.location),
            agent: (n.agent != neil_core::Agent::Claude).then_some(n.agent),
            discovered: n.discovered,
            inferred: n.discovered && depth > 0 && !n.status_child,
            linked: n.status_child,
            leaf: None,
            group: None,
            stats: neil_board::GroupStats::default(),
            dragging: false,
            drop: "",
            tokens: 0,
            spark: None,
            ..FleetRow::blank()
        });
        if !is_folded {
            for a in &n.subagents {
                out.push(leaf_row(a, &n.id, depth.saturating_add(1)));
            }
            n.children
                .iter()
                .for_each(|c| go(c, depth.saturating_add(1), cx, out));
        }
    }
    let cx = Cx {
        sel: selected,
        folded,
        badge: crate::render::mixed_fleet(b),
    };
    // Sized up front: a row is a large struct, and growing the vector moved every row
    // already built (several times over at 2000 sessions).
    let mut out = Vec::with_capacity(
        b.groups
            .iter()
            .map(|g| 1 + g.roots.iter().map(count).sum::<usize>())
            .sum(),
    );
    for g in &b.groups {
        out.push(FleetRow {
            id: None,
            depth: 0,
            title: g.title.clone(),
            light: g.light,
            state: String::new(),
            unread: 0,
            count: g.roots.iter().map(count).sum(),
            // A selection hidden in a folded group shows on the header.
            selected: collapsed.contains(&g.key)
                && selected.is_some_and(|id| g.roots.iter().any(|r| holds(r, id))),
            pinned: false,
            sub: String::new(),
            key: g.key.clone(),
            collapsed: collapsed.contains(&g.key),
            needs: g.roots.iter().map(needs).sum(),
            moved: false,
            marks: vec![],
            kids: 0,
            folded: false,
            marked: false,
            archived: g.key == ARCHIVED_KEY,
            location: None,
            agent: None,
            discovered: false,
            inferred: false,
            linked: false,
            leaf: None,
            group: g.user,
            stats: g.stats,
            dragging: false,
            drop: "",
            tokens: 0,
            spark: None,
            ..FleetRow::blank()
        });
        if !collapsed.contains(&g.key) {
            g.roots.iter().for_each(|r| go(r, 0, &cx, &mut out));
        }
    }
    out
}

/// Group key of the "Archived" drawer (sorts after every real key; never a config value).
pub const ARCHIVED_KEY: &str = "\u{10ffff}archived";

/// Move archived sessions into one "Archived" group at the end of the rail, so showing
/// them never mixes finished history into the working fleet. An archived session takes
/// its subtree along; nothing in the drawer counts as "needs you".
pub fn archive_drawer(mut b: Board, archived: &BTreeSet<SessionId>) -> Board {
    if archived.is_empty() {
        return b;
    }
    fn split(
        v: Vec<TreeNode>,
        arch: &BTreeSet<SessionId>,
        out: &mut Vec<TreeNode>,
    ) -> Vec<TreeNode> {
        let mut keep = vec![];
        for mut n in v {
            if arch.contains(&n.id) {
                out.push(n);
            } else {
                n.children = split(std::mem::take(&mut n.children), arch, out);
                keep.push(n);
            }
        }
        keep
    }
    let mut drawer = vec![];
    for g in b.groups.iter_mut() {
        g.roots = split(std::mem::take(&mut g.roots), archived, &mut drawer);
        g.stats = neil_board::GroupStats::of(&g.roots);
    }
    // An empty user group stays: it is a drop target.
    b.groups.retain(|g| g.user.is_some() || !g.roots.is_empty());
    if drawer.is_empty() {
        return b;
    }
    // Lowercase once per node, not per comparison.
    drawer.sort_by_cached_key(|n| (n.title.to_lowercase(), n.id.clone()));
    let gone = Board {
        groups: vec![neil_board::GroupNode {
            by: String::new(),
            key: ARCHIVED_KEY.into(),
            title: "Archived".into(),
            light: Light::Grey,
            stats: neil_board::GroupStats::of(&drawer),
            user: None,
            collapsed: false,
            roots: drawer,
        }],
        needs_me: vec![],
    };
    b.needs_me.retain(|id| gone.find(id).is_none());
    b.groups.extend(gone.groups);
    b
}

/// The session a row hangs under (`None` for a root).
pub fn parent_of(b: &Board, id: &SessionId) -> Option<SessionId> {
    fn go(n: &TreeNode, id: &SessionId) -> Option<SessionId> {
        if n.children.iter().any(|c| &c.id == id) {
            return Some(n.id.clone());
        }
        n.children.iter().find_map(|c| go(c, id))
    }
    b.groups
        .iter()
        .flat_map(|g| &g.roots)
        .find_map(|r| go(r, id))
}

/// Key of the group a session is listed under.
pub fn group_of(b: &Board, id: &SessionId) -> Option<String> {
    b.groups
        .iter()
        .find(|g| g.roots.iter().any(|r| holds(r, id)))
        .map(|g| g.key.clone())
}

/// Order siblings by pin, then name: a row keeps its place when its light changes.
pub fn sort_stable(b: &mut Board) {
    fn go(v: &mut [TreeNode]) {
        v.sort_by_cached_key(|n| {
            (
                std::cmp::Reverse(n.pinned),
                n.title.to_lowercase(),
                n.id.clone(),
            )
        });
        v.iter_mut().for_each(|n| go(&mut n.children));
    }
    // User groups keep the order the user gave them.
    b.groups
        .iter_mut()
        .filter(|g| g.user.is_none())
        .for_each(|g| go(&mut g.roots));
}

/// Session ids the rail lists right now (folded groups excluded), in display order.
pub fn visible_ids(st: &UiState) -> Vec<SessionId> {
    fleet_rows_with(&st.board, None, &st.collapsed, &st.folded)
        .into_iter()
        .filter_map(|r| r.id)
        .collect()
}

/// The part of the rail that fits, plus how many sessions are cut off on either side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetWindow {
    pub rows: Vec<FleetRow>,
    pub above: usize,
    pub below: usize,
    /// Index of `rows[0]` in the whole rail.
    pub first: usize,
}

const ROW_PX: f32 = 42.0;
const GROUP_PX: f32 = 30.0;
const MORE_PX: f32 = 24.0;
/// Rows one wheel notch moves the rail.
pub const WHEEL_ROWS: i32 = 3;

/// Height left for fleet rows in a window `h` logical px tall (bars, section label, padding).
pub fn fleet_px(h: f32) -> f32 {
    h - 40.0 - 28.0 - 36.0 - 8.0
}

/// Keep the selected row on screen without a scroll API: when the rail is taller than
/// `avail` px, it is cut into pages and the page holding the selection is shown. Moving
/// inside a page never shifts the list; "more" markers say what is cut off.
pub fn fleet_window(rows: Vec<FleetRow>, avail: f32) -> FleetWindow {
    fleet_window_at(rows, avail, None)
}

fn row_px(r: &FleetRow) -> f32 {
    if r.shaped {
        return match r.kind {
            RowKind::Last => crate::rail::LAST_PX,
            _ if r.att => crate::rail::ATT_PX,
            _ => crate::rail::ROW_PX,
        };
    }
    if r.id.is_some() { ROW_PX } else { GROUP_PX }
}

/// As [`fleet_window`], or — when the wheel scrolled the rail — the rows from `top` on.
/// Only the returned rows are rendered (and annotated), so the cost of a frame does not
/// grow with the fleet.
pub fn fleet_window_at(rows: Vec<FleetRow>, avail: f32, top: Option<usize>) -> FleetWindow {
    if rows.iter().map(row_px).sum::<f32>() <= avail {
        return FleetWindow {
            rows,
            above: 0,
            below: 0,
            first: 0,
        };
    }
    let page_px = (avail - 2.0 * MORE_PX).max(ROW_PX);
    let (a, b) = match top {
        Some(t) => {
            // Never scroll past the end: the last window is as full as the first.
            let mut last = rows.len();
            let mut used = 0.0;
            while last > 0 && used + row_px(&rows[last - 1]) <= page_px {
                last -= 1;
                used += row_px(&rows[last]);
            }
            let a = t.min(last.min(rows.len().saturating_sub(1)));
            let (mut b, mut used) = (a, 0.0);
            while b < rows.len() && (used + row_px(&rows[b]) <= page_px || b == a) {
                used += row_px(&rows[b]);
                b += 1;
            }
            (a, b)
        }
        None => {
            let mut pages: Vec<(usize, usize)> = vec![];
            let (mut start, mut used) = (0, 0.0);
            for (i, r) in rows.iter().enumerate() {
                if used + row_px(r) > page_px && i > start {
                    pages.push((start, i));
                    (start, used) = (i, 0.0);
                }
                used += row_px(r);
            }
            pages.push((start, rows.len()));
            let sel = rows.iter().position(|r| r.selected).unwrap_or(0);
            pages
                .into_iter()
                .find(|(a, b)| (*a..*b).contains(&sel))
                .unwrap_or((0, rows.len()))
        }
    };
    let count = |v: &[FleetRow]| v.iter().filter(|r| r.id.is_some()).count();
    let (above, below) = (count(&rows[..a]), count(&rows[b..]));
    // The rows are ours: keep the window in place instead of cloning it out.
    let mut rows = rows;
    rows.truncate(b);
    rows.drain(..a);
    FleetWindow {
        above,
        below,
        rows,
        first: a,
    }
}

/// Wheel over the rail: move the window by `by` rows without touching the selection.
pub fn scroll_fleet(st: &mut UiState, avail: f32, by: i32) {
    let rows = fleet_rows_for(st);
    let n = rows.len();
    let now = fleet_window_at(rows.clone(), avail, st.fleet_top);
    if now.above == 0 && now.below == 0 {
        st.fleet_top = None;
        return;
    }
    let want = (now.first as i64 + i64::from(by)).clamp(0, n as i64 - 1) as usize;
    // Store the clamped position, so scrolling back from the end reacts at once.
    st.fleet_top = Some(fleet_window_at(rows, avail, Some(want)).first);
}

/// Fill each session row's secondary line from the session views: `state · age · #PR stage`.
/// "needs you" is left out (the row already carries the red tag).
pub fn annotate_rows(rows: &mut [FleetRow], views: &[SessionView], now: i64, moved: &[SessionId]) {
    let by_id: std::collections::HashMap<&SessionId, &SessionView> =
        views.iter().map(|v| (&v.facts.id, v)).collect();
    for r in rows.iter_mut() {
        r.moved = r.id.as_ref().is_some_and(|id| moved.contains(id));
        let Some(v) = r.id.as_ref().and_then(|id| by_id.get(id).copied()) else {
            continue;
        };
        let mut parts = vec![];
        // A cloud session Neil never attached is not "exited": it shows its cloud signal.
        if let Some(sig) = cloud_live(v) {
            parts.push(sig.to_string());
        } else if v.facts.state == "cloud_failed" && v.facts.status == "exited" {
            // the last turn of the cloud session failed; its launcher did not "exit"
            parts.push("failed".into());
        } else if v.facts.status != "running" {
            parts.push(v.facts.status.clone());
        } else if v.facts.state != "needs_me" {
            parts.push(state_label(&v.facts.state));
        }
        parts.push(fmt_age(v.facts.age_secs));
        if let Some(p) = v.prs.first() {
            parts.push(format!("#{} {}", p.number, p.stage));
        }
        // Pin is a chip; the quieter overlay flags are words on the second line.
        let asleep = v.overlay.snooze_until.is_some_and(|t| t > now);
        r.marks = [
            (r.pinned, "pinned"),
            (v.overlay.muted, "muted"),
            (asleep, "snoozed"),
            (v.overlay.note.is_some(), "note"),
        ]
        .iter()
        .filter(|m| m.0)
        .map(|m| m.1)
        .collect();
        parts.extend(
            r.marks
                .iter()
                .filter(|m| **m != "pinned")
                .map(|m| m.to_string()),
        );
        // The round-3 rail writes its own sub-lines (attention rows only).
        if !r.shaped {
            r.sub = parts.join(" · ");
        }
    }
}

/// The board narrowed to sessions whose title, repo or state contains `q` (case-insensitive).
/// A matching session keeps its whole subtree; a parent stays when a descendant matches.
pub fn filter_board(b: &Board, q: &str) -> Board {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return b.clone();
    }
    fn keep(n: &TreeNode, q: &str) -> Option<TreeNode> {
        let hit = n.title.to_lowercase().contains(q)
            || n.repo
                .as_ref()
                .is_some_and(|r| r.to_lowercase().contains(q))
            || state_label(&n.state).contains(q);
        if hit {
            return Some(n.clone());
        }
        let children: Vec<_> = n.children.iter().filter_map(|c| keep(c, q)).collect();
        (!children.is_empty()).then(|| TreeNode {
            children,
            ..n.clone()
        })
    }
    let groups: Vec<_> = b
        .groups
        .iter()
        .filter_map(|g| {
            let roots: Vec<_> = g.roots.iter().filter_map(|r| keep(r, &q)).collect();
            (!roots.is_empty()).then(|| neil_board::GroupNode { roots, ..g.clone() })
        })
        .collect();
    let mut out = Board {
        groups,
        needs_me: vec![],
    };
    out.needs_me = b
        .needs_me
        .iter()
        .filter(|id| out.find(id).is_some())
        .cloned()
        .collect();
    out
}

/// Session ids in display order.
pub fn flat_ids(b: &Board) -> Vec<SessionId> {
    fleet_rows(b, None)
        .into_iter()
        .filter_map(|r| r.id)
        .collect()
}

/// Keep the selection valid: a vanished selection (or none) falls to the first
/// session needing attention, else the first row. Returns true if it changed.
pub fn ensure_selection(st: &mut UiState) -> bool {
    // A selected rail line (round 3) is a selection too.
    if st.rail_stop_active().is_some() {
        return false;
    }
    // Until the user acts, an app pick of a session that does not wait gives way to the
    // oldest waiting one when it arrives (WP10: sessions load after the first board read).
    // Round 3 WP10: waiting = the rail's NEEDS YOU bucket (the attention queue before the
    // rail facts exist).
    let fact = |id: &SessionId| st.rail.get(id);
    let ids = flat_ids(&st.board);
    let waiting: Vec<&SessionId> = if st.rail.is_empty() {
        st.board.needs_me.iter().collect()
    } else {
        ids.iter()
            .filter(|id| {
                fact(id).is_some_and(|f| f.bucket == crate::rail::Bucket::Needs && !f.archived)
            })
            .collect()
    };
    // Until the user moves, an app pick of a session that does not wait gives way to the
    // oldest waiting one when it arrives (sessions load after the first board read).
    let waiting_arrived = !st.start_settled
        && !waiting.is_empty()
        && st.selected.as_ref().is_some_and(|s| !waiting.contains(&s));
    if !waiting_arrived
        && st
            .selected
            .as_ref()
            .is_some_and(|s| st.board.find(s).is_some())
    {
        return false;
    }
    // The oldest waiting session, else the newest change (rail order on ties).
    let next = waiting
        .iter()
        .enumerate()
        .min_by_key(|(i, id)| {
            let since = fact(id).map_or(0, |f| f.since);
            (if since > 0 { since } else { i64::MAX }, *i)
        })
        .map(|(_, id)| (*id).clone())
        .or_else(|| {
            ids.iter()
                .enumerate()
                .max_by_key(|(i, id)| {
                    (fact(id).map_or(0, |f| f.last_change), std::cmp::Reverse(*i))
                })
                .map(|(_, id)| id.clone())
        });
    let changed = next != st.selected;
    st.selected = next;
    changed
}

/// A count shown as a pill in the top bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pill {
    pub light: Option<Light>,
    pub label: String,
    pub active: bool,
    /// What a click does (`None` = not clickable).
    pub action: Option<Action>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopBar {
    /// The view tabs (plan 3 §3.1), in order.
    pub tabs: Vec<Tab>,
    pub pills: Vec<Pill>,
    pub filters: Vec<Pill>,
}

/// One view tab: `1 Sessions 3`. `label` is empty when the bar only has room for digits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub view: crate::registry::ViewId,
    pub label: String,
    pub badge: Option<String>,
    pub active: bool,
}

pub fn top_bar(b: &Board, f: &BoardFilter, query: &str) -> TopBar {
    let rows = fleet_rows(b, None);
    let sessions: Vec<_> = rows.iter().filter(|r| r.id.is_some()).collect();
    let n = |l: Light| sessions.iter().filter(|r| r.light == l).count();
    let mut pills = vec![];
    let mut push = |light, count: usize, label: &str| {
        if count > 0 {
            pills.push(Pill {
                light: Some(light),
                label: format!("{count} {label}"),
                active: light == Light::Red,
                action: Some(match light {
                    Light::Red => Action::NextNeedsMe,
                    l => Action::JumpLight(l),
                }),
            });
        }
    };
    push(Light::Red, b.needs_me.len().max(n(Light::Red)), "need you");
    push(Light::Blue, n(Light::Blue), "review");
    push(Light::Yellow, n(Light::Yellow), "stalled");
    push(Light::Green, n(Light::Green), "working");
    if !sessions.is_empty() {
        pills.push(Pill {
            light: None,
            label: match sessions.len() {
                1 => "1 session".into(),
                n => format!("{n} sessions"),
            },
            active: false,
            action: None,
        });
    }
    let chip = |label: &str, active, action| Pill {
        light: None,
        label: label.into(),
        active,
        action: Some(action),
    };
    let mut filters = vec![];
    if !query.trim().is_empty() {
        // An active text filter is always visible and one click from gone.
        filters.push(chip(
            &format!("filter: {} ✕", clip(query.trim(), 24)),
            true,
            Action::ClearFilter,
        ));
    }
    filters.push(chip("unread only", f.unread_only, Action::ToggleUnread));
    filters.push(chip("archived", f.show_archived, Action::ToggleArchived));
    TopBar {
        tabs: vec![],
        pills,
        filters,
    }
}

/// Top bar for the whole UI state: the order chip appears while rows are kept by name.
pub fn top_bar_for(st: &UiState) -> TopBar {
    let mut bar = top_bar(&st.all, &st.filter, st.query.as_str());
    bar.tabs = crate::registry::ViewId::ALL
        .iter()
        .map(|v| Tab {
            view: *v,
            label: v.label().into(),
            badge: crate::views::badge(st, *v),
            active: st.view == *v,
        })
        .collect();
    if st.stable {
        bar.filters.insert(
            0,
            Pill {
                light: None,
                label: "by name".into(),
                active: true,
                action: Some(Action::ToggleStable),
            },
        );
    }
    if !st.marked.is_empty() {
        bar.filters.insert(
            0,
            Pill {
                light: None,
                label: format!("{} marked", st.marked.len()),
                active: true,
                action: None,
            },
        );
    }
    // Profiles (only with more than one): who new sessions run as, and the fleet filter.
    let (who, only) = crate::profiles::chips(st);
    if let Some(only) = only {
        let at = bar
            .filters
            .iter()
            .position(|p| p.action == Some(Action::ToggleArchived))
            .map_or(bar.filters.len(), |i| i + 1);
        bar.filters.insert(at, only);
    }
    // Round 3 WP8 (D3, D11): the counts live in the rail heads and the tab badges; the
    // profile control is the active profile, its meters and each other profile that waits.
    bar.pills.clear();
    if let Some(who) = who {
        bar.filters.insert(0, who);
    }
    for (i, p) in crate::profiles::others_waiting(st).into_iter().enumerate() {
        bar.filters.insert(1 + i, p);
    }
    bar.pills.push(usage_pill(st));
    // The bell: quiet until Neil has notified you about something you have not looked at.
    let unseen = unseen_notices(st);
    bar.filters.push(Pill {
        light: None,
        label: match unseen {
            0 => "notices".into(),
            n => format!("notices {n}"),
        },
        active: unseen > 0 || matches!(st.mode, Mode::Notices),
        action: Some(Action::ToggleNotices),
    });
    // Updates drawer: workflow results and subscription events not read yet.
    let updates = crate::updates::unread(st);
    bar.filters.push(Pill {
        light: None,
        label: crate::updates::pill_label(st),
        active: updates > 0 || st.updates.open,
        action: Some(Action::ToggleUpdates),
    });
    bar
}

/// The plan limits the usage pill and the stage Line show: the active profile's lines, or
/// every profile's when the active one has no measured window.
pub fn usage_limits(st: &UiState) -> crate::views::ledger::limits::LimitsView {
    use crate::views::ledger::limits::LimitsView;
    let all = &st.hub.data.ledger.limits;
    let mine: Vec<_> = all
        .lines
        .iter()
        .filter(|l| l.profile == st.profile)
        .cloned()
        .collect();
    if mine.iter().any(|l| l.pct.is_some()) {
        LimitsView {
            lines: mine,
            ..all.clone()
        }
    } else {
        all.clone()
    }
}

/// Top-bar plan-limit pill (roadmap-next 5.3): the active profile's tightest windows
/// (`5h 62% · 14:20  7d 31% · Thu`), every profile when the active one has no data, and
/// `usage: unknown` without data (never zero). Quiet below 75 %, amber from 75 %, red from
/// 90 % or `rejected`, grey when stale. A click opens the Ledger. Read from the Ledger's
/// data, which the hub loads off the UI thread.
pub fn usage_pill(st: &UiState) -> Pill {
    use crate::views::ledger::limits::Level;
    let v = usage_limits(st);
    let worst = v.lines.iter().map(|l| l.level).max_by_key(|l| match l {
        Level::Hot => 3,
        Level::Warn => 2,
        Level::Quiet => 1,
        Level::Grey => 0,
    });
    let light = match worst {
        _ if v.is_unknown() => None,
        _ if v.stale => Some(Light::Grey),
        Some(Level::Hot) => Some(Light::Red),
        Some(Level::Warn) => Some(Light::Yellow),
        Some(Level::Grey) => Some(Light::Grey),
        _ => None,
    };
    Pill {
        active: light == Some(Light::Red),
        light,
        // `pill()` joins windows with two spaces, which HTML collapses: a visible separator.
        label: v.pill().replace("  ", " | "),
        action: Some(Action::GoView(crate::registry::ViewId::Ledger)),
    }
}

/// Notifications sent since the trace was last opened.
pub fn unseen_notices(st: &UiState) -> usize {
    st.notices.iter().filter(|n| n.at > st.notices_seen).count()
}

/// One line of the notification trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeRow {
    pub ago: String,
    /// Session title (or "session gone").
    pub title: String,
    pub light: Option<Light>,
    /// `desktop notification`.
    pub bridge: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticesView {
    pub rows: Vec<NoticeRow>,
    pub picked: usize,
    pub start: usize,
    pub total: usize,
}

pub const NOTICE_ROWS: usize = 10;

/// The open notification trace: what Neil told you, through which channel and why —
/// never text from a terminal. Enter jumps to the session.
pub fn notices_view(st: &UiState, now: i64) -> Option<NoticesView> {
    if !matches!(st.mode, Mode::Notices) {
        return None;
    }
    let red = Redactor::default();
    let total = st.notices.len();
    let at = st.choice.min(total.saturating_sub(1));
    let start = at.saturating_sub(NOTICE_ROWS - 1);
    let rows = st
        .notices
        .iter()
        .skip(start)
        .take(NOTICE_ROWS)
        .map(|n| {
            let node = st.all.find(&n.session);
            NoticeRow {
                ago: format!("{} ago", fmt_age((now - n.at).max(0) as u64)),
                title: node.map_or_else(
                    || "session no longer on the board".into(),
                    |t| clip(&t.title, 48),
                ),
                light: node.map(|t| t.own_light),
                bridge: match n.bridge.as_str() {
                    "os" => "desktop notification".into(),
                    b => clip(&red.redact(b), 24),
                },
                reason: clip(&red.redact(&state_label(&n.reason)), 40),
            }
        })
        .collect();
    Some(NoticesView {
        rows,
        picked: at - start,
        start,
        total,
    })
}

/// The anu compose / preview overlay. `lines` is the compose text or the app's rendered
/// preview, one entry per line, shown verbatim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnuView {
    pub title: String,
    /// The identity posts go out as (with its handle when known).
    pub identity: String,
    /// What the box takes (compose) or what happens next (preview).
    pub hint: String,
    pub lines: Vec<String>,
    /// The compose box's field (caret, selection, wrap); `None` in the preview.
    pub edit: Option<crate::lineedit::LineEdit>,
    /// The preview (Enter posts) rather than the editable compose box.
    pub preview: bool,
}

pub const ANU_COMPOSE_HINT: &str = "First line: headline; the rest: summary. Optional lines: \
     `kind: release`, `url: https://…`, `topics: a, b`, `products: x`, fields like \
     `version: 1.2.0`. Enter: preview (nothing is posted yet) · Shift+Enter: new line";

pub fn anu_view(st: &UiState) -> Option<AnuView> {
    let identity = match st.anu.iter().find(|a| a.active) {
        Some(a) => match &a.handle {
            Some(h) => format!("as {} ({h})", a.name),
            None => format!("as {}", a.name),
        },
        None => "no active identity".into(),
    };
    let split = |t: &str| t.split('\n').map(str::to_string).collect::<Vec<_>>();
    match &st.mode {
        Mode::AnuCompose { buf } => Some(AnuView {
            title: "Post to anu".into(),
            identity,
            hint: ANU_COMPOSE_HINT.into(),
            lines: split(buf.as_str()),
            edit: Some(buf.clone()),
            preview: false,
        }),
        Mode::AnuPreview { render, .. } => Some(AnuView {
            title: "Post to anu — preview".into(),
            identity,
            hint: "Enter: post · Esc: edit".into(),
            lines: split(render),
            edit: None,
            preview: true,
        }),
        _ => None,
    }
}

/// Accessible name of a fleet row: everything the row shows, as one sentence.
pub fn row_a11y(r: &FleetRow) -> String {
    if let Some(l) = &r.leaf {
        return format!(
            "Subagent {}, {}",
            r.title,
            if l.running { "running" } else { "done" }
        );
    }
    if r.id.is_none() {
        let fold = if r.collapsed { ", folded" } else { "" };
        let sel = if r.selected { ", selected" } else { "" };
        return format!("Group {}, {} sessions{fold}{sel}", r.title, r.count);
    }
    let mut v = vec![r.title.clone()];
    if !r.sub.is_empty() {
        v.push(r.sub.replace(" · ", ", "));
    }
    if let Some(l) = r.location {
        v.push(l.to_string());
    }
    if r.state == "needs_me" {
        v.push("needs you".into());
    }
    if r.folded {
        v.push(format!("{} child sessions folded", r.kids));
    }
    if r.unread > 0 {
        v.push(format!("{} unread", r.unread));
    }
    for (on, word) in [
        (r.pinned, "pinned"),
        (r.archived, "archived"),
        (r.marked, "marked"),
        (r.selected, "selected"),
    ] {
        if on {
            v.push(word.into());
        }
    }
    v.join(", ")
}

/// Words for the header while the terminal shows history instead of its live tail.
pub fn scroll_label(back: usize, max_back: usize, live_key: Option<&str>) -> Option<String> {
    (back > 0).then(|| {
        let key = live_key
            .map(|k| format!(" · {k} for live"))
            .unwrap_or_default();
        format!("scrolled back {back} of {max_back} lines{key}")
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub keys: String,
    pub label: String,
}

fn hint(km: &Keymap, a: &Action, label: &str) -> Option<Hint> {
    km.key_for(a).map(|keys| Hint {
        keys,
        label: label.into(),
    })
}

fn fixed(keys: &str, label: &str) -> Option<Hint> {
    Some(Hint {
        keys: keys.into(),
        label: label.into(),
    })
}

fn spawn_action(cfg: &Config) -> Action {
    Action::OpenWizard(
        cfg.wizard
            .first()
            .map(|w| w.id.clone())
            .unwrap_or_else(|| "spawn".into()),
    )
}

fn nav_hint(km: &Keymap) -> Option<Hint> {
    let (d, u) = (
        km.key_for(&Action::SelectDown)?,
        km.key_for(&Action::SelectUp)?,
    );
    Some(Hint {
        keys: format!("{d}/{u}"),
        label: "move".into(),
    })
}

/// Context-sensitive footer hints: only what is useful right now.
pub fn footer_hints(
    st: &UiState,
    km: &Keymap,
    cfg: &Config,
    sel: Option<&SessionView>,
    live: bool,
) -> Vec<Hint> {
    let h = match &st.mode {
        Mode::ViewEdit => vec![fixed("Enter", "apply"), fixed("Esc", "clear")],
        Mode::LineInput { .. } => vec![fixed("Enter", "send line"), fixed("Esc", "cancel")],
        // Every other key is the terminal's (Esc included): only the way out and paste.
        Mode::Terminal { .. } => vec![
            hint(km, &Action::TermLeave, "leave terminal"),
            fixed("Ctrl+Shift+V", "paste"),
            fixed("Ctrl+Shift+C", "copy page"),
        ],
        Mode::Wizard => {
            let mut v = vec![fixed("↑/↓", "choose"), fixed("Enter", "next")];
            v.push(fixed("Ctrl+Enter", "start"));
            if st.wizard.as_ref().is_some_and(|w| w.step > 0) {
                v.push(fixed("Backspace", "back"));
            }
            v.push(fixed("Esc", "cancel"));
            v
        }
        Mode::Filter => vec![fixed("Enter", "keep filter"), fixed("Esc", "clear")],
        Mode::Palette => vec![
            fixed("↑/↓", "choose"),
            fixed("Enter", "run"),
            fixed("Esc", "close"),
        ],
        Mode::Note { .. } => vec![fixed("Enter", "save note"), fixed("Esc", "cancel")],
        Mode::GroupName { .. } => vec![fixed("Enter", "save group"), fixed("Esc", "cancel")],
        Mode::MoveTo { .. } => vec![
            fixed("↑/↓", "choose"),
            fixed("Enter", "move"),
            fixed("Esc", "cancel"),
        ],
        Mode::Diary { .. } => vec![fixed("Enter", "save"), fixed("Esc", "cancel")],
        Mode::Narro { .. } => vec![fixed("Enter", "run check"), fixed("Esc", "cancel")],
        Mode::Search => vec![
            hint(km, &Action::SearchNext, "older match"),
            hint(km, &Action::SearchPrev, "newer match"),
            hint(km, &Action::CopyMatch, "copy match"),
            fixed("Enter", "keep place"),
            fixed("Esc", "cancel"),
        ],
        Mode::Snooze { .. } => vec![
            fixed("↑/↓", "preset"),
            fixed("Enter", "snooze"),
            fixed("Esc", "cancel"),
        ],
        Mode::Inbox => crate::inbox::footer_hints(km)
            .into_iter()
            .map(Some)
            .collect(),
        Mode::Notices => vec![
            fixed("↑/↓", "choose"),
            fixed("Enter", "go to session"),
            fixed("Esc", "close"),
        ],
        Mode::AnuCompose { .. } => vec![
            fixed("Enter", "preview"),
            fixed("Shift+Enter", "new line"),
            fixed("Esc", "cancel"),
        ],
        Mode::AnuPreview { .. } => vec![fixed("Enter", "post"), fixed("Esc", "edit")],
        Mode::Confirm(c) => vec![
            fixed(
                "y",
                match c.kind {
                    ConfirmKind::Archive => "archive",
                    ConfirmKind::ArchiveMany => "archive all",
                    ConfirmKind::Unarchive => "with its children",
                    ConfirmKind::Terminate => "terminate",
                    ConfirmKind::DeleteGroup => "delete group",
                    ConfirmKind::Slash(_) => "send it",
                    ConfirmKind::ApprovePrs(..) => "approve",
                    ConfirmKind::AutoMergePr(_) => "auto-merge",
                },
            ),
            fixed("n", "keep it"),
        ],
        Mode::Normal if st.help => vec![fixed("Esc", "close help")],
        Mode::Normal => {
            let mut v = vec![];
            if live && sel.is_some_and(|s| s.facts.state == "needs_me") {
                v.push(fixed("1-9", "select option"));
                v.push(hint(
                    km,
                    &Action::AnswerEnter,
                    if st.pick.is_some() {
                        "send selected"
                    } else {
                        "select"
                    },
                ));
                v.push(hint(km, &Action::AnswerYes, "yes"));
                v.push(hint(km, &Action::AnswerNo, "no"));
            }
            if sel.is_some() {
                v.push(nav_hint(km));
            }
            if sel.is_some() && live {
                v.push(hint(km, &Action::TermFocus, "type in terminal"));
                v.push(hint(km, &Action::LineInput, "send line"));
            }
            // The claude.ai page, once the session printed its link.
            if sel.is_some_and(|s| crate::profiles::session_link(s).is_some()) {
                v.push(hint(km, &Action::OpenClaude, "claude.ai"));
            }
            if !st.marked.is_empty() {
                v.push(hint(km, &Action::Archive, "archive marked"));
                v.push(hint(km, &Action::Cancel, "clear marks"));
            }
            if st.term_back > 0 {
                v.push(hint(km, &Action::TermLive, "live terminal"));
            }
            if !st.search.is_empty() {
                v.push(hint(km, &Action::SearchNext, "next match"));
            }
            if !st.board.needs_me.is_empty() {
                v.push(hint(km, &Action::NextNeedsMe, "next needs-me"));
                v.push(hint(km, &Action::ToggleInbox, "inbox"));
            }
            if sel.is_some() || !st.query.is_empty() {
                v.push(hint(km, &Action::Filter, "filter"));
            }
            v.push(hint(km, &spawn_action(cfg), "new session"));
            v.push(hint(km, &Action::Palette, "commands"));
            v.push(hint(km, &Action::ToggleHelp, "help"));
            v
        }
    };
    h.into_iter().flatten().collect()
}

pub fn mode_label(st: &UiState) -> &'static str {
    match st.mode {
        Mode::Normal if !st.help && st.view != crate::registry::ViewId::Sessions => {
            crate::views::mode_label(st.view)
        }
        Mode::ViewEdit => "EDIT",
        Mode::Normal if st.help => "HELP",
        Mode::Normal => "NORMAL",
        Mode::LineInput { .. } => "INPUT",
        Mode::Terminal { .. } => "TERMINAL",
        Mode::Wizard => "WIZARD",
        Mode::Filter => "FILTER",
        Mode::Palette => "COMMAND",
        Mode::Note { .. } => "NOTE",
        Mode::GroupName { .. } => "GROUP",
        Mode::MoveTo { .. } => "MOVE",
        Mode::Diary { .. } => "DIARY",
        Mode::Narro { .. } => "CHECK",
        Mode::Search => "SEARCH",
        Mode::Snooze { .. } => "SNOOZE",
        Mode::Notices => "NOTICES",
        Mode::AnuCompose { .. } | Mode::AnuPreview { .. } => "ANU",
        Mode::Inbox => "INBOX",
        Mode::Confirm(_) => "CONFIRM",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpSection {
    pub title: String,
    pub hints: Vec<Hint>,
}

/// Full keyboard reference, generated from the live keymap (config overrides included).
pub fn help_sections(km: &Keymap, cfg: &Config) -> Vec<HelpSection> {
    crate::registry::help_sections(km, cfg, true)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptyState {
    pub title: String,
    pub body: String,
    pub hints: Vec<Hint>,
}

pub fn empty_fleet(f: &BoardFilter, query: &str, km: &Keymap, cfg: &Config) -> EmptyState {
    if !query.trim().is_empty() {
        return EmptyState {
            title: "No match".into(),
            body: format!("No session matches “{}”.", clip(query.trim(), 40)),
            hints: fixed("Esc", "clear filter").into_iter().collect(),
        };
    }
    if f.unread_only {
        return EmptyState {
            title: "Nothing unread".into(),
            body: "The unread filter is hiding every session.".into(),
            hints: hint(km, &Action::ToggleUnread, "show all")
                .into_iter()
                .collect(),
        };
    }
    EmptyState {
        title: "No sessions yet".into(),
        body: "Spawn a cloud session and it shows up here with a traffic light.".into(),
        hints: hint(km, &spawn_action(cfg), "new session")
            .into_iter()
            .collect(),
    }
}

/// The empty fleet when setup knows better than the generic text: Claude is missing, so
/// pressing the spawn key could not work (onboarding §5 "Empty states"). `None` leaves the
/// ordinary `empty_fleet` in charge, byte for byte.
pub fn empty_fleet_setup(st: &UiState, km: &Keymap, cfg: &Config) -> Option<EmptyState> {
    use neil_core::onboard::detect::Claude;
    let info = st.setup.as_ref()?;
    if !st.query.as_str().trim().is_empty() || st.filter.unread_only {
        return None;
    }
    matches!(info.detected.claude, Claude::Missing { .. })
        .then(|| setup_empty(SetupEmpty::FleetClaudeMissing, km, cfg))
}

/// The empty places of the spec's table, each with one primary key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupEmpty {
    /// Fleet, no sessions, Claude found.
    Fleet,
    /// Fleet, no sessions, Claude missing.
    FleetClaudeMissing,
    /// New-session picker without repositories.
    PickerNoRepos,
    /// New local session without `work_dirs`.
    LocalNoWorkDirs,
    /// Pull request panel, `gh` not ready.
    PrNotReady,
    /// The OS blocks notifications.
    NotifyDenied,
}

impl SetupEmpty {
    /// What the primary key does.
    pub fn action(self, cfg: &Config) -> Action {
        use neil_core::onboard::Step;
        match self {
            Self::Fleet => spawn_action(cfg),
            Self::FleetClaudeMissing => Action::OpenSetup(Some(Step::Claude)),
            Self::PickerNoRepos => Action::OpenSetup(Some(Step::Repos)),
            Self::LocalNoWorkDirs => Action::OpenSetup(Some(Step::Location)),
            Self::PrNotReady => Action::OpenSetup(Some(Step::Gh)),
            Self::NotifyDenied => Action::OpenSetup(Some(Step::Notify)),
        }
    }
}

/// One row of the empty-state table: the text and its primary key first.
pub fn setup_empty(kind: SetupEmpty, km: &Keymap, cfg: &Config) -> EmptyState {
    let key = |keys: &str, label: &str| Hint {
        keys: keys.into(),
        label: label.into(),
    };
    let (title, body, hints) = match kind {
        SetupEmpty::Fleet => (
            "No sessions yet",
            "No sessions yet.",
            vec![Hint {
                keys: km.key_for(&spawn_action(cfg)).unwrap_or_else(|| "n".into()),
                label: "New session".into(),
            }],
        ),
        SetupEmpty::FleetClaudeMissing => (
            "Claude Code not found",
            "Neil cannot start sessions yet: Claude Code was not found.",
            vec![key("Enter", "Fix it")],
        ),
        SetupEmpty::PickerNoRepos => (
            "No repositories listed",
            "No repositories listed. Type owner/name, or let Neil find them.",
            vec![key("Tab", "Find repositories")],
        ),
        SetupEmpty::LocalNoWorkDirs => (
            "Local sessions are not limited",
            "Local sessions may run anywhere in your home folder. Limit them?",
            vec![key("Enter", "Choose folders")],
        ),
        SetupEmpty::PrNotReady => (
            "Pull request state is off",
            "Pull request state is off: gh is not logged in.",
            vec![key("y", "copy gh auth login"), key("r", "re-check")],
        ),
        SetupEmpty::NotifyDenied => (
            "Notifications are blocked",
            "The system blocks notifications from Neil.",
            vec![key("Enter", "Open system settings")],
        ),
    };
    EmptyState {
        title: title.into(),
        body: body.into(),
        hints,
    }
}

// ---- safe mode (S06) ----

/// One problem of the safe-mode list.
#[derive(Clone, Debug, PartialEq)]
pub struct ProblemRow {
    /// The number key that picks this row's fix (1-based).
    pub n: usize,
    /// `file:line` (the file alone when the line is unknown).
    pub location: String,
    /// The setting involved, when known.
    pub key: Option<String>,
    pub message: String,
    /// Plain words from `config::docs`.
    pub explanation: Option<String>,
    pub fix: Option<crate::model::QuickFix>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SafeModeView {
    pub banner: String,
    pub rows: Vec<ProblemRow>,
    /// The fix waiting for its confirm, as a question.
    pub confirm: Option<String>,
    pub hints: Vec<Hint>,
}

fn problem_row(n: usize, sm: &crate::model::SafeMode, p: &neil_core::Located) -> ProblemRow {
    use neil_core::{ConfigError as E, config::docs};
    let file = p
        .file
        .as_ref()
        .map_or_else(|| "config".to_string(), |f| f.display().to_string());
    let location = match p.line {
        Some(l) => format!("{file}:{l}"),
        None => file,
    };
    let (key, message) = match &p.err {
        E::Parse { msg, .. } => (
            msg.strip_prefix("unknown field `")
                .and_then(|r| r.split('`').next())
                .map(String::from),
            msg.clone(),
        ),
        E::Invalid { path, msg } | E::WidensGuard { path, msg } => {
            (Some(path.clone()), msg.clone())
        }
        E::Io(m) => (None, m.clone()),
    };
    // `repos[acme/api].environment` is documented as `repos.environment`.
    let doc_path = |k: &str| match k.split_once('[') {
        Some((a, r)) => format!("{a}{}", r.split_once(']').map_or("", |x| x.1)),
        None => k.to_string(),
    };
    let explanation = match &p.err {
        E::Parse { msg, .. } => msg
            .split_once("(did you mean ")
            .and_then(|(_, r)| r.strip_suffix("?)"))
            .and_then(|want| {
                let mut hits = docs::FIELDS
                    .iter()
                    .filter(|d| d.path.rsplit('.').next() == Some(want));
                let first = hits.next()?;
                hits.next().is_none().then_some(first)
            })
            .map(|d| d.summary.to_string()),
        _ => key
            .as_deref()
            .and_then(|k| docs::get(&doc_path(k)))
            .map(|d| d.summary.to_string()),
    };
    ProblemRow {
        n,
        location,
        key,
        message,
        explanation,
        fix: sm.fix_for(p),
    }
}

/// The safe-mode panel: banner, every problem, the keys that act.
pub fn safe_mode_view(sm: &crate::model::SafeMode) -> SafeModeView {
    let n = sm.problems.len();
    let rows: Vec<ProblemRow> = sm
        .problems
        .iter()
        .enumerate()
        .map(|(i, p)| problem_row(i + 1, sm, p))
        .collect();
    let mut hints = vec![
        Hint {
            keys: "f".into(),
            label: "fix in setup".into(),
        },
        Hint {
            keys: "e".into(),
            label: "open the file".into(),
        },
    ];
    if rows.iter().any(|r| r.fix.is_some()) {
        hints.push(Hint {
            keys: "1-9".into(),
            label: "quick fix".into(),
        });
    }
    hints.push(Hint {
        keys: "r".into(),
        label: "re-check".into(),
    });
    if sm.has_backup {
        hints.push(Hint {
            keys: "b".into(),
            label: "restore the backup".into(),
        });
    }
    hints.push(Hint {
        keys: "Esc".into(),
        label: "close panel".into(),
    });
    SafeModeView {
        banner: format!(
            "Safe mode: the config has {n} problem{}. Neil cannot start sessions until it is fixed.",
            if n == 1 { "" } else { "s" }
        ),
        confirm: sm.pending_fix().map(|f| {
            format!(
                "{}? Enter applies it, Esc leaves the file as it is.",
                f.summary
            )
        }),
        rows,
        hints,
    }
}

/// Center pane when nothing is selected.
pub fn empty_center(st: &UiState, km: &Keymap, cfg: &Config) -> EmptyState {
    if flat_ids(&st.board).is_empty() {
        return EmptyState {
            title: "Welcome to Neil".into(),
            body: "Mission control for your cloud coding sessions. Red means a session is \
                   waiting on you; everything else can run unattended."
                .into(),
            hints: [
                hint(km, &spawn_action(cfg), "spawn your first session"),
                hint(km, &Action::NextNeedsMe, "jump to whatever needs you"),
                hint(km, &Action::ToggleHelp, "all keyboard shortcuts"),
            ]
            .into_iter()
            .flatten()
            .collect(),
        };
    }
    EmptyState {
        title: "No session selected".into(),
        body: "Pick a session on the left to see its terminal.".into(),
        hints: [
            nav_hint(km),
            hint(km, &Action::NextNeedsMe, "next needs-me"),
        ]
        .into_iter()
        .flatten()
        .collect(),
    }
}

/// A cloud session whose local launcher ended (found on GitHub, or started by Neil): it is
/// not "exited", its life is the cloud signal (busy / idle / active / quiet / stale). Done
/// and PR sessions, and archived ones, count as ended.
pub fn cloud_live(s: &SessionView) -> Option<&'static str> {
    if (!s.discovered && s.location != Location::Cloud) || s.archived || s.facts.status != "exited"
    {
        return None;
    }
    Some(match s.facts.state.as_str() {
        "cloud_busy" => "busy",
        "cloud_idle" => "idle",
        "cloud_waiting" => "waiting for you",
        "cloud_unknown" => "in the cloud",
        "cloud_active" => "active",
        "cloud_quiet" => "quiet",
        "cloud_stale" => "stale",
        "discovered" | "in_cloud" => "in the cloud",
        _ => return None,
    })
}

/// Center pane when the selected session has no terminal frame to show. Says why in words
/// (never "connecting" for a terminal that is not hosted here) and what still works.
pub fn empty_terminal(s: &SessionView, d: &SessionDetail, km: &Keymap, cfg: &Config) -> EmptyState {
    if let Some(sig) = cloud_live(s) {
        let mut body = if s.discovered {
            format!(
                "This session runs in the cloud ({sig}); Neil did not start it, so there is no terminal here."
            )
        } else {
            format!("This session runs in the cloud ({sig}); its terminal is not attached here.")
        };
        if let Some(b) = &s.branch {
            body.push_str(&format!(" Branch {b}."));
        }
        // Only a row found from its commits is titled by one; a session listed by the claude
        // login has its own title (already in the header).
        if matches!(
            s.facts.state.as_str(),
            "cloud_active" | "cloud_quiet" | "cloud_stale" | "discovered"
        ) {
            body.push_str(&format!(" Last commit: {}.", s.title));
        }
        // A session Neil can follow gets the attach action (`claude --cloud <id>` in a Neil
        // terminal); when it waits for you, attach is the primary one.
        let waiting = s.facts.state == "cloud_waiting";
        let attach = s
            .cloud_session_id
            .as_ref()
            .and_then(|_| hint(km, &Action::CloudAttach, "attach here (claude --cloud)"));
        let open = fixed("Shift+O", "open on claude.ai");
        let next = hint(km, &Action::NextNeedsMe, "next session that needs you");
        let (title, hints) = if waiting {
            (
                "Waiting for you in the cloud",
                [
                    attach.map(|h| Hint {
                        label: "answer it here: attach (claude --cloud)".into(),
                        ..h
                    }),
                    open,
                    next,
                ],
            )
        } else {
            ("Running in the cloud", [attach, open, next])
        };
        return EmptyState {
            title: title.into(),
            body,
            hints: hints.into_iter().flatten().collect(),
        };
    }
    let (title, body) = match (s.facts.status.as_str(), d.live) {
        ("queued", _) => (
            "Queued",
            "Waiting for a free slot; the terminal attaches when the session starts.",
        ),
        ("spawning", _) => ("Starting", "The cloud session is being created."),
        ("running", true) => ("Connecting", "Waiting for the first terminal frame."),
        ("running", false) => (
            "Terminal not attached",
            "This session is running, but its terminal is not hosted by this Neil window, so \
             there is nothing to show or answer here. State, events and pull requests on the \
             right keep updating.",
        ),
        ("failed", _) => (
            "Session failed",
            "The session ended with an error; its terminal is gone. The timeline on the right \
             shows what happened.",
        ),
        _ => (
            "Session ended",
            "The session finished; its terminal is gone. The timeline on the right shows what \
             happened.",
        ),
    };
    let mut body = body.to_string();
    if let Some(last) = timeline(&d.events, d.now, 1).first() {
        match last.detail.as_str() {
            "" => body.push_str(&format!(" Last event: {} ({} ago).", last.label, last.ago)),
            why => body.push_str(&format!(
                " Last event: {} ({} ago): {why}",
                last.label, last.ago
            )),
        }
    }
    EmptyState {
        title: title.into(),
        body,
        hints: [
            hint(km, &Action::NextNeedsMe, "next session that needs you"),
            hint(km, &spawn_action(cfg), "new session"),
        ]
        .into_iter()
        .flatten()
        .collect(),
    }
}

/// Bottom prompt bar (line input or wizard step).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptView {
    pub label: String,
    pub step: Option<String>,
    pub buf: crate::lineedit::LineEdit,
    pub choices: Vec<String>,
    /// Index of the highlighted choice (`Enter` takes it).
    pub picked: Option<usize>,
    /// Steps already answered, in order.
    pub done: Vec<(String, String)>,
    /// A tag per choice ("recent", "local", "GitHub", "new"; "" = none). Empty when the
    /// choices have no tags.
    pub tags: Vec<String>,
    /// Index of the first background search result (the "Found" divider goes above it).
    pub found_at: Option<usize>,
    /// A quiet line under the choices ("Searching…").
    pub note: Option<String>,
    /// Shown in an empty input.
    pub placeholder: Option<String>,
    /// The choices are a list (one per row) rather than chips.
    pub list: bool,
}

/// The argument hint of the slash command being typed (`/review 12` -> `[pr]`), if known.
fn slash_hint(st: &UiState, id: &neil_core::SessionId, typed: &str) -> Option<String> {
    let name = typed.strip_prefix('/')?.split_whitespace().next()?;
    let found = if st.slash_for.as_ref() == Some(id) {
        crate::slash::find(&st.slash, name).and_then(|c| c.arg_hint.clone())
    } else {
        None
    };
    found.or_else(|| {
        crate::slash::find(&crate::slash::builtins(), name)?
            .arg_hint
            .clone()
    })
}

pub fn prompt_view(st: &UiState, _cfg: &Config) -> Option<PromptView> {
    match &st.mode {
        Mode::Normal
        | Mode::Terminal { .. }
        | Mode::Palette
        | Mode::Confirm(_)
        | Mode::Notices
        | Mode::Inbox
        | Mode::AnuCompose { .. }
        | Mode::AnuPreview { .. }
        | Mode::ViewEdit => None,
        Mode::Snooze { buf, id } => Some(PromptView {
            label: match st.all.find(id) {
                _ if st.bulk_snooze.len() > 1 => {
                    format!("snooze {} marked sessions for ›", st.bulk_snooze.len())
                }
                Some(n) => format!("snooze “{}” for ›", clip(&n.title, 40)),
                None => "snooze for ›".into(),
            },
            step: None,
            buf: buf.clone(),
            choices: crate::duration::SNOOZE_PRESETS
                .iter()
                .map(|p| p.to_string())
                .collect(),
            // A preset is only taken while nothing is typed.
            picked: buf
                .as_str()
                .trim()
                .is_empty()
                .then(|| st.choice.min(crate::duration::SNOOZE_PRESETS.len() - 1)),
            done: vec![],
            ..Default::default()
        }),
        Mode::Search => Some(PromptView {
            label: "search history ›".into(),
            step: None,
            buf: st.search.clone(),
            choices: vec![],
            picked: None,
            done: vec![],
            ..Default::default()
        }),
        Mode::Narro { buf, id, kind } => Some(PromptView {
            label: match st.all.find(id) {
                Some(n) => format!("{} URL for “{}” ›", kind.label(), clip(&n.title, 32)),
                None => format!("{} URL ›", kind.label()),
            },
            step: None,
            buf: buf.clone(),
            choices: vec![],
            picked: None,
            done: vec![],
            ..Default::default()
        }),
        Mode::Diary { kind, buf, id } => {
            let title = id
                .as_ref()
                .and_then(|i| st.all.find(i))
                .map(|n| clip(&n.title, 32))
                .unwrap_or_default();
            let (label, ph) = match kind {
                crate::model::DiaryInput::Topic => (
                    format!("topic for “{title}” ›"),
                    "area / topic (typing a new one creates it)",
                ),
                crate::model::DiaryInput::Learning => (
                    format!("learning from “{title}” ›"),
                    "one line; rule: … for a rule, todo: … for a todo",
                ),
                crate::model::DiaryInput::EditLearning(_) => {
                    ("edit learning ›".to_string(), "the learning")
                }
            };
            let choices = if matches!(kind, crate::model::DiaryInput::Topic) {
                crate::views::diary::topic_choices(st, buf.as_str())
            } else {
                vec![]
            };
            Some(PromptView {
                label,
                step: None,
                buf: buf.clone(),
                choices,
                picked: None,
                done: vec![],
                placeholder: Some(ph.into()),
                ..Default::default()
            })
        }
        Mode::GroupName { buf, target } => Some(PromptView {
            label: match target {
                crate::model::GroupTarget::New(ids) if ids.len() > 1 => {
                    format!("new group for {} sessions ›", ids.len())
                }
                crate::model::GroupTarget::New(_) => "new group ›".into(),
                crate::model::GroupTarget::Rename(_) => "rename group ›".into(),
            },
            step: None,
            buf: buf.clone(),
            choices: vec![],
            picked: None,
            done: vec![],
            placeholder: Some("name of the group".into()),
            ..Default::default()
        }),
        Mode::MoveTo { ids } => Some(PromptView {
            label: match ids.as_slice() {
                [one] => match st.all.find(one) {
                    Some(n) => format!("move “{}” to ›", clip(&n.title, 40)),
                    None => "move to ›".into(),
                },
                many => format!("move {} sessions to ›", many.len()),
            },
            step: None,
            buf: crate::lineedit::LineEdit::default(),
            choices: crate::groups::move_dests(st)
                .into_iter()
                .map(|(l, _)| l)
                .collect(),
            picked: Some(st.choice),
            done: vec![],
            list: true,
            ..Default::default()
        }),
        Mode::Note { buf, id } => Some(PromptView {
            label: match st.all.find(id) {
                Some(n) => format!("note for “{}” ›", clip(&n.title, 40)),
                None => "note ›".into(),
            },
            step: None,
            buf: buf.clone(),
            choices: vec![],
            picked: None,
            done: vec![],
            ..Default::default()
        }),
        Mode::LineInput { buf, id } => Some(PromptView {
            label: {
                let hint = slash_hint(st, id, buf.as_str())
                    .map(|h| format!(" · args: {h}"))
                    .unwrap_or_default();
                match st.all.find(id) {
                    Some(n) => format!("send line to “{}”{hint} ›", clip(&n.title, 40)),
                    None => format!("send line{hint} ›"),
                }
            },
            step: None,
            buf: buf.clone(),
            choices: vec![],
            picked: None,
            done: vec![],
            ..Default::default()
        }),
        Mode::Filter => Some(PromptView {
            label: "filter ›".into(),
            step: None,
            buf: st.query.clone(),
            choices: vec![],
            picked: None,
            done: vec![],
            placeholder: Some("Search title, repo, branch, #PR, group, output".into()),
            ..Default::default()
        }),
        // The new-session form is a dialog of its own (`wizard::form_view`).
        Mode::Wizard => None,
    }
}

/// Human wording for a rule state (`needs_me` reads as "needs you" from the app's side).
pub fn state_label(state: &str) -> String {
    match state {
        "needs_me" => "needs you".into(),
        s => s.replace('_', " "),
    }
}

/// Label/value facts for the inspector's session card.
pub fn session_details(s: &SessionView, live: bool) -> Vec<(String, String)> {
    let mut v = vec![
        ("State".to_string(), state_label(&s.facts.state)),
        (
            "Status".into(),
            cloud_live(s).map_or_else(|| s.facts.status.clone(), |c| c.to_string()),
        ),
    ];
    if let Some(r) = &s.facts.repo {
        v.push(("Repo".into(), r.clone()));
    }
    v.push(("Where".into(), s.location.to_string()));
    // Short key, so the value is never cut (no text-overflow in Blitz).
    if let Some(b) = &s.branch {
        v.push(("Branch".into(), b.clone()));
    }
    v.push(("Agent".into(), s.agent.to_string()));
    // This machine's own path, shown on this machine only (boards and bridges never get it).
    if s.location == Location::Local
        && let Some(d) = &s.work_dir
    {
        // A long path keeps its end (the folder name) and fits the inspector column.
        v.push(("Directory".into(), clip_left(d, DIR_CHARS)));
    }
    v.push(("Age".into(), fmt_age(s.facts.age_secs)));
    v.push((
        "Terminal".into(),
        if live { "live" } else { "not attached" }.into(),
    ));
    if let Some(u) = s.facts.context {
        v.push(("Context".into(), u.label()));
    }
    if s.facts.unread > 0 {
        v.push(("Unread".into(), s.facts.unread.to_string()));
    }
    // Pin / mute / snooze are the toggle chips below the card.
    if s.archived {
        v.push(("Flags".into(), "archived".into()));
    }
    if let Some(n) = &s.overlay.note {
        v.push(("Note".into(), n.clone()));
    }
    v
}

/// Clickable chips under the session card: overlay toggles (only kinds the config allows),
/// the rule trace, and archive or terminate — the same actions as the keys.
pub fn session_actions(
    s: &SessionView,
    cfg: &Config,
    km: &Keymap,
    now: i64,
    why: bool,
) -> Vec<Choice> {
    let allowed = |k: &str| cfg.overlay.allow.iter().any(|a| a == k);
    let asleep = s.overlay.snooze_until.is_some_and(|t| t > now);
    let running = matches!(s.facts.status.as_str(), "queued" | "spawning" | "running");
    let mut v = vec![];
    let mut add = |a: Action, label: &str, on: bool| {
        if let Some(keys) = km.key_for(&a) {
            v.push(Choice {
                keys,
                label: label.into(),
                action: a,
                primary: on,
            });
        }
    };
    if allowed("pin") {
        add(
            Action::TogglePin,
            if s.overlay.pinned { "pinned" } else { "pin" },
            s.overlay.pinned,
        );
    }
    if allowed("mute") {
        add(
            Action::ToggleMute,
            if s.overlay.muted { "muted" } else { "mute" },
            s.overlay.muted,
        );
    }
    if allowed("snooze") {
        let left = s
            .overlay
            .snooze_until
            .map(|t| fmt_age((t - now).max(0) as u64));
        let label = match (asleep, left) {
            (true, Some(l)) => format!("snoozed {l}"),
            _ => "snooze".into(),
        };
        add(Action::Snooze, &label, asleep);
    }
    if allowed("note") {
        add(Action::EditNote, "note", s.overlay.note.is_some());
    }
    add(Action::ToggleWhy, "why", why);
    // The claude.ai page: always offered (the key says in words when there is no link yet).
    add(Action::OpenClaude, "claude.ai", false);
    if running {
        add(Action::Terminate, "terminate", false);
    } else if s.archived {
        add(Action::Archive, "unarchive", false);
    } else {
        add(Action::Archive, "archive", false);
    }
    v
}

/// Tone of a timeline entry (colours the marker; mirrors the light semantics).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Good,
    Attention,
    Warn,
    You,
}

impl Tone {
    pub fn class(self) -> &'static str {
        match self {
            Tone::Neutral => "neutral",
            Tone::Good => "good",
            Tone::Attention => "attention",
            Tone::Warn => "warn",
            Tone::You => "you",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineItem {
    pub ago: String,
    pub label: String,
    pub detail: String,
    pub tone: Tone,
}

pub fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
    t.push('…');
    t
}

/// Approximate advance of a character in the UI font, in em (Inter / DejaVu Sans).
pub(crate) fn char_em(c: char) -> f32 {
    match c {
        'i' | 'j' | 'l' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 0.27,
        'f' | 't' | 'r' | ' ' | '(' | ')' | '[' | ']' | '/' | '-' => 0.36,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.86,
        c if c.is_uppercase() => 0.68,
        c if c.is_ascii() => 0.57,
        // CJK and emoji take about a full em.
        _ => 1.0,
    }
}

/// `s` cut with an ellipsis so that it fits `px` at `font_px` (bold runs ~6% wider).
/// The renderer clips overflowing text but paints no ellipsis, so the cut is made here.
pub fn ellipsize(s: &str, px: f32, font_px: f32, bold: bool) -> String {
    let k = font_px * if bold { 1.06 } else { 1.0 };
    let width = |t: &str| t.chars().map(char_em).sum::<f32>() * k;
    if width(s) <= px {
        return s.to_string();
    }
    let room = px - char_em('…') * k;
    let (mut used, mut out) = (0.0, String::new());
    for c in s.chars() {
        used += char_em(c) * k;
        if used > room {
            break;
        }
        out.push(c);
    }
    format!("{}…", out.trim_end())
}

/// Most characters of a path in an inspector value (the 280 px column at 13 px).
pub const DIR_CHARS: usize = 28;

/// `s` cut from the left to `max` characters with a leading "…" (paths keep their end).
pub fn clip_left(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let tail: String = s.chars().skip(n - max.saturating_sub(1)).collect();
    format!("…{tail}")
}

/// A row's secondary line cut to `px` at 11 px: whole ` · ` parts go from the end first
/// (the profile tag, then overlay words), and only the first part is ever cut mid-text.
pub fn fit_sub(sub: &str, px: f32) -> String {
    let font = 11.0;
    let width = |t: &str| t.chars().map(char_em).sum::<f32>() * font;
    let mut parts: Vec<&str> = sub.split(" · ").collect();
    while parts.len() > 1 && width(&parts.join(" · ")) > px {
        parts.pop();
    }
    ellipsize(&parts.join(" · "), px, font, false)
}

/// Width left for a fleet row's title, mirroring the row layout in `neil.css`.
pub fn title_px(r: &FleetRow, compact: bool) -> f32 {
    let rail = if compact {
        200.0
    } else {
        crate::model::Layout::rail() as f32
    };
    // border 2 + padding 10 / 12 + dot 8 + gap 8
    let mut px = rail - 2.0 - 10.0 - 12.0 - 8.0 - 8.0;
    px -= f32::from(r.depth) * (13.0 + 8.0);
    let mut take = |on: bool, w: f32| {
        if on {
            px -= w + 8.0;
        }
    };
    take(r.marked, 8.0);
    take(r.kids > 0, 10.0);
    take(r.folded, 24.0);
    take(r.moved, 36.0);
    take(r.pinned && !compact, 30.0);
    // A discovered row shows its `discovered` mark instead of the `cloud` badge.
    take(r.discovered, 82.0);
    take(r.location.is_some() && !r.discovered, 38.0);
    take(r.state == "needs_me" && !compact, 64.0);
    take(r.folded && r.needs > 0 && !compact, 52.0);
    take(r.unread > 0, 12.0 + 7.0 * r.unread.to_string().len() as f32);
    take(
        r.spark.is_some() && r.id.is_some() && !compact,
        40.0 - 8.0 + 6.0,
    );
    px.max(40.0)
}

/// A `cloud_*` state in words (`cloud_waiting` → "waiting for you").
fn cloud_state_word(state: &str) -> &str {
    match state {
        "cloud_waiting" => "waiting for you",
        s => s.strip_prefix("cloud_").unwrap_or(s),
    }
}

/// Channel of a `notify.*` event in words (the event carries no other text).
fn bridge_label(e: &Event) -> String {
    match e.data.get("bridge").and_then(|v| v.as_str()) {
        Some("os") => "desktop notification".into(),
        Some(b) => clip(&Redactor::default().redact(b), 24),
        None => String::new(),
    }
}

/// Newest-first, human wording for the event log. Free text from events is redacted.
pub fn timeline(events: &[Event], now: i64, max: usize) -> Vec<TimelineItem> {
    let red = Redactor::default();
    let text = |e: &Event, k: &str| {
        e.data
            .get(k)
            .and_then(|v| v.as_str())
            .map(|s| clip(&red.redact(s), 120))
            .unwrap_or_default()
    };
    let num = |e: &Event, k: &str| e.data.get(k).and_then(|v| v.as_i64());
    let items = events.iter().enumerate().rev().map(|(i, e)| {
        let (label, detail, tone) = match e.kind.as_str() {
            // What changed, from the previous status event still in the window.
            "session.cloud_status" => {
                let word = |e: &Event| {
                    e.data
                        .get("state")
                        .and_then(|v| v.as_str())
                        .map(|s| cloud_state_word(s).to_string())
                };
                let to = word(e).unwrap_or_else(|| "unknown".into());
                let from = events[..i]
                    .iter()
                    .rev()
                    .find(|p| p.kind == "session.cloud_status")
                    .and_then(word);
                let label = match from {
                    Some(f) if f != to => format!("{f} → {to}"),
                    Some(_) => format!("Still {to}"),
                    None => format!("Now {to}"),
                };
                let tone = match to.as_str() {
                    "waiting for you" | "failed" => Tone::Attention,
                    "busy" => Tone::Good,
                    _ => Tone::Neutral,
                };
                (label, String::new(), tone)
            }
            k if k.starts_with("narro.") => crate::narro::timeline_label(e).unwrap_or((
                k.replace(['.', '_'], " "),
                String::new(),
                Tone::Neutral,
            )),
            "session.spawned" => ("Started".to_string(), String::new(), Tone::Good),
            "session.failed" => ("Failed to start".into(), text(e, "error"), Tone::Attention),
            "session.exited" => (
                match num(e, "code") {
                    Some(0) => "Finished".into(),
                    Some(c) => format!("Exited with code {c}"),
                    None => "Exited".into(),
                },
                text(e, "reason"),
                if num(e, "code") == Some(0) {
                    Tone::Neutral
                } else {
                    Tone::Attention
                },
            ),
            "session.archived" => ("Archived".into(), String::new(), Tone::Neutral),
            "session.unarchived" => ("Back in the fleet".into(), String::new(), Tone::Neutral),
            "notify.sent" => ("Notified you".into(), bridge_label(e), Tone::Neutral),
            "notify.failed" => ("Notification failed".into(), bridge_label(e), Tone::Warn),
            "session.terminated" => ("Terminated".into(), String::new(), Tone::Neutral),
            "user.overlay" => {
                let on = e.data.get("on").and_then(|v| v.as_bool()).unwrap_or(false);
                let what = match (text(e, "kind").as_str(), on) {
                    ("pin", true) => "pinned it",
                    ("pin", false) => "unpinned it",
                    ("mute", true) => "muted it",
                    ("mute", false) => "unmuted it",
                    ("snooze", true) => "snoozed it",
                    ("snooze", false) => "woke it",
                    ("note", true) => "saved a note",
                    ("note", false) => "cleared the note",
                    _ => "changed a flag",
                };
                (format!("You {what}"), String::new(), Tone::You)
            }
            "session.lost" => ("Lost contact".into(), String::new(), Tone::Warn),
            // The question when it was recorded; else the probe line (not a bare menu row).
            "vt.decision" => (
                "Asked you".into(),
                match text(e, "question") {
                    q if q.is_empty() => decision::tidy(&text(e, "line")),
                    q => q,
                },
                Tone::Attention,
            ),
            "vt.decision_cleared" => ("Prompt cleared".into(), String::new(), Tone::Neutral),
            "vt.stall" => (
                "Stalled".into(),
                num(e, "secs")
                    .map(|s| format!("no output for {}", fmt_age(s.max(0) as u64)))
                    .unwrap_or_default(),
                Tone::Warn,
            ),
            "vt.resumed" => ("Resumed".into(), String::new(), Tone::Good),
            "vt.activity" => ("Working".into(), String::new(), Tone::Good),
            "vt.context_high" => (
                "Context high".into(),
                num(e, "pct").map(|p| format!("{p}%")).unwrap_or_default(),
                Tone::Warn,
            ),
            "user.answered" => (
                format!("You answered {}", text(e, "answer").to_lowercase()),
                match text(e, "via").as_str() {
                    "" | "Local" => String::new(),
                    v => format!("via {}", v.to_lowercase()),
                },
                Tone::You,
            ),
            "user.line" => (
                "You sent a line".into(),
                num(e, "len")
                    .map(|n| format!("{n} chars"))
                    .unwrap_or_default(),
                Tone::You,
            ),
            "user.compact" => ("You sent /compact".into(), String::new(), Tone::You),
            k => (k.replace(['.', '_'], " "), String::new(), Tone::Neutral),
        };
        TimelineItem {
            ago: fmt_age(now.saturating_sub(e.ts.unix_timestamp()).max(0) as u64),
            label,
            detail,
            tone,
        }
    });
    // Consecutive repeats are one row ("Working ×4", the newest one's age and detail), and
    // the cut to `max` comes after, so the rows reach further back.
    let mut out: Vec<(TimelineItem, usize)> = vec![];
    for it in items {
        if let Some((_, n)) = out.last_mut().filter(|(l, _)| l.label == it.label) {
            *n += 1;
        } else if out.len() >= max {
            break;
        } else {
            out.push((it, 1));
        }
    }
    out.into_iter()
        .map(|(mut it, n)| {
            if n > 1 {
                it.label = format!("{} ×{n}", it.label);
            }
            it
        })
        .collect()
}

/// One step of the PR flow stepper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub name: String,
    pub done: bool,
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrCard {
    pub repo: String,
    pub number: u64,
    pub url: String,
    pub stage: String,
    pub light: Light,
    /// Configured flow stages; empty when the stage is not part of the flow.
    pub steps: Vec<Step>,
    pub problems: Vec<String>,
    pub updated: String,
    /// Checks / review / auto-merge / mergeability, as far as the last snapshot knows.
    pub indicators: Vec<Indicator>,
    /// What the repo's policy says about the review-flow actions (quiet tags; filled by the
    /// shell from `Orchestrator::policy_verdicts`, empty until then).
    pub policy: Vec<PolicyTag>,
}

/// One quiet policy tag on a PR card: `merge ✓` or `auto-merge — needs review_flow.auto_merge`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyTag {
    pub label: String,
    pub allowed: bool,
}

/// Tags for the review-flow actions only (`GhAction::FLOW`, in flow order); the forbidden
/// actions are never shown as choices. Allowed ones are a bare check, blocked ones say why.
pub fn policy_tags(v: &[neil_orchestrator::PolicyVerdict]) -> Vec<PolicyTag> {
    neil_orchestrator::GhAction::FLOW
        .iter()
        .filter_map(|a| v.iter().find(|x| x.action == *a))
        .map(|x| PolicyTag {
            label: if x.allowed {
                format!("{} ✓", x.action.label())
            } else {
                format!("{} — {}", x.action.label(), x.reason)
            },
            allowed: x.allowed,
        })
        .collect()
}

/// One small status chip on a PR card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Indicator {
    pub label: String,
    pub tone: Tone,
}

fn indicators(p: &PrInfo) -> Vec<Indicator> {
    let mut v = vec![];
    let mut add = |label: &str, tone| {
        v.push(Indicator {
            label: label.into(),
            tone,
        })
    };
    match p.checks.as_deref() {
        Some("success") => add("checks passed", Tone::Good),
        Some("failure") => add("checks failed", Tone::Attention),
        Some("pending") => add("checks running", Tone::Warn),
        Some("none") | Some("") | None => {}
        Some(_) => add("checks unknown", Tone::Neutral),
    }
    match (p.approved, p.review_requested) {
        (Some(true), _) => add("approved", Tone::Good),
        (_, Some(true)) => add("review requested", Tone::You),
        _ => {}
    }
    match p.auto_merge {
        Some(true) => add("auto-merge on", Tone::Good),
        Some(false) => add("auto-merge off", Tone::Neutral),
        None => {}
    }
    match p.mergeable.as_deref() {
        Some("CONFLICTING") => add("conflicts", Tone::Attention),
        Some("MERGEABLE") => add("mergeable", Tone::Neutral),
        _ => {}
    }
    if p.draft == Some(true) {
        add("draft", Tone::Neutral);
    }
    v
}

/// PR cards with the stage placed on the configured `flow.pr.stages` track.
pub fn pr_cards(prs: &[PrInfo], cfg: &Config, now: i64) -> Vec<PrCard> {
    let stages = cfg
        .flow
        .get("pr")
        .map(|f| f.stages.as_slice())
        .unwrap_or(&[]);
    prs.iter()
        .map(|p| {
            let at = stages.iter().position(|s| s == &p.stage);
            PrCard {
                repo: p.repo.clone(),
                number: p.number,
                url: format!("github.com/{}/pull/{}", p.repo, p.number),
                stage: p.stage.clone(),
                light: p.light,
                steps: at
                    .map(|at| {
                        stages
                            .iter()
                            .enumerate()
                            .map(|(i, s)| Step {
                                name: s.clone(),
                                done: i < at,
                                current: i == at,
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                problems: p.problems.iter().map(|s| s.replace('_', " ")).collect(),
                updated: fmt_age(now.saturating_sub(p.updated_at).max(0) as u64),
                indicators: indicators(p),
                policy: vec![],
            }
        })
        .collect()
}

/// A button on the decision card: the key that triggers it, its meaning, the action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub keys: String,
    pub label: String,
    pub action: Action,
    pub primary: bool,
}

/// One option of a numbered prompt; clickable (and keyed) when it can be answered here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionView {
    pub label: String,
    /// The option the terminal cursor is on; `Enter` confirms it.
    pub current: bool,
    pub keys: Option<String>,
    pub action: Option<Action>,
}

/// The pending question of a needs-you session, lifted out of the terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionView {
    pub question: String,
    pub options: Vec<OptionView>,
    /// Empty when the terminal is not hosted here (nothing can be answered).
    pub choices: Vec<Choice>,
    pub note: Option<String>,
}

/// Card above the terminal for a session that needs you. `screen` is the terminal text.
/// A numbered menu is answered by its numbers (`1`–`9`); a yes / no prompt by `y` / `n`.
pub fn decision_view(
    s: &SessionView,
    screen: Option<&str>,
    live: bool,
    km: &Keymap,
) -> Option<DecisionView> {
    if s.facts.state != "needs_me" {
        return None;
    }
    let d = screen.and_then(decision::extract);
    let anchored = d.as_ref().is_some_and(|d| d.anchored);
    // The orchestrator only types into a prompt that is the last thing on screen; the
    // card offers no answer for anything else. (The card reads the text without the
    // cursor position, so the orchestrator can still refuse — it has the last word.)
    let pending = screen.is_none() || d.as_ref().is_some_and(|d| d.pending);
    let (question, opts) = match d {
        Some(d) if !d.question.is_empty() => (d.question, d.options),
        Some(d) => ("This session is waiting for your answer.".into(), d.options),
        None => ("This session is waiting for your answer.".into(), vec![]),
    };
    let confirm = match opts.iter().find(|o| o.current) {
        Some(o) => format!("confirm “{}”", clip(&o.label, 40)),
        None => "confirm default".into(),
    };
    let options: Vec<OptionView> = opts
        .iter()
        .map(|o| {
            // Clickable only when the menu is unmistakably the active prompt.
            let action = (live && anchored && (1..=9).contains(&o.number))
                .then_some(Action::AnswerOption(o.number));
            OptionView {
                label: o.label.clone(),
                current: o.current,
                keys: action.as_ref().and_then(|a| km.key_for(a)),
                action,
            }
        })
        .collect();
    let menu = !options.is_empty();
    let choice = |a: Action, label: String, primary| {
        km.key_for(&a).map(|keys| Choice {
            keys,
            label,
            action: a,
            primary,
        })
    };
    let choices = match (live, menu) {
        (false, _) => vec![],
        (true, _) if !pending => vec![choice(Action::LineInput, "reply…".into(), false)],
        // The numbers are the answers; yes / no would be a guess about the menu.
        (true, true) => vec![
            choice(Action::AnswerEnter, confirm, true),
            choice(Action::LineInput, "reply…".into(), false),
        ],
        // A free-text question takes no y / n (the orchestrator refuses them there).
        (true, false) if screen.is_some() && !question.to_lowercase().contains("y/n") => vec![
            choice(Action::LineInput, "reply…".into(), true),
            choice(Action::AnswerEnter, confirm, false),
        ],
        (true, false) => vec![
            choice(Action::AnswerYes, "yes".into(), true),
            choice(Action::AnswerNo, "no".into(), false),
            choice(Action::AnswerEnter, confirm, false),
            choice(Action::LineInput, "reply…".into(), false),
        ],
    };
    Some(DecisionView {
        question,
        options,
        choices: choices.into_iter().flatten().collect(),
        note: if !live {
            Some("Terminal not attached here — answer where it is hosted.".into())
        } else if !pending {
            Some(
                "The terminal moved on after this prompt — read it below; y / n / Enter \
                 are not sent."
                    .into(),
            )
        } else {
            None
        },
    })
}

/// The open command palette: the hits around the highlighted one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteView {
    pub query: crate::lineedit::LineEdit,
    pub items: Vec<PaletteItem>,
    /// Index of the highlighted hit inside `items`.
    pub picked: usize,
    /// Index of `items[0]` among all hits.
    pub start: usize,
    /// All hits (the list shows a window of them).
    pub total: usize,
}

pub const PALETTE_ROWS: usize = 9;

pub fn palette_view(st: &UiState, km: &Keymap) -> Option<PaletteView> {
    if !matches!(st.mode, Mode::Palette) {
        return None;
    }
    let mut hits = palette::hits(st);
    hits.iter_mut().for_each(|h| h.keys = km.key_for(&h.action));
    let total = hits.len();
    let at = st.choice.min(total.saturating_sub(1));
    let start = at.saturating_sub(PALETTE_ROWS - 1);
    Some(PaletteView {
        query: st.input.clone(),
        items: hits.into_iter().skip(start).take(PALETTE_ROWS).collect(),
        picked: at - start,
        start,
        total,
    })
}

/// The yes / no question in front of archive and terminate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmView {
    pub title: String,
    pub body: String,
    pub yes: String,
    /// Terminate stops work in progress: the confirm button is red.
    pub danger: bool,
    /// A second way to say yes, on `t` (unarchive: "this one only").
    pub alt: Option<String>,
}

pub fn confirm_view(st: &UiState) -> Option<ConfirmView> {
    let Mode::Confirm(c) = &st.mode else {
        return None;
    };
    let name = st
        .all
        .find(&c.id)
        .map(|n| clip(&n.title, 48))
        .unwrap_or_else(|| "this session".into());
    Some(match &c.kind {
        ConfirmKind::Archive => ConfirmView {
            title: format!("Archive “{name}”?"),
            body: "It leaves the fleet together with its child sessions. Nothing is deleted: \
                   the Archived drawer brings it back."
                .into(),
            yes: "archive".into(),
            danger: false,
            alt: None,
        },
        ConfirmKind::ArchiveMany => {
            let n = c.ids.len();
            let skipped = st.marked.len().saturating_sub(n);
            let skip = match skipped {
                0 => String::new(),
                1 => " 1 marked session is still running or already archived and stays.".into(),
                k => {
                    format!(" {k} marked sessions are still running or already archived and stay.")
                }
            };
            ConfirmView {
                title: match n {
                    1 => format!("Archive “{name}”?"),
                    _ => format!("Archive {n} ended sessions?"),
                },
                body: format!(
                    "They leave the fleet together with their child sessions. Nothing is \
                     deleted: the Archived drawer brings them back.{skip}"
                ),
                yes: "archive all".into(),
                danger: false,
                alt: None,
            }
        }
        ConfirmKind::DeleteGroup => ConfirmView {
            title: "Delete this group?".into(),
            body: "Its sessions stay in the fleet and fall back to the automatic groups. \
                   Nothing else is deleted."
                .into(),
            yes: "delete group".into(),
            danger: false,
            alt: None,
        },
        ConfirmKind::Terminate => ConfirmView {
            title: format!("Terminate “{name}”?"),
            body: "The cloud session is stopped and its terminal closes. Work that was not \
                   pushed is lost. This cannot be undone."
                .into(),
            yes: "terminate".into(),
            danger: true,
            alt: None,
        },
        ConfirmKind::Slash(line) => {
            let n = line
                .trim_start_matches('/')
                .split_whitespace()
                .next()
                .unwrap_or("");
            ConfirmView {
                title: format!("Send {} to “{name}”?", clip(line, 60)),
                body: crate::slash::danger_of(n)
                    .unwrap_or("This command cannot be undone from here.")
                    .into(),
                yes: "send it".into(),
                danger: true,
                alt: None,
            }
        }
        ConfirmKind::ApprovePrs(items, skipped) => {
            crate::views::prs::approve_confirm(items, skipped)
        }
        ConfirmKind::AutoMergePr(t) => crate::views::prs::auto_merge_confirm(t),
        ConfirmKind::Unarchive => {
            let n = c.ids.len();
            ConfirmView {
                title: format!("Bring back “{name}”?"),
                body: format!(
                    "{n} archived child {} below it.",
                    if n == 1 {
                        "session sits"
                    } else {
                        "sessions sit"
                    }
                ),
                yes: format!("with its {n} {}", if n == 1 { "child" } else { "children" }),
                danger: false,
                alt: Some("this one only".into()),
            }
        }
    })
}

/// "Why is it in this state?" — the rule engine's trace in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhyView {
    /// Newest first: one line per state change.
    pub trace: Vec<WhyLine>,
    /// Rules looked at for the last event.
    pub considered: Vec<WhyLine>,
    pub queues: Vec<String>,
}

/// One rule in words: what it means first, the verdict, and the expression as fine print.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhyLine {
    /// `stalled → working`, or `Enter needs you`.
    pub label: String,
    /// `held` / `no` / `error`; for a state change the rule that fired.
    pub verdict: String,
    /// The rule's expression (redacted; wraps in the pane).
    pub expr: String,
    pub tone: Tone,
}

/// `needs_me.enter` → `Enter needs you`.
pub fn rule_label(rule: &str) -> String {
    let words = match rule.rsplit_once('.') {
        Some((state, verb)) if !state.is_empty() => {
            format!("{} {}", verb.replace('_', " "), state_label(state))
        }
        _ => rule.replace(['_', '.'], " "),
    };
    let mut c = words.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => words,
    }
}

pub fn why_view(w: &Why, max: usize) -> WhyView {
    let red = Redactor::default();
    let expr = |e: &str| clip(&red.redact(e), 160);
    WhyView {
        trace: w
            .trace
            .iter()
            .rev()
            .take(max)
            .map(|(from, to, rule, e)| WhyLine {
                label: format!("{} → {}", state_label(from), state_label(to)),
                verdict: clip(&red.redact(rule), 32),
                expr: expr(e),
                tone: Tone::Good,
            })
            .collect(),
        considered: w
            .considered
            .iter()
            .take(max)
            .map(|(rule, e, res)| {
                let (mark, tone) = match res {
                    Ok(true) => ("held", Tone::Good),
                    Ok(false) => ("no", Tone::Neutral),
                    Err(_) => ("error", Tone::Attention),
                };
                WhyLine {
                    label: clip(&red.redact(&rule_label(rule)), 40),
                    verdict: mark.into(),
                    expr: expr(e),
                    tone,
                }
            })
            .collect(),
        queues: w.queues.clone(),
    }
}

/// Class of the context-usage pill: quiet until the configured warning threshold.
pub fn context_class(pct: u8, cfg: &Config) -> &'static str {
    if pct >= cfg.thresholds.context_warn_pct {
        "tag tag-warn"
    } else {
        "tag"
    }
}

/// What fits at a logical window width. Decided here and rendered conditionally: hiding a
/// pane with a CSS media query leaves it in the DOM, and blitz mis-tracks layout children
/// of `display: none` subtrees that keep changing (selection change at a narrow width).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    pub inspector: bool,
    /// Narrow rail, no header meta, footer hints as keys only.
    pub compact: bool,
    /// Rail and inspector widths in logical px (round 3 §3.1; the inspector is 0 when hidden).
    pub left: u32,
    pub right: u32,
    /// The width class on `.app` (WP11): `w-narrow`, `w-mid` or `w-wide`.
    pub class: &'static str,
}

pub fn fit(w: f32) -> Fit {
    use crate::model::Layout as L;
    let inspector = w > L::HIDE_RIGHT_BELOW_PX as f32;
    let compact = w <= L::NARROW_BELOW_PX as f32;
    let wide = w >= L::WIDE_FROM_PX as f32;
    let (left, class) = match () {
        _ if compact => (200, "w-narrow"),
        _ if !inspector => (L::NARROW_LEFT_PX, "w-narrow"),
        _ if wide => (L::WIDE_LEFT_PX, "w-wide"),
        _ => (L::LEFT_PX, "w-mid"),
    };
    let right = match () {
        _ if !inspector => 0,
        _ if wide => L::WIDE_RIGHT_PX,
        _ => L::RIGHT_PX,
    };
    crate::model::Layout::set_rail(left);
    Fit {
        inspector,
        compact,
        left,
        right,
        class,
    }
}

const CELL_W: f32 = 7.83; // 13px mono, 0.602em advance
pub(crate) const CELL_H: f32 = 17.55; // 13px * 1.35 line-height

/// The terminal cell (col, row), 0-based, under logical point (`x`, `y`) of a `w`×`h`
/// window, clamped to [`term_grid`]. Approximate (the pane is laid out by the same
/// constants); used to place wheel reports for an application that asked for the mouse.
pub fn term_cell(w: f32, h: f32, x: f32, y: f32) -> (u16, u16) {
    let (rows, cols) = term_grid(w, h);
    let left = fit(w).left as f32;
    let col = ((x - left - 1.0 - 16.0) / CELL_W).floor().max(0.0) as u16;
    let row = ((y - 40.0 - 1.0 - 12.0) / CELL_H).floor().max(0.0) as u16;
    (col.min(cols - 1), row.min(rows - 1))
}

/// Terminal grid (rows, cols) that fills the center pane of a `w`×`h` logical-px window.
/// Mirrors the layout constants in `neil.css` (bars, rail widths, padding, mono cell size).
pub fn term_grid(w: f32, h: f32) -> (u16, u16) {
    let f = fit(w);
    let (left, right) = (f.left as f32, f.right as f32);
    let pane_w = w - left - right - 2.0 - 2.0 * 16.0;
    let pane_h = h - 40.0 - 40.0 - 28.0 - 2.0 * 12.0;
    grid_of(pane_w, pane_h)
}

/// Terminal grid (rows, cols) of a terminal area of `pane_w`×`pane_h` logical px inside
/// its padding (the stage pane: `stage::pane::term_room`).
pub fn grid_of(pane_w: f32, pane_h: f32) -> (u16, u16) {
    (
        (pane_h / CELL_H).floor().clamp(8.0, 200.0) as u16,
        (pane_w / CELL_W).floor().clamp(20.0, 400.0) as u16,
    )
}

/// What a command will have done once it succeeds, e.g. `Sent yes to “Rotate auth tokens”`.
pub fn cmd_label(c: &Cmd, b: &Board) -> Option<String> {
    let title = |id: &SessionId| {
        b.find(id)
            .map(|n| format!(" to “{}”", clip(&n.title, 40)))
            .unwrap_or_default()
    };
    let name = |id: &SessionId| {
        b.find(id)
            .map(|n| format!(" “{}”", clip(&n.title, 40)))
            .unwrap_or_default()
    };
    Some(match c {
        Cmd::Answer { guard, a } => format!(
            "Sent {}{}",
            match a {
                neil_runner::Answer::Yes => "yes".to_string(),
                neil_runner::Answer::No => "no".into(),
                neil_runner::Answer::Enter => "Enter".into(),
                neil_runner::Answer::Option(d) => format!("option {}", d.get()),
            },
            title(&guard.session_id)
        ),
        Cmd::Resume(id) => format!("Resuming{}", name(id)),
        Cmd::FollowCloud(id, neil_orchestrator::CloudFollow::Attach) => {
            format!("Attaching to the cloud session{}", name(id))
        }
        Cmd::FollowCloud(id, neil_orchestrator::CloudFollow::Teleport) => {
            format!("Teleporting here{}", name(id))
        }
        Cmd::Local(_) => return None,
        Cmd::Group(e) => match e {
            neil_orchestrator::GroupEdit::Create { title, .. } => {
                format!("Group “{}” created", clip(title, 40))
            }
            neil_orchestrator::GroupEdit::Rename { .. } => "Group renamed".into(),
            // The fold is quiet: it is not worth a toast.
            neil_orchestrator::GroupEdit::Collapse { .. } => return None,
            neil_orchestrator::GroupEdit::Move { .. } => "Group moved".into(),
            neil_orchestrator::GroupEdit::Delete { .. } => "Group deleted".into(),
            neil_orchestrator::GroupEdit::Assign {
                sessions, group, ..
            } => match (group, sessions.len()) {
                (None, _) => "Taken out of the group".into(),
                (Some(_), 1) => "Moved".into(),
                (Some(_), n) => format!("Moved {n} sessions"),
            },
        },
        Cmd::Archive(id) => format!("Archived{}", name(id)),
        Cmd::Unarchive(id) => format!("Back in the fleet:{}", name(id)),
        Cmd::Terminate(id) => format!("Terminating{}", name(id)),
        Cmd::Overlay { id, edit } => format!(
            "{}{}",
            match edit {
                OverlayEdit::Pin(true) => "Pinned".to_string(),
                OverlayEdit::Pin(false) => "Unpinned".into(),
                OverlayEdit::Mute(true) => "Muted".into(),
                OverlayEdit::Mute(false) => "Unmuted".into(),
                OverlayEdit::Snooze(Some(s)) => format!("Snoozed for {}:", fmt_age(u64::from(*s))),
                OverlayEdit::Snooze(None) => "Woke".into(),
                OverlayEdit::Note(Some(n)) if !n.trim().is_empty() => "Note saved for".into(),
                OverlayEdit::Note(_) => "Note cleared for".into(),
            },
            name(id)
        ),
        Cmd::OpenPr(l) => format!("Opened {} in the browser", l.label()),
        Cmd::Narro { id, kind, .. } => {
            format!("{} finished{} (see the inspector)", kind.label(), name(id))
        }
        Cmd::SendLine { guard, .. } => format!("Line sent{}", title(&guard.session_id)),
        Cmd::Compact { guard } => format!("Sent /compact{}", title(&guard.session_id)),
        Cmd::Spawn(r) => format!(
            "Session queued{}",
            r.repo
                .as_ref()
                .map(|r| format!(" for {r}"))
                .unwrap_or_default()
        ),
        Cmd::Batch(_)
        | Cmd::OpenCompare(_)
        | Cmd::PrTask { .. }
        | Cmd::ApprovePrs(..)
        | Cmd::AutoMergePr(_)
        | Cmd::Anu(_)
        | Cmd::CopyTerm { .. }
        | Cmd::CopyQuestion(_)
        | Cmd::CopyMatch { .. }
        | Cmd::OpenClaude { .. }
        | Cmd::OpenArtifact { .. }
        | Cmd::SwitchProfile(_)
        | Cmd::Diary(_)
        | Cmd::CopyText(_)
        | Cmd::OpenPath(_)
        | Cmd::OpenMemory(_)
        | Cmd::Attach(..)
        | Cmd::OpenSetup(_)
        | Cmd::OpenSetupPage(_)
        | Cmd::OpenConfigFile(_)
        | Cmd::ExplainSetting
        | Cmd::CheckConfig
        | Cmd::ShowPaths
        | Cmd::DismissSetup
        | Cmd::OpenIntegrations(_)
        | Cmd::OpenAddTool
        | Cmd::OpenCapabilities
        | Cmd::OpenFeedback
        | Cmd::OpenFeedbackDraft(_)
        | Cmd::OpenCharts
        | Cmd::OpenOrganize
        | Cmd::OpenSlackThread(_)
        | Cmd::OpenCloudGuide
        | Cmd::ConfigureWithClaude(_)
        | Cmd::ConfigureWithAgent
        | Cmd::ApplyQuickFix(_) => {
            return None;
        }
        Cmd::Plugin { plugin, .. } => format!("Sent to plugin {plugin}"),
        Cmd::Refresh
        | Cmd::CloudCheck
        | Cmd::ReloadView(_)
        | Cmd::HubKv(..)
        | Cmd::Record(_)
        | Cmd::ItemOverlay { .. }
        | Cmd::Config(_)
        | Cmd::Allow(_) => {
            return None;
        }
        Cmd::RunWorkflow(n) => format!("Workflow {n} started"),
        Cmd::Schedule(n, op) => format!("Schedule {n}: {op:?}"),
        Cmd::SubPause(id, p) => {
            format!("Subscription {id}: {}", if *p { "pause" } else { "resume" })
        }
    })
}

/// Whether a command types into a terminal (its refusal reads "Not sent").
pub fn cmd_types(c: &Cmd) -> bool {
    matches!(
        c,
        Cmd::Answer { .. } | Cmd::SendLine { .. } | Cmd::Compact { .. }
    )
}

/// Toast for a finished command. Errors are redacted and say plainly that nothing was sent.
pub fn cmd_feedback(label: &str, res: Result<(), String>) -> Toast {
    cmd_feedback_for(label, true, res)
}

/// As [`cmd_feedback`]; commands that type nothing fail with "Not done".
pub fn cmd_feedback_for(label: &str, types: bool, res: Result<(), String>) -> Toast {
    match res {
        Ok(()) => Toast::ok(format!("{label} ✓")),
        // Long enough for a refusal's whole reason and fix (a spawn refusal names the repo,
        // what is missing and where to set it); a long one stays up longer.
        Err(e) => {
            let mut t = Toast::error(format!(
                "{} — {}",
                if types { "Not sent" } else { "Not done" },
                clip(&Redactor::default().redact(&e), 400)
            ));
            if t.text.chars().count() > 140 {
                t.ttl_ms = t.ttl_ms.max(20_000);
            }
            t
        }
    }
}

/// Highlight the matched row: by contract `Orchestrator::vt_search` offsets show the match on
/// the view's top row, so when the view sits exactly on the current match the first row of
/// the page gets the `vt-match` class. A live view (`back == 0`) is left alone.
pub fn mark_match(html: String, query: &str, matches: &[usize], hit: usize, back: usize) -> String {
    if query.is_empty() || back == 0 || matches.get(hit) != Some(&back) {
        return html;
    }
    html.replacen(
        "<div class=\"vt-row\">",
        "<div class=\"vt-row vt-match\">",
        1,
    )
}

// ---- inspector paging (it. 5) -------------------------------------------------------------

/// One pageable block of the inspector, with the height it takes (px at 100 % zoom).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspBlock {
    /// Activity strip, context bar and tokens sparkline (`vitals`).
    Vitals,
    /// The session card (details, attention, actions).
    Session,
    /// A rule-trace entry (`why_view` trace line `i`).
    WhyTrace(usize),
    /// Rules checked on the last event, entry `i`.
    WhyEval(usize),
    WhyNone,
    Pr(usize),
    PrNone,
    Timeline(usize),
    TimelineNone,
    /// A browser-check result card (`narro::cards` entry `i`).
    Narro(usize),
    /// A workflow result card of the session (`updates::session_cards` entry `i`).
    Results(usize),
    /// The artifacts of the session (`artifacts::session_rows`, one block).
    Artifacts,
}

/// The blocks of one inspector page and what is cut off (rendered with "more" markers).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct InspPage {
    pub shown: Vec<InspBlock>,
    pub above: usize,
    pub below: usize,
}

impl InspPage {
    pub fn has(&self, b: InspBlock) -> bool {
        self.shown.contains(&b)
    }
    /// Everything (no paging).
    pub fn all(blocks: &[(InspBlock, f32)]) -> Self {
        Self {
            shown: blocks.iter().map(|b| b.0).collect(),
            above: 0,
            below: 0,
        }
    }
}

/// The page of `blocks` starting at `top` in `avail` px, plus the clamped `top` to write back.
pub fn inspector_page(blocks: &[(InspBlock, f32)], top: usize, avail: f32) -> (InspPage, usize) {
    let h: Vec<f32> = blocks.iter().map(|b| b.1).collect();
    let p = crate::paging::page(&h, top, avail);
    (
        InspPage {
            shown: blocks[p.from..p.to].iter().map(|b| b.0).collect(),
            above: p.above,
            below: p.below,
        },
        p.from,
    )
}

/// Heights follow `neil.css` (section label 34, card padding + margin 26, kv row 22, why
/// row ~26 + wrapped expression, timeline row ~30).
pub fn inspector_blocks(
    details: &[(String, String)],
    attention: bool,
    actions: usize,
    why: Option<&WhyView>,
    prs: &[PrCard],
    timeline: &[bool],
) -> Vec<(InspBlock, f32)> {
    use crate::paging::text_h;
    const SECTION: f32 = 34.0;
    let mut v = vec![];
    let mut h = SECTION + 26.0;
    for (_, val) in details {
        h += 6.0 + text_h(val, 12.0, 160.0, 16.0);
    }
    if attention {
        h += 24.0;
    }
    h += (actions as f32 / 2.0).ceil() * 30.0;
    v.push((InspBlock::Session, h));
    if let Some(w) = why {
        if w.trace.is_empty() {
            v.push((InspBlock::WhyNone, SECTION + 14.0 + 30.0));
        }
        for (i, l) in w.trace.iter().enumerate() {
            let lead = if i == 0 { SECTION + 14.0 } else { 0.0 };
            v.push((
                InspBlock::WhyTrace(i),
                lead + 12.0 + 18.0 + text_h(&l.expr, 10.0, 250.0, 14.5),
            ));
        }
        for (i, l) in w.considered.iter().enumerate() {
            let lead = if i == 0 { 24.0 } else { 0.0 };
            v.push((
                InspBlock::WhyEval(i),
                lead + 6.0 + 18.0 + text_h(&l.expr, 10.0, 236.0, 14.5),
            ));
        }
    }
    if prs.is_empty() {
        v.push((InspBlock::PrNone, SECTION + 24.0));
    }
    for (i, c) in prs.iter().enumerate() {
        let lead = if i == 0 { SECTION } else { 0.0 };
        // measured on 55-inspector-paged: head 22 + steps 32 + tags 28 per row + url 30 + padding
        let mut h = lead + 26.0 + 22.0 + 30.0 + 30.0; // + policy line
        if !c.steps.is_empty() {
            h += 32.0;
        }
        if !c.problems.is_empty() || !c.indicators.is_empty() {
            h += 28.0 * (((c.problems.len() + c.indicators.len()) as f32) / 3.0).ceil();
        }
        v.push((InspBlock::Pr(i), h));
    }
    if timeline.is_empty() {
        v.push((InspBlock::TimelineNone, SECTION + 24.0));
    }
    for (i, detail) in timeline.iter().enumerate() {
        let lead = if i == 0 { SECTION } else { 0.0 };
        // 33 px for a label, 44 with its detail line (measured)
        v.push((
            InspBlock::Timeline(i),
            lead + if *detail { 45.0 } else { 34.0 },
        ));
    }
    // Estimates stay a little wide: a cut must always show its marker.
    for b in &mut v {
        b.1 *= 1.04;
    }
    v
}

/// Height the inspector may use in a window `h` logical px tall (bars, padding).
pub fn inspector_px(h: f32) -> f32 {
    h - 40.0 - 28.0 - 12.0
}

// ---- Cloud to local hand-off (roadmap-next 4.2 steps 3-5) ----

use neil_orchestrator::handoff::{self, Capture, LocalRequest, Route, RouteCaps};

/// The hand-off as the window holds it. The request is read off the UI thread when a
/// `cloud_waiting` row is opened (one transcript read per state); the shell itself lives in
/// the GUI (`gui/terminal.rs`), this is what the views draw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudLoop {
    /// The local request of the selected session, with the session it was read for.
    pub req: Option<(SessionId, LocalRequest)>,
    /// Requests found for waiting sessions the inbox lists (read off the UI thread, once
    /// per state of each session). `req` is the selected session's own.
    pub found: std::collections::BTreeMap<SessionId, LocalRequest>,
    /// Sessions of `found` that were shown in the inbox: `local_request.shown` is recorded
    /// once per (session, command).
    pub shown: BTreeSet<(SessionId, String)>,
    /// Requests the user skipped: (session, command).
    pub skipped: BTreeSet<(SessionId, String)>,
    /// The result preview, while it is open.
    pub preview: Option<ResultPreview>,
}

impl CloudLoop {
    /// Every request known now: the selected session's, then the inbox's finds.
    pub fn known(&self) -> Vec<(SessionId, LocalRequest)> {
        let mut v: Vec<_> = self.req.iter().cloned().collect();
        for (id, r) in &self.found {
            if !v.iter().any(|(i, _)| i == id) {
                v.push((id.clone(), r.clone()));
            }
        }
        v
    }

    /// The request of `id`, whichever way it was read.
    pub fn request_of(&self, id: &SessionId) -> Option<&LocalRequest> {
        match &self.req {
            Some((i, r)) if i == id => Some(r),
            _ => self.found.get(id),
        }
    }
}

/// The exact text that would leave the machine, and how it would go back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultPreview {
    pub for_id: SessionId,
    pub capture: Capture,
    /// Routes the login allows, best first, each with the line that says why.
    pub routes: Vec<(Route, &'static str)>,
}

/// What the GUI does for the hand-off (it hosts the shell).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalCmd {
    /// Start the user's shell for `for_id` in the session's checkout (validated against the
    /// profile's roots; else the profile's folder) and pre-fill `command`. Never run.
    /// `n` is the shell's tab number (`shells.rs`); `command` is empty for a plain shell.
    Open {
        for_id: SessionId,
        n: u8,
        profile: String,
        work_dir: Option<String>,
        command: String,
    },
    /// Read shell `n`'s output since the command, redacted and cut, into the preview.
    Capture {
        for_id: SessionId,
        n: u8,
    },
    /// Stop shell `n` of the session.
    Close {
        for_id: SessionId,
        n: u8,
    },
    /// Stop every shell of the session (terminate, archive).
    CloseAll(SessionId),
    /// Read the session's shell history (`query`: a search, empty for all).
    History {
        for_id: SessionId,
        query: String,
    },
    HistoryDelete {
        for_id: SessionId,
        id: i64,
    },
    HistoryClear(SessionId),
    /// Put `text` on shell `n`'s prompt line (bracketed paste; never run).
    Paste {
        for_id: SessionId,
        n: u8,
        text: String,
    },
    /// Pause (`false`) or resume recording in shell `n`.
    Recording {
        for_id: SessionId,
        n: u8,
        on: bool,
    },
    /// Save `text` to a file the user picks (suggested `name`); never into a repository.
    Export {
        name: String,
        text: String,
    },
}

/// The request card of the selected session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalCard {
    pub question: String,
    pub command: String,
    /// "Asked to run this locally" (a ` ```neil-run ` block) or a guess from the words.
    pub explicit: bool,
    /// A login, password or code: only a person can type it.
    pub needs_person: bool,
    /// The local terminal is open for this session.
    pub open: bool,
    /// Buttons, primary first.
    pub actions: Vec<Choice>,
}

/// The first time a request is on screen for `id`: its `local_request.shown` event (lengths
/// only). `None` when it was recorded already, or when no request is known for `id`.
pub fn note_shown(st: &mut UiState, id: &SessionId) -> Option<neil_core::NewEvent> {
    let r = st.cloud_loop.request_of(id)?.clone();
    st.cloud_loop
        .shown
        .insert((id.clone(), r.command.clone()))
        .then(|| handoff::record(id, handoff::Stage::Shown, &r, None))
}

/// The card is shown for the selected `cloud_waiting` session with a request not skipped.
pub fn local_card_for(st: &UiState, ctx: &crate::ReduceCtx) -> Option<LocalCard> {
    let v = st.selected.as_ref().and_then(|id| (ctx.view)(id))?;
    local_card(st, &v, &Keymap::defaults())
}

/// [`local_card_for`] for a known view; `km` names the keys.
pub fn local_card(st: &UiState, v: &SessionView, km: &Keymap) -> Option<LocalCard> {
    let id = &v.facts.id;
    let r = st.cloud_loop.request_of(id)?;
    let open = st.shells.handoff(id).is_some();
    if (!open && v.facts.state != "cloud_waiting")
        || st
            .cloud_loop
            .skipped
            .contains(&(id.clone(), r.command.clone()))
    {
        return None;
    }
    let key = |a: &Action, k: &str| km.key_for(a).unwrap_or_else(|| k.into());
    let choice = |a: Action, keys: String, label: &str, primary| Choice {
        keys,
        label: label.into(),
        action: a,
        primary,
    };
    let actions = if open {
        vec![
            choice(
                Action::TermFocus,
                key(&Action::TermFocus, "t"),
                "type in the local terminal",
                false,
            ),
            choice(
                Action::LocalResult,
                key(&Action::LocalResult, "Ctrl+Enter"),
                "use its output as the result",
                true,
            ),
            choice(Action::LocalClose, String::new(), "close terminal", false),
        ]
    } else {
        vec![
            choice(
                Action::LocalRun,
                "Enter".into(),
                "open a local terminal with it",
                true,
            ),
            choice(
                Action::OpenClaude,
                key(&Action::OpenClaude, "Shift+O"),
                "open on claude.ai",
                false,
            ),
            choice(
                Action::LocalSkip,
                key(&Action::LocalSkip, "Shift+X"),
                "skip",
                false,
            ),
        ]
    };
    // Defense at display: `classify` already masks, this covers a request built elsewhere.
    let red = neil_runner::Redactor::default();
    Some(LocalCard {
        question: red.redact(&r.question),
        command: red.redact(&r.command),
        explicit: r.explicit,
        needs_person: handoff::needs_person(&r.command),
        open,
        actions,
    })
}

/// Return routes for a session: attach when the account allows it; Remote Control is not
/// offered yet (its serve flow is a later step), so copy is the fallback.
pub fn local_routes(st: &UiState, v: &SessionView, command: &str) -> Vec<(Route, &'static str)> {
    handoff::routes(RouteCaps {
        remote_control: false,
        checkout: v.work_dir.is_some(),
        // R2 needs the `SendCloud` verb (not built yet): only copy is offered for now.
        attach: false,
        needs_person: handoff::needs_person(command),
    })
    .into_iter()
    .filter(|(r, _)| *r == Route::Copy || !st.attach_unavailable.contains(&v.profile))
    .collect()
}

/// The hand-off actions. Pure: the shell is started, read and stopped by the GUI.
pub fn reduce_local(st: &mut UiState, a: Action, ctx: &crate::ReduceCtx) -> Vec<crate::Cmd> {
    use crate::{Cmd, Toast};
    let warn = |st: &mut UiState, m: &str| {
        st.toast = Some(Toast::warn(m));
        vec![]
    };
    let sel = st.selected.clone();
    let view = sel.as_ref().and_then(|id| (ctx.view)(id));
    match a {
        Action::LocalRun => {
            let (Some(v), Some(card)) = (view, local_card_for(st, ctx)) else {
                return warn(st, "This session does not ask you to run anything locally");
            };
            if let Some(n) = st.shells.handoff(&v.facts.id).map(|t| t.n) {
                crate::shells::select(st, &v.facts.id, crate::shells::TermTab::Shell(n));
                st.mode = Mode::Terminal { id: v.facts.id };
                return vec![];
            }
            let ev = st
                .cloud_loop
                .request_of(&v.facts.id)
                .map(|r| Cmd::Record(handoff::record(&v.facts.id, handoff::Stage::Run, r, None)));
            let mut out = crate::shells::open(st, &v, card.command);
            if out.is_empty() {
                return out;
            }
            out.extend(ev);
            out
        }
        Action::LocalSkip => {
            match st.cloud_loop.req.clone() {
                Some((id, r)) if Some(&id) == sel.as_ref() => {
                    st.cloud_loop.skipped.insert((id, r.command));
                    st.toast = Some(Toast::ok("Skipped — the session keeps waiting"));
                }
                _ => st.toast = Some(Toast::warn("Nothing to skip on this session")),
            }
            vec![]
        }
        // The selected shell tab, else the hand-off's shell.
        Action::LocalResult => {
            let n = sel.as_ref().and_then(|id| {
                st.shells
                    .active(id)
                    .or_else(|| st.shells.handoff(id).map(|t| t.n))
            });
            match (sel, n) {
                (Some(for_id), Some(n)) => vec![Cmd::Local(LocalCmd::Capture { for_id, n })],
                _ => warn(st, "No local terminal is open"),
            }
        }
        Action::LocalReturn => {
            let Some(p) = st.cloud_loop.preview.take() else {
                return vec![];
            };
            let v = (ctx.view)(&p.for_id);
            let req = st.cloud_loop.request_of(&p.for_id).cloned();
            let mut out = vec![];
            if let Some(r) = &req {
                out.push(Cmd::Record(handoff::record(
                    &p.for_id,
                    handoff::Stage::Returned(Route::Copy),
                    r,
                    Some(&p.capture),
                )));
            }
            out.push(Cmd::CopyText(p.capture.text));
            match v.as_ref().and_then(crate::profiles::session_link) {
                Some(link) => out.push(Cmd::OpenClaude {
                    link,
                    profile: v
                        .as_ref()
                        .map_or_else(String::new, |v| crate::profiles::label_of(st, &v.profile)),
                    by: v.map_or_else(|| st.profile.clone(), |v| v.profile),
                }),
                None => st.toast = Some(Toast::warn(crate::profiles::NO_LINK)),
            }
            out
        }
        Action::LocalPreviewClose => {
            st.cloud_loop.preview = None;
            vec![]
        }
        Action::LocalClose => {
            st.cloud_loop.preview = None;
            let n = sel.as_ref().and_then(|id| {
                st.shells
                    .active(id)
                    .or_else(|| st.shells.handoff(id).map(|t| t.n))
            });
            match (sel, n) {
                (Some(id), Some(n)) => crate::shells::close(st, &id, n),
                _ => vec![],
            }
        }
        _ => vec![],
    }
}

/// The centre pane of a waiting cloud session that asks you to run something locally: the
/// question in words, the keys that act on it (the card on the right has the command).
pub fn local_empty(c: &LocalCard, km: &Keymap) -> EmptyState {
    let mut body = if c.question.is_empty() {
        "The session waits for you to run a command on your machine.".to_string()
    } else {
        c.question.clone()
    };
    body.push_str(
        " The command is on the card on the right. Neil puts it on a terminal's prompt line; \
         nothing runs until you press Enter there.",
    );
    EmptyState {
        title: "Asks you to run something locally".into(),
        body,
        hints: [
            fixed("Enter", "open a local terminal with it"),
            hint(km, &Action::OpenClaude, "open on claude.ai"),
            hint(km, &Action::LocalSkip, "skip"),
        ]
        .into_iter()
        .flatten()
        .collect(),
    }
}

/// The height of one line of a lens (stage-spec §9.1).
pub const LENS_LINE_PX: u32 = 24;

/// The rows of a lens that one page draws (stage-spec §9.1): per column a range of row
/// indices, in reading order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LensWindow {
    /// The filled columns, at most the columns asked for. Contiguous: each starts where
    /// the one before ends, the first at the offset.
    pub cols: Vec<std::ops::Range<usize>>,
    /// The first row after the page: the offset of the next page.
    pub end: usize,
    /// Per column, the continued head (§9.1): the group head that is drawn again, dim,
    /// with the word `continued`, as the first line of a column whose first row is inside
    /// a group (a row that is no head and not [`LENS_FREE`], with a head before it). The
    /// index of that head row. It takes one line of the column, cannot be selected and is
    /// no row. `None`: the column starts with a head or with a row of no group.
    pub continued: Vec<Option<usize>>,
}

/// A flag on a line count of [`lens_window`]: the row is a group head.
pub const LENS_HEAD: u8 = 0x80;

/// A flag on a line count of [`lens_window`]: the row is in no group (the stale fold of
/// the Sessions lens and its rows), so a column that starts with it has no continued head.
pub const LENS_FREE: u8 = 0x40;

/// One column from row `start`: the row after it, and the continued head of the column.
/// Greedy; a head stays with its first row (see [`lens_window`]). `head` is the last
/// head before `start` on entry and the last head before the returned row on return, so
/// a walk over many columns looks back once.
fn lens_column(
    lines: &[u8],
    start: usize,
    cap: u32,
    head: &mut Option<usize>,
) -> (usize, Option<usize>) {
    let size = |i: usize| u32::from((lines[i] & !(LENS_HEAD | LENS_FREE)).max(1));
    let continued = match lines.get(start) {
        Some(l) if l & (LENS_HEAD | LENS_FREE) == 0 => *head,
        _ => None,
    };
    // The continued head takes the first line of the column.
    let (mut at, mut used) = (start, u32::from(continued.is_some()));
    // A column takes one row at least, so paging always goes on.
    while at < lines.len() && (used < cap || at == start) {
        let n = size(at);
        let is_head = lines[at] & LENS_HEAD != 0;
        let with = match is_head && at + 1 < lines.len() {
            true => n + size(at + 1),
            false => n,
        };
        if used + with > cap && at > start {
            break;
        }
        if is_head {
            *head = Some(at);
        }
        used += n;
        at += 1;
    }
    (at, continued)
}

fn lens_cap(height: u32) -> u32 {
    (height / LENS_LINE_PX).max(1)
}

/// The last head before row `at`, for [`lens_column`].
fn lens_head_before(lines: &[u8], at: usize) -> Option<usize> {
    lines[..at.min(lines.len())]
        .iter()
        .rposition(|l| l & LENS_HEAD != 0)
}

/// The row after the page that starts at `offset`. No allocation.
fn lens_page_end(
    lines: &[u8],
    offset: usize,
    cap: u32,
    cols: usize,
    head: &mut Option<usize>,
) -> usize {
    let mut at = offset.min(lines.len());
    for _ in 0..cols.max(1) {
        let (end, _) = lens_column(lines, at, cap, head);
        if end == at {
            break;
        }
        at = end;
    }
    at
}

/// The column flow of a lens (stage-spec §9.1): the list fills column 1 from row `offset`
/// and continues in the next column, like a newspaper; one paging offset. `lines[i]` is
/// how many 24 px lines row `i` takes (one or two; a row counts as one line at least),
/// with [`LENS_HEAD`] set on a group head and [`LENS_FREE`] on a row of no group;
/// `height` is the height of a column in px.
///
/// Greedy: a row goes into the column while all its lines fit; a row is never cut by a
/// column end (a line stays empty instead). A row taller than a column takes a column
/// for itself, so a page with rows left never is empty and paging by [`LensWindow::end`]
/// loses no row and draws none twice. The cost is the rows of the page, and one look
/// back for the head of the first row.
///
/// A column whose first row is inside a group starts with the head of that group again
/// ([`LensWindow::continued`]): one line of the column, no row.
///
/// A group head is never the last line of a column while a row follows it: a head that
/// fits but whose next row does not goes to the next column with that row. Only a head
/// at the start of a column whose next row does not fit beside it stays alone (a column
/// of one line, or a row as tall as the column). With no head in `lines` the flow is the
/// plain greedy one.
pub fn lens_window(lines: &[u8], offset: usize, height: u32, cols: usize) -> LensWindow {
    let cap = lens_cap(height);
    let mut at = offset.min(lines.len());
    let mut head = lens_head_before(lines, at);
    let mut out = Vec::with_capacity(cols.max(1));
    let mut continued = Vec::with_capacity(cols.max(1));
    for _ in 0..cols.max(1) {
        let (end, again) = lens_column(lines, at, cap, &mut head);
        if end == at {
            break;
        }
        out.push(at..end);
        continued.push(again);
        at = end;
    }
    LensWindow {
        cols: out,
        end: at,
        continued,
    }
}

/// The starts of the pages of a list, counted from row 0 (each starts at the end of the
/// one before): `page x of y` (§9.3 "Head"). One walk over the list; made with the rows,
/// never for a frame. An empty list has no page.
pub fn lens_pages(lines: &[u8], height: u32, cols: usize) -> Vec<usize> {
    let cap = lens_cap(height);
    let (mut at, mut head, mut out) = (0, None, vec![]);
    while at < lines.len() {
        out.push(at);
        let end = lens_page_end(lines, at, cap, cols, &mut head);
        if end == at {
            break;
        }
        at = end;
    }
    out
}

/// Where row `row` is drawn on the page at `offset`: its column and its line in the
/// column, the continued head counted. `None`: the row is not on that page.
pub fn lens_place(
    lines: &[u8],
    offset: usize,
    row: usize,
    height: u32,
    cols: usize,
) -> Option<(usize, u32)> {
    let w = lens_window(lines, offset, height, cols);
    let col = w.cols.iter().position(|c| c.contains(&row))?;
    let size = |i: usize| u32::from((lines[i] & !(LENS_HEAD | LENS_FREE)).max(1));
    let above: u32 = (w.cols[col].start..row).map(size).sum();
    Some((col, above + u32::from(w.continued[col].is_some())))
}

/// The start of the page that holds `row`, of the pages counted from row 0 (each starts
/// at the end of the one before). Paging moves between these starts only, so page back
/// and page forward undo each other. A `row` past the list: the last page. The cost is
/// the rows before `row`; it is paid on a key, never for a frame.
pub fn lens_page_start(lines: &[u8], row: usize, height: u32, cols: usize) -> usize {
    let cap = lens_cap(height);
    let (mut at, mut head) = (0, None);
    loop {
        let end = lens_page_end(lines, at, cap, cols, &mut head);
        if row < end || end >= lines.len() || end == at {
            return at;
        }
        at = end;
    }
}

/// `PgDn`: the offset of the next page; `offset` itself on the last page.
pub fn lens_page_next(lines: &[u8], offset: usize, height: u32, cols: usize) -> usize {
    let mut head = lens_head_before(lines, offset);
    let end = lens_page_end(lines, offset, lens_cap(height), cols, &mut head);
    if end >= lines.len() {
        return offset;
    }
    lens_page_start(lines, end, height, cols)
}

/// `PgUp`: the offset of the page before `offset`; 0 on the first page.
pub fn lens_page_back(lines: &[u8], offset: usize, height: u32, cols: usize) -> usize {
    match offset.min(lines.len()) {
        0 => 0,
        at => lens_page_start(lines, at - 1, height, cols),
    }
}

/// The offset that shows `row`: `offset` while its page holds the row (the window does
/// not move under a selection in view), else the start of the page of `row`
/// ([`lens_page_start`]).
pub fn lens_reveal(lines: &[u8], offset: usize, row: usize, height: u32, cols: usize) -> usize {
    let mut head = lens_head_before(lines, offset);
    if offset <= row && row < lens_page_end(lines, offset, lens_cap(height), cols, &mut head) {
        return offset;
    }
    lens_page_start(lines, row, height, cols)
}

/// The class list of the root element: width class, `compact`, `theme-light`, and
/// `reduce-motion` when `ui.reduce_motion` is on (stage-spec §11; no look changes).
pub fn root_class(fit: &str, compact: bool, light: bool, reduce_motion: bool) -> String {
    let mut c = format!("app {fit}");
    for (on, w) in [
        (compact, "compact"),
        (light, "theme-light"),
        (reduce_motion, "reduce-motion"),
    ] {
        if on {
            c.push(' ');
            c.push_str(w);
        }
    }
    c
}

#[cfg(test)]
mod root_class_tests {
    use super::root_class;

    #[test]
    fn reduce_motion_class_follows_the_flag() {
        assert_eq!(
            root_class("w-wide", false, false, true),
            "app w-wide reduce-motion"
        );
        assert_eq!(
            root_class("w-wide", true, true, false),
            "app w-wide compact theme-light"
        );
        assert_eq!(
            root_class("w-narrow", true, true, true),
            "app w-narrow compact theme-light reduce-motion"
        );
    }
}

#[cfg(test)]
mod sort_tests {
    use super::*;

    fn node(id: &str, title: &str, pinned: bool) -> TreeNode {
        TreeNode {
            id: id.parse().unwrap(),
            title: title.into(),
            repo: None,
            own_light: Light::Grey,
            light: Light::Grey,
            state: String::new(),
            unread: 0,
            pinned,
            silenced: false,
            location: Location::Local,
            agent: Default::default(),
            discovered: false,
            subagents: vec![],
            status_child: false,
            children: vec![],
        }
    }

    // Pin first, then case-insensitive title, then id on equal titles; kids sorted too.
    #[test]
    fn sort_stable_orders_pin_then_folded_title_then_id() {
        let mut kid = node("p", "root", false);
        kid.children = vec![node("k2", "Kid", false), node("k1", "kid", false)];
        let mut b = Board {
            groups: vec![neil_board::GroupNode {
                by: String::new(),
                key: "k".into(),
                title: "g".into(),
                light: Light::Grey,
                roots: vec![
                    node("z", "alpha", false),
                    node("c", "Beta", false),
                    node("b", "beta", false),
                    node("y", "zulu", true),
                    kid,
                ],
                user: None,
                stats: Default::default(),
                collapsed: false,
            }],
            needs_me: vec![],
        };
        sort_stable(&mut b);
        let ids: Vec<String> = b.groups[0].roots.iter().map(|n| n.id.to_string()).collect();
        assert_eq!(ids, ["y", "z", "b", "c", "p"]);
        let kids: Vec<String> = b.groups[0].roots[4]
            .children
            .iter()
            .map(|n| n.id.to_string())
            .collect();
        assert_eq!(kids, ["k1", "k2"]);
    }
}
