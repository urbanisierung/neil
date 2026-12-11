//! Session grants (TUI round 3, E9; `docs/GRANTS.md`): a scoped, expiring auto-allow for
//! one MCP tool of one local `claude` session.
//!
//! A grant is one exact tool name (`mcp__<server>__<tool>`, no wildcard) plus at least one
//! pinned argument (JSON pointer, exact scalar value). A call matches when the session, the
//! tool and every pinned value are equal, the grant has not expired and its use limit is not
//! reached. Anything else is "no answer": the hook prints nothing and Claude Code shows its
//! normal prompt. Neil never denies and never changes a tool's input.
//!
//! The hook path (verified with claude 2.1.345, see `docs/GRANTS.md`): `PreToolUse`
//! (matcher `mcp__.*`) asks [`Request`] `pre` and prints [`PRE_ALLOW`] only on a match.
//! `PreToolUse` and not `PermissionRequest` carries the allow, because Claude Code still
//! evaluates the user's `deny` and `ask` rules after a `PreToolUse` allow, while a
//! `PermissionRequest` allow overrides an `ask` rule. `PermissionRequest` only reports the
//! pending call (`ask`) for the create dialog and never prints anything.
use neil_core::SessionId;
use serde_json::Value;

/// File name of the grant socket, next to the hook datagram socket.
pub const SOCK_NAME: &str = "grant.sock";
/// Most grant-socket connections served at once.
pub const MAX_CONNS: usize = 32;
/// Most live grants one session may hold.
pub const MAX_PER_SESSION: usize = 16;

/// Hard cap of a grant's life, in minutes (8 h). Config can only lower it.
pub const CAP_MINUTES: u32 = 480;
/// Default life of a new grant, in minutes.
pub const DEFAULT_MINUTES: u32 = 60;
/// The duration choices of the dialog, in minutes; `None` is "until the session ends"
/// (still capped).
pub const DURATIONS: [Option<u32>; 4] = [Some(15), Some(60), Some(240), None];
/// Most pinned arguments per grant.
pub const MAX_PINS: usize = 16;
/// Longest pinned string value (bytes); a longer one is text, not an identifier.
pub const MAX_PIN_LEN: usize = 200;
/// Longest hook request line accepted (bytes).
pub const MAX_REQUEST: usize = 64 * 1024;
/// How long the hook helper waits for Neil, in all, before it gives up silently.
pub const HOOK_BUDGET_MS: u64 = 300;
/// The only thing the helper ever prints: the `PreToolUse` allow.
pub const PRE_ALLOW: &str =
    r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"allow"}}"#;
const MAGIC: &str = "neil-grant1";

/// The effective cap: the configured minutes, never above [`CAP_MINUTES`], at least 1.
pub fn cap_minutes(configured: Option<u32>) -> u32 {
    configured.unwrap_or(CAP_MINUTES).clamp(1, CAP_MINUTES)
}

/// One pinned argument.
#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    /// RFC 6901 pointer into `tool_input`, e.g. `/channel`.
    pub pointer: String,
    /// Exact scalar value (string, number or bool).
    pub value: Value,
}

impl Pin {
    /// `{"pointer": …, "value": …}`.
    pub fn to_json(&self) -> Value {
        serde_json::json!({"pointer": self.pointer, "value": self.value})
    }

    /// Reads [`Pin::to_json`]; `None` on any other shape.
    pub fn of(v: &Value) -> Option<Self> {
        Some(Self {
            pointer: v.get("pointer")?.as_str()?.to_string(),
            value: v.get("value")?.clone(),
        })
    }

    /// Pins as a JSON array.
    pub fn list_json(pins: &[Pin]) -> Value {
        Value::Array(pins.iter().map(Pin::to_json).collect())
    }

    /// The value in words (strings bare, others as JSON).
    pub fn shown(&self) -> String {
        match &self.value {
            Value::String(s) => s.clone(),
            v => v.to_string(),
        }
    }
}

/// A live grant.
#[derive(Clone, Debug, PartialEq)]
pub struct Grant {
    /// Unique id (uuid v4).
    pub id: String,
    pub session: SessionId,
    pub tool: String,
    pub pins: Vec<Pin>,
    pub created_ms: u64,
    /// Always set: a grant "until the session ends" still ends at the cap.
    pub expires_ms: u64,
    pub max_uses: Option<u32>,
    pub uses: u32,
}

/// Why a grant cannot be created.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("grants are switched off (grants.enabled)")]
    Disabled,
    #[error("only an exact MCP tool name (mcp__server__tool) can be granted")]
    Tool,
    #[error("pin at least one argument")]
    NoPin,
    #[error("too many pinned arguments")]
    TooMany,
    #[error("argument {0} cannot be pinned (not a short scalar)")]
    Value(String),
    #[error("argument {0} looks like a secret and cannot be pinned")]
    Secret(String),
    #[error("argument {0} is pinned twice")]
    Twice(String),
    #[error("duration must be 1 to {0} min")]
    Duration(u32),
    #[error("use limit must be at least 1")]
    Uses,
    #[error("only a waiting local claude session can get a grant")]
    Session,
    #[error("grants are created in the local terminal UI only")]
    Surface,
}

/// `true` for `mcp__<server>__<tool>` made of `[A-Za-z0-9_-]`, with both parts non-empty.
pub fn valid_tool(t: &str) -> bool {
    let Some(rest) = t.strip_prefix("mcp__") else {
        return false;
    };
    let Some((server, tool)) = rest.split_once("__") else {
        return false;
    };
    t.len() <= 200
        && !server.is_empty()
        && !tool.is_empty()
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `true` for an RFC 6901 pointer below the root (`/a`, `/a/0`, `/a~1b`).
pub fn valid_pointer(p: &str) -> bool {
    p.starts_with('/')
        && p.len() > 1
        && p.len() <= 200
        && !p.chars().any(char::is_control)
        && p.split('~')
            .skip(1)
            .all(|s| s.starts_with('0') || s.starts_with('1'))
}

fn pinnable(v: &Value) -> bool {
    match v {
        Value::String(s) => !s.is_empty() && s.len() <= MAX_PIN_LEN && !s.contains('\n'),
        Value::Number(_) | Value::Bool(_) => true,
        _ => false,
    }
}

/// What a new grant asks for (from the dialog).
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub session: SessionId,
    pub tool: String,
    pub pins: Vec<Pin>,
    /// `None`: until the session ends (still capped).
    pub minutes: Option<u32>,
    pub max_uses: Option<u32>,
}

