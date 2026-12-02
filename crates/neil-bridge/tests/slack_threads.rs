//! Slack thread following against a mock Slack Web API on loopback.
use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use neil_bridge::slack_threads::*;
use neil_core::config::SlackThreads;
use neil_runner::{Redactor, Secret};
use neil_storage::Db;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

const TOKEN: &str = "xoxp-test-token-123";
const CLAUDE: &str = "UCLAUDE";
const ME: &str = "UME";
const ROOT: &str = "1700000000.000100";

#[derive(Default)]
struct Mock {
    /// thread ts → messages (root first)
    threads: HashMap<String, Vec<Value>>,
    history: Vec<Value>,
    posts: Vec<Value>,
    /// Next N calls answer 429 with this Retry-After.
    limit: Option<(u32, u64)>,
    /// Answer every call with `ok:false, error:<this>`.
    fail: Option<&'static str>,
    calls: u32,
    bad_auth: bool,
}
type S = Arc<Mutex<Mock>>;

fn msg(ts: &str, user: &str, text: &str) -> Value {
    json!({"ts": ts, "thread_ts": ROOT, "user": user, "text": text})
}

fn gate(s: &S, h: &HeaderMap) -> Option<Response> {
    let mut m = s.lock().unwrap();
    m.calls += 1;
    if h.get("authorization").and_then(|v| v.to_str().ok()) != Some(&format!("Bearer {TOKEN}")) {
        m.bad_auth = true;
        return Some(Json(json!({"ok": false, "error": "invalid_auth"})).into_response());
    }
    if let Some((n, secs)) = m.limit
        && n > 0
    {
        m.limit = Some((n - 1, secs));
        return Some(
            (
                StatusCode::TOO_MANY_REQUESTS,
                [("retry-after", secs.to_string())],
                "",
            )
                .into_response(),
        );
    }
    m.fail
        .map(|e| Json(json!({"ok": false, "error": e})).into_response())
}

async fn auth_test(State(s): State<S>, h: HeaderMap) -> Response {
    gate(&s, &h).unwrap_or_else(|| Json(json!({"ok": true, "user_id": ME})).into_response())
}

async fn replies(
    State(s): State<S>,
    h: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = gate(&s, &h) {
        return r;
    }
    let m = s.lock().unwrap();
    let Some(all) = m.threads.get(&q["ts"]) else {
        return Json(json!({"ok": false, "error": "thread_not_found"})).into_response();
    };
    let oldest = q.get("oldest").cloned().unwrap_or_default();
    let msgs: Vec<Value> = all
        .iter()
        .enumerate()
        .filter(|(i, v)| {
            *i == 0 || oldest.is_empty() || v["ts"].as_str().unwrap() > oldest.as_str()
        })
        .map(|(_, v)| v.clone())
        .collect();
    Json(json!({"ok": true, "messages": msgs})).into_response()
}

async fn history(State(s): State<S>, h: HeaderMap) -> Response {
    if let Some(r) = gate(&s, &h) {
        return r;
    }
    let m = s.lock().unwrap();
    Json(json!({"ok": true, "messages": m.history})).into_response()
}

async fn permalink(
    State(s): State<S>,
    h: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = gate(&s, &h) {
        return r;
    }
    let p = format!(
        "https://acme.slack.com/archives/{}/p{}",
        q["channel"],
        q["message_ts"].replace('.', "")
    );
    Json(json!({"ok": true, "permalink": p})).into_response()
}

async fn post_message(State(s): State<S>, h: HeaderMap, Json(b): Json<Value>) -> Response {
    if let Some(r) = gate(&s, &h) {
        return r;
    }
    let mut m = s.lock().unwrap();
    m.posts.push(b);
    Json(json!({"ok": true, "ts": "1700000099.000001"})).into_response()
}

async fn serve(s: S) -> String {
    let app = Router::new()
        .route("/auth.test", get(auth_test))
        .route("/conversations.replies", get(replies))
        .route("/conversations.history", get(history))
        .route("/chat.getPermalink", get(permalink))
        .route("/chat.postMessage", post(post_message))
        .with_state(s);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}")
}

fn token() -> Secret {
    Secret::from_reader_line(&mut format!("{TOKEN}\n").as_bytes()).unwrap()
}

async fn setup() -> (S, Arc<HttpSlackApi>, Db, Redactor) {
    let s: S = Arc::default();
    s.lock().unwrap().threads.insert(
        ROOT.into(),
        vec![json!({"ts": ROOT, "user": ME, "text": format!("<@{CLAUDE}> why does CI fail?"), "reply_count": 1, "reply_users": [CLAUDE]}),
             msg("1700000001.000000", CLAUDE, "Looking now.")],
    );
    let base = serve(s.clone()).await;
    let api = Arc::new(HttpSlackApi::with_base(&base, token()).unwrap());
    let t = token();
    (s, api, Db::open_in_memory().unwrap(), Redactor::new(&[&t]))
}

