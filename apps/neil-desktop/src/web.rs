//! Loopback-only web surface. Everything leaves through `Gate`.
//!
//! Every request needs the per-launch token (fail closed): the launch URL
//! `/auth/<code>` carries a single-use exchange code (not the token) and sets a separate
//! random session value as an `HttpOnly; SameSite=Strict` cookie, then redirects to `/`;
//! scripts send the token as `X-Neil-Token`. Guards for answers are kept server-side and
//! handed out as single-use nonces.
use crate::wire::Wire;
use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use neil_board::{BoardFilter, Surface, Verb};
use neil_core::{
    SessionId,
    config::{Config, Source},
    onboard::{
        Claude, Probe, State as SetupState, StepState, SystemProbe,
        detect::detect_claude,
        state::{ALL_STEPS, step_name, step_required},
    },
};
use neil_runner::{Answer, PtyGuard};
use neil_ui::render::{esc, light_class};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::IsTerminal,
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex},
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

/// How long an issued guard nonce stays usable (matches the PTY guard's own max age).
const GUARD_TTL: Duration = Duration::from_secs(30);
/// Outstanding guard nonces kept at most; the oldest is dropped beyond this.
const MAX_GUARDS: usize = 64;
/// Unspent exchange codes kept at most (one per `launch_url()` call).
const MAX_CODES: usize = 8;
const TOKEN_HEADER: &str = "x-neil-token";

/// `n` bytes from the OS RNG as lowercase hex.
pub(crate) fn random_hex(n: usize) -> anyhow::Result<String> {
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).map_err(|e| anyhow::anyhow!("OS random source: {e}"))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Constant-time equality (length is not secret: tokens and nonces have a fixed length).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Guards issued to the page, keyed by a random nonce. Single use, expire after
/// [`GUARD_TTL`]; the client never supplies any guard field itself.
#[derive(Default)]
struct Guards(Mutex<HashMap<String, PtyGuard>>);

impl Guards {
    fn issue(&self, g: PtyGuard) -> anyhow::Result<String> {
        let nonce = random_hex(16)?;
        let mut m = self.0.lock().unwrap_or_else(|p| p.into_inner());
        m.retain(|_, g| g.issued_at.elapsed() <= GUARD_TTL);
        while m.len() >= MAX_GUARDS {
            let Some(oldest) = m
                .iter()
                .min_by_key(|(_, g)| g.issued_at)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            m.remove(&oldest);
        }
        m.insert(nonce.clone(), g);
        Ok(nonce)
    }

    /// Removes the nonce whatever happens next (a replay never finds it again).
    fn take(&self, nonce: &str) -> Option<PtyGuard> {
        let mut m = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let key = m
            .keys()
            .find(|k| ct_eq(k.as_bytes(), nonce.as_bytes()))
            .cloned()?;
        m.remove(&key)
            .filter(|g| g.issued_at.elapsed() <= GUARD_TTL)
    }
}

/// Server state: the wiring, this launch's token and the outstanding guard nonces.
pub struct Web {
    w: Arc<Wire>,
    token: String,
    /// Cookie value: never the API token, so a cookie leaked to another loopback port
    /// cannot be replayed as `X-Neil-Token`.
    session: String,
    /// Outstanding single-use exchange codes (`/auth/<code>`). No time limit: the URL is
    /// shown once at start and the user may open it much later.
    codes: Mutex<Vec<String>>,
    guards: Guards,
    /// Where the config came from; derived from the config when the app does not say.
    source: Source,
    /// Finds Claude; replaceable so tests need no real binary.
    claude_probe: fn(&str) -> bool,
    /// Last Claude lookup, reused for a few seconds.
    claude_cache: Mutex<Option<(Instant, bool)>>,
    /// The port actually bound (0 until `serve` has bound): with `port = 0` or a fallback it
    /// differs from the configured one.
    bound: std::sync::atomic::AtomicU16,
    /// In-flight request permits (SA-13): beyond this a request gets 503, not a queue.
    permits: Arc<tokio::sync::Semaphore>,
    /// Longest a request may run before it is answered 408.
    timeout: Duration,
}

/// Concurrent requests served at once (loopback, one user: generous but bounded).
const MAX_INFLIGHT: usize = 64;
/// Longest a handler may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Largest request body (the only body is a small JSON answer).
const MAX_BODY: usize = 64 * 1024;

/// How long a Claude lookup is reused (the setup status is polled, probing is a subprocess).
const CLAUDE_TTL: Duration = Duration::from_secs(5);

fn probe_claude(bin: &str) -> bool {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let home = home.unwrap_or_default();
    let l = neil_core::onboard::Limits::default();
    matches!(
        detect_claude(&SystemProbe as &dyn Probe, bin, &home, &l),
        Claude::Found { .. }
    )
}