impl Spec {
    /// Checks a spec and makes the grant. `flagged` is the redactor check: `true` when a
    /// value looks like a secret. `cap` from [`cap_minutes`].
    pub fn build(
        self,
        id: String,
        now_ms: u64,
        cap: u32,
        flagged: impl Fn(&str) -> bool,
    ) -> Result<Grant, Refused> {
        if !valid_tool(&self.tool) {
            return Err(Refused::Tool);
        }
        if self.pins.is_empty() {
            return Err(Refused::NoPin);
        }
        if self.pins.len() > MAX_PINS {
            return Err(Refused::TooMany);
        }
        for (i, p) in self.pins.iter().enumerate() {
            if !valid_pointer(&p.pointer) || !pinnable(&p.value) {
                return Err(Refused::Value(p.pointer.clone()));
            }
            if flagged(&p.pointer) || flagged(&p.shown()) {
                return Err(Refused::Secret(p.pointer.clone()));
            }
            if self.pins[..i].iter().any(|q| q.pointer == p.pointer) {
                return Err(Refused::Twice(p.pointer.clone()));
            }
        }
        let cap = cap.clamp(1, CAP_MINUTES);
        let minutes = self.minutes.unwrap_or(cap);
        if minutes == 0 || minutes > cap {
            return Err(Refused::Duration(cap));
        }
        if self.max_uses == Some(0) {
            return Err(Refused::Uses);
        }
        Ok(Grant {
            id,
            session: self.session,
            tool: self.tool,
            pins: self.pins,
            created_ms: now_ms,
            expires_ms: now_ms + u64::from(minutes) * 60_000,
            max_uses: self.max_uses,
            uses: 0,
        })
    }
}

impl Grant {
    /// Live at `now`: not expired, use limit not reached.
    pub fn live(&self, now_ms: u64) -> bool {
        now_ms < self.expires_ms && self.max_uses.is_none_or(|m| self.uses < m)
    }

    /// Pure. Does this grant cover a call of `tool` with `input` in `session` at `now`?
    /// Exact: equal session, equal tool, every pinned pointer present with an equal value
    /// (same JSON type, same value).
    pub fn matches(&self, session: &SessionId, tool: &str, input: &Value, now_ms: u64) -> bool {
        self.live(now_ms)
            && &self.session == session
            && self.tool == tool
            && !self.pins.is_empty()
            && self
                .pins
                .iter()
                .all(|p| lookup(input, &p.pointer) == Some(&p.value))
    }

    /// Minutes left at `now` (rounded up).
    pub fn minutes_left(&self, now_ms: u64) -> u64 {
        self.expires_ms.saturating_sub(now_ms).div_ceil(60_000)
    }

    /// The tool in words: `slack · post_message`.
    pub fn tool_words(&self) -> String {
        tool_words(&self.tool)
    }

    /// The grant in one sentence (no unpinned value ever).
    pub fn sentence(&self, now_ms: u64) -> String {
        let pins: Vec<String> = self.pins.iter().map(pin_words).collect();
        let uses = match self.max_uses {
            Some(m) => format!(", {}/{m} uses", self.uses),
            None => format!(", {} uses", self.uses),
        };
        format!(
            "{} with {}, {} min left{uses}",
            self.tool_words(),
            pins.join(", "),
            self.minutes_left(now_ms)
        )
    }

    /// Event data: tool, pinned values, times, counts. Never an unpinned argument.
    pub fn event_data(&self) -> Value {
        serde_json::json!({
            "grant": self.id,
            "tool": self.tool,
            "pins": Pin::list_json(&self.pins),
            "expires_ms": self.expires_ms,
            "uses": self.uses,
            "max_uses": self.max_uses,
        })
    }
}

/// Pure. The value at RFC 6901 `pointer` in `v`, through objects only (an array index never
/// matches a key pinned from an object).
pub fn lookup<'a>(v: &'a Value, pointer: &str) -> Option<&'a Value> {
    let mut cur = v;
    for raw in pointer.strip_prefix('/')?.split('/') {
        let key = raw.replace("~1", "/").replace("~0", "~");
        cur = cur.as_object()?.get(&key)?;
    }
    Some(cur)
}

/// Pure. Whether the terminal `screen` shows, as the waiting prompt whose question line is
/// `question`, an MCP permission prompt for exactly `tool` with every pinned value. Only the
/// prompt block is read (from the question up to the rule above it, at most 40 rows), never
/// the transcript: its one `(MCP)` title starts with the server name, its option 2 names the
/// server, each top-level pin is its own `name: <value as JSON>` row, a nested pin's JSON
/// value is in the block. Anything doubtful is `false`.
pub fn prompt_shows(
    screen: &str,
    question: &str,
    option2: Option<&str>,
    tool: &str,
    pins: &[Pin],
) -> bool {
    let Some((server, _)) = tool.strip_prefix("mcp__").and_then(|r| r.split_once("__")) else {
        return false;
    };
    let rows: Vec<&str> = screen.lines().collect();
    let q = question.trim();
    let Some(qi) = (!q.is_empty())
        .then(|| rows.iter().rposition(|l| l.trim() == q))
        .flatten()
    else {
        return false;
    };
    let rule = |l: &str| {
        let t = l.trim();
        !t.is_empty() && t.chars().all(|c| matches!(c, '─' | '━' | '-' | '╌' | '═'))
    };
    let top = rows[..qi]
        .iter()
        .rposition(|l| rule(l))
        .map_or(0, |i| i + 1)
        .max(qi.saturating_sub(40));
    let block: Vec<&str> = rows[top..qi].iter().map(|l| l.trim()).collect();
    let titles: Vec<&&str> = block.iter().filter(|l| l.contains("(MCP)")).collect();
    let title_ok = titles.len() == 1 && titles[0].starts_with(&format!("{server} "));
    let option_ok = option2.is_some_and(|o| o.contains(&format!(" {server} ")));
    let pins_ok = pins.iter().all(|p| {
        let json = p.value.to_string();
        match p.pointer.strip_prefix('/').filter(|k| !k.contains('/')) {
            Some(k) => {
                let k = k.replace("~1", "/").replace("~0", "~");
                block.iter().any(|l| *l == format!("{k}: {json}"))
            }
            None => block.iter().any(|l| l.contains(&json)),
        }
    });
    title_ok && option_ok && pins_ok
}

