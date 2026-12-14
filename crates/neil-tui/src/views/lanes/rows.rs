//! The rows of the Projects and Activities lanes, built from a [`Snapshot`]. Pure: no I/O,
//! no `App`. The lanes keep their selection by identity, so a reload keeps it.

use crate::ui::Role;
use crate::ui::tree::{Fold, Row, TreeData};
use crate::views::home::store::{BranchLine, Snapshot};
use crate::views::status::{Badge, Cell};
use neil_core::project::{ActivityId, ActivityKind, ProjectId};
use neil_storage::ActivityRow;
use std::collections::{BTreeMap, BTreeSet};

/// The branches and PRs read for one session activity, and when (`Snapshot::now`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refs {
    pub at: i64,
    pub rows: Vec<BranchLine>,
}

/// The read branches of the session activities, by activity.
pub type RefMap = BTreeMap<ActivityId, Refs>;

/// The pseudo-project "Loose sessions" at the top of Projects: sessions in no project that
/// were started from a session profile ([`Snapshot::loose`]). Never a stored project id.
pub const LOOSE: ProjectId = -1;

/// Its label.
pub const LOOSE_LABEL: &str = "Loose sessions";

/// Deepest row painted (a deeper tree is cut, never looped).
const DEPTH: u8 = 16;

/// One Projects row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PRow {
    pub id: ProjectId,
    pub depth: u8,
    pub fold: Fold,
    pub label: String,
    /// Activities filed directly in it.
    pub count: usize,
    /// Rows under it (sub-projects too) that need the user ([`rollup`]); 0 until set.
    pub alert: usize,
}

/// One Activities row: a sub-project group or an activity (index into `snap.acts`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ARow {
    Group {
        id: ProjectId,
        depth: u8,
        fold: Fold,
        label: String,
        count: usize,
    },
    Act {
        idx: usize,
        id: ActivityId,
        depth: u8,
        fold: Fold,
        /// Byte offset of the label in the title: a member of an open title group shows
        /// only its rest (0: the whole title).
        skip: usize,
    },
    /// Sibling activities of one kind whose titles share their first words (S2):
    /// `fix flaky test … (4)`, closed until opened (`l`).
    Title {
        key: u64,
        depth: u8,
        fold: Fold,
        label: String,
        /// Its activities (indices into `snap.acts`), in row order.
        members: Vec<usize>,
        /// One of them needs the user: the row starts with `!`.
        needs: bool,
    },
    /// Branch `b` of session activity `act` (an index into its [`Refs`]).
    Branch {
        act: ActivityId,
        b: usize,
        depth: u8,
        label: String,
    },
    /// PR `p` of branch `b` of session activity `act`.
    Pr {
        act: ActivityId,
        b: usize,
        p: usize,
        depth: u8,
        label: String,
        state: &'static str,
    },
}

/// What the Activities lane has selected (by identity).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ASel {
    Group(ProjectId),
    /// A title group by its key ([`title_key`]).
    Title(u64),
    Act(ActivityId),
    Branch(ActivityId, usize),
    Pr(ActivityId, usize, usize),
}

impl ASel {
    /// The activity a row is or belongs to (`None`: a group).
    pub fn act(self) -> Option<ActivityId> {
        match self {
            ASel::Group(_) | ASel::Title(_) => None,
            ASel::Act(a) | ASel::Branch(a, _) | ASel::Pr(a, _, _) => Some(a),
        }
    }
}

impl ARow {
    pub fn sel(&self) -> ASel {
        match self {
            ARow::Group { id, .. } => ASel::Group(*id),
            ARow::Act { id, .. } => ASel::Act(*id),
            ARow::Title { key, .. } => ASel::Title(*key),
            ARow::Branch { act, b, .. } => ASel::Branch(*act, *b),
            ARow::Pr { act, b, p, .. } => ASel::Pr(*act, *b, *p),
        }
    }
}

/// The branch and PR of a ref row, from the read refs.
pub fn ref_of(
    refs: &RefMap,
    sel: ASel,
) -> Option<(&BranchLine, Option<&crate::views::home::store::PrRef>)> {
    match sel {
        ASel::Branch(a, b) => Some((refs.get(&a)?.rows.get(b)?, None)),
        ASel::Pr(a, b, p) => {
            let br = refs.get(&a)?.rows.get(b)?;
            Some((br, Some(br.prs.get(p)?)))
        }
        _ => None,
    }
}

