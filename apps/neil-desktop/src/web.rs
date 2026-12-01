//! Loopback-only web surface. Everything leaves through `Gate`.
use crate::wire::Wire;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{Html, IntoResponse},
    routing::{get, post},
};
use neil_board::{BoardFilter, Surface, Verb};
use neil_core::SessionId;
use neil_runner::Answer;
use neil_ui::{light_glyph, render::esc};
use serde_json::Value;
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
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

#[derive(serde::Deserialize)]
struct AnswerReq {
    id: String,
    answer: String,
}

async fn api_answer(State(w): State<S>, Json(r): Json<AnswerReq>) -> StatusCode {
    if !w.gate.allow(Surface::Web, Verb::Answer) {
        return StatusCode::FORBIDDEN;
    }
    let a = match r.answer.as_str() {
        "yes" => Answer::Yes,
        "no" => Answer::No,
        "enter" => Answer::Enter,
        _ => return StatusCode::BAD_REQUEST,
    };
    let Ok(id) = r.id.parse::<SessionId>() else {
        return StatusCode::BAD_REQUEST;
    };
    let Some(g) = w.orchestrator.issue_guard(&id) else {
        return StatusCode::NOT_FOUND;
    };
    match w.orchestrator.answer(g, a, Surface::Web).await {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::CONFLICT,
    }
}

pub fn router(w: Arc<Wire>) -> Router {
    Router::new()
        .route("/api/board", get(api_board))
        .route("/view/{id}", get(view))
        .route("/api/answer", post(api_answer))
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
        let w = Arc::new(crate::wire::build_wire(&[p]).unwrap());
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
        })
        .unwrap();
        let r = router(w.clone())
            .oneshot(Request::get("/api/board").body(Body::empty()).unwrap())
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
