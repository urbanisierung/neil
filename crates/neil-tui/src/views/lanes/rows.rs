//! The rows of the Projects and Activities lanes, built from a [`Snapshot`]. Pure: no I/O,
//! no `App`. The lanes keep their selection by identity, so a reload keeps it.

use crate::ui::Role;
use crate::ui::tree::{Fold, Row, TreeData};
use crate::views::home::store::Snapshot;
use neil_core::project::{ActivityId, ActivityKind, ProjectId};
use std::collections::BTreeSet;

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
}

/// What the Activities lane has selected (by identity).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ASel {
    Group(ProjectId),
    Act(ActivityId),
}

impl ARow {
    pub fn sel(&self) -> ASel {
        match self {
            ARow::Group { id, .. } => ASel::Group(*id),
            ARow::Act { id, .. } => ASel::Act(*id),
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
) -> Vec<ARow> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    project_acts(s, root, 0, folded, &mut out);
    for c in children(s, Some(root)) {
        group(s, c, 0, folded_groups, folded, &mut seen, &mut out);
    }
    out
}

fn group(
    s: &Snapshot,
    i: usize,
    depth: u8,
    fg: &BTreeSet<ProjectId>,
    fa: &BTreeSet<ActivityId>,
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
    project_acts(s, p.id, depth + 1, fa, out);
    for k in kids {
        group(s, k, depth + 1, fg, fa, seen, out);
    }
}

fn project_acts(
    s: &Snapshot,
    p: ProjectId,
    depth: u8,
    folded: &BTreeSet<ActivityId>,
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
        out: &mut Vec<ARow>,
    ) {
        let a = &s.acts[at];
        let kids: Vec<usize> = (mine.iter().copied())
            .filter(|&c| s.acts[c].parent_id == Some(a.id) && c != at)
            .collect();
        let closed = folded.contains(&a.id);
        out.push(ARow::Act {
            idx: at,
            id: a.id,
            depth,
            fold: fold(!kids.is_empty(), closed),
        });
        if closed || depth >= DEPTH {
            return;
        }
        for c in kids {
            add(s, mine, c, depth + 1, folded, out);
        }
    }
    for &i in &mine {
        if s.acts[i].parent_id.is_none_or(|q| !has(q)) {
            add(s, &mine, i, depth, folded, out);
        }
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
        x
    }
}

/// [`TreeData`] over Activities rows (labels borrowed from the snapshot).
pub struct AData(pub Vec<ARow>, pub std::sync::Arc<Snapshot>);

impl TreeData for AData {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn row(&self, i: usize) -> Row<'_> {
        match &self.0[i] {
            ARow::Group {
                depth,
                fold,
                label,
                count,
                ..
            } => {
                let mut x = Row::new(label);
                x.depth = *depth;
                x.fold = *fold;
                x.head = true;
                x.count = Some(*count);
                x
            }
            ARow::Act {
                idx, depth, fold, ..
            } => {
                let a = &self.1.acts[*idx];
                let mut x = Row::new(&a.title);
                x.depth = *depth;
                x.fold = *fold;
                x.lead = Some(mark(a.kind));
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
        let r = activities(&s, 1, &BTreeSet::new(), &BTreeSet::new());
        let v: Vec<_> = r
            .iter()
            .map(|r| match r {
                ARow::Group { id, depth, .. } => (format!("g{id}"), *depth),
                ARow::Act { id, depth, .. } => (format!("a{id}"), *depth),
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
        let r = activities(&s, 1, &BTreeSet::from([2]), &BTreeSet::from([10]));
        assert_eq!(r.len(), 2, "child of 10 and the group's rows are folded");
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
        let r = activities(&s, LOOSE, &BTreeSet::new(), &BTreeSet::new());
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
