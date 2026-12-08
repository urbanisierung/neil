//! Cloud sessions as the `claude` CLI lists them (docs/design/cloud-api.md, Route A). Pure:
//! request lines, answer parsing, state mapping and the adoption rules. The process that talks
//! to the CLI lives in `neil-backend::cloud_host`. Neil reads no token here or there: the CLI
//! uses its own login.
//!
//! The requests are `@internal` in the CLI, so every field is optional, an unknown word maps to
//! "unknown", and a line that does not parse is "no answer", never a panic.

use serde_json::{Value, json};

/// Most characters of a title Neil keeps.
pub const MAX_TITLE: usize = 200;
/// Most rows of one answer Neil reads (the service sends 200 a page).
pub const MAX_ROWS: usize = 1000;
/// Most pages of one poll.
pub const MAX_PAGES: usize = 5;
/// `origin` of a session that another session started.
pub const ORIGIN_CHILD: &str = "claude_code_mcp_seed";
/// Most characters of `status_detail`, `recap` and `pending_action` Neil keeps.
pub const MAX_DETAIL: usize = 500;
/// Most characters of one transcript entry's text Neil keeps.
pub const MAX_ENTRY_TEXT: usize = 16 * 1024;

/// One control request line (no trailing newline). `request` is the inner object.
fn envelope(request_id: &str, request: Value) -> String {
    json!({"type": "control_request", "request_id": request_id, "request": request}).to_string()
}

/// `list_cloud_sessions`: the first page, or the page after `cursor`.
pub fn list_request(request_id: &str, cursor: Option<&str>) -> String {
    let mut r = json!({"subtype": "list_cloud_sessions"});
    if let Some(c) = cursor {
        r["cursor"] = Value::from(c);
    }
    envelope(request_id, r)
}

/// `get_cloud_session`. `None` for an id that is not a session id.
pub fn get_request(request_id: &str, session_id: &str) -> Option<String> {
    crate::claude_ai::valid_session_id(session_id).then(|| {
        envelope(
            request_id,
            json!({"subtype": "get_cloud_session", "session_id": session_id}),
        )
    })
}

/// `get_cloud_session_transcript`, one page of at most `limit` (1..=1000) entries.
pub fn transcript_request(
    request_id: &str,
    session_id: &str,
    cursor: Option<&str>,
    limit: u32,
) -> Option<String> {
    if !crate::claude_ai::valid_session_id(session_id) {
        return None;
    }
    let mut r = json!({
        "subtype": "get_cloud_session_transcript",
        "session_id": session_id,
        "limit": limit.clamp(1, 1000),
    });
    if let Some(c) = cursor {
        r["cursor"] = Value::from(c);
    }
    Some(envelope(request_id, r))
}

/// `get_usage`: the login's plan usage (experimental in the CLI; parse with
/// [`crate::limits::usage_from_value`]). The CLI answers from its own login.
pub fn usage_request(request_id: &str) -> String {
    envelope(request_id, json!({"subtype": "get_usage"}))
}

/// The `get_usage` body in `line`, `None` when the line is not the answer to `request_id`.
/// `Err` is an error envelope (a CLI without the request).
pub fn parse_usage_answer(line: &str, request_id: &str) -> Option<Result<Value, Unavailable>> {
    Some(match response_for(line, request_id)? {
        Ok(body) if body.is_object() => Ok(body),
        _ => Err(Unavailable::Unsupported),
    })
}

/// Why the CLI did not serve the list. `hint` is the one line Setup status shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unavailable {
    /// `not_signed_in` / `sign_in_expired`.
    NotSignedIn,
    /// `policy` / `policy_unverified` / `forbidden`: the organization refuses cloud sessions.
    Policy,
    /// `provider`: the login is an API key, Bedrock or Vertex, not claude.ai.
    Provider,
    /// `temporarily_unavailable` / `failed` / `nonessential_traffic`: try again later.
    Temporary,
    /// The CLI answered with an error envelope or a reason Neil does not know: most likely a
    /// CLI version without these requests.
    Unsupported,
}

impl Unavailable {
    pub fn from_reason(reason: &str) -> Self {
        match reason {
            "not_signed_in" | "sign_in_expired" => Self::NotSignedIn,
            "policy" | "policy_unverified" | "forbidden" => Self::Policy,
            "provider" => Self::Provider,
            "temporarily_unavailable" | "failed" | "nonessential_traffic" => Self::Temporary,
            _ => Self::Unsupported,
        }
    }

