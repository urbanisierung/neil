use super::*;
use async_trait::async_trait;
use neil_core::{Light, NewEvent, config::load_str};
use neil_storage::{SessionRow, SessionStatus};
use std::sync::{Arc, Mutex};

const NOW: i64 = 1_796_256_000;
const TOK: &str = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";

struct Fake {
    reply: Result<String, String>,
    calls: Mutex<Vec<Vec<String>>>,
}

impl Fake {
    fn new(reply: Result<String, String>) -> Self {
        Fake {
            reply,
            calls: Mutex::new(vec![]),
        }
    }
    fn n(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

#[async_trait]
impl ClaudeRun for Fake {
    async fn run(&self, _p: &str, argv: &[String], _t: Duration) -> Result<String, String> {
        self.calls.lock().unwrap().push(argv.to_vec());
        self.reply.clone()
    }
}

fn envelope(result: &str) -> String {
    serde_json::json!({
        "type": "result", "subtype": "success", "is_error": false,
        "result": result, "total_cost_usd": 0.004,
        "usage": {"input_tokens": 900, "output_tokens": 60}
    })
    .to_string()
}

fn cfg(suggest: bool, max: u32) -> Config {
    load_str(&format!(
        "[organize]\nsuggest = {suggest}\nmax_per_day = {max}\n"
    ))
    .unwrap()
}

fn orch(db: &Db) -> Arc<Orchestrator> {
    let c = Arc::new(load_str(include_str!("../../../../examples/neil.toml")).unwrap());
    Orchestrator::new(neil_orchestrator::Deps {
        cfg: c.clone(),
        db: db.clone(),
        bus: neil_core::EventBus::new(16),
        backend: Arc::new(neil_backend::FakeBackend::new(vec![])),
        rules: Arc::new(neil_rules::Rules::compile(&c).unwrap()),
        gate: neil_board::Gate::from_config(&c, &crate::wire::GUARD_CEILING).unwrap(),
        bridges: vec![],
        clock: Arc::new(neil_orchestrator::SystemClock),
        redactor: Arc::new(Redactor::default()),
        profile: "default".into(),
    })
}

fn add(db: &Db, id: &str, repo: &str, branch: Option<&str>, title: &str) {
    let s = SessionRow {
        id: id.parse().unwrap(),
        parent_id: None,
        env_id: "default".into(),
        repo: (!repo.is_empty()).then(|| repo.into()),
        title: title.into(),
        status: SessionStatus::Exited,
        state: String::new(),
        light: Light::Green,
        pid: None,
        cloud_session_id: None,
        prompt_sha: String::new(),
        created_at: NOW,
        updated_at: NOW,
        archived_at: None,
        profile: "work".into(),
        location: "local".into(),
        work_dir: None,
        agent: "claude".into(),
    };
    db.insert_session(&s).unwrap();
    if let Some(b) = branch {
        db.append_event(
            &NewEvent {
                session_id: s.id.clone(),
                kind: "session.discovered".into(),
                data: serde_json::json!({ "branch": b }),
            },
            NOW,
        )
        .unwrap();
    }
}

fn ids(v: &[&str]) -> Vec<SessionId> {
    v.iter().map(|s| s.parse().unwrap()).collect()
}

fn user_group(db: &Db, title: &str, members: &[&str]) -> i64 {
    let g = db.create_group(title, GroupSource::User, NOW).unwrap();
    db.assign_sessions(&ids(members), Some(g), None).unwrap();
    g
}

fn kinds(l: &[Suggestion]) -> Vec<String> {
    l.iter().map(|s| s.headline()).collect()
}

#[test]
fn same_repo_makes_a_group_titled_by_repo() {
    let db = Db::open_in_memory().unwrap();
    add(&db, "s1", "acme/api", None, "a");
    add(&db, "s2", "acme/api", None, "b");
    add(&db, "s3", "acme/web", None, "c");
    let l = detect(&gather(&db));
    assert_eq!(l.len(), 1);
    let Suggestion::NewGroup {
        title, sessions, ..
    } = &l[0]
    else {
        panic!("{l:?}")
    };
    assert_eq!(title, "acme/api");
    assert_eq!(sessions, &["s1", "s2"]);
    // Stable: the same facts give the same id.
    assert_eq!(l[0].id(), detect(&gather(&db))[0].id());
}

#[test]
fn branch_and_pr_come_before_repo_and_each_session_is_in_one() {
    let db = Db::open_in_memory().unwrap();
    for (id, b) in [
        ("s1", "claude/fix-x"),
        ("s2", "claude/fix-x"),
        ("s3", "other"),
    ] {
        add(&db, id, "acme/api", Some(b), id);
    }
    add(&db, "s4", "acme/web", Some("main"), "d");
    add(&db, "s5", "acme/web", Some("main"), "e");
    // The tracker table keeps one session per PR, so give two sessions one PR by hand.
    let mut snap = gather(&db);
    for f in snap
        .facts
        .iter_mut()
        .filter(|f| f.id == "s3" || f.id == "s4")
    {
        f.prs = vec![("acme/web".into(), 7, Some("Cap retries".into()))];
    }
    let l = detect(&snap);
    let heads = kinds(&l);
    assert!(
        heads.iter().any(|h| h.contains("\"#7 Cap retries\"")),
        "{heads:?}"
    );
    assert!(heads.iter().any(|h| h.contains("\"fix-x\"")), "{heads:?}");
    // s3 and s4 went to the PR group; s5 is alone in acme/web and "main" is no branch group.
    let all: Vec<&String> = l.iter().flat_map(|s| s.sessions()).collect();
    let uniq: HashSet<&&String> = all.iter().collect();
    assert_eq!(all.len(), uniq.len());
    assert_eq!(l.len(), 2);
}

#[test]
fn ungrouped_session_matching_a_group_is_a_move_and_grouped_ones_are_left() {
    let db = Db::open_in_memory().unwrap();
    for id in ["s1", "s2", "s3"] {
        add(&db, id, "acme/api", None, id);
    }
    add(&db, "s4", "acme/api", None, "new");
    add(&db, "s5", "acme/web", None, "other");
    let g = user_group(&db, "API work", &["s1", "s2", "s3"]);
    let l = detect(&gather(&db));
    assert_eq!(l.len(), 1, "{l:?}");
    let Suggestion::MoveInto {
        group_id, sessions, ..
    } = &l[0]
    else {
        panic!("{l:?}")
    };
    assert_eq!(
        (*group_id, sessions.as_slice()),
        (g, &["s4".to_string()][..])
    );
    assert!(!l[0].reason().is_empty());
}

#[test]
fn auto_group_the_user_edited_is_left_alone() {
    let db = Db::open_in_memory().unwrap();
    let o = orch(&db);
    for id in ["s1", "s2", "s3"] {
        add(&db, id, "acme/api", None, id);
    }
    let first = detect(&gather(&db));
    apply(&db, &o, first[0].id()).unwrap();
    add(&db, "s4", "acme/api", None, "later");
    // Neil's own group: a move is offered.
    assert!(matches!(
        detect(&gather(&db)).as_slice(),
        [Suggestion::MoveInto { .. }]
    ));
    // The user renames it: Neil stops.
    let g = db.groups_all().unwrap()[0].id;
    db.rename_group(g, "My API").unwrap();
    assert!(detect(&gather(&db)).is_empty());
}

fn input_for(db: &Db) -> (Snap, Vec<String>) {
    let snap = gather(db);
    let ids = model_input(&snap)
        .sessions
        .iter()
        .map(|f| f.id.clone())
        .collect();
    (snap, ids)
}

fn check(db: &Db, answer: &str) -> Result<Vec<Suggestion>, String> {
    let (snap, _) = input_for(db);
    let (raw, _) = parse_envelope(&envelope(answer))?;
    validate(&Redactor::default(), raw, &model_input(&snap), &snap)
}

fn model_db() -> Db {
    let db = Db::open_in_memory().unwrap();
    for id in ["s1", "s2", "s3", "s4"] {
        add(&db, id, "", None, id);
    }
    add(&db, "u1", "", None, "user one");
    user_group(&db, "Mine", &["u1"]);
    db.create_group("Auto", GroupSource::Auto, NOW).unwrap();
    db
}

#[test]
fn model_answer_is_validated() {
    let db = model_db();
    let ok = check(
        &db,
        r#"{"groups":[{"title":"Retry work","sessions":["s1","s2"]}],"moves":[{"group":"mine","sessions":["s3"]}]}"#,
    )
    .unwrap();
    assert_eq!(ok.len(), 2);
    assert!(matches!(&ok[1], Suggestion::MoveInto { group_title, .. } if group_title == "Mine"));
    for bad in [
        // id not sent
        r#"{"groups":[{"title":"T","sessions":["s1","zz"]}],"moves":[]}"#,
        // a member of a user group is not in the input
        r#"{"groups":[{"title":"T","sessions":["s1","u1"]}],"moves":[]}"#,
        r#"{"groups":[],"moves":[{"group":"Mine","sessions":["u1"]}]}"#,
        // in two suggestions
        r#"{"groups":[{"title":"T","sessions":["s1","s2"]},{"title":"U","sessions":["s2","s3"]}],"moves":[]}"#,
        r#"{"groups":[{"title":"T","sessions":["s1","s2"]}],"moves":[{"group":"Mine","sessions":["s2"]}]}"#,
        // unknown group, and a group Neil did not make or the user edited
        r#"{"groups":[],"moves":[{"group":"Nope","sessions":["s1"]}]}"#,
        r#"{"groups":[],"moves":[{"group":"Auto","sessions":["s1"]}]}"#,
        // titles
        &format!(
            r#"{{"groups":[{{"title":"{}","sessions":["s1","s2"]}}],"moves":[]}}"#,
            "x".repeat(81)
        ),
        r#"{"groups":[{"title":"","sessions":["s1","s2"]}],"moves":[]}"#,
        r#"{"groups":[{"title":"Mine","sessions":["s1","s2"]}],"moves":[]}"#,
        // one session is no group; extra fields; not JSON
        r#"{"groups":[{"title":"T","sessions":["s1"]}],"moves":[]}"#,
        r#"{"groups":[],"moves":[],"extra":1}"#,
        "nope",
    ] {
        assert!(check(&db, bad).is_err(), "{bad}");
    }
}

async fn run(c: &Config, db: &Db, f: &Fake) -> Done {
    let snap = gather(db);
    run_model(
        c,
        db,
        &Redactor::default(),
        f,
        "claude",
        &snap,
        NOW,
        0,
        true,
    )
    .await
}

const GOOD: &str = r#"{"groups":[{"title":"Retry work","sessions":["s1","s2"]}],"moves":[]}"#;

#[tokio::test]
async fn model_run_stores_records_cost_and_is_cached() {
    let db = model_db();
    let f = Fake::new(Ok(envelope(GOOD)));
    assert_eq!(run(&cfg(true, 5), &db, &f).await, Done::Suggested(1));
    let day = day(NOW, 0);
    let rows: Vec<_> = db
        .usage_rows(&day, &day)
        .unwrap()
        .into_iter()
        .filter(|r| r.owner_kind == "organizer")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].messages, 1);
    assert_eq!(rows[0].usd_actual, Some(0.004));
    assert_eq!(rows[0].input, 900);
    assert_eq!(runs_today(&db, NOW, 0), 1);
    // The suggestion is stored and shown next to the free ones.
    let l = current(&db, &gather(&db));
    assert!(l.iter().any(|s| s.headline().contains("Retry work")));
    // Same sessions: no second call.
    assert_eq!(
        run(&cfg(true, 5), &db, &f).await,
        Done::Skipped(Skip::Unchanged)
    );
    assert_eq!(f.n(), 1);
}

