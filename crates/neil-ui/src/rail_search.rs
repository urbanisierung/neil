//! Rail search: fuzzy, ranked, over title, repo, state, branch, PR, group title and the
//! last line on screen. The index is built off the UI thread with the board read; a key
//! press only scores the prepared strings (`palette::score`), so typing stays cheap with
//! hundreds of sessions.
use neil_board::{Board, GroupNode, SessionView, TreeNode};
use neil_core::SessionId;
use std::collections::HashMap;

/// Search text per session (lower-case, space-joined fields).
pub type Index = HashMap<SessionId, String>;

/// Build the index. `last` gives a session's last non-empty screen line (live sessions
/// only); it is searched, never shown.
pub fn index(
    views: &[SessionView],
    b: &Board,
    last: impl Fn(&SessionId) -> Option<String>,
) -> Index {
    let mut group: HashMap<&SessionId, &str> = HashMap::new();
    fn walk<'a>(n: &'a TreeNode, g: &'a str, out: &mut HashMap<&'a SessionId, &'a str>) {
        out.insert(&n.id, g);
        n.children.iter().for_each(|c| walk(c, g, out));
    }
    for g in &b.groups {
        g.roots.iter().for_each(|r| walk(r, &g.title, &mut group));
    }
    views
        .iter()
        .map(|v| {
            let mut s = String::with_capacity(96);
            let mut push = |t: &str| {
                if !t.is_empty() {
                    s.push_str(t);
                    s.push(' ');
                }
            };
            push(&v.title);
            push(v.facts.repo.as_deref().unwrap_or(""));
            push(&crate::view::state_label(&v.facts.state));
            push(v.branch.as_deref().unwrap_or(""));
            for p in &v.prs {
                push(&format!("#{} {}", p.number, p.stage));
            }
            push(group.get(&v.facts.id).copied().unwrap_or(""));
            push(&v.profile);
            if let Some(l) = last(&v.facts.id) {
                push(l.trim());
            }
            (v.facts.id.clone(), s.to_lowercase())
        })
        .collect()
}

/// The words of a filter text, lower case, in order: the token reader of the lens filter
/// (stage-spec §9.3 "Filter"). A word `is:asks` reads as `asks`; a bare `is:` is no word.
pub fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split_whitespace()
        .map(|w| w.to_lowercase())
        .map(|w| w.strip_prefix("is:").map_or(w.clone(), str::to_owned))
        .filter(|w| !w.is_empty())
}

/// The last non-empty line of a screen, cut to 200 chars.
pub fn last_line(screen: &str) -> Option<String> {
    screen
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(200).collect())
}

/// The board narrowed to sessions matching `q`, best match first (groups too). A parent
/// stays when a descendant matches; a match keeps its subtree. Sessions missing from the
/// index fall back to title and repo.
pub fn filter(b: &Board, q: &str, idx: &Index) -> Board {
    let q = q.trim();
    if q.is_empty() {
        return b.clone();
    }
    fn hay(n: &TreeNode, idx: &Index) -> String {
        idx.get(&n.id).cloned().unwrap_or_else(|| {
            format!("{} {}", n.title, n.repo.as_deref().unwrap_or("")).to_lowercase()
        })
    }
    fn keep(n: &TreeNode, q: &str, idx: &Index) -> Option<(i32, TreeNode)> {
        if let Some(s) = crate::palette::score(q, &hay(n, idx)) {
            return Some((s, n.clone()));
        }
        let mut kids: Vec<(i32, TreeNode)> =
            n.children.iter().filter_map(|c| keep(c, q, idx)).collect();
        let best = kids.iter().map(|k| k.0).max()?;
        neil_core::sort::by_key(&mut *kids, |k| std::cmp::Reverse(k.0));
        Some((
            best,
            TreeNode {
                children: kids.into_iter().map(|k| k.1).collect(),
                ..n.clone()
            },
        ))
    }
    let mut groups: Vec<(i32, GroupNode)> = b
        .groups
        .iter()
        .filter_map(|g| {
            let mut roots: Vec<(i32, TreeNode)> =
                g.roots.iter().filter_map(|r| keep(r, q, idx)).collect();
            let best = roots.iter().map(|r| r.0).max()?;
            neil_core::sort::by_key(&mut *roots, |r| std::cmp::Reverse(r.0));
            let roots: Vec<TreeNode> = roots.into_iter().map(|r| r.1).collect();
            Some((
                best,
                GroupNode {
                    stats: neil_board::GroupStats::of(&roots),
                    roots,
                    ..g.clone()
                },
            ))
        })
        .collect();
    neil_core::sort::by_key(&mut *groups, |g| std::cmp::Reverse(g.0));
    let mut out = Board {
        groups: groups.into_iter().map(|g| g.1).collect(),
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
