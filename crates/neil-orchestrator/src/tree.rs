use neil_core::SessionId;
use neil_storage::{Db, SessionFilter, SessionRow, SessionStatus};
use std::collections::{HashMap, HashSet};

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

/// Direct children of `id` that are alive (not ended, not archived) and wait on someone:
/// [`blocks_parent`]. Read-only; the queue rank (spec §3) may use it later.
pub fn blocked_children(db: &Db, id: &SessionId) -> Vec<SessionId> {
    db.list_sessions(SessionFilter {
        include_archived: false,
        parent: Some(id.clone()),
    })
    .unwrap_or_default()
    .into_iter()
    .filter(blocks_parent)
    .map(|k| k.id)
    .collect()
}

/// A row that blocks its parent: alive, not archived, and waiting on someone (state
/// `needs_me`, `unknown_screen` or `stalled`).
pub fn blocks_parent(k: &SessionRow) -> bool {
    k.archived_at.is_none()
        && matches!(k.status, SessionStatus::Spawning | SessionStatus::Running)
        && matches!(k.state.as_str(), "needs_me" | "unknown_screen" | "stalled")
}

/// [`blocked_children`] of every parent in `rows`, from the rows alone (no query): the
/// board read has them all. Parents with none are absent.
pub fn blocked_counts(rows: &[SessionRow]) -> HashMap<SessionId, u32> {
    let mut out = HashMap::new();
    for k in rows.iter().filter(|k| blocks_parent(k)) {
        if let Some(p) = &k.parent_id {
            *out.entry(p.clone()).or_insert(0) += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::Light;
    use neil_storage::SessionRow;

    fn row(parent: Option<&SessionId>, status: SessionStatus, state: &str) -> SessionRow {
        SessionRow {
            id: SessionId::new(),
            parent_id: parent.cloned(),
            env_id: "e".into(),
            repo: None,
            title: "t".into(),
            status,
            state: state.into(),
            light: Light::Green,
            pid: None,
            cloud_session_id: None,
            prompt_sha: String::new(),
            created_at: 1,
            updated_at: 1,
            archived_at: None,
            profile: "default".into(),
            location: "local".into(),
            work_dir: None,
            agent: "claude".into(),
        }
    }

    #[test]
    fn blocked_children_counts_live_waiting_direct_children_only() {
        let db = Db::open_in_memory().unwrap();
        let p = row(None, SessionStatus::Running, "working");
        db.insert_session(&p).unwrap();
        let mk = |par: &SessionId, st, state| {
            let r = row(Some(par), st, state);
            db.insert_session(&r).unwrap();
            r.id
        };
        let a = mk(&p.id, SessionStatus::Running, "needs_me");
        let b = mk(&p.id, SessionStatus::Running, "stalled");
        mk(&p.id, SessionStatus::Running, "working");
        mk(&p.id, SessionStatus::Exited, "needs_me");
        // grandchild does not count for the parent
        mk(&a, SessionStatus::Running, "needs_me");
        assert_eq!(blocked_children(&db, &p.id), vec![a.clone(), b]);
        assert_eq!(blocked_children(&db, &a).len(), 1);
        assert!(blocked_children(&db, &SessionId::new()).is_empty());
    }

    #[test]
    fn blocked_counts_from_rows_agree_with_the_query() {
        let db = Db::open_in_memory().unwrap();
        let p = row(None, SessionStatus::Running, "working");
        db.insert_session(&p).unwrap();
        let mut rows = vec![p.clone()];
        for (st, state) in [
            (SessionStatus::Running, "needs_me"),
            (SessionStatus::Spawning, "unknown_screen"),
            (SessionStatus::Running, "stalled"),
            (SessionStatus::Running, "maybe_waiting"),
            (SessionStatus::Running, "working"),
            (SessionStatus::Exited, "needs_me"),
        ] {
            let r = row(Some(&p.id), st, state);
            db.insert_session(&r).unwrap();
            rows.push(r);
        }
        let q = blocked_children(&db, &p.id);
        assert_eq!(q.len(), 3, "an unknown screen blocks; a hint does not");
        let m = blocked_counts(&rows);
        assert_eq!(m.get(&p.id).copied(), Some(3));
        assert_eq!(m.len(), 1);
    }
}
