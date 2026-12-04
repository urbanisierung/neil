use crate::{group, overlay::Overlay};
use neil_core::{Agent, Light, LightRank, Location, SessionId, config::Config};
use neil_rules::{AttentionHit, SessionFacts};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct PrView {
    pub repo: String,
    pub number: u64,
    pub light: Light,
    pub stage: String,
}

#[derive(Clone, Debug)]
pub struct SessionView {
    pub facts: SessionFacts,
    pub parent: Option<SessionId>,
    pub title: String,
    pub overlay: Overlay,
    pub prs: Vec<PrView>,
    pub archived: bool,
    pub attention: Vec<AttentionHit>,
    /// Profile (Claude login) the session runs under (`neil_core::config::profile`).
    pub profile: String,
    /// `session_…` id on claude.ai, once the session printed it (validated on use).
    pub cloud_session_id: Option<String>,
    /// Where the session runs (cloud or this machine); fixed at spawn.
    pub location: Location,
    /// Working directory of a local session. Local-only information: never put it on a
    /// board, a bridge or any remote surface.
    pub work_dir: Option<String>,
    /// Coding agent the session runs (claude or opencode); fixed at spawn.
    pub agent: Agent,
    /// Adopted by cloud discovery: Neil did not start it.
    pub discovered: bool,
    /// Branch found by discovery (inspector only).
    pub branch: Option<String>,
    /// Subagents from the newest `session.cloud_status` event (not sessions: leaf rows).
    pub subagents: Vec<SubagentView>,
    /// The parent's status names this session as a child (a true link, not inferred).
    pub status_child: bool,
}

/// A subagent a cloud session reported through its status ref.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubagentView {
    pub id: String,
    /// Agent type (`Explore`, ...): the leaf row's label.
    pub kind: String,
    /// `false`: finished (kept, drawn dimmed).
    pub running: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BoardFilter {
    pub unread_only: bool,
    pub show_archived: bool,
}

pub struct BoardInput<'a> {
    pub cfg: &'a Config,
    pub rank: &'a LightRank,
    pub sessions: &'a [SessionView],
    pub now: i64,
    pub filter: BoardFilter,
}

#[derive(Clone, Debug)]
pub struct TreeNode {
    pub id: SessionId,
    pub title: String,
    pub repo: Option<String>,
    pub own_light: Light,
    /// worst(own, non-silenced children)
    pub light: Light,
    pub state: String,
    pub unread: u32,
    pub pinned: bool,
    pub silenced: bool,
    /// Where the session runs (never its directory).
    pub location: Location,
    pub agent: Agent,
    pub discovered: bool,
    pub subagents: Vec<SubagentView>,
    pub status_child: bool,
    pub children: Vec<TreeNode>,
}

#[derive(Clone, Debug)]
pub struct GroupNode {
    /// Grouping dimension (`repo`, `state`, ...); key/title derive from it.
    pub by: String,
    pub key: String,
    pub title: String,
    pub light: Light,
    pub roots: Vec<TreeNode>,
}

#[derive(Clone, Debug, Default)]
pub struct Board {
    pub groups: Vec<GroupNode>,
    pub needs_me: Vec<SessionId>,
}

impl Board {
    pub fn next_needs_me(&self, after: Option<&SessionId>) -> Option<&SessionId> {
        let n = &self.needs_me;
        let i = after.and_then(|a| n.iter().position(|x| x == a));
        match i {
            Some(i) => n.get((i + 1) % n.len()),
            None => n.first(),
        }
    }
    pub fn find(&self, id: &SessionId) -> Option<&TreeNode> {
        fn go<'a>(n: &'a TreeNode, id: &SessionId) -> Option<&'a TreeNode> {
            if &n.id == id {
                Some(n)
            } else {
                n.children.iter().find_map(|c| go(c, id))
            }
        }
        self.groups
            .iter()
            .flat_map(|g| &g.roots)
            .find_map(|r| go(r, id))
    }
}

struct Ctx<'a> {
    i: &'a BoardInput<'a>,
    by_id: BTreeMap<&'a SessionId, &'a SessionView>,
    kids: BTreeMap<&'a SessionId, Vec<&'a SessionView>>,
}

