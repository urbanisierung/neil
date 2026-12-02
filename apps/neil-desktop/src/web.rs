//! Loopback-only web surface. Everything leaves through `Gate`.
use crate::wire::Wire;
use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::{Method, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use neil_board::{BoardFilter, Surface, Verb};
use neil_core::SessionId;
use neil_runner::{Answer, PtyGuard};
use neil_ui::{light_glyph, render::esc};
use serde_json::Value;
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::{Duration, Instant},
};

/// Only constructor binds 127.0.0.1; there is no way to pick another address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopbackAddr(SocketAddr);

impl LoopbackAddr {
    pub fn new(port: u16) -> Self {
        Self(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
    }
    pub fn get(&self) -> SocketAddr {
        self.0
    }
}

type S = Arc<Wire>;

fn board_json(w: &Wire) -> Value {
    let v = w.views();
    w.gate
        .redact(Surface::Web, &w.board(&v, BoardFilter::default()))
}

async fn api_board(State(w): State<S>) -> impl IntoResponse {
    if !w.gate.allow(Surface::Web, Verb::View) {
        return (StatusCode::FORBIDDEN, Json(Value::Null));
    }
    (StatusCode::OK, Json(board_json(&w)))
}

fn collect<'a>(n: &'a Value, out: &mut Vec<&'a Value>) {
    out.push(n);
    n["children"]
        .as_array()
        .into_iter()
        .flatten()
        .for_each(|c| collect(c, out));
}