    /// True when a later poll can succeed without the user doing anything.
    pub fn retry(self) -> bool {
        self == Self::Temporary
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::NotSignedIn => "Not signed in: run `claude` and /login.",
            Self::Policy => "Your organization turned cloud sessions off for this login.",
            Self::Provider => "Cloud sessions need a claude.ai login (not an API key).",
            Self::Temporary => "The cloud service did not answer. Neil tries again later.",
            Self::Unsupported => "This `claude` version does not list cloud sessions. Update it.",
        }
    }
}

/// One cloud session of the list. Text fields are from the service: plain text, never markup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudSession {
    /// Passed [`crate::claude_ai::valid_session_id`].
    pub id: String,
    /// Cleaned by [`clean_text`]; empty when the session has no title.
    pub title: String,
    /// `active`, `archived`, `paused`, … (the service's word; empty when absent).
    pub lifecycle: String,
    /// `idle`, `running`, `requires_action`, … (the service's word; empty when absent).
    pub worker: String,
    /// Some(true) = a machine is connected.
    pub connected: Option<bool>,
    /// Where the session was begun: `web_claude_ai`, `ios`, `claude_code_cli`, ….
    pub origin: String,
    /// A valid session id, when the session has a parent and was not detached from it.
    pub parent: Option<String>,
    /// `owner/name`, when it is one.
    pub repo: Option<String>,
    /// The branch the session works on (`current_branch`, else `branch`), when it is a safe ref.
    pub branch: Option<String>,
    pub created_at: Option<i64>,
    /// Sort by this (`last_event_at`, else `updated_at`, else `created_at`).
    pub last_event_at: Option<i64>,
    /// `blocked`, `waiting`, `completed`, `review_ready`, `failed` (empty when absent).
    pub status_category: String,
    pub needs_action: bool,
    /// `summary.status_detail`: what the session says it waits for. Cleaned by [`clean_text`],
    /// at most [`MAX_DETAIL`] characters; not redacted here (the caller redacts).
    pub status_detail: String,
    /// `external_metadata.recap` (a string or `{text|summary}`), cleaned like `status_detail`.
    pub recap: String,
    /// `pending_action` (a string or `{description|title|message|text}`), cleaned likewise.
    pub pending_action: String,
    /// The scheduled task (routine) that started the session, when it is a safe word.
    pub trigger_id: Option<String>,
    /// When the session finished (`completed_at`).
    pub completed_at: Option<i64>,
}

/// One page of the list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListPage {
    pub sessions: Vec<CloudSession>,
    /// Send it as the next `cursor`; `None` ends the list.
    pub next_cursor: Option<String>,
    /// Rows the page held that Neil dropped (no valid id).
    pub dropped: usize,
}

/// What a control response line says about a list request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListAnswer {
    Ok(ListPage),
    Unavailable(Unavailable),
}

/// The inner answer of the control response line for `request_id`, `None` for any other line
/// (other request, other message type, not JSON). `Err` is an error envelope.
pub fn response_for(line: &str, request_id: &str) -> Option<Result<Value, ()>> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v.get("type")?.as_str()? != "control_response" {
        return None;
    }
    let r = v.get("response")?;
    if r.get("request_id")?.as_str()? != request_id {
        return None;
    }
    Some(match r.get("subtype").and_then(Value::as_str) {
        Some("success") => Ok(r.get("response").cloned().unwrap_or(Value::Null)),
        _ => Err(()),
    })
}

/// The list answer in `line`, `None` when the line is not the answer to `request_id`.
pub fn parse_list(line: &str, request_id: &str) -> Option<ListAnswer> {
    Some(match response_for(line, request_id)? {
        Ok(body) => list_from(&body),
        Err(()) => ListAnswer::Unavailable(Unavailable::Unsupported),
    })
}

pub(crate) fn list_from(body: &Value) -> ListAnswer {
    match body.get("status").and_then(Value::as_str) {
        Some("ok") => {}
        Some("unavailable") => {
            let reason = body.get("reason").and_then(Value::as_str).unwrap_or("");
            return ListAnswer::Unavailable(Unavailable::from_reason(reason));
        }
        _ => return ListAnswer::Unavailable(Unavailable::Unsupported),
    }
    let rows = body
        .get("sessions")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut page = ListPage::default();
    for row in rows.iter().take(MAX_ROWS) {
        match session_from(row) {
            Some(s) => page.sessions.push(s),
            None => page.dropped += 1,
        }
    }
    page.dropped += rows.len().saturating_sub(MAX_ROWS);
    page.next_cursor = body
        .get("next_cursor")
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty() && c.len() <= 4096)
        .map(str::to_string);
    ListAnswer::Ok(page)
}

