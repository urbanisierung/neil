use neil_core::{Light, SessionId};
use neil_orchestrator::tree::subtree;
use neil_storage::{Db, SessionRow, SessionStatus};

pub fn row(id: &str, parent: Option<&str>) -> SessionRow {
    SessionRow {
        id: id.parse().unwrap(),
        parent_id: parent.map(|p| p.parse().unwrap()),
        env_id: "default".into(),
        repo: None,
        title: id.into(),
        status: SessionStatus::Running,
        state: "working".into(),
        light: Light::Green,
        pid: None,
        cloud_session_id: None,
        prompt_sha: String::new(),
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
fn subtree_walks_children_and_limits_depth() {
    let db = Db::open_in_memory().unwrap();
    db.insert_session(&row("a", None)).unwrap();
    db.insert_session(&row("b", Some("a"))).unwrap();
    db.insert_session(&row("c", Some("b"))).unwrap();
    db.insert_session(&row("x", None)).unwrap();
    let s = subtree(&db, &"a".parse().unwrap());
    let names: Vec<_> = s.iter().map(|i| i.as_str()).collect();
    assert_eq!(names, ["a", "b", "c"]);
    // chain deeper than the limit is truncated
    let mut prev = "n0".to_string();
    db.insert_session(&row(&prev, None)).unwrap();
    for i in 1..=12 {
        let id = format!("n{i}");
        db.insert_session(&row(&id, Some(&prev))).unwrap();
        prev = id;
    }
    assert_eq!(subtree(&db, &"n0".parse::<SessionId>().unwrap()).len(), 9);
}

#[test]
fn subtree_is_cycle_safe() {
    let db = Db::open_in_memory().unwrap();
    db.insert_session(&row("a", None)).unwrap();
    db.insert_session(&row("b", Some("a"))).unwrap();
    db.with_conn(|c| {
        c.execute("UPDATE sessions SET parent_id='b' WHERE id='a'", [])
            .unwrap()
    });
    assert_eq!(subtree(&db, &"a".parse().unwrap()).len(), 2);
}