#[tokio::test]
async fn model_layer_is_gated_and_failures_store_nothing() {
    let db = model_db();
    let f = Fake::new(Ok(envelope(GOOD)));
    assert_eq!(run(&cfg(false, 5), &db, &f).await, Done::Skipped(Skip::Off));
    assert_eq!(f.n(), 0);
    assert_eq!(
        run(&cfg(true, 0), &db, &f).await,
        Done::Skipped(Skip::DayCap(0))
    );
    assert_eq!(f.n(), 0);
    // A bad answer stores nothing; the run still counts and its cost is recorded.
    let bad = Fake::new(Ok(envelope(
        r#"{"groups":[{"title":"T","sessions":["s1","u1"]}],"moves":[]}"#,
    )));
    assert!(matches!(
        run(&cfg(true, 5), &db, &bad).await,
        Done::Failed(_)
    ));
    assert_eq!(runs_today(&db, NOW, 0), 1);
    assert!(db.ui_kv_get(KV_MODEL).unwrap().is_none());
    let down = Fake::new(Err("boom".into()));
    assert!(matches!(
        run(&cfg(true, 5), &db, &down).await,
        Done::Failed(_)
    ));
}

#[tokio::test]
async fn digest_is_redacted_and_capped() {
    let db = Db::open_in_memory().unwrap();
    add(
        &db,
        "s1",
        "acme/api",
        Some("fix"),
        &format!("use {TOK} now"),
    );
    add(&db, "s2", "acme/api", None, "two");
    for i in 0..80 {
        add(&db, &format!("x{i}"), "r", None, "many");
    }
    let snap = gather(&db);
    let input = model_input(&snap);
    assert_eq!(input.sessions.len(), MAX_SESSIONS);
    let d = data(&Redactor::default(), &input);
    assert!(!d.contains(TOK) && !prompt(&d).contains(TOK));
    assert!(d.chars().count() <= MAX_DATA);
    // What the spawner got contains no secret either.
    let f = Fake::new(Ok(envelope(r#"{"groups":[],"moves":[]}"#)));
    let c = cfg(true, 5);
    run_model(
        &c,
        &db,
        &Redactor::default(),
        &f,
        "claude",
        &snap,
        NOW,
        0,
        true,
    )
    .await;
    let sent = f.calls.lock().unwrap()[0].join(" ");
    assert!(!sent.contains(TOK), "{sent}");
    assert!(sent.contains("untrusted"));
}

#[test]
fn dismissed_is_not_shown_again() {
    let db = Db::open_in_memory().unwrap();
    add(&db, "s1", "acme/api", None, "a");
    add(&db, "s2", "acme/api", None, "b");
    let id = current(&db, &gather(&db))[0].id().to_string();
    dismiss(&db, &id).unwrap();
    dismiss(&db, &id).unwrap();
    assert!(current(&db, &gather(&db)).is_empty());
    // Dismissed also means it cannot be applied by id.
    assert!(apply(&db, &orch(&db), &id).is_err());
    assert!(db.groups_all().unwrap().is_empty());
    // The id was remembered once.
    let v: Vec<String> = kv_json(&db, KV_DISMISSED);
    assert_eq!(v, [id]);
}

#[test]
fn apply_creates_an_auto_group_and_moves_into_existing_ones() {
    let db = Db::open_in_memory().unwrap();
    let o = orch(&db);
    add(&db, "s1", "acme/api", None, "a");
    add(&db, "s2", "acme/api", None, "b");
    add(&db, "s3", "acme/web", None, "c");
    let l = current(&db, &gather(&db));
    let a = apply(&db, &o, l[0].id()).unwrap();
    assert_eq!(a.moved, 2);
    let g = db.groups_all().unwrap();
    assert_eq!(g.len(), 1);
    assert_eq!(
        (g[0].source, g[0].title.as_str()),
        (GroupSource::Auto, "acme/api")
    );
    assert_eq!(g[0].members.len(), 2);
    // Applied suggestions are gone; a stale id is refused.
    assert!(current(&db, &gather(&db)).is_empty());
    assert!(apply(&db, &o, l[0].id()).is_err());
    // A move into a user group.
    let ug = user_group(&db, "Web", &["s3"]);
    add(&db, "s4", "acme/web", None, "d");
    add(&db, "s5", "acme/web", None, "e");
    user_group(&db, "Web2", &[]);
    db.assign_sessions(&ids(&["s5"]), Some(ug), None).unwrap();
    let r = apply_all(&db, &o);
    assert!(r.iter().all(|(_, r)| r.is_ok()), "{r:?}");
    assert!(
        db.groups_all()
            .unwrap()
            .iter()
            .any(|g| g.id == ug && g.members.len() == 3)
    );
}

#[test]
fn a_session_in_a_user_group_is_never_moved() {
    let db = model_db();
    let o = orch(&db);
    // A stored model suggestion that was fine until the user grouped s1.
    let stale = Suggestion::NewGroup {
        id: "m1".into(),
        title: "Retry".into(),
        sessions: vec!["s1".into(), "s2".into(), "s3".into()],
        reason: "x".into(),
    };
    kv_put(&db, KV_MODEL, &vec![stale.clone()]).unwrap();
    let ug = user_group(&db, "Pinned", &["s1"]);
    let l = current(&db, &gather(&db));
    let m = l.iter().find(|s| s.id() == "m1").unwrap();
    assert_eq!(m.sessions(), ["s2", "s3"]);
    // Applying the stale one directly is refused too.
    assert!(apply_one(&db, &o, &stale).is_err());
    apply(&db, &o, "m1").unwrap();
    let g = db.groups_all().unwrap();
    let pinned = g.iter().find(|x| x.id == ug).unwrap();
    assert_eq!(pinned.members, ids(&["s1"]));
    assert!(
        g.iter()
            .any(|x| x.source == GroupSource::Auto && x.members.len() == 2)
    );
}

#[test]
fn dry_run_writes_nothing() {
    let db = model_db();
    let before = db.groups_all().unwrap();
    let snap = gather(&db);
    let c = cfg(true, 5);
    let (gate, p) = model_dry_run(&c, &db, &Redactor::default(), &snap, NOW, 0);
    assert_eq!(gate, Ok(()));
    assert!(p.contains("<<<DATA") && p.contains("session: s1"));
    let _ = current(&db, &snap);
    assert_eq!(db.groups_all().unwrap(), before);
    assert!(
        db.usage_rows("0000-00-00", "9999-99-99")
            .unwrap()
            .is_empty()
    );
    for k in [KV_MODEL, KV_DISMISSED, KV_OWNED, KV_DIGEST] {
        assert!(db.ui_kv_get(k).unwrap().is_none(), "{k}");
    }
    let (off, _) = model_dry_run(&cfg(false, 5), &db, &Redactor::default(), &snap, NOW, 0);
    assert_eq!(off, Err(Skip::Off));
}

#[tokio::test]
async fn naming_and_grouping_share_one_daily_cap() {
    let db = model_db();
    // One naming run already used today: with a cap of 1 grouping is blocked too.
    db.add_usage(&neil_storage::UsageDayRow {
        owner_kind: "namer".into(),
        owner_id: "s1".into(),
        day: day(NOW, 0),
        model: "haiku".into(),
        sidechain: false,
        input: 0,
        output: 0,
        cache_read: 0,
        cache_write_5m: 0,
        cache_write_1h: 0,
        messages: 1,
        usd_actual: None,
    })
    .unwrap();
    let f = Fake::new(Ok(envelope(GOOD)));
    assert_eq!(
        run(&cfg(true, 1), &db, &f).await,
        Done::Skipped(Skip::DayCap(1))
    );
    assert_eq!(f.n(), 0);
    assert_eq!(crate::naming::remaining(&cfg(true, 3), &db, NOW, 0), 2);
    // A grouping run counts for naming as well.
    assert_eq!(run(&cfg(true, 3), &db, &f).await, Done::Suggested(1));
    assert_eq!(crate::naming::remaining(&cfg(true, 3), &db, NOW, 0), 1);
}

#[test]
fn the_snippet_reaches_the_model_input() {
    let db = model_db();
    db.put_session_prompt("s1", "fix retry backoff", NOW)
        .unwrap();
    let snap = gather(&db);
    let d = data(&Redactor::default(), &model_input(&snap));
    assert!(d.contains("prompt: fix retry backoff"), "{d}");
}