fn word(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .filter(|s| {
            s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
        .unwrap_or("")
        .to_string()
}

fn session_from(row: &Value) -> Option<CloudSession> {
    let id = row.get("id")?.as_str()?;
    if !crate::claude_ai::valid_session_id(id) {
        return None;
    }
    let summary = row.get("summary");
    let s = |k: &str| summary.and_then(|v| v.get(k));
    let detached = row
        .get("detached_from_parent_at")
        .is_some_and(|v| !v.is_null());
    let created_at = row.get("created_at").and_then(time_of);
    Some(CloudSession {
        id: id.to_string(),
        title: clean_text(
            row.get("title").and_then(Value::as_str).unwrap_or(""),
            MAX_TITLE,
        ),
        lifecycle: {
            let l = word(row, "lifecycle_status");
            if l.is_empty() { word(row, "status") } else { l }
        },
        worker: word(row, "worker_status"),
        connected: match row.get("connection_status").and_then(Value::as_str) {
            Some("connected") => Some(true),
            Some("disconnected") => Some(false),
            _ => None,
        },
        origin: word(row, "origin"),
        parent: row
            .get("parent_session_id")
            .and_then(Value::as_str)
            .filter(|p| !detached && *p != id && crate::claude_ai::valid_session_id(p))
            .map(str::to_string),
        repo: row.get("repository").and_then(repo_of),
        branch: ["current_branch", "branch"]
            .iter()
            .find_map(|k| row.get(*k).and_then(Value::as_str).filter(|b| safe_ref(b)))
            .map(str::to_string),
        created_at,
        last_event_at: ["last_event_at", "updated_at"]
            .iter()
            .find_map(|k| row.get(*k).and_then(time_of))
            .or(created_at),
        status_category: s("status_category")
            .and_then(Value::as_str)
            .filter(|c| c.len() <= 32 && c.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
            .unwrap_or("")
            .to_string(),
        needs_action: s("needs_action").is_some_and(|v| match v {
            Value::String(t) => !t.trim().is_empty(),
            Value::Bool(b) => *b,
            _ => false,
        }),
        status_detail: prose(s("status_detail"), &[]),
        recap: prose(
            row.pointer("/external_metadata/recap"),
            &["text", "summary", "content"],
        ),
        pending_action: prose(
            row.get("pending_action").or_else(|| s("pending_action")),
            &["description", "title", "message", "text", "summary"],
        ),
        trigger_id: Some(word(row, "trigger_id")).filter(|t| !t.is_empty()),
        completed_at: row.get("completed_at").and_then(time_of),
    })
}

/// Text of a field that is a string, or an object with one of `keys` as a string. Cleaned and
/// cut to [`MAX_DETAIL`]; empty for anything else.
fn prose(v: Option<&Value>, keys: &[&str]) -> String {
    let t = match v {
        Some(Value::String(t)) => t.as_str(),
        Some(o @ Value::Object(_)) => keys
            .iter()
            .find_map(|k| o.get(*k).and_then(Value::as_str))
            .unwrap_or(""),
        _ => "",
    };
    clean_text(t, MAX_DETAIL)
}

/// One entry of a cloud session transcript, reduced to what Neil reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TranscriptEntry {
    /// `assistant`, `user`, `system`, `attachment`, … (a safe word; empty when absent).
    pub kind: String,
    /// The text blocks joined by blank lines, line breaks kept, other controls removed, cut to
    /// [`MAX_ENTRY_TEXT`]. Tool calls and tool results are not text.
    pub text: String,
    /// `message.stop_reason` of an assistant entry (`end_turn`, `tool_use`, …).
    pub stop_reason: String,
    /// Unix seconds, when the entry has a time.
    pub at: Option<i64>,
    /// Artifacts found in this entry (links, `Artifact` tool results, session metadata).
    pub artifacts: Vec<crate::artifacts::Found>,
}

/// One transcript page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TranscriptPage {
    pub entries: Vec<TranscriptEntry>,
    pub next_cursor: Option<String>,
}

impl TranscriptPage {
    /// The newest assistant entry that has text: by time when every candidate has one, else the
    /// last in page order. (The page order is not known for sure: see roadmap-next 4.3.)
    pub fn last_assistant(&self) -> Option<&TranscriptEntry> {
        let c: Vec<_> = self
            .entries
            .iter()
            .filter(|e| e.kind == "assistant" && !e.text.is_empty())
            .collect();
        if !c.is_empty() && c.iter().all(|e| e.at.is_some()) {
            return c.into_iter().rev().max_by_key(|e| e.at);
        }
        c.last().copied()
    }
}

/// The transcript answer in `line`, `None` when the line is not the answer to `request_id`.
/// Lenient: the entry list is read from `entries`, `events`, `transcript`, `messages` or `data`.
pub fn parse_transcript(
    line: &str,
    request_id: &str,
) -> Option<Result<TranscriptPage, Unavailable>> {
    let body = match response_for(line, request_id)? {
        Ok(b) => b,
        Err(()) => return Some(Err(Unavailable::Unsupported)),
    };
    if body.get("status").and_then(Value::as_str) == Some("unavailable") {
        let reason = body.get("reason").and_then(Value::as_str).unwrap_or("");
        return Some(Err(Unavailable::from_reason(reason)));
    }
    let rows = ["entries", "events", "transcript", "messages", "data"]
        .iter()
        .find_map(|k| body.get(*k).and_then(Value::as_array))
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    // one scanner over the rows in page order, so a tool call pairs with its later result
    let mut scanner = crate::artifacts::Scanner::new();
    Some(Ok(TranscriptPage {
        entries: rows
            .iter()
            .take(MAX_ROWS)
            .map(|r| {
                let mut e = entry_from(r);
                e.artifacts = scanner.feed(r);
                e
            })
            .collect(),
        next_cursor: body
            .get("next_cursor")
            .and_then(Value::as_str)
            .filter(|c| !c.is_empty() && c.len() <= 4096)
            .map(str::to_string),
    }))
}

fn entry_from(row: &Value) -> TranscriptEntry {
    // some shapes wrap the entry: `{type, data|entry|event: {...}}`
    let inner = ["data", "entry", "event"]
        .iter()
        .find_map(|k| row.get(*k).filter(|v| v.is_object()))
        .filter(|v| v.get("message").is_some() || v.get("type").is_some())
        .unwrap_or(row);
    let kind = {
        let k = word(inner, "type");
        if k.is_empty() { word(row, "type") } else { k }
    };
    let msg = inner.get("message").unwrap_or(inner);
    let mut text = String::new();
    let mut add = |t: &str| {
        if !t.trim().is_empty() {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(t);
        }
    };
    match msg.get("content") {
        Some(Value::String(t)) => add(t),
        Some(Value::Array(blocks)) => {
            for b in blocks {
                match b {
                    Value::String(t) => add(t),
                    o if o.get("type").and_then(Value::as_str) == Some("text") => {
                        add(o.get("text").and_then(Value::as_str).unwrap_or(""))
                    }
                    _ => {}
                }
            }
        }
        _ => {
            if let Some(t) = inner.get("text").and_then(Value::as_str) {
                add(t)
            }
        }
    }
    TranscriptEntry {
        kind,
        text: clean_block(&text, MAX_ENTRY_TEXT),
        stop_reason: word(msg, "stop_reason"),
        at: ["timestamp", "created_at", "at"]
            .iter()
            .find_map(|k| inner.get(*k).or_else(|| row.get(*k)).and_then(time_of)),
        artifacts: Vec::new(),
    }
}

/// Service text that keeps its line breaks: `\r\n` becomes `\n`, a tab stays, every other control
/// and the invisible direction / zero-width marks are removed. Cut at `max` characters.
pub fn clean_block(s: &str, max: usize) -> String {
    s.replace("\r\n", "\n")
        .chars()
        .filter(|c| {
            matches!(c, '\n' | '\t')
                || !(c.is_control() || crate::text::is_invisible(*c))
        })
        .take(max)
        .collect()
}

/// Unix seconds of an RFC 3339 string, or of a number (seconds, or milliseconds when large).
fn time_of(v: &Value) -> Option<i64> {
    match v {
        Value::String(s) => {
            time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
                .ok()
                .map(time::OffsetDateTime::unix_timestamp)
        }
        Value::Number(n) => {
            let n = n.as_i64()?;
            (n > 0).then_some(if n > 100_000_000_000 { n / 1000 } else { n })
        }
        _ => None,
    }
}

fn slug_part(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s != "."
        && s != ".."
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// `owner/name` from the row's `repository`: a string (`owner/name`, or a github.com URL), or
/// an object with `full_name`, or `owner` (a string or `{login}`) and `name`.
fn repo_of(v: &Value) -> Option<String> {
    let full = match v {
        Value::String(s) => s.clone(),
        Value::Object(o) => match o.get("full_name").and_then(Value::as_str) {
            Some(f) => f.to_string(),
            None => {
                let owner = match o.get("owner")? {
                    Value::String(s) => s.as_str(),
                    w => w.get("login")?.as_str()?,
                };
                format!("{owner}/{}", o.get("name")?.as_str()?)
            }
        },
        _ => return None,
    };
    let full = full
        .strip_prefix("https://github.com/")
        .unwrap_or(&full)
        .trim_end_matches('/');
    let full = full.strip_suffix(".git").unwrap_or(full);
    let (owner, name) = full.split_once('/')?;
    (slug_part(owner) && slug_part(name)).then(|| format!("{owner}/{name}"))
}

/// A branch name that is safe to show and to hand to git as a ref: no leading `-`, no `..`,
/// no space or control, only `[A-Za-z0-9._/-]`, at most 200 bytes.
pub fn safe_ref(b: &str) -> bool {
    !b.is_empty()
        && b.len() <= 200
        && !b.starts_with('-')
        && !b.starts_with('/')
        && !b.ends_with('/')
        && !b.contains("..")
        && !b.contains("//")
        && b.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'/' | b'-'))
}