fn cfg(channels: &[&str]) -> SlackThreads {
    SlackThreads {
        enabled: true,
        claude_user_id: CLAUDE.into(),
        channels: channels.iter().map(|c| c.to_string()).collect(),
        poll_secs: 15,
        ..Default::default()
    }
}

const LINK: &str =
    "https://acme.slack.com/archives/C0DEV/p1700000001000000?thread_ts=1700000000.000100&cid=C0DEV";

#[test]
fn links_parse_and_reject() {
    let r = parse_thread_link("https://acme.slack.com/archives/C0DEV/p1700000000000100").unwrap();
    assert_eq!((r.channel.as_str(), r.ts.as_str()), ("C0DEV", ROOT));
    assert_eq!(parse_thread_link(LINK).unwrap().ts, ROOT);
    for bad in [
        "http://acme.slack.com/archives/C0DEV/p1700000000000100",
        "https://evil.com/archives/C0DEV/p1700000000000100",
        "https://slack.com.evil.com/archives/C0DEV/p1700000000000100",
        "https://acme.slack.com/archives/c0dev/p1700000000000100",
        "https://acme.slack.com/archives/C0DEV/1700000000000100",
        "https://acme.slack.com/archives/C0DEV/p17?thread_ts=x",
        "not a link",
    ] {
        assert!(parse_thread_link(bad).is_none(), "{bad}");
    }
    assert_eq!(
        web_link("", &r),
        "https://slack.com/archives/C0DEV/p1700000000000100"
    );
}

#[test]
fn backoff_rules() {
    let mut b = Backoff::default();
    assert!(b.ready(0));
    b.fail(100, &SlackApiError::Transport);
    assert_eq!(b.until, 115);
    b.fail(100, &SlackApiError::Transport);
    assert_eq!(b.until, 130);
    for _ in 0..20 {
        b.fail(100, &SlackApiError::Transport);
    }
    assert_eq!(b.until, 100 + Backoff::CAP);
    b.fail(100, &SlackApiError::RateLimited(7));
    assert_eq!(b.until, 107);
    b.fail(100, &SlackApiError::Auth("invalid_auth".into()));
    assert_eq!(b.until, 100 + Backoff::CAP);
    b.ok(100, 60);
    assert_eq!(
        b,
        Backoff {
            failures: 0,
            until: 160
        }
    );
}

#[test]
fn insecure_base_refused() {
    for bad in [
        "http://example.com",
        "https://evil.example",
        "https://evil.example/api",
        // userinfo trick: the host is evil.example
        "http://localhost:@evil.example",
        "http://127.0.0.1:@evil.example",
        "https://slack.com@evil.example",
        "https://user:pw@slack.com/api",
        "https://slack.com.evil.example/api",
        "https://api.slack.com.evil.example",
        "http://slack.com/api",
        "https://slack.com:8443/api",
        "https://slack.com/api?x=1",
        "http://10.0.0.1:9",
        "http://[::2]:9",
        "file:///etc/passwd",
        "not a url",
        "",
    ] {
        assert!(HttpSlackApi::with_base(bad, token()).is_err(), "{bad}");
        assert!(!HttpSlackApi::is_loopback_base(bad), "{bad}");
    }
    for ok in [
        "https://slack.com/api",
        "https://slack.com/api/",
        "http://127.0.0.1:9",
        "http://localhost:9",
        "http://[::1]:9",
        "https://127.0.0.1:9/api",
    ] {
        assert!(HttpSlackApi::with_base(ok, token()).is_ok(), "{ok}");
    }
    assert!(HttpSlackApi::is_loopback_base("http://127.0.0.1:9"));
    assert!(!HttpSlackApi::is_loopback_base("https://slack.com/api"));
}

#[test]
fn preview_strips_terminal_escapes_and_bidi() {
    let r = Redactor::default();
    let p = preview(&r, "a\x1b]52;c;eA==\x07\u{9b}b");
    assert!(!p.chars().any(|c| c.is_control()), "{p:?}");
    assert_eq!(p, "a ]52;c;eA== b");
    let p = preview(&r, "x\u{202e}y\u{2066}z\u{200b}w\u{feff}v\x7f\r\nu");
    assert!(!p.chars().any(is_unsafe_char), "{p:?}");
    assert_eq!(p, "x y z w v u");
    assert_eq!(sanitize_line("  ok\ttext  "), "ok text");
}

