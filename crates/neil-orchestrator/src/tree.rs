use neil_core::SessionId;
use neil_storage::{Db, SessionFilter, SessionStatus};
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

/// Direct children of `id` that are alive (not ended, not archived) and wait on someone:
/// state `needs_me` or `stalled`. Read-only; the queue rank (spec §3) may use it later.
pub fn blocked_children(db: &Db, id: &SessionId) -> Vec<SessionId> {
    db.list_sessions(SessionFilter {
        include_archived: false,
        parent: Some(id.clone()),
    })
    .unwrap_or_default()
    .into_iter()
    .filter(|k| {
        matches!(k.status, SessionStatus::Spawning | SessionStatus::Running)
            && matches!(k.state.as_str(), "needs_me" | "stalled")
    })
    .map(|k| k.id)
    .collect()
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
}