impl Web {
    /// Fresh 256-bit token from the OS RNG; fails (server not started) if there is none.
    pub fn new(w: Arc<Wire>) -> anyhow::Result<Arc<Self>> {
        let source = if *w.cfg == Config::default() {
            Source::Defaults
        } else {
            Source::Files
        };
        let token = random_hex(32)?;
        // The token never belongs in a log or reply; the launch URL is printed directly.
        neil_runner::register_secret(&token);
        let session = random_hex(32)?;
        neil_runner::register_secret(&session);
        Ok(Arc::new(Self {
            w,
            token,
            session,
            codes: Mutex::new(Vec::new()),
            guards: Guards::default(),
            source,
            claude_probe: probe_claude,
            claude_cache: Mutex::new(None),
            bound: std::sync::atomic::AtomicU16::new(0),
            permits: Arc::new(tokio::sync::Semaphore::new(MAX_INFLIGHT)),
            timeout: REQUEST_TIMEOUT,
        }))
    }
    /// Claude found on this machine (cached, probed off the async threads).
    async fn claude_found(self: &Arc<Self>) -> bool {
        let cached = {
            let c = self.claude_cache.lock().unwrap_or_else(|p| p.into_inner());
            c.filter(|(t, _)| t.elapsed() < CLAUDE_TTL).map(|(_, f)| f)
        };
        if let Some(f) = cached {
            return f;
        }
        let (probe, bin) = (self.claude_probe, self.w.cfg.global.claude_bin.clone());
        let f = tokio::task::spawn_blocking(neil_core::task::blocking(move || probe(&bin)))
            .await
            .unwrap_or(false);
        *self.claude_cache.lock().unwrap_or_else(|p| p.into_inner()) = Some((Instant::now(), f));
        f
    }
    /// `(step name, state)` per step plus whether Claude was found. Read-only.
    async fn setup_status(self: &Arc<Self>) -> (Vec<(&'static str, StepState)>, bool) {
        let found = self.claude_found().await;
        let st = SetupState::load(&crate::wire::data_dir(&self.w.cfg));
        let steps = ALL_STEPS
            .iter()
            .map(|s| {
                let state = if step_required(*s) {
                    if found {
                        StepState::Done
                    } else {
                        StepState::Open
                    }
                } else {
                    st.step(*s)
                };
                (step_name(*s), state)
            })
            .collect();
        (steps, found)
    }
    fn port(&self) -> u16 {
        match self.bound.load(std::sync::atomic::Ordering::Relaxed) {
            0 => port(&self.w),
            p => p,
        }
    }
    fn cookie_name(&self) -> String {
        // Per port: cookies are not isolated by port, two instances must not clash.
        format!("neil_token_{}", self.port())
    }
    /// A URL carrying a fresh single-use exchange code; shown on a terminal only, never
    /// logged. Falls back to the bare address if there is no random source.
    pub fn launch_url(&self) -> String {
        let Ok(code) = random_hex(32) else {
            return format!("http://127.0.0.1:{}", self.port());
        };
        neil_runner::register_secret(&code);
        let mut c = self.codes.lock().unwrap_or_else(|p| p.into_inner());
        if c.len() >= MAX_CODES {
            c.remove(0);
        }
        c.push(code.clone());
        format!("http://127.0.0.1:{}/auth/{code}", self.port())
    }
    /// Spends `code` (constant-time compare); false when unknown or already used.
    fn take_code(&self, code: &str) -> bool {
        let mut c = self.codes.lock().unwrap_or_else(|p| p.into_inner());
        match c.iter().position(|k| ct_eq(k.as_bytes(), code.as_bytes())) {
            Some(i) => {
                c.remove(i);
                true
            }
            None => false,
        }
    }
    fn authorized(&self, h: &HeaderMap) -> bool {
        let t = self.token.as_bytes();
        if h.get_all(TOKEN_HEADER)
            .iter()
            .any(|v| ct_eq(v.as_bytes(), t))
        {
            return true;
        }
        let name = self.cookie_name();
        h.get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .filter_map(|c| c.trim().split_once('='))
            .any(|(k, v)| k == name && ct_eq(v.as_bytes(), self.session.as_bytes()))
    }
}

type S = Arc<Web>;

/// Pattern redactor for everything the web surface sends: titles and PR text can carry a
/// pasted token. Keys are left alone (`tokens` is a context count, not a secret).
static REDACT: std::sync::LazyLock<neil_runner::Redactor> =
    std::sync::LazyLock::new(neil_runner::Redactor::default);

/// Masks secret-shaped text in every string of `v` (values only, keys kept).
fn scrub(mut v: Value) -> Value {
    fn walk(v: &mut Value) {
        match v {
            Value::String(s) => *s = REDACT.redact(s),
            Value::Array(a) => a.iter_mut().for_each(walk),
            Value::Object(m) => m.values_mut().for_each(walk),
            _ => {}
        }
    }
    walk(&mut v);
    v
}

fn board_json(w: &Wire) -> Value {
    let v = w.views();
    scrub(
        w.gate
            .redact(Surface::Web, &w.board(&v, BoardFilter::default())),
    )
}

async fn api_board(State(s): State<S>) -> impl IntoResponse {
    if !s.w.gate.allow(Surface::Web, Verb::View) {
        return (StatusCode::FORBIDDEN, Json(Value::Null));
    }
    (StatusCode::OK, Json(board_json(&s.w)))
}

fn collect<'a>(n: &'a Value, out: &mut Vec<&'a Value>) {
    out.push(n);
    n["children"]
        .as_array()
        .into_iter()
        .flatten()
        .for_each(|c| collect(c, out));
}

/// Stylesheet for the HTML pages: same-origin, behind the token like every route, and the
/// only thing the CSP's `style-src 'self'` admits (no inline style, no script, no fonts).
const WEB_CSS: &str = include_str!("../assets/web.css");
const CSS_PATH: &str = "/assets/web.css";

async fn css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], WEB_CSS)
}

/// A whole HTML document: viewport meta, the stylesheet and a top bar (`back` links home).
fn page(title: &str, back: bool, body: &str) -> String {
    let nav = if back {
        "<a class=\"back\" href=\"/\">All views</a>"
    } else {
        ""
    };
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <meta name=\"color-scheme\" content=\"light dark\">\
         <title>{t} · Neil</title><link rel=\"stylesheet\" href=\"{CSS_PATH}\"></head>\
         <body><header class=\"topbar\"><a class=\"brand\" href=\"/\">Neil</a>{nav}</header>\
         <main>{body}</main></body></html>",
        t = esc(title)
    )
}

/// Light semantics as words (docs/UX.md), so the dot is never the only signal.
fn light_word(l: neil_core::Light) -> &'static str {
    use neil_core::Light::*;
    match l {
        Red => "needs you",
        Blue => "review",
        Yellow => "stalled",
        Green => "working",
        Pending => "queued",
        Grey => "done",
        Unknown => "lost contact",
    }
}

fn state_word(s: StepState) -> &'static str {
    match s {
        StepState::Open => "open",
        StepState::Done => "done",
        StepState::Skipped => "skipped",
    }
}

/// `GET /api/setup`: step states, whether Claude was found and where the config came from.
/// Nothing else: no paths, no config values. Read-only (D7).
async fn api_setup(State(s): State<S>) -> impl IntoResponse {
    if !s.w.gate.allow(Surface::Web, Verb::View) {
        return (StatusCode::FORBIDDEN, Json(Value::Null));
    }
    let (steps, found) = s.setup_status().await;
    let steps: Vec<Value> = steps
        .iter()
        .map(|(id, st)| json!({"id": id, "state": state_word(*st)}))
        .collect();
    (
        StatusCode::OK,
        Json(json!({
            "steps": steps,
            "claude": if found { "found" } else { "missing" },
            "source": if s.source == Source::Defaults { "defaults" } else { "files" },
        })),
    )
}