#[test]
fn links_with_controls_are_refused() {
    for bad in [
        "https://acme.slack.com/archives/C0DEV/p1700000000000100?x=\x1b[2J",
        "https://acme.slack.com/archives/C0DEV/p1700000000000100?x=\u{202e}",
        "https://acme.slack.com/archives/C0DEV/p1700000000000100?x=a b",
    ] {
        assert!(parse_thread_link(bad).is_none(), "{bad:?}");
    }
}

#[tokio::test]
async fn follow_link_stores_thread_as_read() {
    let (_, api, db, red) = setup().await;
    let row = follow_link(api.as_ref(), &db, "default", CLAUDE, &red, LINK)
        .await
        .unwrap();
    assert_eq!(row.channel, "C0DEV");
    assert_eq!(row.thread_ts, ROOT);
    assert_eq!(row.title, format!("<@{CLAUDE}> why does CI fail?"));
    assert_eq!(row.unread, 0);
    assert!(row.claude_active);
    assert_eq!(row.latest_ts, "1700000001.000000");
    assert_eq!(row.last_text, "Looking now.");
    assert!(matches!(
        follow_link(
            api.as_ref(),
            &db,
            "default",
            CLAUDE,
            &red,
            "https://x.com/a"
        )
        .await,
        Err(FollowError::BadLink)
    ));
}

#[tokio::test]
async fn unreadable_link_is_not_stored() {
    let (_, api, db, red) = setup().await;
    let l = "https://acme.slack.com/archives/C0DEV/p1700000055000000";
    let e = follow_link(api.as_ref(), &db, "default", CLAUDE, &red, l).await;
    assert!(
        matches!(e, Err(FollowError::Api(SlackApiError::Api(ref c))) if c == "thread_not_found")
    );
    assert!(db.slack_threads(None).unwrap().is_empty());
}

#[tokio::test]
async fn poll_counts_new_replies_but_not_mine() {
    let (s, api, db, red) = setup().await;
    let row = follow_link(api.as_ref(), &db, "default", CLAUDE, &red, LINK)
        .await
        .unwrap();
    {
        let mut m = s.lock().unwrap();
        let t = m.threads.get_mut(ROOT).unwrap();
        t.push(msg("1700000002.000000", ME, "thanks"));
        t.push(msg(
            "1700000003.000000",
            CLAUDE,
            &format!("Fixed. Your token {TOKEN} leaked in the log"),
        ));
    }
    let mut p = ThreadPoller::new(api.clone(), db.clone(), cfg(&[]), "default", red);
    let rep = p.tick(1000).await;
    assert_eq!(rep.error, None);
    assert_eq!((rep.polled, rep.new_unread), (1, 1));
    let r = db.slack_thread(row.id).unwrap();
    assert_eq!(r.unread, 1);
    assert_eq!(r.last_author, CLAUDE);
    assert!(!r.last_text.contains(TOKEN), "{}", r.last_text);
    // Not due again until poll_secs passed: no request.
    let before = s.lock().unwrap().calls;
    assert_eq!(p.tick(1005).await.polled, 0);
    assert_eq!(s.lock().unwrap().calls, before);
    assert_eq!(p.tick(1015).await.polled, 1);
    assert_eq!(db.slack_thread(row.id).unwrap().unread, 1);
    db.mark_slack_read(row.id).unwrap();
    assert_eq!(db.slack_unread_total().unwrap(), 0);
}

#[tokio::test]
async fn rate_limit_holds_every_request() {
    let (s, api, db, red) = setup().await;
    follow_link(api.as_ref(), &db, "default", CLAUDE, &red, LINK)
        .await
        .unwrap();
    let mut p = ThreadPoller::new(api.clone(), db.clone(), cfg(&[]), "default", red);
    s.lock().unwrap().limit = Some((1, 7));
    let rep = p.tick(1000).await;
    assert_eq!(rep.error, Some(SlackApiError::RateLimited(7)));
    assert_eq!(p.global().until, 1007);
    let before = s.lock().unwrap().calls;
    assert_eq!(p.tick(1006).await, TickReport::default());
    assert_eq!(s.lock().unwrap().calls, before);
    let rep = p.tick(1007).await;
    assert_eq!(rep.error, None);
    assert_eq!(rep.polled, 1);
}

#[tokio::test]
async fn auth_failure_fails_closed() {
    let (s, api, db, red) = setup().await;
    s.lock().unwrap().fail = Some("token_revoked");
    let mut p = ThreadPoller::new(api, db, cfg(&["C0DEV"]), "default", red);
    let rep = p.tick(1000).await;
    assert_eq!(rep.error, Some(SlackApiError::Auth("token_revoked".into())));
    assert_eq!(p.global().until, 1000 + Backoff::CAP);
    let before = s.lock().unwrap().calls;
    p.tick(1500).await;
    assert_eq!(s.lock().unwrap().calls, before);
}