impl Ctx<'_> {
    fn node(&self, s: &SessionView, seen: &mut BTreeSet<SessionId>) -> TreeNode {
        seen.insert(s.facts.id.clone());
        let mut children: Vec<TreeNode> = Vec::new();
        for c in self.kids.get(&s.facts.id).into_iter().flatten() {
            if !seen.contains(&c.facts.id) {
                children.push(self.node(c, seen));
            }
        }
        self.sort(&mut children);
        let silenced = s.overlay.silenced(self.i.cfg, self.i.now);
        let light = self.i.rank.worst(
            std::iter::once(s.facts.light)
                .chain(children.iter().filter(|c| !c.silenced).map(|c| c.light)),
        );
        TreeNode {
            id: s.facts.id.clone(),
            title: s.title.clone(),
            repo: s.facts.repo.clone(),
            own_light: s.facts.light,
            light,
            state: s.facts.state.clone(),
            unread: s.facts.unread,
            pinned: s.overlay.pinned(self.i.cfg),
            silenced,
            location: s.location,
            agent: s.agent,
            discovered: s.discovered,
            subagents: s.subagents.clone(),
            status_child: s.status_child,
            children,
        }
    }

    fn sort(&self, v: &mut [TreeNode]) {
        v.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| {
                    let w = self.i.rank.worst([a.light, b.light]);
                    match (a.light == b.light, w == a.light) {
                        (true, _) => std::cmp::Ordering::Equal,
                        (_, true) => std::cmp::Ordering::Less,
                        _ => std::cmp::Ordering::Greater,
                    }
                })
                .then_with(|| a.title.cmp(&b.title))
                .then_with(|| a.id.cmp(&b.id))
        });
    }
}

fn prune_unread(n: TreeNode) -> Option<TreeNode> {
    let children: Vec<_> = n.children.into_iter().filter_map(prune_unread).collect();
    (n.unread > 0 || !children.is_empty()).then_some(TreeNode { children, ..n })
}

/// Deterministic: output independent of input order.
pub fn build(i: &BoardInput) -> Board {
    let mut vis: Vec<&SessionView> = i
        .sessions
        .iter()
        .filter(|s| i.filter.show_archived || !s.archived)
        .collect();
    vis.sort_by(|a, b| a.facts.id.cmp(&b.facts.id));
    let by_id: BTreeMap<_, _> = vis.iter().map(|s| (&s.facts.id, *s)).collect();
    let mut kids: BTreeMap<&SessionId, Vec<&SessionView>> = BTreeMap::new();
    let mut roots: Vec<&SessionView> = Vec::new();
    for s in &vis {
        match &s.parent {
            Some(p) if p != &s.facts.id && by_id.contains_key(p) => {
                kids.entry(p).or_default().push(s)
            }
            _ => roots.push(s),
        }
    }
    let cx = Ctx { i, by_id, kids };
    let mut seen = BTreeSet::new();
    let mut trees: Vec<(&SessionView, TreeNode)> =
        roots.iter().map(|r| (*r, cx.node(r, &mut seen))).collect();
    // parent cycles: promote anything unreachable to root
    for s in &vis {
        if !seen.contains(&s.facts.id) {
            trees.push((s, cx.node(s, &mut seen)));
        }
    }
    let rule = group::rule(i.cfg);
    let mut groups: BTreeMap<String, Vec<TreeNode>> = BTreeMap::new();
    for (s, t) in trees {
        let k = rule.map_or_else(|| "all".to_string(), |(_, g)| group::key_of(&g.by, s));
        groups.entry(k).or_default().push(t);
    }
    let mut out = Vec::new();
    for (key, mut roots) in groups {
        if i.filter.unread_only {
            roots = roots.into_iter().filter_map(prune_unread).collect();
        }
        if roots.is_empty() {
            continue;
        }
        cx.sort(&mut roots);
        let light = i
            .rank
            .worst(roots.iter().filter(|r| !r.silenced).map(|r| r.light));
        let title = rule.map_or_else(|| "All".to_string(), |(_, g)| group::title(g, &key));
        out.push(GroupNode {
            by: rule.map_or_else(String::new, |(_, g)| g.by.clone()),
            key,
            title,
            light,
            roots,
        });
    }
    let mut nm: Vec<&SessionView> = cx
        .by_id
        .values()
        .copied()
        .filter(|s| !s.attention.is_empty() && !s.overlay.silenced(i.cfg, i.now))
        .collect();
    let prio = |s: &SessionView| {
        s.attention
            .iter()
            .map(|h| h.priority)
            .max()
            .unwrap_or(i64::MIN)
    };
    nm.sort_by(|a, b| {
        prio(b)
            .cmp(&prio(a))
            .then(b.facts.age_secs.cmp(&a.facts.age_secs))
            .then(a.facts.id.cmp(&b.facts.id))
    });
    Board {
        groups: out,
        needs_me: nm.into_iter().map(|s| s.facts.id.clone()).collect(),
    }
}
