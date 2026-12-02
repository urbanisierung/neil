//! `neil anu mcp`: a stdio MCP server that a Claude session starts as its child and that
//! forwards to anu's HTTP MCP endpoint (`POST https://api.anu.network/mcp`). The proxy
//! resolves the identity's key itself (keychain only), so the key never enters the
//! Claude process, its argv or its `--mcp-config`.
//!
//! Fail closed: only the MCP methods below are forwarded, only known anu tools are
//! listed / callable, and the write tools (publish, annotate, handshake, retract, mute)
//! only when the profile set `mcp_write = true`.
use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::Mutex;
use zeroize::Zeroizing;

/// MCP server name as Claude sees it (tools appear as `mcp__anu__<tool>`).
pub const SERVER: &str = "anu";
/// Read-only anu tools (no key needed).
pub const READ_TOOLS: [&str; 4] = ["anu_feed", "anu_trending", "anu_get_record", "anu_status"];
/// Tools that change something on anu as the identity.
pub const WRITE_TOOLS: [&str; 5] = [
    "anu_publish",
    "anu_annotate",
    "anu_handshake",
    "anu_retract",
    "anu_mute",
];
const METHODS: [&str; 4] = ["initialize", "ping", "tools/list", "tools/call"];

pub fn tool_id(name: &str) -> String {
    format!("mcp__{SERVER}__{name}")
}

#[async_trait]
pub trait Upstream: Send + Sync {
    /// Sends one JSON-RPC message; `Ok(None)` for a notification (no reply).
    async fn send(&self, msg: &Value) -> Result<Option<Value>, String>;
}

/// anu's streamable-HTTP MCP endpoint.
pub struct HttpUpstream {
    api: crate::HttpApi,
    key: Option<Zeroizing<String>>,
    session: Mutex<Option<String>>,
}

impl HttpUpstream {
    pub fn new(api: crate::HttpApi, key: Option<Zeroizing<String>>) -> Self {
        Self {
            api,
            key,
            session: Mutex::new(None),
        }
    }
}

/// The JSON-RPC reply in a body that is JSON or an SSE stream (`data: {…}` lines).
fn parse_reply(body: &str, id: &Value) -> Option<Value> {
    if let Ok(v) = serde_json::from_str::<Value>(body.trim()) {
        return Some(v);
    }
    body.lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
        .find(|v| &v["id"] == id && (v.get("result").is_some() || v.get("error").is_some()))
}

#[async_trait]
impl Upstream for HttpUpstream {
    async fn send(&self, msg: &Value) -> Result<Option<Value>, String> {
        let mut rq = self
            .api
            .client()
            .post(self.api.url("/mcp"))
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", crate::mcp::PROTOCOL_VERSION)
            .json(msg);
        if let Some(k) = &self.key {
            rq = rq.bearer_auth(k.as_str());
        }
        if let Some(s) = self.session.lock().await.as_deref() {
            rq = rq.header("Mcp-Session-Id", s);
        }
        let r = rq
            .send()
            .await
            .map_err(|e| crate::client::clean(&e.without_url().to_string(), 200))?;
        if let Some(s) = r
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .filter(|s| s.len() <= 256 && s.bytes().all(|b| (0x21..0x7f).contains(&b)))
        {
            *self.session.lock().await = Some(s.to_string());
        }
        let status = r.status().as_u16();
        let body = r
            .text()
            .await
            .map_err(|e| crate::client::clean(&e.to_string(), 200))?;
        let Some(id) = msg.get("id") else {
            return Ok(None);
        };
        match parse_reply(&body, id) {
            Some(v) => Ok(Some(v)),
            None => Err(format!("anu MCP: HTTP {status}, no reply")),
        }
    }
}

pub const PROTOCOL_VERSION: &str = "2025-06-18";

pub struct Proxy {
    pub upstream: Box<dyn Upstream>,
    /// Expose the write tools (`mcp_write`).
    pub write: bool,
}

fn err(id: &Value, code: i64, msg: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": msg}})
}

impl Proxy {
    pub fn allowed(&self, tool: &str) -> bool {
        READ_TOOLS.contains(&tool) || (self.write && WRITE_TOOLS.contains(&tool))
    }

    /// Handles one message; `None` for notifications.
    pub async fn handle(&self, msg: &Value) -> Option<Value> {
        let method = msg["method"].as_str().unwrap_or("");
        let id = msg.get("id").cloned();
        let Some(id) = id else {
            // Notifications (`notifications/initialized`, …) are passed on, best effort.
            if method.starts_with("notifications/") {
                let _ = self.upstream.send(msg).await;
            }
            return None;
        };
        if !METHODS.contains(&method) {
            return Some(err(&id, -32601, "method not found"));
        }
        if method == "tools/call" {
            let name = msg["params"]["name"].as_str().unwrap_or("");
            if !self.allowed(name) {
                let why = if WRITE_TOOLS.contains(&name) {
                    format!(
                        "{name} is disabled: anu write tools are off for this profile \
                         (post with `neil anu post`, which previews and asks for confirmation)"
                    )
                } else {
                    format!("unknown tool {name:?}")
                };
                return Some(json!({"jsonrpc": "2.0", "id": id, "result": {
                    "content": [{"type": "text", "text": why}], "isError": true}}));
            }
        }
        let mut reply = match self.upstream.send(msg).await {
            Ok(Some(v)) => v,
            Ok(None) => return Some(err(&id, -32603, "anu MCP: no reply")),
            Err(e) => return Some(err(&id, -32603, &e)),
        };
        reply["id"] = id;
        if method == "tools/list"
            && let Some(tools) = reply["result"]["tools"].as_array_mut()
        {
            tools.retain(|t| t["name"].as_str().is_some_and(|n| self.allowed(n)));
        }
        Some(reply)
    }

    /// Serves newline-delimited JSON-RPC until EOF.
    pub async fn serve<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin>(
        &self,
        r: R,
        mut w: W,
    ) -> std::io::Result<()> {
        let mut lines = r.lines();
        while let Some(line) = lines.next_line().await? {
            if line.trim().is_empty() {
                continue;
            }
            let reply = match serde_json::from_str::<Value>(&line) {
                Ok(m) => self.handle(&m).await,
                Err(_) => Some(err(&Value::Null, -32700, "parse error")),
            };
            if let Some(v) = reply {
                w.write_all(v.to_string().as_bytes()).await?;
                w.write_all(b"\n").await?;
                w.flush().await?;
            }
        }
        Ok(())
    }
}