/// `mcp__slack__post_message` → `slack · post_message`.
pub fn tool_words(tool: &str) -> String {
    tool.strip_prefix("mcp__")
        .and_then(|r| r.split_once("__"))
        .map(|(s, t)| format!("{s} · {t}"))
        .unwrap_or_else(|| tool.to_string())
}

/// `/channel = C123` as `channel C123`.
pub fn pin_words(p: &Pin) -> String {
    let name = p.pointer.trim_start_matches('/').replace('/', ".");
    format!("{name} {}", p.shown())
}

/// One scalar argument of a pending call, a row of the create dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct Arg {
    pub pin: Pin,
    /// Pinnable (short scalar, redactor clean).
    pub ok: bool,
    /// Pre-checked: an identifier-like name and a pinnable value.
    pub suggested: bool,
}

/// Names whose values are identifiers (pre-checked in the dialog).
fn id_like(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["id", "channel", "thread", "ts", "repo", "number"]
        .iter()
        .any(|s| n.ends_with(s))
}

/// Pure. The scalar arguments of `input` (top level and one object level down), in input
/// order, as dialog rows. Values that are not short scalars or that `flagged` marks are
/// rows that cannot be pinned, and their value is not kept.
pub fn args_of(input: &Value, flagged: impl Fn(&str) -> bool) -> Vec<Arg> {
    fn esc(k: &str) -> String {
        k.replace('~', "~0").replace('/', "~1")
    }
    let mut out = Vec::new();
    let Some(obj) = input.as_object() else {
        return out;
    };
    let mut push = |pointer: String, name: &str, v: &Value| {
        if out.len() >= 64 {
            return;
        }
        let scalar = matches!(v, Value::String(_) | Value::Number(_) | Value::Bool(_));
        if !scalar {
            return;
        }
        let pin = Pin {
            pointer,
            value: v.clone(),
        };
        let ok = pinnable(v) && !flagged(&pin.shown()) && !flagged(&pin.pointer);
        let pin = if ok {
            pin
        } else {
            Pin {
                value: Value::Null,
                ..pin
            }
        };
        out.push(Arg {
            suggested: ok && id_like(name),
            ok,
            pin,
        });
    };
    for (k, v) in obj {
        match v {
            Value::Object(inner) => {
                for (k2, v2) in inner {
                    push(format!("/{}/{}", esc(k), esc(k2)), k2, v2);
                }
            }
            v => push(format!("/{}", esc(k)), k, v),
        }
    }
    out
}

/// What the hook helper asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// `PreToolUse`: is there a live grant for this call? (counts a use on a match)
    Pre,
    /// `PermissionRequest`: this call is waiting on a prompt (kept for the dialog).
    Prompt,
}

/// One hook request.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub session: String,
    pub nonce: String,
    pub ask: Ask,
    pub tool: String,
    pub input: Value,
}

/// Pure. The request line the helper sends (no newline inside: JSON is one line).
/// `None` when the hook JSON is not an MCP tool call or ids are not plain words.
pub fn request_line(session: &str, nonce: &str, hook: &Value) -> Option<String> {
    let ask = match hook.get("hook_event_name")?.as_str()? {
        "PreToolUse" => "pre",
        "PermissionRequest" => "prompt",
        _ => return None,
    };
    let tool = hook.get("tool_name")?.as_str()?;
    if !valid_tool(tool) || !word(session) || !word(nonce) {
        return None;
    }
    let input = hook.get("tool_input").cloned().unwrap_or(Value::Null);
    let line = serde_json::json!({
        "m": MAGIC, "session": session, "nonce": nonce, "ask": ask,
        "tool": tool, "input": input,
    })
    .to_string();
    (line.len() < MAX_REQUEST).then_some(line)
}

/// Pure. Parses one request line; `None` on anything malformed.
pub fn parse_request(line: &[u8]) -> Option<Request> {
    if line.len() >= MAX_REQUEST {
        return None;
    }
    let v: Value = serde_json::from_slice(line).ok()?;
    if v.get("m")?.as_str()? != MAGIC {
        return None;
    }
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let (session, nonce, tool) = (s("session")?, s("nonce")?, s("tool")?);
    let ask = match v.get("ask")?.as_str()? {
        "pre" => Ask::Pre,
        "prompt" => Ask::Prompt,
        _ => return None,
    };
    (word(&session) && word(&nonce) && valid_tool(&tool)).then(|| Request {
        session,
        nonce,
        ask,
        tool,
        input: v.get("input").cloned().unwrap_or(Value::Null),
    })
}

/// The reply that allows; every other reply (or none) means "no answer".
pub const REPLY_ALLOW: &[u8] = b"allow\n";
/// The reply for every other case.
pub const REPLY_NO: &[u8] = b"no\n";

fn word(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The MCP call a session is waiting on (from its `PermissionRequest` hook), held in memory
/// only, for the create dialog. Only pinnable scalars keep their value ([`args_of`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub tool: String,
    pub args: Vec<Arg>,
    pub at_ms: u64,
}

