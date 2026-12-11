//! The rows of the Projects and Activities lanes, built from a [`Snapshot`]. Pure: no I/O,
//! no `App`. The lanes keep their selection by identity, so a reload keeps it.

use crate::ui::Role;
use crate::ui::tree::{Fold, Row, TreeData};
use crate::views::home::store::{BranchLine, Snapshot};
use crate::views::status::Badge;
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
    Act(ActivityId),
    Branch(ActivityId, usize),
    Pr(ActivityId, usize, usize),
}

impl ASel {
    /// The activity a row is or belongs to (`None`: a group).
    pub fn act(self) -> Option<ActivityId> {
        match self {
            ASel::Group(_) => None,
            ASel::Act(a) | ASel::Branch(a, _) | ASel::Pr(a, _, _) => Some(a),
        }
    }
}

impl ARow {
    pub fn sel(&self) -> ASel {
        match self {
            ARow::Group { id, .. } => ASel::Group(*id),
            ARow::Act { id, .. } => ASel::Act(*id),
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
            label: branch_label(br),
        });
        for (p, pr) in br.prs.iter().enumerate() {
            out.push(ARow::Pr {
                act: a,
                b,
                p,
                depth: depth.saturating_add(1),
                label: format!(
                    "#{} {} · {}",
                    pr.pr.number,
                    pr.pr.title,
                    pr_state(&pr.state)
                ),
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
            count: s.in_project(p.id).count(),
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
            count: s.loose.len(),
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

/// The activities of `root`, children under their parents; then each sub-project as a
/// group row with its own activities and sub-projects under it.
pub fn activities(
    s: &Snapshot,
    root: ProjectId,
    folded_groups: &BTreeSet<ProjectId>,
    folded: &BTreeSet<ActivityId>,
    needs: &dyn Fn(&ActivityRow) -> bool,
    refs: &RefMap,
) -> Vec<ARow> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    project_acts(s, root, 0, folded, needs, refs, &mut out);
    for c in children(s, Some(root)) {
        group(
            s,
            c,
            0,
            folded_groups,
            folded,
            needs,
            refs,
            &mut seen,
            &mut out,
        );
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn group(
    s: &Snapshot,
    i: usize,
    depth: u8,
    fg: &BTreeSet<ProjectId>,
    fa: &BTreeSet<ActivityId>,
    needs: &dyn Fn(&ActivityRow) -> bool,
    refs: &RefMap,
    seen: &mut BTreeSet<ProjectId>,
    out: &mut Vec<ARow>,
) {
    let p = &s.projects[i];
    if !seen.insert(p.id) || depth >= DEPTH {
        return;
    }
    let count = s.in_project(p.id).count();
    let kids: Vec<usize> = children(s, Some(p.id)).collect();
    let closed = fg.contains(&p.id);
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
    project_acts(s, p.id, depth + 1, fa, needs, refs, out);
    for k in kids {
        group(s, k, depth + 1, fg, fa, needs, refs, seen, out);
    }
}

fn project_acts(
    s: &Snapshot,
    p: ProjectId,
    depth: u8,
    folded: &BTreeSet<ActivityId>,
    needs: &dyn Fn(&ActivityRow) -> bool,
    refs: &RefMap,
    out: &mut Vec<ARow>,
) {
    let loose = |i: usize| {
        let a = &s.acts[i];
        s.loose.contains(&a.id)
            || (a.project_id.is_none() && a.parent_id.is_some_and(|q| s.loose.contains(&q)))
    };
    let mine: Vec<usize> = (0..s.acts.len())
        .filter(|&i| {
            if p == LOOSE {
                loose(i)
            } else {
                s.acts[i].project_id == Some(p)
            }
        })
        .collect();
    let has = |id| mine.iter().any(|&i| s.acts[i].id == id);
    fn add(
        s: &Snapshot,
        mine: &[usize],
        at: usize,
        depth: u8,
        folded: &BTreeSet<ActivityId>,
        refs: &RefMap,
        out: &mut Vec<ARow>,
    ) {
        let a = &s.acts[at];
        let kids: Vec<usize> = (mine.iter().copied())
            .filter(|&c| s.acts[c].parent_id == Some(a.id) && c != at)
            .collect();
        let branches = refs.get(&a.id).is_some_and(|r| !r.rows.is_empty());
        let closed = folded.contains(&a.id);
        out.push(ARow::Act {
            idx: at,
            id: a.id,
            depth,
            fold: fold(!kids.is_empty() || branches, closed),
        });
        if closed || depth >= DEPTH {
            return;
        }
        push_refs(refs, a.id, depth + 1, out);
        for c in kids {
            add(s, mine, c, depth + 1, folded, refs, out);
        }
    }
    let mut roots: Vec<usize> = (mine.iter().copied())
        .filter(|&i| s.acts[i].parent_id.is_none_or(|q| !has(q)))
        .collect();
    // What needs the user first (itself or a child), the rest in their order (stable).
    let wants = |i: usize| {
        needs(&s.acts[i])
            || (mine.iter())
                .any(|&c| s.acts[c].parent_id == Some(s.acts[i].id) && needs(&s.acts[c]))
    };
    roots.sort_by_key(|&i| !wants(i));
    for i in roots {
        add(s, &mine, i, depth, folded, refs, out);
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

/// The mark of an activity kind.
pub fn mark(k: ActivityKind) -> (&'static str, Role) {
    match k {
        ActivityKind::Local => ("●", Role::Accent),
        ActivityKind::Cloud => ("◆", Role::Info),
        ActivityKind::Terminal => ("$", Role::Muted),
        ActivityKind::Pr => ("#", Role::Success),
        ActivityKind::Slack => ("@", Role::Muted),
        ActivityKind::WatchPr => ("◎", Role::Warning),
        ActivityKind::WatchCmd => ("⟳", Role::Warning),
    }
}

/// The mark of activity `a`: an opencode session is `◇`, not the Claude `●`.
pub fn mark_of(snap: &Snapshot, a: &neil_storage::ActivityRow) -> (&'static str, Role) {
    if a.kind == ActivityKind::Local && snap.opencode.contains(&a.id) {
        return ("◇", Role::Accent);
    }
    mark(a.kind)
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
            ARow::Act {
                idx, depth, fold, ..
            } => {
                let a = &self.1.acts[*idx];
                let mut x = Row::new(&a.title);
                x.depth = *depth;
                x.fold = *fold;
                x.lead = Some(mark_of(&self.1, a));
                let b = &self.2[i];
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
                x.lead = Some(("⎇", Role::Muted));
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
                x.lead = Some(("#", pr_role(state)));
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
            &|_| false,
            &RefMap::new(),
        );
        assert_eq!(r.len(), 2, "child of 10 and the group's rows are folded");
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
        assert_eq!((label.as_str(), *depth), ("#7 pr7 · merged", 3));
        let m = refs();
        let (b, p) = ref_of(&m, ASel::Pr(12, 0, 0)).unwrap();
        assert_eq!((b.name.as_str(), p.unwrap().pr.number), ("feat/a", 7));
        assert_eq!(ASel::Pr(12, 0, 0).act(), Some(12));
        let r2 = activities(
            &s,
            1,
            &BTreeSet::new(),
            &BTreeSet::from([12]),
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
        let r = activities(&s, 1, &none, &none, &|x| x.id == 14, &RefMap::new());
        assert_eq!(&ids(r)[..3], [14, 10, 11]);
        // A child that needs the user lifts its parent.
        let r = activities(&s, 1, &none, &none, &|x| x.id == 11, &RefMap::new());
        assert_eq!(&ids(r)[..3], [10, 11, 14]);
        let r = activities(&s, 1, &none, &none, &|_| false, &RefMap::new());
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

    #[test]
    fn a_parent_loop_does_not_hang() {
        let mut s = snap();
        s.projects[0].parent_id = Some(3);
        let r = projects(&s, &BTreeSet::new());
        assert!(r.len() <= 4);
    }
}