/// Service text as one plain line: controls and line breaks become spaces, runs of spaces
/// collapse, cut at `max` characters.
pub fn clean_text(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut space = true;
    for c in s.chars() {
        if crate::text::is_invisible(c) {
            continue;
        }
        let c = if c.is_control() || c.is_whitespace() {
            ' '
        } else {
            c
        };
        if c == ' ' {
            if space {
                continue;
            }
            space = true;
        } else {
            space = false;
        }
        out.push(c);
    }
    let out = out.trim_end();
    out.chars().take(max).collect()
}

impl CloudSession {
    pub fn archived(&self) -> bool {
        self.lifecycle == "archived"
    }

    /// True for a session that another session started.
    pub fn is_child(&self) -> bool {
        self.parent.is_some() || self.origin == ORIGIN_CHILD
    }

    /// The Neil state of this session. Order: archived, needs the user, failed, busy, finished,
    /// idle. An unknown worker word with nothing else known is `cloud_unknown`.
    pub fn state(&self) -> &'static str {
        if self.archived() {
            return "cloud_done";
        }
        if self.worker == "requires_action"
            || self.needs_action
            || matches!(self.status_category.as_str(), "blocked" | "waiting")
        {
            return "cloud_waiting";
        }
        if matches!(self.worker.as_str(), "running" | "working") {
            return "cloud_busy";
        }
        match self.status_category.as_str() {
            "failed" => return "cloud_failed",
            "completed" | "review_ready" => return "cloud_done",
            _ => {}
        }
        match self.worker.as_str() {
            "idle" => "cloud_idle",
            _ => "cloud_unknown",
        }
    }

    /// Whether Neil adds a row for this session when it has none: not archived, and its last
    /// event is younger than `max_age_secs` (a session with no time at all is not adopted).
    /// A session Neil already has a row for is always updated: that is not this rule.
    pub fn adoptable(&self, now: i64, max_age_secs: i64) -> bool {
        !self.archived()
            && self
                .last_event_at
                .is_some_and(|t| now.saturating_sub(t) < max_age_secs)
    }
}