/// Grants and pending calls of this run ([`crate::Orchestrator`]).
#[derive(Default)]
pub(crate) struct GrantState {
    list: std::sync::Mutex<Vec<Grant>>,
    pending: std::sync::Mutex<std::collections::HashMap<SessionId, Pending>>,
}

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn row_of(g: &Grant) -> neil_storage::GrantRow {
    neil_storage::GrantRow {
        id: g.id.clone(),
        session_id: g.session.to_string(),
        tool: g.tool.clone(),
        pins: Pin::list_json(&g.pins).to_string(),
        created_ms: g.created_ms as i64,
        expires_ms: g.expires_ms as i64,
        max_uses: g.max_uses.map(i64::from),
        uses: i64::from(g.uses),
    }
}

fn grant_of(r: &neil_storage::GrantRow, now_ms: u64, cap: u32) -> Option<Grant> {
    let v: Value = serde_json::from_str(&r.pins).ok()?;
    let pins = v
        .as_array()?
        .iter()
        .map(Pin::of)
        .collect::<Option<Vec<Pin>>>()?;
    let g = Grant {
        id: r.id.clone(),
        session: r.session_id.parse().ok()?,
        tool: r.tool.clone(),
        pins,
        created_ms: u64::try_from(r.created_ms).ok()?,
        expires_ms: u64::try_from(r.expires_ms).ok()?,
        max_uses: match r.max_uses {
            None => None,
            Some(m) => Some(u32::try_from(m).ok().filter(|m| *m > 0)?),
        },
        uses: u32::try_from(r.uses).ok()?,
    };
    // A stored row is checked like a new one: a row that would be refused now never matches.
    let ok = valid_tool(&g.tool)
        && !g.pins.is_empty()
        && g.pins.len() <= MAX_PINS
        && g.pins
            .iter()
            .all(|p| valid_pointer(&p.pointer) && pinnable(&p.value))
        && g.created_ms <= now_ms
        && g.expires_ms <= g.created_ms + u64::from(cap.clamp(1, CAP_MINUTES)) * 60_000;
    ok.then_some(g)
}

