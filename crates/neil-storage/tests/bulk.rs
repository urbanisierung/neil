//! Whole-table board reads agree with the per-session reads.
use neil_core::{Light, SessionId};
use neil_storage::*;
use serde_json::json;

fn sess() -> SessionRow {
    SessionRow {
        id: SessionId::new(),
        parent_id: None,
        env_id: "default".into(),
        repo: Some("a/b".into()),
        title: "t".into(),
        status: SessionStatus::Queued,
        state: "unknown".into(),
        light: Light::Unknown,
        pid: None,
        cloud_session_id: None,
        prompt_sha: "x".into(),
        created_at: 1,
        updated_at: 1,
        archived_at: None,
        profile: "default".into(),
        location: "cloud".into(),
        work_dir: None,
        agent: "claude".into(),
    }
}

#[test]
fn bulk_reads_match_per_session_reads() {
    let db = Db::open_in_memory().unwrap();
    let (a, b) = (sess(), sess());
    db.insert_session(&a).unwrap();
    db.insert_session(&b).unwrap();
    for (n, s) in [(7, &a), (8, &a), (9, &b)] {
        db.upsert_pr(&PrTrackerRow {
            session_id: s.id.clone(),
            repo: "a/b".into(),
            number: n,
            stage: "open".into(),
            problems: json!([]),
            snapshot: json!({"n": n}),
            updated_at: 5,
        })
        .unwrap();
    }
    for (x, u) in [("T1", 2), ("T2", 1)] {
        db.upsert_thread(&ThreadRow {
            session_id: a.id.clone(),
            bridge: "slack".into(),
            external_id: x.into(),
            unread: u,
            updated_at: 1,
        })
        .unwrap();
    }
    let o = OverlayRow {
        session_id: b.id.clone(),
        pinned: true,
        muted: false,
        note: Some("hi".into()),
        snooze_until: Some(9),
    };
    db.set_overlay(&o).unwrap();

    let prs = db.prs_all().unwrap();
    assert_eq!(prs[&a.id], db.prs_for(&a.id).unwrap());
    assert_eq!(prs[&b.id], db.prs_for(&b.id).unwrap());
    let un = db.unread_counts().unwrap();
    assert_eq!(un.get(&a.id), Some(&3));
    assert_eq!(un.get(&b.id), None);
    let ov = db.overlays_all().unwrap();
    assert_eq!(ov.get(&b.id), Some(&o));
    assert!(!ov.contains_key(&a.id));
}
