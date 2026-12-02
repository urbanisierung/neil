use neil_anu::{
    AnuApi, AnuFile, Base, Draft, DraftError, HttpApi, Identity, Kind,
    mcp::{HttpUpstream, Proxy, READ_TOOLS, WRITE_TOOLS},
    mock::{MockServer, Route},
    registry::{key_account, key_env_var},
    session::session_anu,
};
use neil_runner::Redactor;
use serde_json::{Value, json};

fn ident(p: &str, n: &str) -> Identity {
    Identity {
        name: n.into(),
        profile: p.into(),
        handle: Some("example.com".into()),
    }
}

// ---------- registry ----------

#[test]
fn registry_add_use_remove_and_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("anu.toml");
    let mut f = AnuFile::default();
    f.add(ident("work", "acme")).unwrap();
    f.add(ident("work", "side")).unwrap();
    f.add(ident("personal", "me")).unwrap();
    assert_eq!(f.settings("work").active.as_deref(), Some("acme"));
    assert!(f.add(ident("work", "acme")).is_err(), "duplicate");
    f.set_active("work", "side").unwrap();
    assert!(
        f.set_active("work", "me").is_err(),
        "other profile's identity"
    );
    f.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.to_lowercase().contains("key ="), "{text}");
    let g = AnuFile::load(&path).unwrap();
    assert_eq!(g, f);
    assert_eq!(g.pick("work", None).unwrap().name, "side");
    assert_eq!(g.pick("personal", None).unwrap().name, "me");
    assert!(g.pick("work", Some("me")).is_err());
    let mut h = g.clone();
    h.remove("work", "side").unwrap();
    assert_eq!(h.settings("work").active, None);
    assert_eq!(h.pick("work", None).unwrap().name, "acme", "only one left");
    assert!(h.remove("work", "nope").is_err());
}

#[test]
fn registry_rejects_bad_names_keys_and_dangling_active() {
    for bad in ["", "A", "-a", "a-", "a--b", "a_b", "a/b", &"a".repeat(25)] {
        assert!(!neil_anu::registry::valid_identity_name(bad), "{bad:?}");
    }
    assert!(AnuFile::parse("[[identity]]\nname='a'\nprofile='work'\nkey='sk-123'\n").is_err());
    assert!(AnuFile::parse("[profiles.work]\nactive='ghost'\n").is_err());
    assert!(AnuFile::parse("[profiles.work]\nauto_post_workflows=['a/b']\n").is_err());
    assert!(AnuFile::parse("[profiles.work]\nmcp=true\nmcp_write=false\n").is_ok());
}

#[test]
fn key_lives_in_the_profiles_keychain_account() {
    assert_eq!(key_account("default", "acme"), "anu-acme");
    assert_eq!(key_account("work", "acme"), "work/anu-acme");
    assert_eq!(
        key_env_var("work", "acme").as_deref(),
        Some("NEIL_SECRET_ANU_ACME__WORK")
    );
    assert_eq!(
        key_env_var("default", "acme").as_deref(),
        Some("NEIL_SECRET_ANU_ACME")
    );
}

// ---------- drafts ----------

fn draft(text: &str) -> Draft {
    let mut d = Draft::from_text("work", "acme", text);
    d.kind = Some(Kind::Release);
    d.url = Some("https://example.com/r".into());
    d.topics = vec!["rust".into()];
    d.fields.insert("version".into(), "1.2.0".into());
    d
}

#[test]
fn draft_builds_the_request_body() {
    let p = draft("Neil 1.2 released\nNow with anu.")
        .prepare(&Redactor::default())
        .unwrap();
    assert_eq!(p.body["type"], "release");
    assert_eq!(p.body["headline"], "Neil 1.2 released");
    assert_eq!(p.body["payload"]["summary"], "Now with anu.");
    assert_eq!(p.body["payload"]["version"], "1.2.0");
    assert_eq!(p.body["topics"], json!(["rust"]));
    assert_eq!(p.code.len(), 12);
    let r = p.render();
    assert!(
        r.contains("confirm code: ") && r.contains("headline: Neil 1.2"),
        "{r}"
    );
}