/// An event to record once the hook has its reply.
type Note = (SessionId, &'static str, Value);

impl crate::Orchestrator {
    fn grant_now_ms(&self) -> u64 {
        u64::try_from(self.d.clock.now()).unwrap_or(0) * 1000
    }

    /// The configured cap in ms: lowering `grants.max_minutes` also shortens live grants.
    fn grant_cap_ms(&self) -> u64 {
        u64::from(cap_minutes(Some(self.cfg().grants.max_minutes))) * 60_000
    }

    /// Live at `now` under the configured cap.
    fn grant_live(&self, g: &Grant, now: u64, cap_ms: u64) -> bool {
        g.live(now) && now < g.created_ms.saturating_add(cap_ms)
    }

    fn flagged(&self, v: &str) -> bool {
        self.d.redactor.redact(v) != v
    }

    /// Live grants of this run, oldest first.
    pub fn live_grants(&self) -> Vec<Grant> {
        let (now, cap) = (self.grant_now_ms(), self.grant_cap_ms());
        lock(&self.grants.list)
            .iter()
            .filter(|g| self.grant_live(g, now, cap))
            .cloned()
            .collect()
    }

    /// The MCP call session `id` waits on, when its prompt was reported by the hook.
    pub fn grant_pending(&self, id: &SessionId) -> Option<Pending> {
        lock(&self.grants.pending).get(id).cloned()
    }

    /// Why session `id` cannot get a grant now, in words; `None` when it can.
    pub fn grant_unavailable(&self, id: &SessionId) -> Option<&'static str> {
        if !self.cfg().grants.enabled {
            return Some("grants are off (grants.enabled = false)");
        }
        {
            let g = crate::orchestrator::lock(&self.live);
            let Some(l) = g.get(id) else {
                return Some("grants need a running local claude session");
            };
            if l.agent != neil_core::Agent::Claude {
                return Some("grants need claude: opencode has no hook layer");
            }
            if l.hook_nonce.is_none() {
                return Some("this session has no hook layer (started before this run of Neil)");
            }
        }
        if self.grant_pending(id).is_none() {
            return Some("no MCP tool prompt is waiting in this session");
        }
        None
    }

    /// Creates a grant from the local terminal UI and answers the waiting prompt "Yes" once
    /// (never "don't ask again"). The grant can only pin values of the call that is waiting:
    /// it never covers more than what the person sees. Returns the status line.
    pub async fn create_grant(
        &self,
        spec: Spec,
        via: neil_board::Surface,
    ) -> Result<String, String> {
        if self.allow(via, neil_board::Verb::Grant).is_err() {
            return Err(Refused::Surface.to_string());
        }
        let cfg = self.cfg();
        if !cfg.grants.enabled {
            return Err(Refused::Disabled.to_string());
        }
        if let Some(why) = self.grant_unavailable(&spec.session) {
            return Err(why.into());
        }
        let pending = self
            .grant_pending(&spec.session)
            .ok_or(Refused::Session.to_string())?;
        if pending.tool != spec.tool {
            return Err("the waiting prompt is for another tool".into());
        }
        for p in &spec.pins {
            let seen = pending
                .args
                .iter()
                .any(|a| a.ok && a.pin.pointer == p.pointer && a.pin.value == p.value);
            if !seen {
                return Err(format!("{} is not a value of the waiting call", p.pointer));
            }
        }
        // The waiting call must be the one on screen: a report from the session's own
        // processes (they inherit the nonce) or a stale one never makes a grant.
        self.prompt_check(&spec.session, &spec.tool, &spec.pins)?;
        let now = self.grant_now_ms();
        let held = lock(&self.grants.list)
            .iter()
            .filter(|g| g.session == spec.session && g.live(now))
            .count();
        if held >= MAX_PER_SESSION {
            return Err("this session holds too many grants; revoke one first".into());
        }
        let id = uuid::Uuid::now_v7().to_string();
        let g = spec
            .build(id, now, cap_minutes(Some(cfg.grants.max_minutes)), |v| {
                self.flagged(v)
            })
            .map_err(|e| e.to_string())?;
        self.dbw(&g.session, self.d.db.grant_put(&row_of(&g)))
            .ok_or("the grant could not be stored")?;
        lock(&self.grants.list).push(g.clone());
        self.emit(&g.session, "grant.created", g.event_data()).await;
        let line = format!("Granted {}", g.sentence(now));
        match self.yes_once(&g.session, &g.tool, &g.pins).await {
            Ok(()) => Ok(line),
            Err(e) => Ok(format!("{line}; answer the waiting prompt yourself ({e})")),
        }
    }

    /// Types "1" (Yes, once) into the waiting MCP prompt of `id`, only when the screen shows
    /// an MCP prompt for `tool`'s server whose option 1 is exactly "Yes" and every pinned
    /// value is on screen. Everything doubtful is refused (the prompt stays for the person).
    /// `Ok` when session `id`'s screen shows, as its pending anchored prompt, the MCP prompt
    /// of `tool` with every pinned value, and option 1 is exactly "Yes" ([`prompt_shows`]).
    fn prompt_check(&self, id: &SessionId, tool: &str, pins: &[Pin]) -> Result<(), String> {
        let live = crate::orchestrator::lock(&self.live);
        let l = live.get(id).ok_or("the session ended")?;
        let vt = crate::orchestrator::lock(&l.vt);
        let d = neil_vt::decision::extract_vt(&**vt).ok_or("no prompt on screen")?;
        let yes = d
            .options
            .iter()
            .any(|o| o.number == 1 && option_words(&o.label) == "Yes");
        let option2 = d
            .options
            .iter()
            .find(|o| o.number == 2)
            .map(|o| o.label.as_str());
        let shows = prompt_shows(&vt.screen_text(), &d.question, option2, tool, pins);
        if d.has_option(1) && yes && shows {
            Ok(())
        } else {
            Err("the prompt on screen is not this call: answer it yourself".into())
        }
    }

    async fn yes_once(&self, id: &SessionId, tool: &str, pins: &[Pin]) -> Result<(), String> {
        use neil_runner::{Answer, MenuDigit};
        let (g, _) = self
            .issue_guard_with_question(id)
            .map_err(|e| e.to_string())?;
        self.prompt_check(id, tool, pins)?;
        let one = MenuDigit::new(1).ok_or("menu digit")?;
        self.answer(g, Answer::Option(one), neil_board::Surface::Local)
            .await
            .map_err(|e| e.to_string())
    }

    /// Revokes one grant at once (revoking only narrows: no confirm). `true` when it was live.
    pub async fn revoke_grant(&self, id: &str) -> bool {
        let g = {
            let mut l = lock(&self.grants.list);
            let i = l.iter().position(|g| g.id == id);
            i.map(|i| l.remove(i))
        };
        let Some(g) = g else { return false };
        self.dbw(&g.session, self.d.db.grant_remove(&g.id));
        self.emit(&g.session, "grant.revoked", g.event_data()).await;
        true
    }

    /// Revokes every grant; how many.
    pub async fn revoke_all_grants(&self) -> usize {
        let all = std::mem::take(&mut *lock(&self.grants.list));
        for g in &all {
            self.dbw(&g.session, self.d.db.grant_remove(&g.id));
            self.emit(&g.session, "grant.revoked", g.event_data()).await;
        }
        all.len()
    }

    /// Drops the grants and the pending call of session `id` (it ended).
    pub(crate) async fn end_grants(&self, id: &SessionId, reason: &str) {
        lock(&self.grants.pending).remove(id);
        let gone: Vec<Grant> = {
            let mut l = lock(&self.grants.list);
            let (gone, keep) = std::mem::take(&mut *l)
                .into_iter()
                .partition(|g| &g.session == id);
            *l = keep;
            gone
        };
        if gone.is_empty() {
            return;
        }
        self.dbw(id, self.d.db.grants_remove_session(id.as_str()));
        for g in gone {
            let mut data = g.event_data();
            data["reason"] = reason.into();
            self.emit(id, "grant.expired", data).await;
        }
    }

    /// Drops expired and used-up grants.
    async fn expire_grants(&self) {
        let (now, cap) = (self.grant_now_ms(), self.grant_cap_ms());
        let gone: Vec<Grant> = {
            let mut l = lock(&self.grants.list);
            let (keep, gone) = std::mem::take(&mut *l)
                .into_iter()
                .partition(|g| self.grant_live(g, now, cap));
            *l = keep;
            gone
        };
        for g in gone {
            self.dbw(&g.session, self.d.db.grant_remove(&g.id));
            let mut data = g.event_data();
            data["reason"] = if now >= g.expires_ms {
                "expired"
            } else {
                "use limit"
            }
            .into();
            self.emit(&g.session, "grant.expired", data).await;
        }
    }

    /// Start of a run: rows of ended sessions and expired rows go; the rest become live only
    /// for a session of this run with a hook nonce. A session kept across a restart lost its
    /// nonce, so its grants could never match again: they are deleted and reported.
    pub(crate) async fn load_grants(&self) {
        let now = self.grant_now_ms();
        let db = &self.d.db;
        let _ = db.track(db.grants_prune(now as i64));
        let rows = db.track(db.grants()).unwrap_or_default();
        for r in rows {
            let cap = cap_minutes(Some(self.cfg().grants.max_minutes));
            let g = grant_of(&r, now, cap);
            let usable = g.as_ref().is_some_and(|g| {
                g.live(now)
                    && crate::orchestrator::lock(&self.live)
                        .get(&g.session)
                        .is_some_and(|l| l.hook_nonce.is_some())
            });
            match g {
                Some(g) if usable => lock(&self.grants.list).push(g),
                _ => {
                    let _ = db.track(db.grant_remove(&r.id));
                    if let Some(g) = g {
                        let mut data = g.event_data();
                        data["reason"] = "restart".into();
                        self.emit(&g.session, "grant.expired", data).await;
                    }
                }
            }
        }
    }

    /// Pure apart from the in-memory state. One hook request: `true` only when a live grant
    /// of that very session (right nonce) matches a `PreToolUse` call. A `PermissionRequest`
    /// report keeps the waiting call for the dialog and is never answered with `true`.
    pub(crate) fn grant_decide(&self, line: &[u8]) -> (bool, Option<Note>) {
        let Some(r) = parse_request(line) else {
            return (false, None);
        };
        let Ok(id) = r.session.parse::<SessionId>() else {
            return (false, None);
        };
        let known = crate::orchestrator::lock(&self.live)
            .get(&id)
            .is_some_and(|l| {
                l.agent == neil_core::Agent::Claude
                    && l.hook_nonce
                        .as_deref()
                        .is_some_and(|n| ct_eq(n.as_bytes(), r.nonce.as_bytes()))
            });
        if !known {
            return (false, None);
        }
        let now = self.grant_now_ms();
        match r.ask {
            Ask::Prompt => {
                if !self.cfg().grants.enabled {
                    return (false, None);
                }
                let args = args_of(&r.input, |v| self.flagged(v));
                let p = Pending {
                    tool: r.tool,
                    args,
                    at_ms: now,
                };
                lock(&self.grants.pending).insert(id, p);
                (false, None)
            }
            Ask::Pre => {
                // A new call: whatever prompt was waiting before is over.
                lock(&self.grants.pending).remove(&id);
                if !self.cfg().grants.enabled {
                    return (false, None);
                }
                let cap = self.grant_cap_ms();
                let mut l = lock(&self.grants.list);
                let Some(g) = l.iter_mut().find(|g| {
                    g.matches(&id, &r.tool, &r.input, now) && now < g.created_ms.saturating_add(cap)
                }) else {
                    return (false, None);
                };
                g.uses += 1;
                let mut data = g.event_data();
                data["first"] = (g.uses == 1).into();
                (true, Some((id, "grant.used", data)))
            }
        }
    }

    /// Serves the grant socket until `stop` (0600 in the 0700 hooks dir). Each request gets
    /// at most [`HOOK_BUDGET_MS`] in all; a slow or broken client is dropped.
    #[cfg(unix)]
    pub(crate) async fn grant_loop(
        self: std::sync::Arc<Self>,
        stop: tokio_util::sync::CancellationToken,
    ) {
        use std::os::unix::fs::PermissionsExt;
        let mut rx = self.recovered.subscribe();
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = rx.wait_for(|v| *v) => {}
        }
        self.load_grants().await;
        let Some(sock) = self.grant_sock() else {
            return;
        };
        let path = sock.clone();
        let bound = tokio::task::spawn_blocking(move || {
            let _ = std::fs::remove_file(&path);
            let l = std::os::unix::net::UnixListener::bind(&path)?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            l.set_nonblocking(true)?;
            Ok::<_, std::io::Error>(l)
        })
        .await;
        let l = match bound.map(|r| r.and_then(tokio::net::UnixListener::from_std)) {
            Ok(Ok(l)) => l,
            e => {
                tracing::debug!("grant socket: {:?}", e.map(|r| r.err()));
                return;
            }
        };
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
        let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(MAX_CONNS));
        loop {
            tokio::select! {
                _ = stop.cancelled() => break,
                _ = tick.tick() => self.expire_grants().await,
                r = l.accept() => match r {
                    // Each connection on its own task (a slow client never holds the
                    // others), at most MAX_CONNS at once; beyond that a client is dropped and
                    // its hook prints nothing.
                    Ok((s, _)) => {
                        let Ok(slot) = slots.clone().try_acquire_owned() else {
                            continue;
                        };
                        let me = self.clone();
                        tokio::spawn(async move {
                            me.grant_conn(s).await;
                            drop(slot);
                        });
                    }
                    Err(_) => tokio::time::sleep(std::time::Duration::from_millis(100)).await,
                },
            }
        }
        drop(l);
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(sock)).await;
    }

    #[cfg(not(unix))]
    pub(crate) async fn grant_loop(
        self: std::sync::Arc<Self>,
        _: tokio_util::sync::CancellationToken,
    ) {
    }

    #[cfg(unix)]
    async fn grant_conn(&self, mut s: tokio::net::UnixStream) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let budget = std::time::Duration::from_millis(HOOK_BUDGET_MS);
        let read = async {
            let mut buf = Vec::with_capacity(1024);
            let mut chunk = [0u8; 4096];
            loop {
                let n = s.read(&mut chunk).await.ok()?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() >= MAX_REQUEST {
                    return None;
                }
                if buf.ends_with(b"\n") {
                    break;
                }
            }
            Some(buf)
        };
        let Ok(Some(buf)) = tokio::time::timeout(budget, read).await else {
            return;
        };
        let line = buf.strip_suffix(b"\n").unwrap_or(&buf);
        let (allow, note) = self.grant_decide(line);
        let reply = if allow { REPLY_ALLOW } else { REPLY_NO };
        let _ = tokio::time::timeout(budget, s.write_all(reply)).await;
        drop(s);
        if let Some((id, kind, data)) = note {
            if let Some(g) = data["grant"].as_str() {
                let uses = data["uses"].as_i64().unwrap_or(0);
                self.dbw(&id, self.d.db.grant_used(g, uses));
            }
            self.emit(&id, kind, data).await;
        }
    }
}

