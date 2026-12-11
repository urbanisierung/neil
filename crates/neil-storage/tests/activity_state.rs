//! `activity_state` / `activity_spec` (migration 0032): round trip, cleaning, caps, and the
//! rows leave with their activity.
use neil_core::kind::{ActivityKind, ItemState, State};
use neil_core::project::NewActivity;
use neil_storage::{ActivityScope, Db, MAX_SPEC};

fn db_with_one() -> (Db, i64) {
    let db = Db::open_in_memory().unwrap();
    db.activities_sync(
        &[NewActivity {
            kind: ActivityKind::WatchPr,
            key: "acme/widgets#7".into(),
            title: "Fix the cache".into(),
            repo: Some("acme/widgets".into()),
            account: None,
            parent: None,
        }],
        1_000,
    )
    .unwrap();
    let id = db.activities(ActivityScope::All).unwrap()[0].id;
    (db, id)
}

#[test]
fn state_round_trips_and_is_cleaned() {
    let (db, id) = db_with_one();
    assert_eq!(db.activity_state(id).unwrap(), None);
    let s = ItemState {
        state: State::Failed,
        needs: true,
        text: "CI failing\nsecond line".into(),
        url: Some("javascript:alert(1)".into()),
        facts: vec![("Checks".into(), "2 of 5 failed".into())],
        read_at: 1_700,
    };
    db.activity_state_put(id, &s).unwrap();
    let back = db.activity_state(id).unwrap().unwrap();
    assert_eq!(back.state, State::Failed);
    assert!(back.needs);
    assert_eq!(back.text, "CI failing second line");
    assert_eq!(back.url, None);
    assert_eq!(back.facts, s.facts);
    assert_eq!(db.activity_states().unwrap(), vec![(id, back)]);
}

#[test]
fn an_unknown_stored_state_reads_as_unknown() {
    let (db, id) = db_with_one();
    db.with_conn(|c| {
        c.execute(
            "INSERT INTO activity_state(activity_id,state,read_at) VALUES (?1,'paused_later',1)",
            [id],
        )
        .unwrap()
    });
    assert_eq!(
        db.activity_state(id).unwrap().unwrap().state,
        State::Unknown
    );
}

#[test]
fn spec_is_json_and_capped() {
    let (db, id) = db_with_one();
    assert_eq!(db.activity_spec(id).unwrap(), None);
    db.activity_spec_put(id, r#"{"workflow":"ci.yml","branch":"main"}"#)
        .unwrap();
    assert!(db.activity_spec(id).unwrap().unwrap().contains("ci.yml"));
    assert!(db.activity_spec_put(id, "not json").is_err());
    assert!(db.activity_spec_put(id, r#"{"env":{"A":"1"}}"#).is_err());
    assert!(
        db.activity_spec_put(id, r#"{"u":"https://x:y@acme.example"}"#)
            .is_err()
    );
    let big = format!(r#"{{"t":"{}"}}"#, "x".repeat(MAX_SPEC));
    assert!(db.activity_spec_put(id, &big).is_err());
}

#[test]
fn rows_go_with_their_activity() {
    let (db, id) = db_with_one();
    db.activity_state_put(id, &ItemState::default()).unwrap();
    db.activity_spec_put(id, "{}").unwrap();
    db.with_conn(|c| {
        c.execute("DELETE FROM activity WHERE id = ?1", [id])
            .unwrap()
    });
    assert_eq!(db.activity_state(id).unwrap(), None);
    assert_eq!(db.activity_spec(id).unwrap(), None);
}

#[test]
fn nest_files_a_row_under_another_and_refuses_a_loop() {
    let db = Db::open_in_memory().unwrap();
    let mk = |kind, key: &str| NewActivity {
        kind,
        key: key.into(),
        title: key.into(),
        repo: None,
        account: None,
        parent: None,
    };
    db.activities_sync(
        &[
            mk(ActivityKind::WatchPr, "acme/widgets#1"),
            mk(ActivityKind::Local, "s1"),
        ],
        1,
    )
    .unwrap();
    let all = db.activities(ActivityScope::All).unwrap();
    let id = |k: &str| all.iter().find(|a| a.key == k).unwrap().id;
    let (p, c) = (id("acme/widgets#1"), id("s1"));
    let proj = db.project_create_under("Widgets", None, 1).unwrap();
    db.activity_file(p, Some(proj), 1).unwrap();
    db.activity_nest(c, p, 2).unwrap();
    let row = db.activities(ActivityScope::All).unwrap();
    let child = row.iter().find(|a| a.id == c).unwrap();
    assert_eq!((child.parent_id, child.project_id), (Some(p), Some(proj)));
    assert!(db.activity_nest(p, c, 3).is_err());
    assert!(db.activity_nest(c, c, 3).is_err());
}

#[test]
fn session_tokens_sum_input_and_output() {
    let db = Db::open_in_memory().unwrap();
    let row = |id: &str, input: u64| neil_storage::UsageDayRow {
        owner_kind: "session".into(),
        owner_id: id.into(),
        day: "2026-12-03".into(),
        model: "m".into(),
        sidechain: false,
        input,
        output: input / 10,
        cache_read: 0,
        cache_write_5m: 0,
        cache_write_1h: 0,
        messages: 1,
        usd_actual: None,
    };
    db.add_usage(&row("s1", 40_000)).unwrap();
    db.add_usage(&row("s2", 4_000)).unwrap();
    db.add_usage(&row("other", 9_000)).unwrap();
    assert_eq!(
        db.session_tokens(&["s1".into(), "s2".into()]).unwrap(),
        48_400
    );
    assert_eq!(db.session_tokens(&[]).unwrap(), 0);
}