/// Status card for an empty fleet while setup is open: step words and the commands to run.
fn setup_card(steps: &[(&'static str, StepState)], found: bool) -> String {
    let mut h = String::from("<h2>Setup</h2>");
    if !found {
        h.push_str("<p class=\"empty\">Claude Code was not found. Install it, then run <code>neil doctor</code>.</p>");
    }
    h.push_str("<ul class=\"cards\">");
    for (id, st) in steps {
        h.push_str(&format!(
            "<li class=\"card\"><span class=\"card-title\">{}</span><span class=\"where\">{}</span></li>",
            esc(id),
            state_word(*st)
        ));
    }
    h.push_str(
        "</ul><p class=\"foot\">Change settings in a terminal: <code>neil init</code> \
         · check with <code>neil doctor</code>. This page never changes them.</p>",
    );
    h
}

/// Index of the configured views (links only, no script).
async fn index(State(s): State<S>) -> impl IntoResponse {
    if !s.w.gate.allow(Surface::Web, Verb::View) {
        return (StatusCode::FORBIDDEN, Html(String::new()));
    }
    let mut card = String::new();
    if s.w.views().is_empty() {
        let (steps, found) = s.setup_status().await;
        let open = !found || steps.iter().any(|(_, st)| *st == StepState::Open);
        if open {
            card = setup_card(&steps, found);
        }
    }
    let mut h = String::from("<h1>Views</h1><ul class=\"cards\">");
    for v in &s.w.cfg.web.view {
        h.push_str(&format!(
            "<li><a class=\"card\" href=\"/view/{}\"><span class=\"card-title\">{}</span>\
             <span class=\"chev\" aria-hidden=\"true\"></span></a></li>",
            esc(&v.id),
            esc(&REDACT.redact(&v.title))
        ));
    }
    h.push_str("</ul>");
    h.push_str(&card);
    h.push_str("<p class=\"foot\"><a href=\"/api/board\">Board as JSON</a></p>");
    (StatusCode::OK, Html(page("Views", false, &h)))
}

async fn view(State(s): State<S>, Path(id): Path<String>) -> impl IntoResponse {
    let w = &s.w;
    if !w.gate.allow(Surface::Web, Verb::View) {
        return (StatusCode::FORBIDDEN, Html(String::new()));
    }
    let Some(v) = w.cfg.web.view.iter().find(|v| v.id == id) else {
        return (StatusCode::NOT_FOUND, Html(String::new()));
    };
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let scope = w.orchestrator.scope();
    let facts: Vec<_> =
        w.db.list_sessions(Default::default())
            .unwrap_or_default()
            .iter()
            .filter(|r| scope.visible_at(&r.profile, &r.location, r.repo.as_deref()))
            .map(|r| w.facts(r, now))
            .collect();
    let ids: Vec<String> = w
        .orchestrator
        .rules()
        .queue(&v.queue, &facts)
        .unwrap_or_default()
        .iter()
        .map(|i| i.to_string())
        .collect();
    // Fail closed: membership needs the (allowlisted) `id` field; fields shown are whatever survived redaction.
    let j = board_json(w);
    let mut nodes = vec![];
    j["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|g| g["roots"].as_array().into_iter().flatten())
        .for_each(|r| collect(r, &mut nodes));
    // `local` / `cloud` badges only for a mixed fleet, and only if the surface allows the field.
    let badge = nodes.iter().any(|n| n["location"] == "local");
    let shown: Vec<_> = nodes
        .iter()
        .filter(|n| n["id"].as_str().is_some_and(|i| ids.iter().any(|x| x == i)))
        .collect();
    let mut rows = String::new();
    for n in &shown {
        let place = n["location"]
            .as_str()
            .filter(|_| badge)
            .map(|l| format!("<span class=\"where\">{}</span>", esc(l)))
            .unwrap_or_default();
        // The light only if the surface allows the field; shape + colour + word.
        let (dot, tag) = match n.get("light") {
            Some(v) => {
                let l: neil_core::Light =
                    serde_json::from_value(v.clone()).unwrap_or(neil_core::Light::Unknown);
                let dot = format!(
                    "<span class=\"dot dot-{}\" role=\"img\" aria-label=\"{}\"></span>",
                    light_class(l),
                    light_word(l)
                );
                let tag = if l == neil_core::Light::Red {
                    "<span class=\"tag tag-red\">needs you</span>"
                } else {
                    ""
                };
                (dot, tag)
            }
            None => (String::new(), ""),
        };
        let sub: Vec<String> = ["state", "repo"]
            .iter()
            .filter_map(|k| n[*k].as_str())
            .filter(|t| !t.is_empty())
            .map(|t| esc(&t.replace('_', " ")))
            .collect();
        let sub = if sub.is_empty() {
            String::new()
        } else {
            format!("<span class=\"row-sub\">{}</span>", sub.join(" · "))
        };
        rows.push_str(&format!(
            "<li class=\"row\">{dot}<span class=\"row-text\"><span class=\"row-title\">{}</span>\
             {sub}</span>{tag}{place}</li>",
            esc(n["title"].as_str().unwrap_or(""))
        ));
    }
    let n = shown.len();
    let mut h = format!(
        "<h1>{} <span class=\"count\">{n}</span></h1>",
        esc(&REDACT.redact(&v.title))
    );
    if n == 0 {
        h.push_str("<p class=\"empty\">Nothing here right now.</p>");
    } else {
        h.push_str(&format!("<ul class=\"fleet\">{rows}</ul>"));
    }
    (
        StatusCode::OK,
        Html(page(&REDACT.redact(&v.title), true, &h)),
    )
}

/// Guard for the decision currently on screen, as a single-use nonce valid for
/// [`GUARD_TTL`]; 404 unless the session is live and waiting on a decision.
/// `GET /api/session/{id}/info`: the GUI's session info panel (`Shift+S`) as JSON.
/// Read-only. Unknown fields are `null` with a `why`. Title, repository, branch and pull
/// request only when `[surface.web].fields` lists `title` / `repo`; never a local path.
async fn api_session_info(State(s): State<S>, Path(id): Path<String>) -> impl IntoResponse {
    if !s.w.gate.allow(Surface::Web, Verb::View) {
        return (StatusCode::FORBIDDEN, Json(Value::Null));
    }
    let Ok(id) = id.parse::<SessionId>() else {
        return (StatusCode::BAD_REQUEST, Json(Value::Null));
    };
    let Some(v) = s.w.views().into_iter().find(|v| v.facts.id == id) else {
        return (StatusCode::NOT_FOUND, Json(Value::Null));
    };
    let d = s.w.detail(&id);
    // A `/context` report on the live screen right now.
    let seen =
        s.w.orchestrator
            .screen_text(&id)
            .and_then(|t| neil_vt::context::parse_context_usage(&t))
            .map(|c| (c, d.now));
    let fields = &s.w.cfg.surface.web.fields;
    let allow = |f: &str| fields.iter().any(|x| x == f);
    (
        StatusCode::OK,
        Json(scrub(info_json(
            &neil_ui::info::session_info(&v, &d, seen.as_ref()),
            allow("title"),
            allow("repo"),
        ))),
    )
}

fn info_json(i: &neil_ui::info::SessionInfo, title: bool, repo: bool) -> Value {
    let field = |f: &neil_ui::info::InfoField| {
        let hidden = !repo && matches!(f.label, "Repository" | "Branch");
        json!({
            "label": f.label,
            "value": if hidden { None } else { f.value.clone() },
            "why": if hidden { "not shared with this surface" } else { f.why },
        })
    };
    let c = &i.context;
    json!({
        "title": title.then(|| i.title.clone()),
        "environment": i.environment.iter().map(field).collect::<Vec<_>>(),
        "context": {
            "pct_used": c.pct_used,
            "is_estimate": c.is_estimate,
            "totals": c.totals,
            "model": c.model,
            "source": c.source,
            "rows": c.rows.iter().map(|r| json!({"label": r.label, "tokens": r.tokens, "pct": r.pct})).collect::<Vec<_>>(),
            "mcp_tools": c.mcp_tools,
            "memory_files": c.memory_files.len(),
        },
        "connectors": field(&i.connectors),
        "pr": i.pr.as_ref().filter(|_| repo).map(|p| json!({
            "repo": p.repo, "number": p.number, "title": p.title,
            "additions": p.additions, "deletions": p.deletions, "ci": p.ci, "more": p.more,
        })),
    })
}

async fn api_guard(State(s): State<S>, Path(id): Path<String>) -> impl IntoResponse {
    if !s.w.gate.allow(Surface::Web, Verb::Answer) {
        return (StatusCode::FORBIDDEN, Json(Value::Null));
    }
    let Ok(id) = id.parse::<SessionId>() else {
        return (StatusCode::BAD_REQUEST, Json(Value::Null));
    };
    let Some(g) =
        s.w.orchestrator
            .issue_guard(&id)
            .filter(|g| g.fingerprint.is_some())
    else {
        return (StatusCode::NOT_FOUND, Json(Value::Null));
    };
    let state = g.state.clone();
    match s.guards.issue(g) {
        Ok(nonce) => (
            StatusCode::OK,
            Json(json!({
                "guard": nonce,
                "session_id": id.to_string(),
                "state": state,
                "expires_in_secs": GUARD_TTL.as_secs(),
            })),
        ),
        Err(_) => (StatusCode::SERVICE_UNAVAILABLE, Json(Value::Null)),
    }
}

#[derive(serde::Deserialize)]
struct AnswerReq {
    id: String,
    answer: String,
    /// The nonce from `GET /api/guard/{id}`.
    guard: Option<String>,
}

async fn api_answer(State(s): State<S>, Json(r): Json<AnswerReq>) -> StatusCode {
    if !s.w.gate.allow(Surface::Web, Verb::Answer) {
        return StatusCode::FORBIDDEN;
    }
    let Some(nonce) = r.guard else {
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
    // Unknown, used or expired nonce ⇒ stale.
    let Some(g) = s.guards.take(&nonce) else {
        return StatusCode::CONFLICT;
    };
    if g.session_id != id {
        return StatusCode::BAD_REQUEST;
    }
    match s.w.orchestrator.answer(g, a, Surface::Web).await {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::CONFLICT,
    }
}

/// `GET /auth/<code>`: spends the exchange code, sets the session cookie and redirects to
/// the clean URL.
async fn auth(State(s): State<S>, Path(t): Path<String>) -> Response {
    if !s.take_code(&t) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let cookie = format!(
        "{}={}; HttpOnly; SameSite=Strict; Path=/",
        s.cookie_name(),
        s.session
    );
    let mut r = StatusCode::SEE_OTHER.into_response();
    let h = r.headers_mut();
    h.insert(header::LOCATION, HeaderValue::from_static("/"));
    if let Ok(v) = HeaderValue::from_str(&cookie) {
        h.insert(header::SET_COOKIE, v);
    }
    r
}

fn port(w: &Wire) -> u16 {
    w.cfg
        .surface
        .web
        .port
        .unwrap_or_else(neil_core::config::default_web_port)
}

/// `<data_dir>/web.port`: the port in use, so scripts and a second `neil` can find it.
pub fn port_file(data_dir: &std::path::Path) -> std::path::PathBuf {
    data_dir.join("web.port")
}

/// Bind the configured port; when that fails (B14) say why on stderr and take a free one,
/// so the page is never silently dead and another process is never in the way.
async fn bind(port: u16) -> anyhow::Result<tokio::net::TcpListener> {
    match tokio::net::TcpListener::bind(LoopbackAddr::new(port).get()).await {
        Ok(l) => Ok(l),
        Err(e) if port != 0 => {
            eprintln!("neil: web surface: port {port} is not available ({e}); using a free port");
            Ok(tokio::net::TcpListener::bind(LoopbackAddr::new(0).get()).await?)
        }
        Err(e) => Err(e.into()),
    }
}

fn harden(mut r: Response) -> Response {
    let h = r.headers_mut();
    for (k, v) in [
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    r
}

/// DNS-rebinding / CSRF hardening: Host must name our loopback listener;
/// a POST carrying an Origin must be same-origin. Then the token (except on `/auth/`,
/// which checks it itself). Every response gets no-store/nosniff/CSP headers.
async fn gatekeeper(State(s): State<S>, req: Request, next: Next) -> Response {
    let p = s.port();
    let ok_host = |h: &str| h == format!("127.0.0.1:{p}") || h == format!("localhost:{p}");
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok());
    if !host.is_some_and(ok_host) {
        return harden(StatusCode::FORBIDDEN.into_response());
    }
    // Browsers always send Sec-Fetch-Site; a request from another site is never ours.
    // `none` is a typed or app-opened link (the launch URL).
    if let Some(v) = req.headers().get("sec-fetch-site")
        && !matches!(v.as_bytes(), b"same-origin" | b"none")
    {
        return harden(StatusCode::FORBIDDEN.into_response());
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
            return harden(StatusCode::FORBIDDEN.into_response());
        }
    }
    let is_auth = req.method() == Method::GET && req.uri().path().starts_with("/auth/");
    if !is_auth && !s.authorized(req.headers()) {
        return harden(StatusCode::UNAUTHORIZED.into_response());
    }
    harden(next.run(req).await)
}

/// SA-13: bounded concurrency (503 when full) and a per-request time limit (408).
async fn limits(State(s): State<S>, req: Request, next: Next) -> Response {
    let Ok(_permit) = s.permits.clone().try_acquire_owned() else {
        return harden(StatusCode::SERVICE_UNAVAILABLE.into_response());
    };
    match tokio::time::timeout(s.timeout, next.run(req)).await {
        Ok(r) => r,
        Err(_) => harden(StatusCode::REQUEST_TIMEOUT.into_response()),
    }
}

pub fn router(s: Arc<Web>) -> Router {
    Router::new()
        .route("/", get(index))
        .route(CSS_PATH, get(css))
        .route("/auth/{token}", get(auth))
        .route("/api/board", get(api_board))
        .route("/api/setup", get(api_setup))
        .route("/view/{id}", get(view))
        .route("/api/guard/{id}", get(api_guard))
        .route("/api/session/{id}/info", get(api_session_info))
        .route("/api/answer", post(api_answer))
        .layer(middleware::from_fn_with_state(s.clone(), gatekeeper))
        .layer(middleware::from_fn_with_state(s.clone(), limits))
        .layer(axum::extract::DefaultBodyLimit::max(MAX_BODY))
        .with_state(s)
}

/// The start line. The URL with its secret goes to a terminal only: any other stderr is
/// usually `neil.log`, which a session can read.
fn open_hint(tty: bool, port: u16, secret_url: impl FnOnce() -> String) -> String {
    if tty {
        format!("neil: open the web surface at {}", secret_url())
    } else {
        format!(
            "neil: web surface on http://127.0.0.1:{port} (run `neil --foreground` in a terminal for the sign-in link)"
        )
    }
}

/// Starts only when `[surface.web].enabled`. The launch URL (with the token) is printed
/// once, on a terminal only, not through the log.
pub async fn serve(
    w: Arc<Wire>,
    shutdown: tokio_util::sync::CancellationToken,
) -> anyhow::Result<()> {
    if !w.cfg.surface.web.enabled {
        return Ok(());
    }
    let dir = crate::wire::data_dir(&w.cfg);
    let want = port(&w);
    let s = Web::new(w)?;
    let l = match bind(want).await {
        Ok(l) => l,
        Err(e) => {
            // B14: reported, not lost in a dropped task.
            eprintln!("neil: web surface is off: cannot listen on 127.0.0.1: {e}");
            return Err(e);
        }
    };
    let got = l.local_addr()?.port();
    s.bound.store(got, std::sync::atomic::Ordering::Relaxed);
    let file = port_file(&dir);
    // Write then rename, so a reader never sees an empty or partial file.
    let tmp = file.with_extension("port.tmp");
    if let Err(e) =
        std::fs::write(&tmp, format!("{got}\n")).and_then(|()| std::fs::rename(&tmp, &file))
    {
        tracing::warn!("web.port not written ({}): {e}", file.display());
    }
    tracing::info!("web surface on http://127.0.0.1:{got}");
    eprintln!(
        "{}",
        open_hint(std::io::stderr().is_terminal(), got, || s.launch_url())
    );
    let r = axum::serve(l, router(s))
        .with_graceful_shutdown(async move { shutdown.cancelled().await })
        .await;
    let _ = std::fs::remove_file(&file);
    r?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use neil_core::Light;
    use neil_storage::{SessionRow, SessionStatus};
    use std::time::Instant;
    use tower::ServiceExt;

    #[test]
    fn loopback_only() {
        assert!(LoopbackAddr::new(1234).get().ip().is_loopback());
        assert_eq!(LoopbackAddr::new(7341).get().to_string(), "127.0.0.1:7341");
    }

    fn wire(verbs: &str) -> (Arc<Web>, std::path::PathBuf) {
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
        let w = Arc::new(crate::wire::build_wire(&[p], None).unwrap());
        (Web::new(w).unwrap(), d)
    }

    async fn send(s: &Arc<Web>, r: Request<Body>) -> Response {
        router(s.clone()).oneshot(r).await.unwrap()
    }

    async fn call(s: &Arc<Web>, r: Request<Body>) -> StatusCode {
        send(s, r).await.status()
    }

    #[tokio::test]
    async fn over_limit_is_rejected_and_slow_times_out() {
        let (mut s, d) = wire("[]");
        Arc::get_mut(&mut s).unwrap().timeout = Duration::from_millis(50);
        // All permits taken: the next request is refused, not queued.
        let held = s
            .permits
            .clone()
            .try_acquire_many_owned(MAX_INFLIGHT as u32)
            .unwrap();
        let r = Request::get("/")
            .header("host", format!("127.0.0.1:{}", s.port()))
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&s, r).await, StatusCode::SERVICE_UNAVAILABLE);
        drop(held);
        // A handler slower than the limit is answered 408 (virtual time).
        let app = Router::new()
            .route(
                "/slow",
                get(|| async { tokio::time::sleep(Duration::from_secs(30)).await }),
            )
            .layer(middleware::from_fn_with_state(s.clone(), limits))
            .with_state(s.clone());
        let r = Request::get("/slow").body(Body::empty()).unwrap();
        assert_eq!(
            app.oneshot(r).await.unwrap().status(),
            StatusCode::REQUEST_TIMEOUT
        );
        // Oversized body: 413.
        let r = Request::post("/api/answer")
            .header("host", format!("127.0.0.1:{}", s.port()))
            .header("x-neil-token", &s.token)
            .header("content-type", "application/json")
            .body(Body::from(vec![b'a'; MAX_BODY + 1]))
            .unwrap();
        assert_eq!(call(&s, r).await, StatusCode::PAYLOAD_TOO_LARGE);
        std::fs::remove_dir_all(d).ok();
    }

    async fn body(r: Response) -> String {
        let b = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        String::from_utf8(b.to_vec()).unwrap()
    }

    fn get_req(s: &Web, path: &str) -> Request<Body> {
        Request::get(path)
            .header("host", "127.0.0.1:7341")
            .header(TOKEN_HEADER, &s.token)
            .body(Body::empty())
            .unwrap()
    }

    fn post_answer(s: &Web, body: String) -> Request<Body> {
        Request::post("/api/answer")
            .header("host", "127.0.0.1:7341")
            .header(TOKEN_HEADER, &s.token)
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap()
    }

    fn guard_for(id: &SessionId, age: Duration) -> PtyGuard {
        PtyGuard {
            session_id: id.clone(),
            pid: 1,
            state: "needs_me".into(),
            generation: 1,
            fingerprint: Some([0; 32]),
            issued_at: Instant::now().checked_sub(age).unwrap(),
        }
    }

    #[tokio::test]
    async fn rejects_foreign_host_and_origin() {
        let (w, d) = wire(r#"["view", "answer"]"#);
        let get = |h: Option<&str>| {
            let mut b = Request::get("/api/board").header(TOKEN_HEADER, &w.token);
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
                .header(TOKEN_HEADER, &w.token)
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
    async fn every_route_requires_the_token() {
        let (w, d) = wire(r#"["view", "answer"]"#);
        let id = SessionId::new();
        let wrong = "0".repeat(w.token.len());
        let reqs = |tok: Option<(&str, String)>| {
            let paths = [
                "/".to_string(),
                "/api/board".into(),
                format!("/api/guard/{id}"),
                "/view/fleet".into(),
                CSS_PATH.into(),
            ];
            let mut v: Vec<Request<Body>> = paths
                .iter()
                .map(|p| {
                    let mut b = Request::get(p.as_str()).header("host", "127.0.0.1:7341");
                    if let Some((k, t)) = &tok {
                        b = b.header(*k, t.as_str());
                    }
                    b.body(Body::empty()).unwrap()
                })
                .collect();
            let mut b = Request::post("/api/answer")
                .header("host", "127.0.0.1:7341")
                .header("content-type", "application/json");
            if let Some((k, t)) = &tok {
                b = b.header(*k, t.as_str());
            }
            v.push(
                b.body(Body::from(format!(r#"{{"id":"{id}","answer":"yes"}}"#)))
                    .unwrap(),
            );
            v
        };
        let cookie = |t: &str| ("cookie", format!("a=b; neil_token_7341={t}"));
        // the API token is not a cookie value, and the cookie value is no header token
        let tok_cookie = Some(cookie(&w.token));
        for tok in [
            None,
            Some((TOKEN_HEADER, wrong.clone())),
            Some((TOKEN_HEADER, w.token[..w.token.len() - 1].to_string())),
            Some(cookie(&wrong)),
            tok_cookie,
            Some((TOKEN_HEADER, w.session.clone())),
            // a cookie for another port's instance is not ours
            Some(("cookie", format!("neil_token_7342={}", w.session))),
        ] {
            for r in reqs(tok.clone()) {
                let path = r.uri().to_string();
                let resp = send(&w, r).await;
                assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{path} {tok:?}");
                assert_eq!(resp.headers()["cache-control"], "no-store");
                assert!(!body(resp).await.contains(&w.token));
            }
        }
        for tok in [
            Some((TOKEN_HEADER, w.token.clone())),
            Some(cookie(&w.session)),
        ] {
            for r in reqs(tok.clone()) {
                let path = r.uri().to_string();
                let resp = send(&w, r).await;
                assert_ne!(resp.status(), StatusCode::UNAUTHORIZED, "{path}");
                assert_ne!(resp.status(), StatusCode::FORBIDDEN, "{path}");
                let h = resp.headers();
                assert_eq!(h["x-content-type-options"], "nosniff");
                assert_eq!(h["referrer-policy"], "no-referrer");
                assert!(
                    h["content-security-policy"]
                        .to_str()
                        .unwrap()
                        .contains("default-src 'none'")
                );
                let b = body(resp).await;
                assert!(!b.contains(&w.token) && !b.contains(&w.session), "{path}");
            }
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn launch_url_sets_cookie_and_redirects_to_clean_url() {
        let (w, d) = wire(r#"["view"]"#);
        let url = w.launch_url();
        let code = url.rsplit('/').next().unwrap().to_string();
        assert_eq!(code.len(), 64);
        assert_ne!(code, w.token);
        assert_ne!(code, w.session);
        assert_ne!(w.token, w.session);
        let r = |t: &str| {
            Request::get(format!("/auth/{t}"))
                .header("host", "127.0.0.1:7341")
                .body(Body::empty())
                .unwrap()
        };
        let resp = send(&w, r(&"f".repeat(64))).await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        assert!(resp.headers().get("set-cookie").is_none());
        // the API token is not an exchange code
        assert_eq!(
            send(&w, r(&w.token)).await.status(),
            StatusCode::UNAUTHORIZED
        );
        let resp = send(&w, r(&code)).await;
        assert_eq!(resp.status(), StatusCode::SEE_OTHER);
        assert_eq!(resp.headers()["location"], "/");
        let c = resp.headers()["set-cookie"].to_str().unwrap().to_string();
        assert!(
            c.starts_with(&format!("neil_token_7341={};", w.session)),
            "{c}"
        );
        assert!(!c.contains(&w.token));
        for a in ["HttpOnly", "SameSite=Strict", "Path=/"] {
            assert!(c.contains(a), "{c}");
        }
        let b = body(resp).await;
        assert!(!b.contains(&w.token) && !b.contains(&w.session));
        // single use: the same URL again is refused
        assert_eq!(send(&w, r(&code)).await.status(), StatusCode::UNAUTHORIZED);
        // the cookie then opens the index
        let resp = send(
            &w,
            Request::get("/")
                .header("host", "127.0.0.1:7341")
                .header("cookie", c.split(';').next().unwrap())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let b = body(resp).await;
        assert!(!b.contains(&w.token) && !b.contains(&w.session));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn start_line_hides_the_secret_unless_on_a_terminal() {
        let url = || "http://127.0.0.1:7341/auth/SECRETCODE".to_string();
        let off = open_hint(false, 7341, url);
        assert!(
            !off.contains("SECRETCODE") && !off.contains("/auth/"),
            "{off}"
        );
        assert!(off.contains("http://127.0.0.1:7341"));
        // the URL is not even minted off a terminal
        open_hint(false, 7341, || panic!("minted a code for a log"));
        assert!(open_hint(true, 7341, url).contains("SECRETCODE"));
    }

    #[tokio::test]
    async fn cross_site_fetch_metadata_is_rejected_for_every_method() {
        let (w, d) = wire(r#"["view"]"#);
        for site in ["cross-site", "same-site", "bogus"] {
            let mut r = get_req(&w, "/api/board");
            r.headers_mut()
                .insert("sec-fetch-site", site.parse().unwrap());
            assert_eq!(call(&w, r).await, StatusCode::FORBIDDEN, "{site}");
            let mut r = post_answer(&w, "{}".into());
            r.headers_mut()
                .insert("sec-fetch-site", site.parse().unwrap());
            assert_eq!(call(&w, r).await, StatusCode::FORBIDDEN, "{site}");
        }
        for site in ["same-origin", "none"] {
            let mut r = get_req(&w, "/api/board");
            r.headers_mut()
                .insert("sec-fetch-site", site.parse().unwrap());
            assert_eq!(call(&w, r).await, StatusCode::OK, "{site}");
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn answer_requires_server_issued_guard_nonce() {
        let (w, d) = wire(r#"["view", "answer"]"#);
        let id = SessionId::new();
        // missing guard ⇒ rejected before touching the session
        let st = call(
            &w,
            post_answer(&w, format!(r#"{{"id":"{id}","answer":"yes"}}"#)),
        )
        .await;
        assert_eq!(st, StatusCode::PRECONDITION_REQUIRED);
        // a client-built guard (forged issued time) is not accepted at all
        let forged = format!(
            r#"{{"session_id":"{id}","pid":1,"state":"needs_me","generation":1,"fingerprint":"{}","issued":99999999999}}"#,
            "00".repeat(32)
        );
        let st = call(
            &w,
            post_answer(
                &w,
                format!(r#"{{"id":"{id}","answer":"yes","guard":{forged}}}"#),
            ),
        )
        .await;
        assert!(st.is_client_error() && st != StatusCode::NO_CONTENT, "{st}");
        // unknown nonce ⇒ stale
        let st = call(
            &w,
            post_answer(
                &w,
                format!(
                    r#"{{"id":"{id}","answer":"yes","guard":"{}"}}"#,
                    "ab".repeat(16)
                ),
            ),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        // nonce for a different session ⇒ bad request, and it is spent
        let other = SessionId::new();
        let n = w.guards.issue(guard_for(&other, Duration::ZERO)).unwrap();
        let st = call(
            &w,
            post_answer(
                &w,
                format!(r#"{{"id":"{id}","answer":"yes","guard":"{n}"}}"#),
            ),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(w.guards.take(&n).is_none());
        // valid nonce, session not live ⇒ conflict; a replay finds no nonce
        let n = w.guards.issue(guard_for(&id, Duration::ZERO)).unwrap();
        let req = format!(r#"{{"id":"{id}","answer":"yes","guard":"{n}"}}"#);
        assert_eq!(
            call(&w, post_answer(&w, req.clone())).await,
            StatusCode::CONFLICT
        );
        assert!(w.guards.take(&n).is_none());
        assert_eq!(call(&w, post_answer(&w, req)).await, StatusCode::CONFLICT);
        // guard endpoint: unknown session ⇒ 404
        assert_eq!(
            call(&w, get_req(&w, &format!("/api/guard/{id}"))).await,
            StatusCode::NOT_FOUND
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn guard_nonces_are_single_use_expire_and_are_bounded() {
        let g = Guards::default();
        let id = SessionId::new();
        let n = g.issue(guard_for(&id, Duration::ZERO)).unwrap();
        assert_eq!(n.len(), 32);
        assert!(g.take(&n).is_some());
        assert!(g.take(&n).is_none(), "replayed nonce accepted");
        let old = g
            .issue(guard_for(&id, GUARD_TTL + Duration::from_secs(1)))
            .unwrap();
        assert!(g.take(&old).is_none(), "guard older than max age accepted");
        let first = g.issue(guard_for(&id, Duration::from_secs(5))).unwrap();
        for _ in 0..MAX_GUARDS {
            g.issue(guard_for(&id, Duration::ZERO)).unwrap();
        }
        assert!(g.0.lock().unwrap().len() <= MAX_GUARDS);
        assert!(g.take(&first).is_none(), "oldest not evicted");
    }

    #[tokio::test]
    async fn board_omits_non_allowlisted_fields() {
        let (w, d) = wire(r#"["view"]"#);
        w.w.db
            .insert_session(&SessionRow {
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
                location: "cloud".into(),
                work_dir: None,
                agent: "claude".into(),
            })
            .unwrap();
        let r = send(&w, get_req(&w, "/api/board")).await;
        assert_eq!(r.status(), StatusCode::OK);
        let s = body(r).await;
        assert!(s.contains("secret-title"), "{s}");
        for banned in ["\"light\"", "\"state\"", "\"red\"", "acme/api"] {
            assert!(!s.contains(banned), "{banned} leaked: {s}");
        }
        // answer verb not granted → 403
        let st = call(&w, post_answer(&w, r#"{"id":"x","answer":"yes"}"#.into())).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn pages_are_mobile_ready_and_css_needs_the_token() {
        let (w, d) = wire(r#"["view"]"#);
        for p in ["/", "/view/fleet"] {
            let r = send(&w, get_req(&w, p)).await;
            assert_eq!(r.status(), StatusCode::OK, "{p}");
            let csp = r.headers()["content-security-policy"]
                .to_str()
                .unwrap()
                .to_string();
            assert!(csp.contains("default-src 'none'"), "{csp}");
            assert!(csp.contains("style-src 'self';"), "{csp}");
            assert!(!csp.contains("unsafe"), "{csp}");
            assert!(!csp.contains("script-src"), "{csp}");
            let b = body(r).await;
            assert!(b.starts_with("<!doctype html>"), "{p}");
            assert!(
                b.contains(
                    r#"<meta name="viewport" content="width=device-width, initial-scale=1">"#
                ),
                "{p}: {b}"
            );
            assert!(
                b.contains(&format!(r#"<link rel="stylesheet" href="{CSS_PATH}">"#)),
                "{p}"
            );
            // nothing inline for the CSP to refuse, nothing fetched from elsewhere
            for banned in ["<style", "style=", "<script", "http://", "https://"] {
                assert!(!b.contains(banned), "{p}: {banned}");
            }
        }
        // the stylesheet is not an auth bypass: same gate as every other route
        let anon = Request::get(CSS_PATH)
            .header("host", "127.0.0.1:7341")
            .body(Body::empty())
            .unwrap();
        let r = send(&w, anon).await;
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        assert!(!body(r).await.contains("--cv-"));
        let foreign = Request::get(CSS_PATH)
            .header("host", "evil.example:7341")
            .header(TOKEN_HEADER, &w.token)
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&w, foreign).await, StatusCode::FORBIDDEN);
        let r = send(&w, get_req(&w, CSS_PATH)).await;
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()["content-type"], "text/css; charset=utf-8");
        assert_eq!(r.headers()["x-content-type-options"], "nosniff");
        let css = body(r).await;
        assert!(css.contains("prefers-color-scheme: light"));
        for banned in ["@import", "url(", "@font-face"] {
            assert!(!css.contains(banned), "{banned}");
        }
        let _ = std::fs::remove_dir_all(d);
    }

    /// Every `--cv-*` token in web.css has the app's value (dark block = neil.css `:root`,
    /// light block = neil.css `.app.theme-light`).
    #[test]
    fn web_css_tokens_match_the_app() {
        fn tokens(block: &str) -> HashMap<String, String> {
            block
                .split(';')
                .filter_map(|d| d.split_once(':'))
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                .filter(|(k, _)| k.starts_with("--cv-"))
                .collect()
        }
        fn block<'a>(css: &'a str, start: &str) -> &'a str {
            let b = &css[css.find(start).unwrap()..];
            &b[b.find('{').unwrap() + 1..b.find('}').unwrap()]
        }
        // comments hold no tokens, but strip them so `/* … */` text cannot match
        fn strip(css: &str) -> String {
            let mut out = String::new();
            let mut rest = css;
            while let Some(i) = rest.find("/*") {
                out.push_str(&rest[..i]);
                rest = &rest[i + rest[i..].find("*/").unwrap() + 2..];
            }
            out + rest
        }
        let app = strip(include_str!("../../../crates/neil-ui/assets/neil.css"));
        let web = strip(WEB_CSS);
        let light = &web[web.find("prefers-color-scheme: light").unwrap()..];
        for (ours, theirs) in [
            (block(&web, ":root"), block(&app, ":root")),
            (block(light, ":root"), block(&app, ".app.theme-light")),
        ] {
            let (ours, theirs) = (tokens(ours), tokens(theirs));
            assert!(ours.len() > 10);
            for (k, v) in &ours {
                let want = theirs
                    .get(k)
                    .unwrap_or_else(|| panic!("{k} not in neil.css"));
                assert_eq!(v, want, "{k}");
            }
        }
    }

    fn with_claude(s: Arc<Web>, found: bool) -> Arc<Web> {
        let mut s = s;
        Arc::get_mut(&mut s).unwrap().claude_probe = if found { |_| true } else { |_| false };
        s
    }

    fn done_state(d: &std::path::Path) {
        let mut st = SetupState::default();
        ALL_STEPS.iter().for_each(|s| st.mark_done(*s));
        st.save(d).unwrap();
    }

    #[tokio::test]
    async fn api_setup_reports_steps_only() {
        let (w, d) = wire(r#"["view"]"#);
        let w = with_claude(w, false);
        let r = send(&w, get_req(&w, "/api/setup")).await;
        assert_eq!(r.status(), StatusCode::OK);
        let t = body(r).await;
        let v: Value = serde_json::from_str(&t).unwrap();
        assert_eq!(v["claude"], "missing");
        assert_eq!(v["source"], "files");
        assert_eq!(v["steps"].as_array().unwrap().len(), ALL_STEPS.len());
        assert_eq!(v["steps"][0], json!({"id": "claude", "state": "open"}));
        let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["claude", "source", "steps"]);
        let home = std::env::var("HOME").unwrap_or_default();
        assert!(!t.contains(d.to_str().unwrap()));
        assert!(home.is_empty() || !t.contains(&home));
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn setup_has_no_write_routes() {
        let (w, d) = wire(r#"["view", "answer"]"#);
        for path in ["/api/setup", "/api/config", "/setup"] {
            for m in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
                let r = Request::builder()
                    .method(m)
                    .uri(path)
                    .header("host", "127.0.0.1:7341")
                    .header(TOKEN_HEADER, &w.token)
                    .body(Body::empty())
                    .unwrap();
                let c = call(&w, r).await;
                assert!(
                    c == StatusCode::NOT_FOUND || c == StatusCode::METHOD_NOT_ALLOWED,
                    "{path} {c}"
                );
            }
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn status_card_follows_setup_state() {
        let (w, d) = wire(r#"["view"]"#);
        let w = with_claude(w, true);
        let t = body(send(&w, get_req(&w, "/")).await).await;
        assert!(t.contains("neil init") && t.contains("Setup"), "{t}");
        assert!(!t.contains(d.to_str().unwrap()));
        done_state(&crate::wire::data_dir(&w.w.cfg));
        let t = body(send(&w, get_req(&w, "/")).await).await;
        assert!(!t.contains("neil init"), "{t}");
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn status_card_absent_with_sessions() {
        let (w, d) = wire(r#"["view"]"#);
        let w = with_claude(w, false);
        w.w.db
            .insert_session(&SessionRow {
                id: SessionId::new(),
                parent_id: None,
                env_id: "default".into(),
                repo: None,
                title: "t".into(),
                status: SessionStatus::Running,
                state: "unknown".into(),
                light: Light::Green,
                pid: None,
                cloud_session_id: None,
                prompt_sha: "x".into(),
                created_at: 1,
                updated_at: 1,
                archived_at: None,
                profile: "default".into(),
                location: "cloud".into(),
                work_dir: None,
                agent: "claude".into(),
            })
            .unwrap();
        assert!(!w.w.views().is_empty());
        let t = body(send(&w, get_req(&w, "/")).await).await;
        assert!(!t.contains("neil init"), "{t}");
        let _ = std::fs::remove_dir_all(d);
    }

    /// Secrets that reach a session title (a pasted prompt, a screen-derived title) are
    /// masked at the web boundary on every route that shows the title.
    #[tokio::test]
    async fn web_masks_secrets_in_titles_on_every_route() {
        let (w, d) = wire(r#"["view"]"#);
        let id = SessionId::new();
        let leak = "ghp_abcdefghijklmnop0123 sk-ant-api03-zzzzzzzzzz token=hunter2hunter2";
        w.w.db
            .insert_session(&SessionRow {
                id: id.clone(),
                parent_id: None,
                env_id: "default".into(),
                repo: None,
                title: format!("fix {leak}"),
                status: SessionStatus::Running,
                state: "unknown".into(),
                light: Light::Green,
                pid: None,
                cloud_session_id: None,
                prompt_sha: "x".into(),
                created_at: 1,
                updated_at: 1,
                archived_at: None,
                profile: "default".into(),
                location: "cloud".into(),
                work_dir: None,
                agent: "claude".into(),
            })
            .unwrap();
        let mut pages = vec!["/api/board".to_string(), format!("/api/session/{id}/info")];
        pages.extend(w.w.cfg.web.view.iter().map(|v| format!("/view/{}", v.id)));
        for p in pages {
            let r = send(&w, get_req(&w, &p)).await;
            assert_eq!(r.status(), StatusCode::OK, "{p}");
            let t = body(r).await;
            for s in ["ghp_abcdefghijklmnop0123", "sk-ant-api03", "hunter2"] {
                assert!(!t.contains(s), "{s} leaked on {p}: {t}");
            }
            if p.starts_with("/api/") {
                assert!(t.contains("[REDACTED]"), "{p}: {t}");
            }
        }
        let _ = std::fs::remove_dir_all(d);
    }

    /// A resolved secret with no known prefix (keychain value, tool env) is masked on the
    /// web too: every redactor shares the process-wide registered set.
    #[tokio::test]
    async fn web_masks_registered_secrets() {
        let (w, d) = wire(r#"["view"]"#);
        let v = "Zz81registeredOpaqueValue";
        neil_runner::register_secret(v);
        w.w.db
            .insert_session(&SessionRow {
                id: SessionId::new(),
                parent_id: None,
                env_id: "default".into(),
                repo: None,
                title: format!("use {v}"),
                status: SessionStatus::Running,
                state: "unknown".into(),
                light: Light::Green,
                pid: None,
                cloud_session_id: None,
                prompt_sha: "x".into(),
                created_at: 1,
                updated_at: 1,
                archived_at: None,
                profile: "default".into(),
                location: "cloud".into(),
                work_dir: None,
                agent: "claude".into(),
            })
            .unwrap();
        let t = body(send(&w, get_req(&w, "/api/board")).await).await;
        assert!(!t.contains(v), "{t}");
        assert!(t.contains("use [REDACTED]"), "{t}");
        // The launch token is registered too.
        assert!(!REDACT.redact(&w.launch_url()).contains(&w.token));
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn session_info_is_read_only_json_with_dashes_and_redaction() {
        let (w, d) = wire(r#"["view"]"#);
        let id = SessionId::new();
        w.w.db
            .insert_session(&SessionRow {
                id: id.clone(),
                parent_id: None,
                env_id: "default".into(),
                repo: Some("acme/api".into()),
                title: "t".into(),
                status: SessionStatus::Running,
                state: "unknown".into(),
                light: Light::Green,
                pid: None,
                cloud_session_id: None,
                prompt_sha: "x".into(),
                created_at: 1,
                updated_at: 1,
                archived_at: None,
                profile: "default".into(),
                location: "local".into(),
                work_dir: Some("/home/me/secret".into()),
                agent: "claude".into(),
            })
            .unwrap();
        let path = format!("/api/session/{id}/info");
        let r = send(&w, get_req(&w, &path)).await;
        assert_eq!(r.status(), StatusCode::OK);
        let t = body(r).await;
        let v: Value = serde_json::from_str(&t).unwrap();
        assert_eq!(v["title"], "t");
        assert_eq!(v["environment"][0]["value"], "default");
        // `repo` is not in this surface's fields: repository withheld, with the reason.
        assert!(v["environment"][1]["value"].is_null());
        assert_eq!(v["environment"][1]["why"], "not shared with this surface");
        assert!(v["connectors"]["value"].is_null());
        assert!(v["pr"].is_null());
        assert!(!t.contains("/home/me/secret"), "{t}");
        // Read-only, token required, unknown ids are 404.
        let post = Request::post(path.as_str())
            .header("host", "127.0.0.1:7341")
            .header(TOKEN_HEADER, &w.token)
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&w, post).await, StatusCode::METHOD_NOT_ALLOWED);
        let no_tok = Request::get(path.as_str())
            .header("host", "127.0.0.1:7341")
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&w, no_tok).await, StatusCode::UNAUTHORIZED);
        let other = format!("/api/session/{}/info", SessionId::new());
        assert_eq!(call(&w, get_req(&w, &other)).await, StatusCode::NOT_FOUND);
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn api_setup_needs_token_and_host() {
        let (w, d) = wire(r#"["view"]"#);
        let w = with_claude(w, true);
        let no_tok = Request::get("/api/setup")
            .header("host", "127.0.0.1:7341")
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&w, no_tok).await, StatusCode::UNAUTHORIZED);
        let bad_host = Request::get("/api/setup")
            .header("host", "evil.example:7341")
            .header(TOKEN_HEADER, &w.token)
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&w, bad_host).await, StatusCode::FORBIDDEN);
        assert_eq!(call(&w, get_req(&w, "/api/setup")).await, StatusCode::OK);
        let _ = std::fs::remove_dir_all(d);
    }
}