/// A menu label without its number: `1. Yes` → `Yes`.
fn option_words(label: &str) -> &str {
    let l = label.trim();
    l.split_once(". ")
        .filter(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .map_or(l, |(_, w)| w.trim())
}

/// Constant-time equality (the nonce is a secret of the session).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The hook helper's side (`neil hook-grant`). Blocking, bounded by [`HOOK_BUDGET_MS`] in
/// all: reads the hook JSON from `stdin` (at most [`MAX_REQUEST`] bytes), asks Neil on
/// `sock` and returns what to print: [`PRE_ALLOW`] only when Neil answered "allow" to a
/// `PreToolUse` request; `None` (print nothing) in every other case.
#[cfg(unix)]
pub fn hook_client(
    session: &str,
    nonce: &str,
    sock: &std::path::Path,
    stdin: &mut dyn std::io::Read,
) -> Option<&'static str> {
    use std::io::{Read, Write};
    let start = std::time::Instant::now();
    let budget = std::time::Duration::from_millis(HOOK_BUDGET_MS);
    let left = || budget.checked_sub(start.elapsed()).filter(|d| !d.is_zero());
    let mut raw = Vec::new();
    stdin.take(MAX_REQUEST as u64).read_to_end(&mut raw).ok()?;
    let hook: Value = serde_json::from_slice(&raw).ok()?;
    let pre = hook.get("hook_event_name")?.as_str()? == "PreToolUse";
    let line = request_line(session, nonce, &hook)?;
    let sock = sock.to_path_buf();
    // On its own thread: `connect` has no timeout and can block on a full backlog. The
    // helper gives up when the budget is spent; the process then exits with the thread.
    let (tx, rx) = std::sync::mpsc::channel();
    let deadline = start + budget;
    std::thread::spawn(move || {
        let left = || deadline.checked_duration_since(std::time::Instant::now());
        let ask = || -> Option<bool> {
            let mut s = std::os::unix::net::UnixStream::connect(&sock).ok()?;
            s.set_write_timeout(Some(left()?)).ok()?;
            s.write_all(line.as_bytes()).ok()?;
            s.write_all(b"\n").ok()?;
            let mut reply = [0u8; 16];
            let mut got = 0;
            while got < reply.len() {
                s.set_read_timeout(Some(left()?)).ok()?;
                match s.read(&mut reply[got..]) {
                    Ok(0) => break,
                    Ok(n) => got += n,
                    Err(_) => return None,
                }
                if reply[..got].ends_with(b"\n") {
                    break;
                }
            }
            Some(&reply[..got] == REPLY_ALLOW)
        };
        let _ = tx.send(ask().unwrap_or(false));
    });
    let allowed = rx.recv_timeout(left()?).ok()?;
    left()?;
    (pre && allowed).then_some(PRE_ALLOW)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sid() -> SessionId {
        SessionId::new()
    }
    fn pin(p: &str, v: Value) -> Pin {
        Pin {
            pointer: p.into(),
            value: v,
        }
    }
    fn spec(s: &SessionId) -> Spec {
        Spec {
            session: s.clone(),
            tool: "mcp__slack__post_message".into(),
            pins: vec![pin("/channel", json!("C123"))],
            minutes: Some(60),
            max_uses: None,
        }
    }
    fn never(_: &str) -> bool {
        false
    }

    #[test]
    fn tool_must_be_exact_mcp() {
        assert!(valid_tool("mcp__slack__post_message"));
        for bad in [
            "Bash",
            "mcp__slack__*",
            "mcp__.*",
            "mcp__slack",
            "mcp____x",
            "mcp__a__",
            "mcp__a b__c",
            "Write",
        ] {
            assert!(!valid_tool(bad), "{bad}");
        }
    }

    #[test]
    fn build_refuses_out_of_scope() {
        let s = sid();
        let b = |sp: Spec| sp.build("g".into(), 0, CAP_MINUTES, never);
        assert!(b(spec(&s)).is_ok());
        assert_eq!(
            b(Spec {
                pins: vec![],
                ..spec(&s)
            }),
            Err(Refused::NoPin)
        );
        assert_eq!(
            b(Spec {
                tool: "mcp__slack__*".into(),
                ..spec(&s)
            }),
            Err(Refused::Tool)
        );
        assert_eq!(
            b(Spec {
                minutes: Some(481),
                ..spec(&s)
            }),
            Err(Refused::Duration(480))
        );
        assert_eq!(
            b(Spec {
                max_uses: Some(0),
                ..spec(&s)
            }),
            Err(Refused::Uses)
        );
        for v in [
            json!(null),
            json!({"a": 1}),
            json!([1]),
            json!(""),
            json!("x".repeat(201)),
        ] {
            assert!(matches!(
                b(Spec {
                    pins: vec![pin("/channel", v)],
                    ..spec(&s)
                }),
                Err(Refused::Value(_))
            ));
        }
        assert!(matches!(
            b(Spec {
                pins: vec![pin("", json!("x"))],
                ..spec(&s)
            }),
            Err(Refused::Value(_))
        ));
        assert!(matches!(
            b(Spec {
                pins: vec![pin("/a", json!(1)), pin("/a", json!(1))],
                ..spec(&s)
            }),
            Err(Refused::Twice(_))
        ));
        let flag = |v: &str| v.starts_with("ghp_");
        assert!(matches!(
            Spec {
                pins: vec![pin("/token", json!("ghp_abcdefabcdefabcdefabcdef"))],
                ..spec(&s)
            }
            .build("g".into(), 0, 480, flag),
            Err(Refused::Secret(_))
        ));
    }

    #[test]
    fn config_only_lowers_the_cap() {
        assert_eq!(cap_minutes(None), 480);
        assert_eq!(cap_minutes(Some(10_000)), 480);
        assert_eq!(cap_minutes(Some(30)), 30);
        assert_eq!(cap_minutes(Some(0)), 1);
        let s = sid();
        // "Until the session ends" is the cap.
        let g = Spec {
            minutes: None,
            ..spec(&s)
        }
        .build("g".into(), 0, cap_minutes(Some(30)), never)
        .unwrap();
        assert_eq!(g.expires_ms, 30 * 60_000);
        // A cap passed above 8 h is still 8 h.
        let g = Spec {
            minutes: None,
            ..spec(&s)
        }
        .build("g".into(), 0, 100_000, never)
        .unwrap();
        assert_eq!(g.expires_ms, 480 * 60_000);
    }

    #[test]
    fn matching_is_exact() {
        let s = sid();
        let mut g = Spec {
            pins: vec![
                pin("/channel", json!("C123")),
                pin("/thread/ts", json!(171)),
            ],
            max_uses: Some(2),
            ..spec(&s)
        }
        .build("g".into(), 1000, 480, never)
        .unwrap();
        let ok = json!({"channel": "C123", "thread": {"ts": 171}, "text": "anything"});
        let t = "mcp__slack__post_message";
        assert!(g.matches(&s, t, &ok, 1000));
        assert!(!g.matches(&sid(), t, &ok, 1000), "other session");
        assert!(!g.matches(&s, "mcp__slack__delete_message", &ok, 1000));
        assert!(!g.matches(
            &s,
            t,
            &json!({"channel": "C124", "thread": {"ts": 171}}),
            1000
        ));
        assert!(!g.matches(
            &s,
            t,
            &json!({"channel": "C123", "thread": {"ts": "171"}}),
            1000
        ));
        assert!(
            !g.matches(&s, t, &json!({"channel": "C123"}), 1000),
            "missing"
        );
        assert!(!g.matches(&s, t, &json!("C123"), 1000));
        assert!(!g.matches(&s, t, &ok, g.expires_ms), "expired");
        g.uses = 2;
        assert!(!g.matches(&s, t, &ok, 1000), "use limit");
    }

    #[test]
    fn args_suggest_ids_and_drop_secrets() {
        let input = json!({
            "channel": "C123", "text": "hello\nworld", "thread": {"ts": "171.2"},
            "token": "ghp_secretsecretsecret", "count": 3, "list": [1, 2]
        });
        let a = args_of(&input, |v| v.starts_with("ghp_"));
        let by = |p: &str| a.iter().find(|x| x.pin.pointer == p).unwrap();
        assert!(by("/channel").suggested);
        assert!(by("/thread/ts").suggested);
        assert!(!by("/text").ok && by("/text").pin.value.is_null());
        assert!(!by("/token").ok && by("/token").pin.value.is_null());
        assert!(by("/count").ok && !by("/count").suggested);
        assert!(a.iter().all(|x| x.pin.pointer != "/list"));
    }

    #[test]
    fn request_round_trip() {
        let hook = json!({"hook_event_name": "PreToolUse", "tool_name": "mcp__a__b",
            "tool_input": {"channel": "C1"}, "session_id": "x"});
        let l = request_line("s-1", "00ff", &hook).unwrap();
        assert!(!l.contains('\n'));
        let r = parse_request(l.as_bytes()).unwrap();
        assert_eq!((r.ask, r.tool.as_str()), (Ask::Pre, "mcp__a__b"));
        assert_eq!(r.input, json!({"channel": "C1"}));
        let p = json!({"hook_event_name": "PermissionRequest", "tool_name": "mcp__a__b"});
        assert_eq!(
            parse_request(request_line("s", "n", &p).unwrap().as_bytes())
                .unwrap()
                .ask,
            Ask::Prompt
        );
        for bad in [
            json!({"hook_event_name": "PreToolUse", "tool_name": "Bash"}),
            json!({"hook_event_name": "Stop", "tool_name": "mcp__a__b"}),
            json!({"tool_name": "mcp__a__b"}),
        ] {
            assert_eq!(request_line("s", "n", &bad), None);
        }
        assert_eq!(request_line("a b", "n", &hook), None);
        assert_eq!(parse_request(b"{}"), None);
        assert_eq!(parse_request(b"\xff"), None);
        assert_eq!(parse_request(&vec![b' '; MAX_REQUEST]), None);
    }

    #[test]
    fn sentence_names_only_pins() {
        let s = sid();
        let g = spec(&s).build("g".into(), 0, 480, never).unwrap();
        assert_eq!(
            g.sentence(0),
            "slack · post_message with channel C123, 60 min left, 0 uses"
        );
        assert!(!g.event_data().to_string().contains("text"));
    }

    const SCREEN: &str = " Tool use\n demo — Post Tool: (MCP)\n\n channel: \"C123\"\n text: \"hi\"\n\n Do you want to proceed?\n ❯ 1. Yes\n";
    const OPT2: &str = "2. Yes, and don't ask again for demo — Post commands in /work";

    #[test]
    fn prompt_block_must_show_this_call() {
        let pins = [pin("/channel", json!("C123"))];
        let q = "Do you want to proceed?";
        let t = "mcp__demo__post";
        assert!(prompt_shows(SCREEN, q, Some(OPT2), t, &pins));
        // Another value, another server, no option 2, a value only in the text.
        assert!(!prompt_shows(
            SCREEN,
            q,
            Some(OPT2),
            t,
            &[pin("/channel", json!("C124"))]
        ));
        assert!(!prompt_shows(
            SCREEN,
            q,
            Some(OPT2),
            "mcp__dem__post",
            &pins
        ));
        assert!(!prompt_shows(SCREEN, q, None, t, &pins));
        assert!(!prompt_shows(
            SCREEN,
            q,
            Some(OPT2),
            t,
            &[pin("/channel", json!("hi"))]
        ));
        // A Bash prompt under an old MCP line of the transcript.
        let bash = format!(
            "{}\n ⏺ demo - post (MCP)(channel: \"C123\")\n────────\n Bash command\n rm -rf build\n\n Do you want to proceed?\n ❯ 1. Yes\n",
            "earlier output"
        );
        assert!(!prompt_shows(
            &bash,
            q,
            Some("2. Yes, and don't ask again for rm commands"),
            t,
            &pins
        ));
    }

    #[test]
    fn lookup_walks_objects_only() {
        let v = json!({"a": {"0": "x", "b~/c": 1}, "l": ["x"]});
        assert_eq!(lookup(&v, "/a/0"), Some(&json!("x")));
        assert_eq!(lookup(&v, "/a/b~0~1c"), Some(&json!(1)));
        assert_eq!(lookup(&v, "/l/0"), None, "no array index");
        assert_eq!(lookup(&json!({"a": ["x"]}), "/a/0"), None);
        assert_eq!(lookup(&v, ""), None);
    }

    #[test]
    fn stored_rows_are_checked_again() {
        let s = sid();
        let g = spec(&s).build("g".into(), 1000, 480, never).unwrap();
        let ok = row_of(&g);
        assert!(grant_of(&ok, 2000, 480).is_some());
        assert!(grant_of(&ok, 500, 480).is_none(), "made in the future");
        assert!(grant_of(&ok, 2000, 30).is_none(), "longer than the cap now");
        let neg = neil_storage::GrantRow {
            max_uses: Some(-1),
            ..ok.clone()
        };
        assert!(grant_of(&neg, 2000, 480).is_none());
        let zero = neil_storage::GrantRow {
            max_uses: Some(0),
            ..ok
        };
        assert!(grant_of(&zero, 2000, 480).is_none());
    }
}
