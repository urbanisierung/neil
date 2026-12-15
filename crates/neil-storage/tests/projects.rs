//! Projects and activities (6.1): migration, sync from stored rows, filing, suggestions.
use neil_core::project::{ActivityKind, NewActivity, Source};
use neil_storage::{ActivityScope, Db, migrate};
use rusqlite::Connection;

const DOWN: &str = include_str!("../migrations/0025_projects.down.sql");
const DOWN36: &str = include_str!("../migrations/0036_row_overlay.down.sql");
const DOWN35: &str = include_str!("../migrations/0035_mention.down.sql");
const DOWN34: &str = include_str!("../migrations/0034_thread_watch.down.sql");
const DOWN33: &str = include_str!("../migrations/0033_review_loop.down.sql");
const DOWN32: &str = include_str!("../migrations/0032_activity_state.down.sql");
const DOWN31: &str = include_str!("../migrations/0031_session_grant.down.sql");
const DOWN30: &str = include_str!("../migrations/0030_session_profile.down.sql");
const DOWN29: &str = include_str!("../migrations/0029_pr_subs.down.sql");
const DOWN28: &str = include_str!("../migrations/0028_activity_archive.down.sql");
const DOWN27: &str = include_str!("../migrations/0027_resume_add_dirs.down.sql");
const DOWN26: &str = include_str!("../migrations/0026_project_parent.down.sql");

#[test]
fn migration_up_down_up() {
    let mut c = Connection::open_in_memory().unwrap();
    assert_eq!(migrate(&mut c).unwrap(), 36);
    let has = |c: &Connection, t: &str| -> bool {
        c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            [t],
            |r| r.get(0),
        )
        .unwrap()
    };
    for t in [
        "project",
        "project_repo",
        "activity",
        "activity_event",
        "repo_account",
        "pr_subs",
        "session_grant",
        "activity_state",
        "activity_spec",
        "review_loop",
        "loop_step",
        "thread_watch",
        "mention",
        "row_overlay",
    ] {
        assert!(has(&c, t), "{t}");
    }
    for (down, v, tables) in [
        (DOWN36, 35, &["row_overlay"][..]),
        (DOWN35, 34, &["mention"][..]),
        (DOWN34, 33, &["thread_watch"][..]),
        (DOWN33, 32, &["review_loop", "loop_step"][..]),
    ] {
        c.execute_batch(down).unwrap();
        c.pragma_update(None, "user_version", v).unwrap();
        for t in tables {
            assert!(!has(&c, t), "{t} after down to {v}");
        }
    }
    c.execute_batch(DOWN32).unwrap();
    c.pragma_update(None, "user_version", 31).unwrap();
    assert!(!has(&c, "activity_state"));
    assert!(!has(&c, "activity_spec"));
    c.execute_batch(DOWN31).unwrap();
    c.pragma_update(None, "user_version", 30).unwrap();
    assert!(!has(&c, "session_grant"));
    c.execute_batch(DOWN30).unwrap();
    c.pragma_update(None, "user_version", 29).unwrap();
    c.execute_batch(DOWN29).unwrap();
    c.pragma_update(None, "user_version", 28).unwrap();
    assert!(!has(&c, "pr_subs"));
    c.execute_batch(DOWN28).unwrap();
    c.pragma_update(None, "user_version", 27).unwrap();
    c.execute_batch(DOWN27).unwrap();
    c.pragma_update(None, "user_version", 26).unwrap();
    c.execute_batch(DOWN26).unwrap();
    c.pragma_update(None, "user_version", 25).unwrap();
    assert!(has(&c, "activity"));
    c.execute_batch(DOWN).unwrap();
    c.pragma_update(None, "user_version", 24).unwrap();
    assert!(!has(&c, "activity"));
    assert!(has(&c, "sessions"));
    assert_eq!(migrate(&mut c).unwrap(), 36);
    assert!(has(&c, "activity"));
    c.execute(
        "INSERT INTO project(name,note,ord,created_at,parent_id) VALUES ('x','',0,1,NULL)",
        [],
    )
    .unwrap();
}