/// A PR state as shown (`open`, `draft`, `merged`, `closed`; else `open`).
pub fn pr_state(s: &str) -> &'static str {
    match s {
        "draft" => "draft",
        "merged" => "merged",
        "closed" => "closed",
        _ => "open",
    }
}

/// The colour of a PR state.
pub fn pr_role(s: &str) -> Role {
    match s {
        "draft" => Role::Muted,
        "merged" => Role::Accent,
        "closed" => Role::Danger,
        _ => Role::Success,
    }
}

/// A branch row's label: the name, then how it stands against its upstream.
pub fn branch_label(b: &BranchLine) -> String {
    if b.sync.is_empty() {
        b.name.clone()
    } else {
        format!("{} {}", b.name, b.sync)
    }
}

fn push_refs(refs: &RefMap, a: ActivityId, depth: u8, out: &mut Vec<ARow>) {
    let Some(r) = refs.get(&a) else { return };
    for (b, br) in r.rows.iter().enumerate() {
        out.push(ARow::Branch {
            act: a,
            b,
            depth,
            label: br.name.clone(),
        });
        for (p, pr) in br.prs.iter().enumerate() {
            out.push(ARow::Pr {
                act: a,
                b,
                p,
                depth: depth.saturating_add(1),
                label: format!("#{} {}", pr.pr.number, pr.pr.title),
                state: pr_state(&pr.state),
            });
        }
    }
}

fn children(s: &Snapshot, parent: Option<ProjectId>) -> impl Iterator<Item = usize> + '_ {
    (0..s.projects.len()).filter(move |&i| s.projects[i].parent_id == parent)
}

fn fold(has: bool, closed: bool) -> Fold {
    match (has, closed) {
        (false, _) => Fold::Leaf,
        (true, true) => Fold::Closed,
        (true, false) => Fold::Open,
    }
}

/// The project tree, top-level projects first, children under their parent; `folded`
/// projects hide their children.
pub fn projects(s: &Snapshot, folded: &BTreeSet<ProjectId>) -> Vec<PRow> {
    fn add(
        s: &Snapshot,
        folded: &BTreeSet<ProjectId>,
        i: usize,
        depth: u8,
        seen: &mut BTreeSet<ProjectId>,
        out: &mut Vec<PRow>,
    ) {
        let p = &s.projects[i];
        if !seen.insert(p.id) {
            return;
        }
        let kids: Vec<usize> = children(s, Some(p.id)).collect();
        let closed = folded.contains(&p.id);
        out.push(PRow {
            id: p.id,
            depth,
            fold: fold(!kids.is_empty(), closed),
            label: p.name.clone(),
            count: s.shown_in_project(p.id).count(),
            alert: 0,
        });
        if closed || depth >= DEPTH {
            return;
        }
        for k in kids {
            add(s, folded, k, depth + 1, seen, out);
        }
    }
    let known: BTreeSet<ProjectId> = s.projects.iter().map(|p| p.id).collect();
    let mut out = Vec::with_capacity(s.projects.len() + 1);
    if !s.loose.is_empty() {
        out.push(PRow {
            id: LOOSE,
            depth: 0,
            fold: Fold::Leaf,
            label: LOOSE_LABEL.into(),
            count: s.shown_loose(),
            alert: 0,
        });
    }
    let mut seen = BTreeSet::new();
    // Roots: no parent, or a parent that is not listed (archived).
    let roots: Vec<usize> = (0..s.projects.len())
        .filter(|&i| s.projects[i].parent_id.is_none_or(|p| !known.contains(&p)))
        .collect();
    for i in roots {
        add(s, folded, i, 0, &mut seen, &mut out);
    }
    out
}

/// The folds of the Activities lane: sub-project groups and activities folded, title
/// groups opened (a title group is closed until opened).
#[derive(Clone, Copy)]
pub struct Folds<'a> {
    pub groups: &'a BTreeSet<ProjectId>,
    pub acts: &'a BTreeSet<ActivityId>,
    pub titles: &'a BTreeSet<u64>,
}

/// The activities of `root`, children under their parents; then each sub-project as a
/// group row with its own activities and sub-projects under it. Opened title groups are
/// `open_titles`; the others are closed.
pub fn activities(
    s: &Snapshot,
    root: ProjectId,
    folded_groups: &BTreeSet<ProjectId>,
    folded: &BTreeSet<ActivityId>,
    open_titles: &BTreeSet<u64>,
    needs: &dyn Fn(&ActivityRow) -> bool,
    refs: &RefMap,
) -> Vec<ARow> {
    let f = Folds {
        groups: folded_groups,
        acts: folded,
        titles: open_titles,
    };
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    project_acts(s, root, 0, f, needs, refs, &mut out);
    for c in children(s, Some(root)) {
        group(s, c, 0, f, needs, refs, &mut seen, &mut out);
    }
    out
}