#[test]
fn draft_is_redacted_before_preview_and_code() {
    let p = draft("Release\ntoken=abc123secret and ghp_abcdefghijklmnop1234")
        .prepare(&Redactor::default())
        .unwrap();
    let s = p.body.to_string();
    assert!(
        !s.contains("abc123secret") && !s.contains("ghp_abcdefghij"),
        "{s}"
    );
    assert!(s.contains("[REDACTED]"));
    assert_eq!(p.redactions, 1);
    assert!(p.render().contains("masked"));
}

#[test]
fn draft_limits_and_required_fields() {
    let r = Redactor::default();
    let long = "x".repeat(121);
    assert!(matches!(draft(&long).prepare(&r), Err(DraftError::Invalid(m)) if m.contains("120")));
    let mut d = draft("h");
    d.summary = "y".repeat(501);
    assert!(d.prepare(&r).unwrap_err().to_string().contains("500"));
    let mut d = draft("h");
    d.url = None;
    assert!(d.prepare(&r).unwrap_err().to_string().contains("url"));
    let mut d = draft("h");
    d.url = Some("http://example.com".into());
    assert!(d.prepare(&r).is_err(), "https only");
    let mut d = draft("h");
    d.topics.clear();
    assert!(d.prepare(&r).is_err());
    let mut d = draft("h");
    d.topics = vec!["Bad Topic".into()];
    assert!(d.prepare(&r).is_err());
    let mut d = draft("h");
    d.fields.clear();
    assert!(d.prepare(&r).unwrap_err().to_string().contains("version"));
    let mut d = draft("h");
    d.fields.insert("bogus".into(), "1".into());
    assert!(d.prepare(&r).is_err());
    let mut d = draft("h");
    d.products = vec!["github:Acme/X".into()];
    assert!(d.prepare(&r).is_err(), "uppercase product");
    d.products = vec!["github:acme/x".into(), "crate:neil".into()];
    assert!(d.prepare(&r).is_ok());
    assert!(
        draft("\x1b[31mred\x1b[0m").prepare(&r).unwrap().body["headline"]
            .as_str()
            .is_some_and(|h| !h.contains('\x1b'))
    );
}

#[test]
fn intents_and_other() {
    let r = Redactor::default();
    let mut d = Draft::from_text("work", "acme", "We are hiring a Rust engineer");
    d.kind = Some(Kind::Hiring);
    d.topics = vec!["rust".into()];
    for (k, v) in [
        ("role", "Engineer"),
        ("stack", "rust, tokio"),
        ("work_mode", "remote"),
        ("timezone", "CET"),
        ("comp_band", "100-120k EUR"),
    ] {
        d.fields.insert(k.into(), v.into());
    }
    let p = d.prepare(&r).unwrap();
    assert_eq!(p.body["payload"]["stack"], json!(["rust", "tokio"]));
    assert!(p.body.get("url").is_none(), "intents need no url");
    d.fields.insert("work_mode".into(), "office".into());
    assert!(d.prepare(&r).is_err());

    let mut o = Draft::from_text("work", "acme", "Shipped a thing");
    o.url = Some("https://e.com".into());
    o.topics = vec!["misc".into()];
    let p = o.prepare(&r).unwrap();
    assert_eq!(p.body["type"], "other");
    assert_eq!(p.body["payload"]["kind"], "update");
    assert_eq!(Kind::parse("seeking-role"), Some(Kind::SeekingRole));
}

#[test]
fn confirm_needs_the_matching_code_or_an_explicit_workflow_opt_in() {
    let r = Redactor::default();
    let p = draft("Neil 1.2").prepare(&r).unwrap();
    assert_eq!(
        p.confirm("000000000000").unwrap_err(),
        DraftError::CodeMismatch
    );
    let c = p.confirm(&p.code).unwrap();
    assert_eq!(c.body(), &p.body);
    // Same draft → same code; a changed draft → another code.
    assert_eq!(draft("Neil 1.2").prepare(&r).unwrap().code, p.code);
    assert_ne!(draft("Neil 1.3").prepare(&r).unwrap().code, p.code);

    let mut s = neil_anu::ProfileSettings::default();
    assert!(matches!(
        p.confirm_auto(&s, "release"),
        Err(DraftError::NotOptedIn(_))
    ));
    s.auto_post_workflows = vec!["release".into()];
    assert!(p.confirm_auto(&s, "release").is_ok());
    assert!(p.confirm_auto(&s, "other").is_err());
}