#[test]
fn nested_projects() {
    let db = db();
    let a = db.project_create_under("a", None, 1).unwrap();
    let b = db.project_create_under("b", Some(a), 2).unwrap();
    let c = db.project_create_under("c", Some(b), 3).unwrap();
    assert!(db.project_create_under("x", Some(999), 4).is_err());
    assert!(db.project_create_under(" ", None, 4).is_err());
    let ps = db.projects_all().unwrap();
    assert_eq!(ps.iter().find(|p| p.id == c).unwrap().parent_id, Some(b));
    // cycles and missing parents refused
    assert!(db.project_set_parent(a, Some(c)).is_err());
    assert!(db.project_set_parent(a, Some(a)).is_err());
    assert!(db.project_set_parent(c, Some(999)).is_err());
    // move to top level
    assert!(db.project_set_parent(c, None).unwrap());
    assert_eq!(db.project_get(c).unwrap().unwrap().parent_id, None);
    assert!(!db.project_set_parent(999, None).unwrap());
    // depth cap
    let mut cur = a;
    for i in 0..neil_core::project::MAX_DEPTH {
        cur = db
            .project_create_under(&format!("d{i}"), Some(cur), 5)
            .unwrap();
    }
    assert!(db.project_create_under("deep", Some(cur), 6).is_err());
    assert!(db.project_set_parent(c, Some(cur)).is_err());
}

#[test]
fn delete_subtree_unassigns_activities() {
    let db = db();
    let a = db.project_create_under("a", None, 1).unwrap();
    let b = db.project_create_under("b", Some(a), 2).unwrap();
    let keep = db.project_create_under("keep", None, 3).unwrap();
    let items = [
        NewActivity {
            kind: ActivityKind::Terminal,
            key: "t1".into(),
            title: "one".into(),
            repo: None,
            account: None,
            parent: None,
        },
        NewActivity {
            kind: ActivityKind::Terminal,
            key: "t2".into(),
            title: "two".into(),
            repo: None,
            account: None,
            parent: None,
        },
        NewActivity {
            kind: ActivityKind::Terminal,
            key: "t3".into(),
            title: "three".into(),
            repo: None,
            account: None,
            parent: None,
        },
    ];
    db.activities_sync(&items, 10).unwrap();
    let acts = db.activities(ActivityScope::All).unwrap();
    let id_of = |k: &str| acts.iter().find(|x| x.key == k).unwrap().id;
    db.activity_file(id_of("t1"), Some(a), 20).unwrap();
    db.activity_file(id_of("t2"), Some(b), 20).unwrap();
    db.activity_file(id_of("t3"), Some(keep), 20).unwrap();
    assert!(db.project_delete(a).unwrap());
    let ps = db.projects_all().unwrap();
    assert_eq!(ps.iter().map(|p| p.id).collect::<Vec<_>>(), vec![keep]);
    let acts = db.activities(ActivityScope::All).unwrap();
    let pid = |k: &str| acts.iter().find(|x| x.key == k).unwrap().project_id;
    assert_eq!(pid("t1"), None);
    assert_eq!(pid("t2"), None);
    assert_eq!(pid("t3"), Some(keep));
}

fn db() -> Db {
    Db::open_in_memory().unwrap()
}

fn act(kind: ActivityKind, key: &str, repo: Option<&str>) -> NewActivity {
    NewActivity {
        kind,
        key: key.into(),
        title: key.into(),
        repo: repo.map(Into::into),
        account: None,
        parent: None,
    }
}

#[test]
fn project_crud_and_validation() {
    let d = db();
    let id = d
        .project_create(
            "Billing",
            "note",
            Some("work"),
            &["Acme/API".into(), "acme/*".into(), "acme/api".into()],
            1,
        )
        .unwrap();
    let p = d.project_get(id).unwrap().unwrap();
    assert_eq!(p.repos, ["acme/*", "acme/api"]);
    assert_eq!(p.account.as_deref(), Some("work"));
    assert!(d.project_create(" ", "", None, &[], 1).is_err());
    assert!(
        d.project_create("x", "", None, &["nope".into()], 1)
            .is_err()
    );
    let id2 = d.project_create("Docs", "", None, &[], 2).unwrap();
    assert_eq!(d.project_get(id2).unwrap().unwrap().ord, 1);
    assert!(d.project_rename(id2, "Docs site").unwrap());
    assert_eq!(d.project_find("docs SITE").unwrap().unwrap().id, id2);
    assert_eq!(d.project_find(&id.to_string()).unwrap().unwrap().id, id);
    d.project_set_repos(id2, &["acme/site".into()]).unwrap();
    assert_eq!(d.project_get(id2).unwrap().unwrap().repos, ["acme/site"]);
    assert!(d.project_archive(id2, Some(9)).unwrap());
    assert_eq!(d.project_get(id2).unwrap().unwrap().archived_at, Some(9));
}