/// The class of an activity for title groups: its kind (only one kind groups together).
fn class(k: ActivityKind) -> u64 {
    k as u64
}

/// The key of the title group of activity `a` filed in project `p` (`None`: its title has
/// too few words). Stable across runs: the fold state is kept by it.
pub fn title_key(p: ProjectId, a: &ActivityRow) -> Option<u64> {
    let k = neil_ui::title_group::key(class(a.kind), &a.title)?;
    Some(neil_ui::title_group::mix(&[p as u64, k]))
}

/// Opens the title group activity `a` is in, in project `p` (Find and `g` reach a member of a
/// closed group). A key with no group is harmless.
pub fn reveal(p: ProjectId, a: &ActivityRow, open: &mut BTreeSet<u64>) {
    if let Some(k) = title_key(p, a) {
        open.insert(k);
    }
}

#[allow(clippy::too_many_arguments)]
fn group(
    s: &Snapshot,
    i: usize,
    depth: u8,
    f: Folds<'_>,
    needs: &dyn Fn(&ActivityRow) -> bool,
    refs: &RefMap,
    seen: &mut BTreeSet<ProjectId>,
    out: &mut Vec<ARow>,
) {
    let p = &s.projects[i];
    if !seen.insert(p.id) || depth >= DEPTH {
        return;
    }
    let count = s.shown_in_project(p.id).count();
    let kids: Vec<usize> = children(s, Some(p.id)).collect();
    let closed = f.groups.contains(&p.id);
    out.push(ARow::Group {
        id: p.id,
        depth,
        fold: fold(count > 0 || !kids.is_empty(), closed),
        label: p.name.clone(),
        count,
    });
    if closed {
        return;
    }
    project_acts(s, p.id, depth + 1, f, needs, refs, out);
    for k in kids {
        group(s, k, depth + 1, f, needs, refs, seen, out);
    }
}

