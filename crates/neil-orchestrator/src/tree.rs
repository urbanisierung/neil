use neil_core::SessionId;
use neil_storage::{Db, SessionFilter};
use std::collections::HashSet;

pub const MAX_DEPTH: usize = 8;

/// `root` followed by its descendants (BFS), archived included. Depth ≤ 8, cycle-safe.
pub fn subtree(db: &Db, root: &SessionId) -> Vec<SessionId> {
    let mut seen: HashSet<SessionId> = HashSet::from([root.clone()]);
    let mut out = vec![root.clone()];
    let mut level = vec![root.clone()];
    for _ in 0..MAX_DEPTH {
        let mut next = vec![];
        for p in &level {
            let kids = db
                .list_sessions(SessionFilter {
                    include_archived: true,
                    parent: Some(p.clone()),
                })
                .unwrap_or_default();
            for k in kids {
                if seen.insert(k.id.clone()) {
                    out.push(k.id.clone());
                    next.push(k.id);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        level = next;
    }
    out
}