#[test]
fn new_activities_land_in_unsorted_with_a_suggestion() {
    let d = db();
    let api = d
        .project_create("API", "", None, &["acme/api".into()], 1)
        .unwrap();
    let _all = d
        .project_create("Acme", "", None, &["acme/*".into()], 1)
        .unwrap();
    let s = d
        .activities_sync(
            &[
                act(ActivityKind::Local, "s1", Some("acme/api")),
                act(ActivityKind::Cloud, "c1", Some("other/x")),
            ],
            5,
        )
        .unwrap();
    assert_eq!((s.added, s.updated), (2, 0));
    let u = d.unsorted_with_suggestions().unwrap();
    assert_eq!(u.len(), 2);
    let s1 = u.iter().find(|(a, _)| a.key == "s1").unwrap();
    assert_eq!(s1.1, Some(api));
    assert_eq!(u.iter().find(|(a, _)| a.key == "c1").unwrap().1, None);
    // Idempotent; a changed title is an update.
    let mut again = act(ActivityKind::Local, "s1", Some("acme/api"));
    assert_eq!(d.activities_sync(&[again.clone()], 6).unwrap().added, 0);
    again.title = "renamed".into();
    assert_eq!(d.activities_sync(&[again], 7).unwrap().updated, 1);
}

#[test]
fn filing_moves_children_and_new_children_follow_the_parent() {
    let d = db();
    let p = d.project_create("P", "", None, &[], 1).unwrap();
    let mut pr = act(ActivityKind::Pr, "acme/api#1", Some("acme/api"));
    pr.parent = Some((ActivityKind::Local, "s1".into()));
    // Child before parent in the batch: the parent is still inserted first.
    d.activities_sync(&[pr, act(ActivityKind::Local, "s1", Some("acme/api"))], 1)
        .unwrap();
    let s1 = d
        .activity_by_key(ActivityKind::Local, "s1")
        .unwrap()
        .unwrap();
    let pr = d
        .activity_by_key(ActivityKind::Pr, "acme/api#1")
        .unwrap()
        .unwrap();
    assert_eq!(pr.parent_id, Some(s1.id));
    assert!(d.activity_file(s1.id, Some(p), 2).unwrap());
    assert_eq!(d.activities(ActivityScope::Project(p)).unwrap().len(), 2);
    assert!(d.activities(ActivityScope::Unsorted).unwrap().is_empty());
    // A terminal of the filed session appears later: it is filed with it.
    let mut t = act(ActivityKind::Terminal, "s1/0", None);
    t.parent = Some((ActivityKind::Local, "s1".into()));
    d.activities_sync(&[t], 3).unwrap();
    assert_eq!(d.activities(ActivityScope::Project(p)).unwrap().len(), 3);
    assert!(d.activity_file(s1.id, Some(999), 4).is_err());
    // Deleting the project sends everything back to Unsorted.
    assert!(d.project_delete(p).unwrap());
    assert_eq!(d.activities(ActivityScope::Unsorted).unwrap().len(), 3);
}

#[test]
fn accounts_repo_default_and_user_choice_kept() {
    let d = db();
    d.repo_account_set("Acme/Api", Some("work")).unwrap();
    assert!(d.repo_account_set("acme/*", Some("x")).is_err());
    d.activities_sync(&[act(ActivityKind::Terminal, "t", Some("acme/api"))], 1)
        .unwrap();
    let t = d
        .activity_by_key(ActivityKind::Terminal, "t")
        .unwrap()
        .unwrap();
    assert_eq!(t.account.as_deref(), Some("work"));
    d.activity_set_account(t.id, Some("home")).unwrap();
    let mut n = act(ActivityKind::Terminal, "t", Some("acme/api"));
    n.title = "new".into();
    n.account = Some("derived".into());
    d.activities_sync(&[n], 2).unwrap();
    let t = d.activity_get(t.id).unwrap().unwrap();
    assert_eq!(t.account.as_deref(), Some("home"));
    assert_eq!(
        d.repo_accounts().unwrap(),
        [("acme/api".into(), "work".into())]
    );
    d.repo_account_set("acme/api", None).unwrap();
    assert!(d.repo_accounts().unwrap().is_empty());
}

#[test]
fn events_are_capped() {
    let d = db();
    d.activities_sync(&[act(ActivityKind::WatchCmd, "w", None)], 1)
        .unwrap();
    let w = d
        .activity_by_key(ActivityKind::WatchCmd, "w")
        .unwrap()
        .unwrap();
    for i in 0..(neil_storage::ACTIVITY_MAX_EVENTS + 5) {
        d.activity_event_add(w.id, i, "fired", &format!("e{i}"))
            .unwrap();
    }
    let ev = d.activity_events(w.id, 10_000).unwrap();
    assert_eq!(ev.len() as i64, neil_storage::ACTIVITY_MAX_EVENTS);
    assert_eq!(
        ev.last().unwrap().text,
        format!("e{}", neil_storage::ACTIVITY_MAX_EVENTS + 4)
    );
    assert_eq!(ev[0].text, "e5");
}