async fn view(State(w): State<S>, Path(id): Path<String>) -> impl IntoResponse {
    if !w.gate.allow(Surface::Web, Verb::View) {
        return (StatusCode::FORBIDDEN, Html(String::new()));
    }
    let Some(v) = w.cfg.web.view.iter().find(|v| v.id == id) else {
        return (StatusCode::NOT_FOUND, Html(String::new()));
    };
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let facts: Vec<_> =
        w.db.list_sessions(Default::default())
            .unwrap_or_default()
            .iter()
            .map(|r| w.facts(r, now))
            .collect();
    let ids: Vec<String> = w
        .rules
        .queue(&v.queue, &facts)
        .unwrap_or_default()
        .iter()
        .map(|i| i.to_string())
        .collect();
    // Fail closed: membership needs the (allowlisted) `id` field; fields shown are whatever survived redaction.
    let j = board_json(&w);
    let mut nodes = vec![];
    j["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|g| g["roots"].as_array().into_iter().flatten())
        .for_each(|r| collect(r, &mut nodes));
    let mut h = format!("<h1>{}</h1><ul class=\"fleet\">", esc(&v.title));
    for n in nodes
        .iter()
        .filter(|n| n["id"].as_str().is_some_and(|i| ids.iter().any(|x| x == i)))
    {
        let l: neil_core::Light =
            serde_json::from_value(n["light"].clone()).unwrap_or(neil_core::Light::Unknown);
        let glyph = if n.get("light").is_some() {
            light_glyph(l)
        } else {
            ""
        };
        h.push_str(&format!(
            "<li>{} {}</li>",
            glyph,
            esc(n["title"].as_str().unwrap_or(""))
        ));
    }
    h.push_str("</ul>");
    (StatusCode::OK, Html(h))
}

/// Wire form of a `PtyGuard`: what the page saw when it rendered the decision.
/// The POST must echo it back unchanged; the server never issues one at request time.
#[derive(serde::Serialize, serde::Deserialize)]
struct GuardWire {
    session_id: String,
    pid: u32,
    state: String,
    generation: u64,
    /// hex sha256 of the decision screen
    fingerprint: String,
    /// unix seconds when issued
    issued: i64,
}

fn unix_now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

impl GuardWire {
    fn from_guard(g: &PtyGuard) -> Option<Self> {
        let fp = g.fingerprint?;
        Some(Self {
            session_id: g.session_id.to_string(),
            pid: g.pid,
            state: g.state.clone(),
            generation: g.generation,
            fingerprint: fp.iter().map(|b| format!("{b:02x}")).collect(),
            issued: unix_now(),
        })
    }

    fn into_guard(self) -> Option<PtyGuard> {
        let f = self.fingerprint.as_bytes();
        if f.len() != 64 {
            return None;
        }
        let mut fp = [0u8; 32];
        for (i, c) in f.chunks(2).enumerate() {
            fp[i] = u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()?;
        }
        let age = u64::try_from(unix_now().checked_sub(self.issued)?).ok()?;
        Some(PtyGuard {
            session_id: self.session_id.parse().ok()?,
            pid: self.pid,
            state: self.state,
            generation: self.generation,
            fingerprint: Some(fp),
            // Future or unrepresentable timestamps ⇒ rejected; old ones expire in check_guard.
            issued_at: Instant::now().checked_sub(Duration::from_secs(age))?,
        })
    }
}

/// Guard for the decision currently on screen; 404 unless the session is live and waiting.
async fn api_guard(State(w): State<S>, Path(id): Path<String>) -> impl IntoResponse {
    if !w.gate.allow(Surface::Web, Verb::Answer) {
        return (StatusCode::FORBIDDEN, Json(Value::Null));
    }
    let Ok(id) = id.parse::<SessionId>() else {
        return (StatusCode::BAD_REQUEST, Json(Value::Null));
    };
    match w
        .orchestrator
        .issue_guard(&id)
        .as_ref()
        .and_then(GuardWire::from_guard)
    {
        Some(g) => (
            StatusCode::OK,
            Json(serde_json::to_value(g).unwrap_or_default()),
        ),
        None => (StatusCode::NOT_FOUND, Json(Value::Null)),
    }
}

#[derive(serde::Deserialize)]
struct AnswerReq {
    id: String,
    answer: String,
    guard: Option<GuardWire>,
}

async fn api_answer(State(w): State<S>, Json(r): Json<AnswerReq>) -> StatusCode {
    if !w.gate.allow(Surface::Web, Verb::Answer) {
        return StatusCode::FORBIDDEN;
    }
    let Some(gw) = r.guard else {
        return StatusCode::PRECONDITION_REQUIRED;
    };
    let a = match r.answer.as_str() {
        "yes" => Answer::Yes,
        "no" => Answer::No,
        "enter" => Answer::Enter,
        _ => return StatusCode::BAD_REQUEST,
    };
    let Ok(id) = r.id.parse::<SessionId>() else {
        return StatusCode::BAD_REQUEST;
    };
    let Some(g) = gw.into_guard() else {
        return StatusCode::BAD_REQUEST;
    };
    if g.session_id != id {
        return StatusCode::BAD_REQUEST;
    }
    match w.orchestrator.answer(g, a, Surface::Web).await {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::CONFLICT,
    }
}

fn port(w: &Wire) -> u16 {
    w.cfg.surface.web.port.unwrap_or(7341)
}

/// DNS-rebinding / CSRF hardening: Host must name our loopback listener;
/// a POST carrying an Origin must be same-origin.
async fn same_origin(State(w): State<S>, req: Request, next: Next) -> Response {
    let p = port(&w);
    let ok_host = |h: &str| h == format!("127.0.0.1:{p}") || h == format!("localhost:{p}");
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok());
    if !host.is_some_and(ok_host) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if req.method() == Method::POST
        && let Some(o) = req.headers().get(header::ORIGIN)
    {
        let ok = o
            .to_str()
            .ok()
            .and_then(|o| o.strip_prefix("http://"))
            .is_some_and(ok_host);
        if !ok {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    next.run(req).await
}

pub fn router(w: Arc<Wire>) -> Router {
    Router::new()
        .route("/api/board", get(api_board))
        .route("/view/{id}", get(view))
        .route("/api/guard/{id}", get(api_guard))
        .route("/api/answer", post(api_answer))
        .layer(middleware::from_fn_with_state(w.clone(), same_origin))
        .with_state(w)
}

/// Starts only when `[surface.web].enabled`.
pub async fn serve(
    w: Arc<Wire>,
    shutdown: tokio_util::sync::CancellationToken,
) -> anyhow::Result<()> {
    if !w.cfg.surface.web.enabled {
        return Ok(());
    }
    let addr = LoopbackAddr::new(w.cfg.surface.web.port.unwrap_or(7341));
    let l = tokio::net::TcpListener::bind(addr.get()).await?;
    tracing::info!("web surface on http://{}", addr.get());
    axum::serve(l, router(w))
        .with_graceful_shutdown(async move { shutdown.cancelled().await })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use neil_core::Light;
    use neil_storage::{SessionRow, SessionStatus};
    use tower::ServiceExt;

    #[test]
    fn loopback_only() {
        assert!(LoopbackAddr::new(1234).get().ip().is_loopback());
        assert_eq!(LoopbackAddr::new(7341).get().to_string(), "127.0.0.1:7341");
    }

    fn wire(verbs: &str) -> (Arc<Wire>, std::path::PathBuf) {
        let d = std::env::temp_dir().join(format!("neil-web-{}", SessionId::new()));
        let cfg = include_str!("../../../examples/neil.toml")
            .replace("~/.local/share/neil", d.to_str().unwrap())
            .replace(
                "[surface.web]\nenabled = false\nport = 7341\nfields = [\"title\", \"light\", \"state\", \"repo\"]",
                "[surface.web]\nenabled = true\nport = 7341\nfields = [\"id\", \"title\"]",
            )
            .replace("verbs = []\n\n[surface.remote]", &format!("verbs = {verbs}\n\n[surface.remote]"));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("neil.toml");
        std::fs::write(&p, cfg).unwrap();
        (Arc::new(crate::wire::build_wire(&[p], None).unwrap()), d)
    }

    async fn call(w: &Arc<Wire>, r: Request<Body>) -> StatusCode {
        router(w.clone()).oneshot(r).await.unwrap().status()
    }

    #[tokio::test]
    async fn rejects_foreign_host_and_origin() {
        let (w, d) = wire(r#"["view", "answer"]"#);
        let get = |h: Option<&str>| {
            let mut b = Request::get("/api/board");
            if let Some(h) = h {
                b = b.header("host", h);
            }
            b.body(Body::empty()).unwrap()
        };
        assert_eq!(call(&w, get(None)).await, StatusCode::FORBIDDEN);
        assert_eq!(
            call(&w, get(Some("evil.example:7341"))).await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call(&w, get(Some("127.0.0.1:9999"))).await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(call(&w, get(Some("127.0.0.1:7341"))).await, StatusCode::OK);
        assert_eq!(call(&w, get(Some("localhost:7341"))).await, StatusCode::OK);
        let post = |o: &str| {
            Request::post("/api/answer")
                .header("host", "localhost:7341")
                .header("origin", o)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"id":"x","answer":"yes"}"#))
                .unwrap()
        };
        assert_eq!(
            call(&w, post("http://evil.example")).await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(call(&w, post("null")).await, StatusCode::FORBIDDEN);
        // matching origin passes the origin check (then fails on the missing guard)
        assert_ne!(
            call(&w, post("http://localhost:7341")).await,
            StatusCode::FORBIDDEN
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn answer_requires_echoed_guard() {
        let (w, d) = wire(r#"["view", "answer"]"#);
        let id = SessionId::new();
        let post = |body: String| {
            Request::post("/api/answer")
                .header("host", "127.0.0.1:7341")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap()
        };
        // missing guard ⇒ rejected before touching the session
        let st = call(&w, post(format!(r#"{{"id":"{id}","answer":"yes"}}"#))).await;
        assert!(st.is_client_error() && st != StatusCode::NOT_FOUND, "{st}");
        // guard for a different session ⇒ bad request
        let other = SessionId::new();
        let g = format!(
            r#"{{"session_id":"{other}","pid":1,"state":"needs_me","generation":1,"fingerprint":"{}","issued":0}}"#,
            "00".repeat(32)
        );
        let st = call(
            &w,
            post(format!(r#"{{"id":"{id}","answer":"yes","guard":{g}}}"#)),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        // well-formed but stale guard (session not live) ⇒ conflict, never a fresh guard
        let g = g.replace(&other.to_string(), &id.to_string());
        let st = call(
            &w,
            post(format!(r#"{{"id":"{id}","answer":"yes","guard":{g}}}"#)),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        // guard endpoint: unknown session ⇒ 404
        let r = Request::get(format!("/api/guard/{id}"))
            .header("host", "127.0.0.1:7341")
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&w, r).await, StatusCode::NOT_FOUND);
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn board_omits_non_allowlisted_fields() {
        let d = std::env::temp_dir().join(format!("neil-web-{}", SessionId::new()));
        let cfg = include_str!("../../../examples/neil.toml")
            .replace("~/.local/share/neil", d.to_str().unwrap())
            .replace(
                "[surface.web]\nenabled = false\nport = 7341\nfields = [\"title\", \"light\", \"state\", \"repo\"]",
                "[surface.web]\nenabled = true\nport = 7341\nfields = [\"id\", \"title\"]",
            )
            .replace("verbs = []\n\n[surface.remote]", "verbs = [\"view\"]\n\n[surface.remote]");
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("neil.toml");
        std::fs::write(&p, cfg).unwrap();
        let w = Arc::new(crate::wire::build_wire(&[p], None).unwrap());
        w.db.insert_session(&SessionRow {
            id: SessionId::new(),
            parent_id: None,
            env_id: "default".into(),
            repo: Some("acme/api".into()),
            title: "secret-title".into(),
            status: SessionStatus::Running,
            state: "needs_me".into(),
            light: Light::Red,
            pid: None,
            cloud_session_id: None,
            prompt_sha: "x".into(),
            created_at: 1,
            updated_at: 1,
            archived_at: None,
            profile: "default".into(),
        })
        .unwrap();
        let r = router(w.clone())
            .oneshot(
                Request::get("/api/board")
                    .header("host", "127.0.0.1:7341")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        let b = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        let s = String::from_utf8(b.to_vec()).unwrap();
        assert!(s.contains("secret-title"), "{s}");
        for banned in ["\"light\"", "\"state\"", "\"red\"", "acme/api"] {
            assert!(!s.contains(banned), "{banned} leaked: {s}");
        }
        // answer verb not granted → 403
        let r = router(w)
            .oneshot(
                Request::post("/api/answer")
                    .header("host", "127.0.0.1:7341")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"id":"x","answer":"yes"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::FORBIDDEN);
        let _ = std::fs::remove_dir_all(d);
    }
}
