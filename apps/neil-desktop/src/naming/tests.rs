use super::*;
use async_trait::async_trait;
use neil_core::{Light, config::load_str};
use neil_storage::SessionStatus;
use std::sync::Mutex;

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
        "result": result, "total_cost_usd": 0.002,
        "usage": {"input_tokens": 200, "output_tokens": 10}
    })
    .to_string()
}

const GOOD: &str = r#"{"title":"Cap retry backoff"}"#;

fn cfg(on: bool, max: u32) -> Config {
    load_str(&format!("[organize]\nnaming = {on}\nmax_per_day = {max}\n")).unwrap()
}

fn session(title: &str) -> SessionRow {
    SessionRow {
        id: "s1".parse().unwrap(),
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
    let s = session(title);
    db.insert_session(&s).unwrap();
    (db, s)
}

async fn run(cfg: &Config, db: &Db, f: &Fake, s: &SessionRow, need_on: bool) -> Done {
    run_one(
        cfg,
        db,
        &Redactor::default(),
        f,
        "claude",
        s,
        NOW,
        0,
        need_on,
    )
    .await
}

#[test]
fn parse_ok_and_errors() {
    let (t, c) = parse(&envelope(GOOD)).unwrap();
    assert_eq!(t, "Cap retry backoff");
    assert_eq!(c.usd, Some(0.002));
    for bad in [
        "nope".to_string(),
        envelope("not json"),
        envelope(r#"{"title":""}"#),
        envelope(&format!(r#"{{"title":"{}"}}"#, "x".repeat(61))),
        envelope(r#"{"title":"a\nb"}"#),
        envelope(r#"{"title":"a","extra":1}"#),
        r#"{"is_error":true,"result":"{}"}"#.to_string(),
    ] {
        assert!(parse(&bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn names_and_records_cost() {
    let (db, s) = setup("t");
    let f = Fake::new(Ok(envelope(GOOD)));
    let r = run(&cfg(true, 5), &db, &f, &s, true).await;
    assert_eq!(r, Done::Named("Cap retry backoff".into()));
    let n = db.session_name("s1").unwrap().unwrap();
    assert_eq!((n.origin.as_str(), n.model.as_str()), ("ai", "haiku"));
    assert_eq!(db.display_title(&s.id, "t"), "Cap retry backoff");
    let rows = db.usage_rows("2026-12-03", "2026-12-04").unwrap();
    let namer: Vec<_> = rows.iter().filter(|r| r.owner_kind == "namer").collect();
    assert_eq!(namer.iter().map(|r| r.messages).sum::<u64>(), 1);
    assert!(namer.iter().any(|r| r.usd_actual == Some(0.002)));
    let argv = f.calls.lock().unwrap()[0].clone();
    for flag in [
        "--max-turns",
        "--tools",
        "--no-session-persistence",
        "dontAsk",
    ] {
        assert!(argv.iter().any(|a| a == flag), "{flag}");
    }
}

#[tokio::test]
async fn bad_answer_stores_nothing_but_counts() {
    let (db, s) = setup("t");
    let f = Fake::new(Ok(envelope("hello")));
    assert!(matches!(
        run(&cfg(true, 5), &db, &f, &s, true).await,
        Done::Failed(_)
    ));
    assert!(db.session_name("s1").unwrap().is_none());
    assert_eq!(runs_today(&db, NOW, 0), 1);
    let f = Fake::new(Err("boom".into()));
    assert!(matches!(
        run(&cfg(true, 5), &db, &f, &s, true).await,
        Done::Failed(_)
    ));
}

#[tokio::test]
async fn manual_name_never_overwritten() {
    let (db, s) = setup("t");
    db.set_session_name_manual("s1", "Mine", NOW).unwrap();
    let f = Fake::new(Ok(envelope(GOOD)));
    assert_eq!(
        run(&cfg(true, 5), &db, &f, &s, true).await,
        Done::Skipped(Skip::Manual)
    );
    assert_eq!(f.n(), 0);
    // A manual rename after an AI name wins too, and the db refuses a late AI write.
    let (db, s) = setup("t");
    let f = Fake::new(Ok(envelope(GOOD)));
    run(&cfg(true, 5), &db, &f, &s, true).await;
    db.set_session_name_manual("s1", "Mine", NOW).unwrap();
    assert!(
        !db.put_session_name_ai("s1", "X", "haiku", "d", NOW)
            .unwrap()
    );
    assert_eq!(db.display_title(&s.id, "t"), "Mine");
}

#[tokio::test]
async fn unchanged_input_skips_call_changed_input_calls() {
    let (db, s) = setup("t");
    let f = Fake::new(Ok(envelope(GOOD)));
    let c = cfg(true, 5);
    run(&c, &db, &f, &s, true).await;
    assert_eq!(
        run(&c, &db, &f, &s, true).await,
        Done::Skipped(Skip::Unchanged)
    );
    assert_eq!(f.n(), 1);
    let s2 = session("a new title");
    assert!(matches!(run(&c, &db, &f, &s2, true).await, Done::Named(_)));
    assert_eq!(f.n(), 2);
}

#[tokio::test]
async fn off_and_cap_gates() {
    let (db, s) = setup("t");
    let f = Fake::new(Ok(envelope(GOOD)));
    assert_eq!(
        run(&cfg(false, 5), &db, &f, &s, true).await,
        Done::Skipped(Skip::Off)
    );
    // `neil name` ignores the switch.
    assert!(matches!(
        run(&cfg(false, 5), &db, &f, &s, false).await,
        Done::Named(_)
    ));
    let s2 = session("other");
    assert_eq!(
        run(&cfg(true, 1), &db, &f, &s2, true).await,
        Done::Skipped(Skip::DayCap(1))
    );
    assert_eq!(f.n(), 1);
}

#[test]
fn data_is_redacted_then_cut() {
    let i = Input {
        title: format!("fix {TOK}"),
        repo: Some("acme/api".into()),
        pr_titles: vec![format!("pr {TOK}"); 9],
        ..Input::default()
    };
    let red = Redactor::default();
    let d = data(&red, &i);
    assert!(!d.contains(TOK), "{d}");
    assert!(d.chars().count() <= MAX_DATA);
    let big = Input {
        title: "x".repeat(5000),
        pr_titles: vec!["y".repeat(500); 20],
        ..Input::default()
    };
    assert!(data(&red, &big).chars().count() <= MAX_DATA);
    let p = prompt(&d);
    assert!(p.contains("untrusted") && p.contains("<<<DATA"));
}

#[tokio::test]
async fn secret_never_reaches_claude() {
    let (db, s) = setup(&format!("deploy {TOK}"));
    let f = Fake::new(Ok(envelope(GOOD)));
    run(&cfg(true, 5), &db, &f, &s, true).await;
    assert!(!f.calls.lock().unwrap()[0].join(" ").contains(TOK));
}

#[test]
fn dry_run_shows_gate_and_prompt() {
    let (db, s) = setup("t");
    let (g, p) = dry_run(&cfg(false, 5), &db, &Redactor::default(), &s, NOW, 0);
    assert!(g.is_ok());
    assert!(p.contains("title: t"));
    assert_eq!(db.usage_rows("2026-12-03", "2026-12-04").unwrap().len(), 0);
}

#[test]
fn snippet_is_redacted_folded_and_cut() {
    let red = Redactor::default();
    let raw = format!(
        "fix  the\nlogin; mail me@corp.io, clone https://u:pw@git.x/r.git token={TOK} {}",
        "z".repeat(400)
    );
    let s = crate::ledger_cmd::snippet(&red, &raw);
    assert!(s.chars().count() <= SNIPPET_MAX, "{}", s.len());
    for bad in ["me@corp.io", "u:pw", TOK, "\n"] {
        assert!(!s.contains(bad), "{bad} in {s}");
    }
    assert!(s.starts_with("fix the login;"), "{s}");
}

#[test]
fn snippet_is_stored_once_and_used_in_the_data() {
    let (db, s) = setup("t");
    let red = Redactor::default();
    crate::ledger_cmd::store_snippet(&db, &red, &s.id, NOW, || Some("first prompt".into()));
    // A second read is never made.
    crate::ledger_cmd::store_snippet(&db, &red, &s.id, NOW, || panic!("read again"));
    assert_eq!(
        db.session_prompt("s1").unwrap().as_deref(),
        Some("first prompt")
    );
    let d = data(&red, &input_of(&db, &s));
    assert!(d.contains("first prompt: first prompt"), "{d}");
}

#[test]
fn the_cap_counts_grouping_runs_too() {
    let (db, _) = setup("t");
    db.add_usage(&UsageDayRow {
        owner_kind: "organizer".into(),
        owner_id: "organize".into(),
        day: day(NOW, 0),
        model: "haiku".into(),
        sidechain: false,
        input: 0,
        output: 0,
        cache_read: 0,
        cache_write_5m: 0,
        cache_write_1h: 0,
        messages: 2,
        usd_actual: None,
    })
    .unwrap();
    assert_eq!(runs_today(&db, NOW, 0), 2);
    assert_eq!(
        check(&cfg(true, 2), &db, NOW, 0, true),
        Err(Skip::DayCap(2))
    );
    assert_eq!(remaining(&cfg(true, 5), &db, NOW, 0), 3);
}