// ---------- client (mock server) ----------

const ID: &str = "01M8R7SSEGDPRBZYYPHPZ75JM2";

#[tokio::test]
async fn publish_sends_bearer_body_and_idempotency_key_and_returns_link() {
    let m = MockServer::start(vec![Route::json(
        "POST",
        "/v1/records",
        201,
        &format!(r#"{{"id":"{ID}"}}"#),
    )])
    .await;
    let api = HttpApi::new(Base::loopback(&m.base).unwrap()).unwrap();
    let p = draft("Neil 1.2").prepare(&Redactor::default()).unwrap();
    let posted = api
        .publish("k-secret", &p.confirm(&p.code).unwrap())
        .await
        .unwrap();
    assert_eq!(posted.id.as_deref(), Some(ID));
    assert_eq!(posted.link.unwrap(), format!("{}/v1/records/{ID}", m.base));
    let rq = &m.requests()[0];
    assert_eq!(rq.header("authorization"), Some("Bearer k-secret"));
    assert_eq!(
        rq.header("idempotency-key").map(String::from),
        Some(format!("neil-{}", p.code))
    );
    let body: Value = serde_json::from_str(&rq.body).unwrap();
    assert_eq!(body, p.body);
}

#[tokio::test]
async fn api_errors_are_cleaned_and_never_echo_the_key() {
    let m = MockServer::start(vec![Route::json(
        "POST",
        "/v1/records",
        429,
        "{\"error\":\"domain_daily_limit\",\"message\":\"slow\\u001b[2J down\",\"retry_after\":60}",
    )])
    .await;
    let api = HttpApi::new(Base::loopback(&m.base).unwrap()).unwrap();
    let p = draft("x").prepare(&Redactor::default()).unwrap();
    let e = api
        .publish("k-secret", &p.confirm(&p.code).unwrap())
        .await
        .unwrap_err();
    let s = e.to_string();
    assert!(s.contains("429") && s.contains("domain_daily_limit"), "{s}");
    assert!(!s.contains('\x1b') && !s.contains("k-secret"), "{s}");
}

#[tokio::test]
async fn me_summary() {
    let m = MockServer::start(vec![Route::json(
        "GET",
        "/v1/me",
        200,
        r#"{"identity":"example.com","trust":0.35,"tier":"reader"}"#,
    )])
    .await;
    let api = HttpApi::new(Base::loopback(&m.base).unwrap()).unwrap();
    let me = api.me("k").await.unwrap();
    assert_eq!(me.summary(), "example.com · trust 0.35 · tier reader");
}

#[test]
fn base_is_production_or_loopback_only() {
    assert!(Base::prod().is_prod());
    assert!(Base::loopback("http://127.0.0.1:8080").is_some());
    assert!(Base::loopback("http://localhost:1/").is_some());
    for bad in [
        "https://evil.example",
        "http://127.0.0.1.evil.com:80",
        "http://127.0.0.1:80@evil.com",
        "http://127.0.0.1:",
    ] {
        assert!(Base::loopback(bad).is_none(), "{bad}");
    }
    assert!(Base::prod().record_link("../x").is_none());
}

// ---------- MCP proxy ----------

fn tools_list_reply() -> String {
    let all: Vec<Value> = READ_TOOLS
        .iter()
        .chain(WRITE_TOOLS.iter())
        .chain(["anu_mystery"].iter())
        .map(|n| json!({"name": n, "inputSchema": {"type": "object"}}))
        .collect();
    json!({"jsonrpc":"2.0","id":2,"result":{"tools": all}}).to_string()
}

async fn proxy(write: bool, routes: Vec<Route>) -> (MockServer, Proxy) {
    let m = MockServer::start(routes).await;
    let api = HttpApi::new(Base::loopback(&m.base).unwrap()).unwrap();
    let up = HttpUpstream::new(api, Some(zeroize::Zeroizing::new("k-mcp".to_string())));
    (
        m,
        Proxy {
            upstream: Box::new(up),
            write,
        },
    )
}

#[tokio::test]
async fn proxy_lists_only_read_tools_by_default_and_injects_the_key() {
    let (m, p) = proxy(
        false,
        vec![Route::json("POST", "/mcp", 200, &tools_list_reply())],
    )
    .await;
    let r = p
        .handle(&json!({"jsonrpc":"2.0","id":7,"method":"tools/list"}))
        .await
        .unwrap();
    let names: Vec<&str> = r["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, READ_TOOLS.to_vec());
    assert_eq!(r["id"], 7, "id of the request, not of upstream");
    assert_eq!(
        m.requests()[0].header("authorization"),
        Some("Bearer k-mcp")
    );
}

#[tokio::test]
async fn proxy_refuses_write_tools_without_contacting_anu() {
    let (m, p) = proxy(false, vec![]).await;
    for t in WRITE_TOOLS.iter().chain(["anu_mystery"].iter()) {
        let r = p
            .handle(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":t,"arguments":{}}}))
            .await
            .unwrap();
        assert_eq!(r["result"]["isError"], true, "{t}");
    }
    let r = p
        .handle(&json!({"jsonrpc":"2.0","id":1,"method":"resources/list"}))
        .await
        .unwrap();
    assert_eq!(r["error"]["code"], -32601);
    assert!(m.requests().is_empty());
}

#[tokio::test]
async fn proxy_with_write_opt_in_forwards_publish_and_parses_sse() {
    let sse = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"ok\"}]}}\n\n";
    let mut route = Route::json("POST", "/mcp", 200, sse);
    route.content_type = "text/event-stream";
    route.headers = vec![("mcp-session-id", "s-1".into())];
    let (m, p) = proxy(true, vec![route]).await;
    for _ in 0..2 {
        let r = p
            .handle(&json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"anu_publish","arguments":{}}}))
            .await
            .unwrap();
        assert_eq!(r["result"]["content"][0]["text"], "ok");
    }
    let rq = m.requests();
    assert_eq!(rq[0].header("mcp-session-id"), None);
    assert_eq!(rq[1].header("mcp-session-id"), Some("s-1"), "session kept");
}