#[test]
fn derivation_from_stored_fleet() {
    let d = db();
    d.with_conn(|c| {
        c.execute_batch(
            "INSERT INTO sessions(id,env_id,repo,title,status,prompt_sha,created_at,updated_at,location,profile)
               VALUES ('s1','e','acme/api','fix login','running','x',1,1,'local','work'),
                      ('c1','e','acme/web','docs','running','x',2,2,'cloud','home'),
                      ('old','e','acme/web','gone','done','x',0,0,'cloud','home');
             UPDATE sessions SET archived_at=5 WHERE id='old';
             INSERT INTO shell_commands(session_id,term,ts_start,ts_end,cmd) VALUES ('s1',0,1,1,'ls'),('s1',0,2,2,'pwd'),('s1',1,3,3,'make');
             INSERT INTO pr_trackers(session_id,repo,number,stage,updated_at) VALUES ('c1','acme/web',4,'open',1);
             INSERT INTO comm_threads(session_id,bridge,external_id,updated_at) VALUES ('s1','slack','C1/1.2',1);",
        )
        .unwrap();
    });
    let src = d.activity_sources().unwrap();
    assert!(
        !src.iter()
            .any(|s| matches!(s, Source::Session { id, .. } if id == "old"))
    );
    let extra = [
        Source::WatchCmd {
            id: "build".into(),
            title: "build".into(),
        },
        Source::WatchPr {
            repo: "acme/api".into(),
            number: 9,
            title: "watched".into(),
        },
    ];
    let st = d.activities_refresh(&extra, 10).unwrap();
    assert_eq!(st.added, 8);
    let all = d.activities(ActivityScope::All).unwrap();
    let kinds: std::collections::BTreeSet<_> = all.iter().map(|a| a.kind).collect();
    assert_eq!(kinds.len(), 7, "{kinds:?}");
    let t = all.iter().find(|a| a.key == "s1/1").unwrap();
    assert_eq!(t.account.as_deref(), Some("work"));
    assert_eq!(d.activities_refresh(&extra, 11).unwrap().added, 0);
}

fn child(kind: ActivityKind, key: &str, parent: (ActivityKind, &str)) -> NewActivity {
    NewActivity {
        parent: Some((parent.0, parent.1.into())),
        ..act(kind, key, None)
    }
}

#[test]
fn archived_activity_and_its_children_leave_every_list_and_stay_gone() {
    let d = db();
    let items = [
        act(ActivityKind::Local, "s1", None),
        child(ActivityKind::Terminal, "s1/0", (ActivityKind::Local, "s1")),
        child(ActivityKind::Pr, "a/b#1", (ActivityKind::Local, "s1")),
        act(ActivityKind::WatchCmd, "watch1", None),
    ];
    d.activities_sync(&items, 1).unwrap();
    let all = d.activities(ActivityScope::All).unwrap();
    let root = all.iter().find(|a| a.key == "s1").unwrap().id;
    let rows = d.activity_archive(root, 5).unwrap();
    let mut keys: Vec<_> = rows.iter().map(|r| r.key.as_str()).collect();
    keys.sort();
    assert_eq!(keys, ["a/b#1", "s1", "s1/0"]);
    let left: Vec<_> = d.activities(ActivityScope::All).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].key, "watch1");
    // Archiving twice does nothing; a refresh does not bring it back.
    assert!(d.activity_archive(root, 6).unwrap().is_empty());
    d.activities_sync(&items, 7).unwrap();
    assert_eq!(d.activities(ActivityScope::All).unwrap().len(), 1);
    assert!(
        d.unsorted_with_suggestions()
            .unwrap()
            .iter()
            .all(|(a, _)| a.key == "watch1")
    );
    // Restoring one brings that one back.
    assert!(d.activity_unarchive(root).unwrap());
    assert_eq!(d.activities(ActivityScope::All).unwrap().len(), 2);
}

#[test]
fn log_keeps_the_newest_rows_and_leaves_the_events_alone() {
    let d = db();
    d.activities_sync(&[act(ActivityKind::WatchCmd, "w", None)], 1)
        .unwrap();
    let id = d.activities(ActivityScope::All).unwrap()[0].id;
    d.activity_event_add(id, 1, "watch.spec", "{}").unwrap();
    for i in 0..1100 {
        d.activity_log_add(id, i, "out", &format!("line {i}\n"))
            .unwrap();
    }
    let log = d.activity_log(id, 5000).unwrap();
    assert_eq!(log.len(), 1000);
    assert_eq!(log.last().unwrap().text, "line 1099\n");
    assert_eq!(d.activity_log(id, 2).unwrap().len(), 2);
    assert_eq!(d.activity_events(id, 10).unwrap().len(), 1);
}
