use super::*;
use async_trait::async_trait;
use neil_core::{Light, config::load_str};
use neil_storage::SessionStatus;
use std::sync::Mutex;

const NOW: i64 = 1_796_256_000;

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
        "usage": {"input_tokens": 300, "output_tokens": 40}
    })
    .to_string()
}

const GOOD: &str = r#"{"summary":"Capped retry backoff.","topic":"payments / retries","learnings":["cap backoff at 5 min"]}"#;

fn cfg(on: bool, max: u32) -> Config {
    load_str(&format!(
        "[profiles.work]\nsummarise = {on}\n[diary]\nsummary_max_per_day = {max}\n"
    ))
    .unwrap()
}

fn session(id: &str, title: &str) -> SessionRow {
    SessionRow {
        id: id.parse().unwrap(),
        parent_id: None,
        env_id: "default".into(),
        repo: Some("acme/api".into()),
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
    }
}

fn setup(title: &str) -> (Db, SessionRow) {
    let db = Db::open_in_memory().unwrap();
    let s = session("s1", title);
    db.insert_session(&s).unwrap();
    (db, s)
}

async fn run(cfg: &Config, db: &Db, f: &Fake, s: &SessionRow) -> Done {
    run_one(cfg, db, &Redactor::default(), f, "claude", s, NOW, 0).await
}

#[tokio::test]
async fn disabled_profile_spawns_nothing() {
    let (db, s) = setup("t");
    let f = Fake::new(Ok(envelope(GOOD)));
    let r = run(&cfg(false, 50), &db, &f, &s).await;
    assert!(matches!(r, Done::Skipped(Skip::Off(_))), "{r:?}");
    assert_eq!(f.n(), 0);
    assert!(db.session_summary("s1").unwrap().is_none());
}

#[tokio::test]
async fn unknown_default_profile_is_off() {
    // No `summarise` key at all: off by default.
    let c = load_str("[profiles.work]\n").unwrap();
    assert!(!enabled(&c, "work"));
}

#[tokio::test]
async fn argv_has_the_contract_flags() {
    let (db, s) = setup("t");
    let f = Fake::new(Ok(envelope(GOOD)));
    run(&cfg(true, 50), &db, &f, &s).await;
    let a = f.calls.lock().unwrap()[0].join(" ");
    for want in [
        "--tools ",
        "--no-session-persistence",
        "--max-turns 1",
        "--max-budget-usd 0.02",
        "--model haiku",
        "--setting-sources user",
        "--output-format json",
    ] {
        assert!(a.contains(want), "{want} missing in {a}");
    }
    assert!(!a.contains("--allowedTools"));
}

#[tokio::test]
async fn valid_output_stores_proposed_rows_only_and_records_cost() {
    let (db, s) = setup("t");
    let f = Fake::new(Ok(envelope(GOOD)));
    assert_eq!(run(&cfg(true, 50), &db, &f, &s).await, Done::Stored);
    let sm = db.session_summary("s1").unwrap().unwrap();
    assert_eq!(
        (sm.origin.as_str(), sm.model.as_str()),
        ("proposed", "haiku")
    );
    let (t, o) = db.session_topic("s1").unwrap().unwrap();
    assert_eq!(o, "proposed");
    assert_eq!(db.list_topics().unwrap().len(), 2);
    assert!(db.list_topics().unwrap().iter().any(|x| x.id == t));
    let l = db.list_learnings(None).unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(
        (l[0].status.as_str(), l[0].origin.as_str()),
        ("proposed", "summariser")
    );
    let u = db.usage_rows("2026-12-01", "2026-12-03").unwrap();
    let u: Vec<_> = u.iter().filter(|r| r.owner_kind == "summariser").collect();
    assert_eq!(u.len(), 1, "{u:?}");
    assert_eq!(
        (u[0].messages, u[0].usd_actual, u[0].input),
        (1, Some(0.004), 300)
    );
}

#[tokio::test]
async fn bad_output_is_discarded_but_still_counts() {
    for bad in [
        "not json".to_string(),
        envelope("sure! {\"summary\":\"x\"}"),
        envelope(&format!("{{\"summary\":\"{}\"}}", "x".repeat(201))),
        envelope(r#"{"summary":"x","learnings":["a","b","c","d"]}"#),
        envelope(r#"{"summary":"x","extra":1}"#),
    ] {
        let (db, s) = setup("t");
        let f = Fake::new(Ok(bad));
        let r = run(&cfg(true, 50), &db, &f, &s).await;
        assert!(matches!(r, Done::Failed(_)), "{r:?}");
        assert!(db.session_summary("s1").unwrap().is_none());
        assert!(db.list_learnings(None).unwrap().is_empty());
        assert_eq!(runs_today(&db, NOW, 0), 1);
    }
}

#[tokio::test]
async fn day_cap_blocks_run_n_plus_1() {
    let (db, s) = setup("t");
    let f = Fake::new(Ok(envelope(GOOD)));
    let c = cfg(true, 2);
    assert_eq!(run(&c, &db, &f, &s).await, Done::Stored);
    assert_eq!(run(&c, &db, &f, &s).await, Done::Stored);
    let r = run(&c, &db, &f, &s).await;
    assert_eq!(r, Done::Skipped(Skip::DayCap(2)));
    assert_eq!(f.n(), 2);
    // The next local day starts clean.
    let r = run_one(
        &c,
        &db,
        &Redactor::default(),
        &f,
        "claude",
        &s,
        NOW + 86_400,
        0,
    )
    .await;
    assert_eq!(r, Done::Stored);
}

#[tokio::test]
async fn prompt_has_no_unredacted_token() {
    let tok = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    let (db, s) = setup(&format!("fix with {tok}"));
    let f = Fake::new(Ok(envelope(GOOD)));
    run(&cfg(true, 50), &db, &f, &s).await;
    let a = f.calls.lock().unwrap()[0].join(" ");
    assert!(!a.contains(tok), "{a}");
    assert!(a.contains("<<<DATA") && a.contains("title:"));
}

#[tokio::test]
async fn user_topic_and_summary_are_kept() {
    let (db, s) = setup("t");
    let a = db.create_topic(None, "mine", 1).unwrap();
    db.set_session_topic("s1", a, "user").unwrap();
    db.put_session_summary(&SessionSummaryRow {
        session_id: "s1".into(),
        text: "by hand".into(),
        origin: "user".into(),
        model: String::new(),
        created_at: 1,
    })
    .unwrap();
    let f = Fake::new(Ok(envelope(GOOD)));
    assert_eq!(run(&cfg(true, 50), &db, &f, &s).await, Done::Stored);
    assert_eq!(db.session_topic("s1").unwrap().unwrap(), (a, "user".into()));
    assert_eq!(db.session_summary("s1").unwrap().unwrap().text, "by hand");
}

#[test]
fn output_text_is_masked_before_storage() {
    let (db, s) = setup("t");
    let tok = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    let o = Out {
        summary: format!("used {tok}"),
        topic: None,
        learnings: vec![format!("rule {tok}")],
    };
    store(&db, &Redactor::default(), &s, &o, "haiku", NOW);
    assert!(
        !db.session_summary("s1")
            .unwrap()
            .unwrap()
            .text
            .contains(tok)
    );
    assert!(!db.list_learnings(None).unwrap()[0].text.contains(tok));
}