#[tokio::test]
async fn proxy_serves_stdio() {
    let (_m, p) = proxy(
        false,
        vec![Route::json("POST", "/mcp", 200, &tools_list_reply())],
    )
    .await;
    let input = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\nnot json\n".to_vec();
    let mut out = vec![];
    p.serve(tokio::io::BufReader::new(&input[..]), &mut out)
        .await
        .unwrap();
    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1]["error"]["code"], -32700);
}

// ---------- session entry ----------

#[test]
fn session_entry_is_opt_in_and_keyless() {
    let mut f = AnuFile::default();
    f.add(ident("work", "acme")).unwrap();
    assert!(session_anu(&f, "work", "/bin/neil", "/c/anu.toml").is_none());
    f.settings_mut("work").mcp = true;
    let s = session_anu(&f, "work", "/bin/neil", "/c/anu.toml").unwrap();
    assert_eq!(
        s.args,
        [
            "anu",
            "mcp",
            "--file",
            "/c/anu.toml",
            "--profile",
            "work",
            "--identity",
            "acme"
        ]
    );
    assert!(s.allow.iter().all(|a| !a.contains("publish")));
    assert!(s.note.contains("untrusted"));
    assert!(session_anu(&f, "personal", "/bin/neil", "/c/anu.toml").is_none());
}

#[test]
fn compose_box_parses_meta_lines() {
    let d = Draft::from_compose(
        "work",
        "acme",
        "Neil 1.2 released\nkind: release\nurl: https://a.dev/r\nversion: 1.2.0\nFaster: really.\nproducts: crate:neil\n",
        &["rust".into()],
    );
    assert_eq!(d.kind, Some(Kind::Release));
    assert_eq!(d.url.as_deref(), Some("https://a.dev/r"));
    assert_eq!(d.fields.get("version").map(String::as_str), Some("1.2.0"));
    assert_eq!(d.headline, "Neil 1.2 released");
    assert_eq!(d.summary, "Faster: really.", "unknown keys stay text");
    assert_eq!(d.topics, vec!["rust".to_string()], "default topics");
    assert_eq!(d.products, vec!["crate:neil".to_string()]);
    assert!(d.prepare(&Redactor::default()).is_ok());
    let d = Draft::from_compose("w", "a", "hi\ntopics: x, y", &["rust".into()]);
    assert_eq!(d.kind, Some(Kind::Other));
    assert_eq!(d.topics, vec!["x".to_string(), "y".to_string()]);
}