#[tokio::test]
async fn wrong_token_is_auth_error() {
    let s: S = Arc::default();
    let base = serve(s.clone()).await;
    let bad = Secret::from_reader_line(&mut &b"xoxp-wrong\n"[..]).unwrap();
    let api = HttpSlackApi::with_base(&base, bad).unwrap();
    assert_eq!(
        api.whoami().await,
        Err(SlackApiError::Auth("invalid_auth".into()))
    );
    assert!(s.lock().unwrap().bad_auth);
}

#[tokio::test]
async fn discovers_threads_claude_is_in() {
    let (s, api, db, red) = setup().await;
    let t2 =
        json!({"ts": "1700000020.000000", "user": ME, "text": format!("<@{CLAUDE}> summarize")});
    s.lock()
        .unwrap()
        .threads
        .insert("1700000020.000000".into(), vec![t2]);
    s.lock().unwrap().history = vec![
        json!({"ts": ROOT, "user": ME, "text": "ci?", "reply_count": 1, "reply_users": [CLAUDE]}),
        json!({"ts": "1700000010.000000", "user": "UOTHER", "text": "lunch?", "reply_count": 3, "reply_users": ["UOTHER"]}),
        json!({"ts": "1700000020.000000", "user": ME, "text": format!("<@{CLAUDE}> summarize"), "reply_count": 0}),
    ];
    let mut p = ThreadPoller::new(api, db.clone(), cfg(&["C0DEV"]), "default", red);
    let rep = p.tick(1_700_000_100).await;
    assert_eq!(rep.error, None);
    assert_eq!(rep.discovered, 2);
    let rows = db.slack_threads(Some("default")).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.source == "auto"));
    let r = rows.iter().find(|r| r.thread_ts == ROOT).unwrap();
    assert_eq!(
        r.link,
        "https://acme.slack.com/archives/C0DEV/p1700000000000100"
    );
    // Dismissed threads stay dismissed on the next discovery pass.
    db.dismiss_slack_thread(r.id).unwrap();
    let rep = p.tick(1_700_000_200).await;
    assert_eq!(rep.discovered, 0);
    assert_eq!(db.slack_threads(None).unwrap().len(), 1);
}

#[tokio::test]
async fn reply_mentions_claude_and_redacts() {
    let (s, api, db, red) = setup().await;
    let row = follow_link(api.as_ref(), &db, "default", CLAUDE, &red, LINK)
        .await
        .unwrap();
    let ts = send_reply(
        api.as_ref(),
        &db,
        CLAUDE,
        &red,
        row.id,
        &format!("try again with {TOKEN}"),
        true,
    )
    .await
    .unwrap();
    assert_eq!(ts, "1700000099.000001");
    let posted = s.lock().unwrap().posts[0].clone();
    assert_eq!(posted["channel"], "C0DEV");
    assert_eq!(posted["thread_ts"], ROOT);
    let text = posted["text"].as_str().unwrap();
    assert!(
        text.starts_with(&format!("<@{CLAUDE}> try again with")),
        "{text}"
    );
    assert!(!text.contains(TOKEN));
    // Plain follow-up: no mention. Empty text and missing Claude id are refused.
    send_reply(api.as_ref(), &db, CLAUDE, &red, row.id, "ok", false)
        .await
        .unwrap();
    assert_eq!(s.lock().unwrap().posts[1]["text"], "ok");
    assert!(matches!(
        send_reply(api.as_ref(), &db, CLAUDE, &red, row.id, "  ", false).await,
        Err(FollowError::EmptyText)
    ));
    assert!(matches!(
        send_reply(api.as_ref(), &db, "", &red, row.id, "hi", true).await,
        Err(FollowError::NoClaudeUser)
    ));
    assert!(matches!(
        send_reply(api.as_ref(), &db, CLAUDE, &red, 999, "hi", false).await,
        Err(FollowError::NotFound)
    ));
}

#[test]
fn credentials_resolve_per_profile() {
    let kc = |n: &str| (n == "work/slack-user").then(token);
    assert!(resolve_credential("keychain:slack-user", "work", &kc).is_some());
    assert!(resolve_credential("keychain:slack-user", "default", &kc).is_none());
    assert!(resolve_credential("plain", "default", &kc).is_none());
    assert!(resolve_credential("env:NEIL_TEST_UNSET_VAR_XYZ", "default", &kc).is_none());
}