/// Whether a poll stops after this page: no later page, or no row of it is adoptable (the list
/// is newest first, so the later pages are older still). An empty page with a cursor goes on:
/// "a page can be empty".
pub fn stop_after(page: &ListPage, now: i64, max_age_secs: i64) -> bool {
    page.next_cursor.is_none()
        || (!page.sessions.is_empty()
            && !page.sessions.iter().any(|s| s.adoptable(now, max_age_secs)))
}

/// Parent of each session for the tree, `(child id, parent id)`: only parents that are in
/// `sessions` too, and no cycles (a row that would close one is left at the top level).
pub fn parent_links(sessions: &[CloudSession]) -> Vec<(String, String)> {
    use std::collections::BTreeMap;
    let parent: BTreeMap<&str, &str> = sessions
        .iter()
        .filter_map(|s| Some((s.id.as_str(), s.parent.as_deref()?)))
        .filter(|(_, p)| sessions.iter().any(|s| s.id == *p))
        .collect();
    parent
        .iter()
        .filter(|(child, _)| {
            let mut at = **child;
            for _ in 0..=parent.len() {
                match parent.get(at) {
                    Some(p) if *p == **child => return false,
                    Some(p) => at = p,
                    None => return true,
                }
            }
            false
        })
        .map(|(c, p)| (c.to_string(), p.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_text_has_no_invisible_characters() {
        let evil = "ok\u{202E}evil\u{00AD}\u{061C}\u{180E}\u{E0041}\u{2066}!";
        assert_eq!(clean_text(evil, 100), "okevil!");
        assert_eq!(clean_block(evil, 100), "okevil!");
    }

    const A: &str = "session_01AAAAAAAAAAAAAAAAAAAAAA";
    const B: &str = "session_01BBBBBBBBBBBBBBBBBBBBBB";
    const C: &str = "session_01CCCCCCCCCCCCCCCCCCCCCC";

    fn line(id: &str, body: Value) -> String {
        json!({"type":"control_response","response":{"subtype":"success","request_id":id,"response":body}})
            .to_string()
    }

    fn page(rows: Value, cursor: Option<&str>) -> ListPage {
        let mut b = json!({"status":"ok","sessions":rows,"truncated":cursor.is_some()});
        if let Some(c) = cursor {
            b["next_cursor"] = c.into();
        }
        match parse_list(&line("r1", b), "r1") {
            Some(ListAnswer::Ok(p)) => p,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn requests_are_one_line_and_refuse_bad_ids() {
        let l = list_request("r1", Some("cur"));
        assert!(!l.contains('\n'));
        let v: Value = serde_json::from_str(&l).unwrap();
        assert_eq!(v["type"], "control_request");
        assert_eq!(v["request"]["subtype"], "list_cloud_sessions");
        assert_eq!(v["request"]["cursor"], "cur");
        assert!(list_request("r1", None).find("cursor").is_none());
        assert!(get_request("r", "x; rm -rf").is_none());
        assert!(get_request("r", A).is_some());
        let t: Value =
            serde_json::from_str(&transcript_request("r", A, None, 9999).unwrap()).unwrap();
        assert_eq!(t["request"]["limit"], 1000);
    }

    #[test]
    fn other_lines_are_not_the_answer() {
        assert!(parse_list("not json", "r1").is_none());
        assert!(parse_list(r#"{"type":"system","subtype":"init"}"#, "r1").is_none());
        assert!(parse_list(&line("r2", json!({"status":"ok"})), "r1").is_none());
    }

    #[test]
    fn unavailable_reasons_and_error_envelope() {
        let u = |r: &str| match parse_list(
            &line("r1", json!({"status":"unavailable","reason":r})),
            "r1",
        ) {
            Some(ListAnswer::Unavailable(u)) => u,
            o => panic!("{o:?}"),
        };
        assert_eq!(u("not_signed_in"), Unavailable::NotSignedIn);
        assert_eq!(u("sign_in_expired"), Unavailable::NotSignedIn);
        assert_eq!(u("policy"), Unavailable::Policy);
        assert_eq!(u("forbidden"), Unavailable::Policy);
        assert_eq!(u("provider"), Unavailable::Provider);
        assert_eq!(u("temporarily_unavailable"), Unavailable::Temporary);
        assert_eq!(u("something_new"), Unavailable::Unsupported);
        assert!(Unavailable::Temporary.retry() && !Unavailable::Policy.retry());
        let err = r#"{"type":"control_response","response":{"subtype":"error","request_id":"r1","error":"Unsupported control request subtype"}}"#;
        assert_eq!(
            parse_list(err, "r1"),
            Some(ListAnswer::Unavailable(Unavailable::Unsupported))
        );
        assert_eq!(
            parse_list(&line("r1", json!({"weird":1})), "r1"),
            Some(ListAnswer::Unavailable(Unavailable::Unsupported))
        );
    }

    #[test]
    fn row_fields_are_read_and_cleaned() {
        let p = page(
            json!([{
                "id": A, "title": "  fix\tthe \u{1b}[31m bug\n now  ",
                "lifecycle_status": "active", "worker_status": "running",
                "connection_status": "connected", "origin": "ios",
                "parent_session_id": B, "repository": "acme/app",
                "branch": "main", "current_branch": "claude/x-1",
                "created_at": "2026-12-04T10:00:00Z", "last_event_at": "2026-12-04T11:00:00Z",
                "summary": {"status_category": "review_ready", "needs_action": ""}
            }, {"id": "nope"}, {"title": "no id"}]),
            Some("next"),
        );
        assert_eq!(p.dropped, 2);
        assert_eq!(p.next_cursor.as_deref(), Some("next"));
        let s = &p.sessions[0];
        assert_eq!(s.title, "fix the [31m bug now");
        assert_eq!(
            (s.lifecycle.as_str(), s.worker.as_str()),
            ("active", "running")
        );
        assert_eq!(s.connected, Some(true));
        assert_eq!(s.parent.as_deref(), Some(B));
        assert_eq!(s.repo.as_deref(), Some("acme/app"));
        assert_eq!(s.branch.as_deref(), Some("claude/x-1"));
        assert_eq!(s.last_event_at, Some(1_796_382_000));
        assert_eq!(s.created_at, Some(1_796_378_400));
        assert!(!s.needs_action);
        assert_eq!(s.state(), "cloud_busy");
    }

    #[test]
    fn repository_shapes_and_unsafe_values() {
        let r = |v: Value| {
            page(json!([{"id": A, "repository": v}]), None).sessions[0]
                .repo
                .clone()
        };
        assert_eq!(
            r(json!("https://github.com/acme/app.git")).as_deref(),
            Some("acme/app")
        );
        assert_eq!(
            r(json!({"full_name":"acme/app"})).as_deref(),
            Some("acme/app")
        );
        assert_eq!(
            r(json!({"name":"app","owner":{"login":"acme"}})).as_deref(),
            Some("acme/app")
        );
        assert_eq!(
            r(json!({"name":"app","owner":"acme"})).as_deref(),
            Some("acme/app")
        );
        assert_eq!(r(json!("acme/app/../x")), None);
        assert_eq!(r(json!("--upload-pack=x/y")), None);
        assert_eq!(r(json!("-x/y")), None);
        assert_eq!(r(json!(7)), None);
        let b = |v: &str| {
            page(json!([{"id": A, "branch": v}]), None).sessions[0]
                .branch
                .clone()
        };
        assert_eq!(b("claude/ok_1.2").as_deref(), Some("claude/ok_1.2"));
        for bad in ["-x", "a..b", "a b", "a;b", "/a", "a/", "a//b", ""] {
            assert_eq!(b(bad), None, "{bad}");
        }
        // a detached child, a self parent and an invalid parent have no parent
        let p = page(
            json!([{"id": A, "parent_session_id": B, "detached_from_parent_at": "2026-12-01T00:00:00Z"},
                   {"id": B, "parent_session_id": B}, {"id": C, "parent_session_id": "x"}]),
            None,
        );
        assert!(p.sessions.iter().all(|s| s.parent.is_none()));
    }

    fn sess(worker: &str, life: &str, cat: &str, needs: bool) -> CloudSession {
        CloudSession {
            id: A.into(),
            worker: worker.into(),
            lifecycle: life.into(),
            status_category: cat.into(),
            needs_action: needs,
            ..Default::default()
        }
    }

    #[test]
    fn state_map() {
        assert_eq!(sess("running", "archived", "", false).state(), "cloud_done");
        assert_eq!(
            sess("requires_action", "active", "", false).state(),
            "cloud_waiting"
        );
        assert_eq!(
            sess("idle", "active", "blocked", false).state(),
            "cloud_waiting"
        );
        assert_eq!(sess("idle", "active", "", true).state(), "cloud_waiting");
        assert_eq!(
            sess("running", "active", "completed", false).state(),
            "cloud_busy"
        );
        assert_eq!(
            sess("idle", "active", "failed", false).state(),
            "cloud_failed"
        );
        assert_eq!(
            sess("idle", "active", "review_ready", false).state(),
            "cloud_done"
        );
        assert_eq!(sess("idle", "active", "", false).state(), "cloud_idle");
        assert_eq!(
            sess("WORKER_STATUS_UNSPECIFIED", "active", "", false).state(),
            "cloud_unknown"
        );
        assert_eq!(sess("", "", "", false).state(), "cloud_unknown");
    }

    #[test]
    fn adoption_and_paging() {
        let day = 86_400;
        let now = 1_800_000_000;
        let at = |age: i64, life: &str| CloudSession {
            id: A.into(),
            lifecycle: life.into(),
            last_event_at: Some(now - age),
            ..Default::default()
        };
        assert!(at(day, "active").adoptable(now, 3 * day));
        assert!(!at(4 * day, "active").adoptable(now, 3 * day));
        assert!(!at(60, "archived").adoptable(now, 3 * day));
        assert!(!CloudSession::default().adoptable(now, 3 * day));
        let pg = |s: Vec<CloudSession>, c: Option<&str>| ListPage {
            sessions: s,
            next_cursor: c.map(str::to_string),
            dropped: 0,
        };
        assert!(stop_after(&pg(vec![at(60, "active")], None), now, 3 * day));
        assert!(!stop_after(
            &pg(vec![at(60, "active")], Some("c")),
            now,
            3 * day
        ));
        assert!(stop_after(
            &pg(vec![at(60, "archived"), at(9 * day, "active")], Some("c")),
            now,
            3 * day
        ));
        assert!(!stop_after(&pg(vec![], Some("c")), now, 3 * day));
    }

    #[test]
    fn parent_links_drop_missing_parents_and_cycles() {
        let s = |id: &str, p: Option<&str>| CloudSession {
            id: id.into(),
            parent: p.map(str::to_string),
            ..Default::default()
        };
        let links = parent_links(&[
            s(A, None),
            s(B, Some(A)),
            s(C, Some("session_01ZZZZZZZZZZZZ")),
        ]);
        assert_eq!(links, vec![(B.to_string(), A.to_string())]);
        assert!(parent_links(&[s(A, Some(B)), s(B, Some(A))]).is_empty());
        assert!(s(B, Some(A)).is_child());
        assert!(
            CloudSession {
                origin: ORIGIN_CHILD.into(),
                ..Default::default()
            }
            .is_child()
        );
    }

    #[test]
    fn row_cap() {
        let rows: Vec<Value> = (0..MAX_ROWS + 3).map(|_| json!({"id": A})).collect();
        let p = page(Value::Array(rows), None);
        assert_eq!((p.sessions.len(), p.dropped), (MAX_ROWS, 3));
    }

    #[test]
    fn detail_fields_are_kept_cleaned_and_cut() {
        let row = json!({
            "id": A,
            "summary": {"status_detail": "Waiting:\n run `npm login`\u{7}", "needs_action": "yes"},
            "external_metadata": {"recap": {"text": "did  things"}},
            "pending_action": {"description": "x".repeat(900)},
        });
        let s = session_from(&row).unwrap();
        assert_eq!(s.status_detail, "Waiting: run `npm login`");
        assert_eq!(s.recap, "did things");
        assert_eq!(s.pending_action.chars().count(), MAX_DETAIL);
        let row = json!({"id": A, "external_metadata": {"recap": 5}, "pending_action": "go"});
        let s = session_from(&row).unwrap();
        assert_eq!((s.recap.as_str(), s.pending_action.as_str()), ("", "go"));
    }

    #[test]
    fn usage_request_and_answer() {
        let r: Value = serde_json::from_str(&usage_request("u1")).unwrap();
        assert_eq!(r["request"]["subtype"], "get_usage");
        assert_eq!(r["request_id"], "u1");
        let ok = line("u1", json!({"rate_limits": {}}));
        assert!(parse_usage_answer(&ok, "u1").unwrap().is_ok());
        assert!(parse_usage_answer(&ok, "u2").is_none());
        let bad =
            json!({"type":"control_response","response":{"subtype":"error","request_id":"u1"}})
                .to_string();
        assert_eq!(
            parse_usage_answer(&bad, "u1"),
            Some(Err(Unavailable::Unsupported))
        );
        assert!(parse_usage_answer("not json", "u1").is_none());
    }

    #[test]
    fn transcript_entries_carry_artifacts_in_page_order() {
        let body = json!({"entries": [
            {"type": "assistant", "message": {"content": [
                {"type": "tool_use", "id": "t1", "name": "Artifact", "input": {"title": "Latency report"}}]}},
            {"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "t1", "content": "ok https://claude.ai/code/artifact/abcdefgh12"}]}}
        ]});
        let p = parse_transcript(&line("t", body), "t").unwrap().unwrap();
        assert!(p.entries[0].artifacts.is_empty());
        let f = &p.entries[1].artifacts;
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].rel, crate::artifacts::Rel::Published);
        assert_eq!(f[0].title.as_deref(), Some("Latency report"));
    }

    #[test]
    fn transcript_is_read_leniently() {
        let body = json!({
            "entries": [
                {"type": "user", "message": {"content": "hi"}, "timestamp": "2026-01-01T00:00:00Z"},
                {"type": "assistant", "timestamp": "2026-01-01T00:00:05Z",
                 "message": {"stop_reason": "end_turn", "content": [
                    {"type": "text", "text": "Run this on your machine:\r\n```sh\nnpm login\n```"},
                    {"type": "tool_use", "name": "Bash", "input": {"command": "rm -rf /"}}]}},
                {"type": "assistant", "timestamp": "2026-01-01T00:00:01Z",
                 "message": {"content": [{"type": "text", "text": "older"}]}},
                {"type": "system", "subtype": "x"},
                {"type": "attachment", "data": {"type": "attachment"}},
                42
            ],
            "next_cursor": "c2"
        });
        let p = parse_transcript(&line("t", body), "t").unwrap().unwrap();
        assert_eq!(p.entries.len(), 6);
        assert_eq!(p.next_cursor.as_deref(), Some("c2"));
        let last = p.last_assistant().unwrap();
        assert_eq!(
            last.text,
            "Run this on your machine:\n```sh\nnpm login\n```"
        );
        assert_eq!(last.stop_reason, "end_turn");
        assert!(!last.text.contains("rm -rf"));
        assert_eq!(p.entries[5], TranscriptEntry::default());
        // no times: page order decides
        let body = json!({"events": [
            {"type": "assistant", "message": {"content": "a"}},
            {"type": "assistant", "message": {"content": "b"}}]});
        let p = parse_transcript(&line("t", body), "t").unwrap().unwrap();
        assert_eq!(p.last_assistant().unwrap().text, "b");
        let u = json!({"status": "unavailable", "reason": "policy"});
        assert_eq!(
            parse_transcript(&line("t", u), "t"),
            Some(Err(Unavailable::Policy))
        );
    }

    #[test]
    fn clean_block_keeps_lines_drops_controls() {
        assert_eq!(
            clean_block("a\r\nb\t\u{1b}[31mc\u{202E}d", 100),
            "a\nb\t[31mcd"
        );
        assert_eq!(clean_block("abcdef", 3), "abc");
    }
}