fn project_acts(
    s: &Snapshot,
    p: ProjectId,
    depth: u8,
    f: Folds<'_>,
    needs: &dyn Fn(&ActivityRow) -> bool,
    refs: &RefMap,
    out: &mut Vec<ARow>,
) {
    let loose = |i: usize| {
        let a = &s.acts[i];
        s.loose.contains(&a.id)
            || (a.project_id.is_none() && a.parent_id.is_some_and(|q| s.loose.contains(&q)))
    };
    // A snoozed row (`row_overlay`) and what is filed under it are out until they wake.
    let snoozed = |a: ActivityId| s.snoozed.binary_search(&a).is_ok();
    let mine: Vec<usize> = (0..s.acts.len())
        .filter(|&i| !snoozed(s.acts[i].id) && !s.acts[i].parent_id.is_some_and(snoozed))
        .filter(|&i| {
            if p == LOOSE {
                loose(i)
            } else {
                s.acts[i].project_id == Some(p)
            }
        })
        .collect();
    let ids: BTreeSet<ActivityId> = mine.iter().map(|&i| s.acts[i].id).collect();
    // Children by parent, in their order (one pass, not one scan per row).
    let mut kids_of: BTreeMap<ActivityId, Vec<usize>> = BTreeMap::new();
    for &i in &mine {
        if let Some(q) = s.acts[i]
            .parent_id
            .filter(|q| ids.contains(q) && *q != s.acts[i].id)
        {
            kids_of.entry(q).or_default().push(i);
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn add(
        s: &Snapshot,
        kids_of: &BTreeMap<ActivityId, Vec<usize>>,
        at: usize,
        depth: u8,
        skip: usize,
        folded: &BTreeSet<ActivityId>,
        refs: &RefMap,
        out: &mut Vec<ARow>,
    ) {
        let a = &s.acts[at];
        let kids = kids_of.get(&a.id).map_or(&[][..], Vec::as_slice);
        let branches = refs.get(&a.id).is_some_and(|r| !r.rows.is_empty());
        let closed = folded.contains(&a.id);
        out.push(ARow::Act {
            idx: at,
            id: a.id,
            depth,
            fold: fold(!kids.is_empty() || branches, closed),
            skip,
        });
        if closed || depth >= DEPTH {
            return;
        }
        push_refs(refs, a.id, depth + 1, out);
        for &c in kids {
            add(s, kids_of, c, depth + 1, 0, folded, refs, out);
        }
    }
    let mut roots: Vec<usize> = (mine.iter().copied())
        .filter(|&i| s.acts[i].parent_id.is_none_or(|q| !ids.contains(&q)))
        .collect();
    // What needs the user first (itself or a child), the rest in their order (stable).
    let wants = |i: usize| {
        needs(&s.acts[i])
            || kids_of
                .get(&s.acts[i].id)
                .is_some_and(|k| k.iter().any(|&c| needs(&s.acts[c])))
    };
    let want: BTreeSet<usize> = roots.iter().copied().filter(|&i| wants(i)).collect();
    roots.sort_by_key(|&i| !want.contains(&i));
    // Title groups among the roots (S2): one row for the group, its members under it.
    let items: Vec<(u64, &str)> = (roots.iter())
        .map(|&i| (class(s.acts[i].kind), s.acts[i].title.as_str()))
        .collect();
    let groups = neil_ui::title_group::group_classed(&items);
    let mut first: BTreeMap<usize, usize> = BTreeMap::new();
    let mut member: BTreeSet<usize> = BTreeSet::new();
    for (g, x) in groups.iter().enumerate() {
        first.insert(x.members[0], g);
        member.extend(x.members.iter().copied());
    }
    for (j, &i) in roots.iter().enumerate() {
        if let Some(&g) = first.get(&j) {
            let x = &groups[g];
            let key = neil_ui::title_group::mix(&[p as u64, x.key]);
            let open = f.titles.contains(&key);
            let members: Vec<usize> = x.members.iter().map(|&m| roots[m]).collect();
            let needs_any = members.iter().any(|&m| want.contains(&m));
            out.push(ARow::Title {
                key,
                depth,
                fold: if open { Fold::Open } else { Fold::Closed },
                label: neil_ui::title_group::label(&s.acts[i].title, x.words, members.len()),
                members: members.clone(),
                needs: needs_any,
            });
            for m in members {
                // A closed group still shows the members that need the user.
                if open || want.contains(&m) {
                    let skip = neil_ui::title_group::rest_at(&s.acts[m].title, x.words);
                    add(s, &kids_of, m, depth + 1, skip, f.acts, refs, out);
                }
            }
            continue;
        }
        if member.contains(&j) {
            continue;
        }
        add(s, &kids_of, i, depth, 0, f.acts, refs, out);
    }
}

/// V1 roll-up: sets each Projects row's `alert` to the activities under it (its own and its
/// sub-projects', any depth) that need the user; "Loose sessions" counts its own.
pub fn rollup(s: &Snapshot, rows: &mut [PRow], needs: &dyn Fn(&ActivityRow) -> bool) {
    let mut n: BTreeMap<ProjectId, usize> = BTreeMap::new();
    let parent: BTreeMap<ProjectId, Option<ProjectId>> =
        s.projects.iter().map(|p| (p.id, p.parent_id)).collect();
    for a in s.acts.iter().filter(|a| needs(a)) {
        let mut up = match a.project_id {
            Some(p) => Some(p),
            None if s.loose.contains(&a.id)
                || a.parent_id.is_some_and(|q| s.loose.contains(&q)) =>
            {
                Some(LOOSE)
            }
            None => None,
        };
        let mut depth = 0;
        while let Some(p) = up {
            *n.entry(p).or_default() += 1;
            up = parent.get(&p).copied().flatten();
            depth += 1;
            if depth > DEPTH {
                break;
            }
        }
    }
    for r in rows {
        r.alert = n.get(&r.id).copied().unwrap_or(0);
    }
}

/// The mark of an activity kind (its `KindSpec::mark`, its view's colour).
pub fn mark(k: ActivityKind) -> (&'static str, Role) {
    super::kinds::mark(k)
}

/// The mark of activity `a`: a local session of another agent shows that agent's mark
/// (opencode `◇`, codex `⬢`, …), not the Claude `●`.
pub fn mark_of(snap: &Snapshot, a: &neil_storage::ActivityRow) -> (&'static str, Role) {
    if a.kind == ActivityKind::Local {
        let ag = snap.agent_of(a.id);
        if ag != neil_core::Agent::Claude {
            let m = neil_core::agents::builtin(ag).map_or("◇", |s| s.mark);
            return (crate::ui::icons::lead(m), Role::Accent);
        }
    }
    mark(a.kind)
}

/// Digits as glyph cells (the status column draws one glyph per cell).
const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

fn number(n: usize, tone: Role, out: &mut Vec<Cell>) {
    for c in n.to_string().bytes() {
        out.push((DIGITS[usize::from(c - b'0')], tone));
    }
}

/// A branch row's status column (two columns, H17): how it stands against its upstream,
/// `↑2↓1`, `✓` pushed, `○` not pushed, `⊘` upstream gone (the words are in Details).
pub fn branch_cells(sync: &str) -> Vec<Cell> {
    let m = Role::Muted;
    let mut out = vec![];
    for part in sync.split_whitespace() {
        let (g, n) = if let Some(n) = part.strip_prefix('↑') {
            ("↑", n)
        } else if let Some(n) = part.strip_prefix('↓') {
            ("↓", n)
        } else {
            continue;
        };
        out.push((g, Role::Warning));
        if let Ok(n) = n.parse() {
            number(n, Role::Warning, &mut out);
        }
    }
    if out.is_empty() {
        match sync {
            "pushed" => out.push(("✓", Role::Success)),
            "not pushed" => out.push(("○", m)),
            "upstream gone" => out.push(("⊘", Role::Danger)),
            _ => {}
        }
    }
    out
}

/// A PR row's status column: its state glyph (`○` open, `◌` draft, `●` merged, `⊘` closed).
pub fn pr_cells(state: &str) -> Vec<Cell> {
    vec![match state {
        "draft" => ("◌", Role::Muted),
        "merged" => ("●", crate::ui::theme::MERGED),
        "closed" => ("⊘", Role::Danger),
        _ => ("○", Role::Success),
    }]
}

/// A title group's status column: how many members stand in each state, `?1 ▶2 ✓1`, by
/// the state glyph of their badges (cell 1), in the order the members come.
pub fn tally(badges: &[Badge]) -> Vec<Cell> {
    let mut seen: Vec<(Cell, usize)> = vec![];
    for b in badges {
        let Some(c) = b.cells.get(1).filter(|c| c.0.trim() != "") else {
            continue;
        };
        match seen.iter_mut().find(|(x, _)| x.0 == c.0) {
            Some((_, n)) => *n += 1,
            None => seen.push((*c, 1)),
        }
    }
    let mut out = vec![];
    for (i, (c, n)) in seen.into_iter().enumerate() {
        if i > 0 {
            out.push((" ", Role::Muted));
        }
        out.push(c);
        number(n, c.1, &mut out);
    }
    out
}

/// Fills the status column of the rows that have no badge of their own: title groups (the
/// tally of their members' `badge`s), branches and PRs. `badges` is parallel to `rows`.
pub fn fill(rows: &[ARow], refs: &RefMap, badges: &mut [Badge], badge: &dyn Fn(usize) -> Badge) {
    for (r, b) in rows.iter().zip(badges.iter_mut()) {
        match r {
            ARow::Title { members, needs, .. } => {
                let m: Vec<Badge> = members.iter().map(|&i| badge(i)).collect();
                b.cells = tally(&m);
                b.needs = *needs;
            }
            ARow::Branch { act, b: i, .. } => {
                if let Some(x) = refs.get(act).and_then(|r| r.rows.get(*i)) {
                    b.cells = branch_cells(&x.sync);
                }
            }
            ARow::Pr { state, .. } => b.cells = pr_cells(state),
            _ => {}
        }
    }
}

/// The number of columns of a painted lane row (H17: at most two, title and status). A run
/// of two or more blanks ends a column; the fold mark and the lead are part of the title.
pub fn columns(line: &str) -> usize {
    line.split("  ").filter(|c| !c.trim().is_empty()).count()
}

/// [`TreeData`] over Projects rows.
pub struct PData(pub Vec<PRow>);

impl TreeData for PData {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn row(&self, i: usize) -> Row<'_> {
        let r = &self.0[i];
        let mut x = Row::new(&r.label);
        x.depth = r.depth;
        x.fold = r.fold;
        x.count = Some(r.count);
        x.alert = r.alert;
        x
    }
}

/// [`TreeData`] over Activities rows (labels borrowed from the snapshot).
pub struct AData(
    pub Vec<ARow>,
    pub std::sync::Arc<Snapshot>,
    /// The status of each row (parallel to the rows; `Badge::default()` for none).
    pub Vec<Badge>,
    /// Group rows: how many activities under it need the user.
    pub std::collections::BTreeMap<ProjectId, usize>,
);

impl TreeData for AData {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn row(&self, i: usize) -> Row<'_> {
        match &self.0[i] {
            ARow::Group {
                id,
                depth,
                fold,
                label,
                count,
            } => {
                let mut x = Row::new(label);
                x.depth = *depth;
                x.fold = *fold;
                x.head = true;
                x.count = Some(*count);
                x.alert = self.3.get(id).copied().unwrap_or(0);
                x
            }
            ARow::Title {
                depth,
                fold,
                label,
                needs,
                ..
            } => {
                let mut x = Row::new(label);
                x.depth = *depth;
                x.fold = *fold;
                x.head = true;
                x.lead = Some(if *needs {
                    (crate::ui::icons::lead("!"), Role::Warning)
                } else {
                    (crate::ui::icons::lead("≡"), Role::Muted)
                });
                if let Some(b) = self.2.get(i) {
                    x.cells = &b.cells;
                }
                if *needs {
                    x.tone = Some(Role::Warning);
                }
                x
            }
            ARow::Act {
                idx,
                depth,
                fold,
                skip,
                ..
            } => {
                let a = &self.1.acts[*idx];
                let b = &self.2[i];
                let title = a.title.get(*skip..).unwrap_or(&a.title);
                let mut x = Row::new(b.row.as_deref().unwrap_or(title));
                x.depth = *depth;
                x.fold = *fold;
                x.lead = Some(mark_of(&self.1, a));
                x.cells = &b.cells;
                if b.needs {
                    x.tone = Some(Role::Warning);
                    x.head = true;
                }
                x
            }
            ARow::Branch { depth, label, .. } => {
                let mut x = Row::new(label);
                x.depth = *depth;
                x.fold = Fold::Leaf;
                x.lead = Some((crate::ui::icons::lead("⎇"), Role::Muted));
                if let Some(b) = self.2.get(i) {
                    x.cells = &b.cells;
                }
                x
            }
            ARow::Pr {
                depth,
                label,
                state,
                ..
            } => {
                let mut x = Row::new(label);
                x.depth = *depth;
                x.fold = Fold::Leaf;
                x.lead = Some((crate::ui::icons::lead("#"), pr_role(state)));
                if let Some(b) = self.2.get(i) {
                    x.cells = &b.cells;
                }
                x
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_storage::{ActivityRow, ProjectRow};

    fn p(id: i64, parent: Option<i64>, name: &str) -> ProjectRow {
        ProjectRow {
            id,
            name: name.into(),
            note: String::new(),
            account: None,
            ord: id,
            archived_at: None,
            created_at: 0,
            repos: vec![],
            parent_id: parent,
        }
    }

    fn a(id: i64, project: i64, parent: Option<i64>) -> ActivityRow {
        ActivityRow {
            id,
            kind: ActivityKind::Local,
            key: format!("k{id}"),
            project_id: Some(project),
            parent_id: parent,
            title: format!("a{id}"),
            repo: None,
            account: None,
            ord: 0,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn snap() -> Snapshot {
        Snapshot {
            projects: vec![
                p(1, None, "top"),
                p(2, Some(1), "sub"),
                p(3, Some(2), "deep"),
                p(4, None, "other"),
            ],
            acts: vec![
                a(10, 1, None),
                a(11, 1, Some(10)),
                a(12, 2, None),
                a(13, 3, None),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn project_tree_nests_and_folds() {
        let s = snap();
        let r = projects(&s, &BTreeSet::new());
        let v: Vec<_> = r.iter().map(|r| (r.id, r.depth)).collect();
        assert_eq!(v, [(1, 0), (2, 1), (3, 2), (4, 0)]);
        assert_eq!(r[0].fold, Fold::Open);
        assert_eq!(r[3].fold, Fold::Leaf);
        let r = projects(&s, &BTreeSet::from([1]));
        assert_eq!(r.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 4]);
        assert_eq!(r[0].fold, Fold::Closed);
    }

    #[test]
    fn activities_group_sub_projects_and_nest_children() {
        let s = snap();
        let r = activities(
            &s,
            1,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &BTreeSet::new(),
            &|_| false,
            &RefMap::new(),
        );
        let v: Vec<_> = r
            .iter()
            .map(|r| match r {
                ARow::Group { id, depth, .. } => (format!("g{id}"), *depth),
                ARow::Act { id, depth, .. } => (format!("a{id}"), *depth),
                _ => unreachable!(),
            })
            .collect();
        let want = [
            ("a10", 0),
            ("a11", 1),
            ("g2", 0),
            ("a12", 1),
            ("g3", 1),
            ("a13", 2),
        ];
        assert_eq!(v, want.map(|(a, b)| (a.to_string(), b as u8)).to_vec());
        let r = activities(
            &s,
            1,
            &BTreeSet::from([2]),
            &BTreeSet::from([10]),
            &BTreeSet::new(),
            &|_| false,
            &RefMap::new(),
        );
        assert_eq!(r.len(), 2, "child of 10 and the group's rows are folded");
    }

    #[test]
    fn a_snoozed_row_and_its_children_are_out() {
        let s = Snapshot {
            snoozed: vec![10],
            ..snap()
        };
        let r = activities(
            &s,
            1,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &BTreeSet::new(),
            &|_| false,
            &RefMap::new(),
        );
        let ids: Vec<_> = (r.iter())
            .filter_map(|r| match r {
                ARow::Act { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(ids, [12, 13]);
        // The lane counts leave them out too.
        assert_eq!(
            s.shown_in_project(1).count(),
            s.in_project(1).count() - (s.in_project(1).filter(|a| s.is_snoozed(a)).count())
        );
        assert!(s.in_project(1).any(|a| s.is_snoozed(a)));
    }

    fn refs() -> RefMap {
        use crate::views::home::store::PrRef;
        let pr = |n, st: &str| PrRef {
            pr: neil_storage::PrMatch {
                number: n,
                title: format!("pr{n}"),
                ..Default::default()
            },
            state: st.into(),
        };
        let br = |name: &str, sync: &str, prs| BranchLine {
            name: name.into(),
            repo: Some("acme/widgets".into()),
            sync: sync.into(),
            prs,
        };
        RefMap::from([(
            12,
            Refs {
                at: 0,
                rows: vec![
                    br("feat/a", "↑2", vec![pr(7, "merged")]),
                    br("main", "pushed", vec![]),
                ],
            },
        )])
    }

    #[test]
    fn session_branches_and_prs_nest_under_their_activity_and_fold() {
        let s = snap();
        let r = activities(
            &s,
            1,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &BTreeSet::new(),
            &|_| false,
            &refs(),
        );
        let at = r.iter().position(|x| x.sel() == ASel::Act(12)).unwrap();
        let ARow::Act { fold, depth, .. } = &r[at] else {
            panic!()
        };
        assert_eq!((*fold, *depth), (Fold::Open, 1));
        assert_eq!(r[at + 1].sel(), ASel::Branch(12, 0));
        assert_eq!(r[at + 2].sel(), ASel::Pr(12, 0, 0));
        assert_eq!(r[at + 3].sel(), ASel::Branch(12, 1));
        let ARow::Pr { label, depth, .. } = &r[at + 2] else {
            panic!()
        };
        assert_eq!((label.as_str(), *depth), ("#7 pr7", 3));
        let m = refs();
        let (b, p) = ref_of(&m, ASel::Pr(12, 0, 0)).unwrap();
        assert_eq!((b.name.as_str(), p.unwrap().pr.number), ("feat/a", 7));
        assert_eq!(ASel::Pr(12, 0, 0).act(), Some(12));
        let r2 = activities(
            &s,
            1,
            &BTreeSet::new(),
            &BTreeSet::from([12]),
            &BTreeSet::new(),
            &|_| false,
            &m,
        );
        assert_eq!(r2.len(), r.len() - 3, "folding the session hides its refs");
    }

    #[test]
    fn rows_that_need_the_user_come_first_children_stay_under_parents() {
        let mut s = snap();
        s.acts.push(a(14, 1, None));
        let ids = |r: Vec<ARow>| -> Vec<i64> {
            r.iter()
                .filter_map(|r| match r {
                    ARow::Act { id, .. } => Some(*id),
                    _ => None,
                })
                .collect()
        };
        let none = BTreeSet::new();
        let r = activities(
            &s,
            1,
            &none,
            &none,
            &BTreeSet::new(),
            &|x| x.id == 14,
            &RefMap::new(),
        );
        assert_eq!(&ids(r)[..3], [14, 10, 11]);
        // A child that needs the user lifts its parent.
        let r = activities(
            &s,
            1,
            &none,
            &none,
            &BTreeSet::new(),
            &|x| x.id == 11,
            &RefMap::new(),
        );
        assert_eq!(&ids(r)[..3], [10, 11, 14]);
        let r = activities(
            &s,
            1,
            &none,
            &none,
            &BTreeSet::new(),
            &|_| false,
            &RefMap::new(),
        );
        assert_eq!(&ids(r)[..3], [10, 11, 14]);
    }

    #[test]
    fn loose_sessions_are_a_pseudo_project_on_top() {
        let mut s = snap();
        assert!(projects(&s, &BTreeSet::new()).iter().all(|r| r.id != LOOSE));
        let mut loose = a(20, 0, None);
        loose.project_id = None;
        let mut child = a(21, 0, Some(20));
        child.project_id = None;
        let mut other = a(22, 0, None);
        other.project_id = None;
        s.acts.extend([loose, child, other]);
        s.loose = vec![20];
        let r = projects(&s, &BTreeSet::new());
        assert_eq!((r[0].id, r[0].count), (LOOSE, 1));
        assert_eq!(r[0].label, LOOSE_LABEL);
        let r = activities(
            &s,
            LOOSE,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &BTreeSet::new(),
            &|_| false,
            &RefMap::new(),
        );
        let ids: Vec<_> = r.iter().map(ARow::sel).collect();
        assert_eq!(
            ids,
            [ASel::Act(20), ASel::Act(21)],
            "unprofiled 22 stays out"
        );
    }

    fn flaky(s: &mut Snapshot, n: i64) {
        for i in 0..n {
            let mut x = a(100 + i, 4, None);
            x.title = format!("Fix flaky test in module {i}");
            s.acts.push(x);
        }
        let mut x = a(200, 4, None);
        x.title = "Add retries".into();
        s.acts.push(x);
    }

    #[test]
    fn similar_titles_fold_into_one_closed_group_row() {
        let mut s = snap();
        flaky(&mut s, 12);
        let none = BTreeSet::new();
        let r = activities(
            &s,
            4,
            &none,
            &none,
            &BTreeSet::new(),
            &|_| false,
            &RefMap::new(),
        );
        assert_eq!(r.len(), 2, "{r:?}");
        let ARow::Title {
            key,
            label,
            fold,
            members,
            needs,
            depth,
        } = &r[0]
        else {
            panic!("{r:?}")
        };
        assert_eq!(label, "Fix flaky test in module … (12)");
        assert_eq!(
            (*fold, members.len(), *needs, *depth),
            (Fold::Closed, 12, false, 0)
        );
        assert_eq!(r[1].sel(), ASel::Act(200));
        assert_eq!(title_key(4, &s.acts[members[0]]), Some(*key));
        // Opened: each member shows only its rest, one level deeper.
        let open = BTreeSet::from([*key]);
        let r = activities(&s, 4, &none, &none, &open, &|_| false, &RefMap::new());
        assert_eq!(r.len(), 14);
        let ARow::Act {
            idx, skip, depth, ..
        } = &r[1]
        else {
            panic!()
        };
        assert_eq!((&s.acts[*idx].title[*skip..], *depth), ("0", 1));
        assert_eq!(r[0].sel(), ASel::Title(*key));
        assert_eq!(ASel::Title(*key).act(), None);
    }

    #[test]
    fn a_member_that_needs_you_shows_under_its_closed_group() {
        let mut s = snap();
        flaky(&mut s, 4);
        let none = BTreeSet::new();
        let r = activities(
            &s,
            4,
            &none,
            &none,
            &BTreeSet::new(),
            &|x| x.id == 102,
            &RefMap::new(),
        );
        let v: Vec<ASel> = r.iter().map(ARow::sel).collect();
        assert!(matches!(r[0], ARow::Title { needs: true, .. }), "{r:?}");
        assert_eq!(v[1], ASel::Act(102));
        assert_eq!(v[2], ASel::Act(200));
        assert_eq!(v.len(), 3);
    }

    #[test]
    fn two_column_cells_for_refs_and_groups() {
        let t = |c: Vec<Cell>| c.iter().map(|c| c.0).collect::<String>();
        assert_eq!(t(branch_cells("↑2 ↓10")), "↑2↓10");
        assert_eq!(t(branch_cells("pushed")), "✓");
        assert_eq!(t(branch_cells("upstream gone")), "⊘");
        assert_eq!(t(branch_cells("")), "");
        assert_eq!(t(pr_cells("merged")), "●");
        let b = |g: &'static str| Badge {
            cells: vec![(" ", Role::Muted), (g, Role::Muted)],
            ..Badge::default()
        };
        let v = [b("?"), b("▶"), b("▶"), b("✓"), Badge::default()];
        assert_eq!(t(tally(&v)), "?1 ▶2 ✓1");
        assert_eq!(columns(" ▸ ≡ fix flaky … (4)        ?1 ▶2 ✓1 "), 2);
        assert_eq!(columns(" ● a  b  c"), 3);
    }

    #[test]
    fn a_parent_loop_does_not_hang() {
        let mut s = snap();
        s.projects[0].parent_id = Some(3);
        let r = projects(&s, &BTreeSet::new());
        assert!(r.len() <= 4);
    }
}
