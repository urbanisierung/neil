//! Minimal MCP server over stdio (newline-delimited JSON-RPC 2.0). One MCP tool per
//! registered CLI: description = purpose + patterns, input = `{ "args": [string] }`.
//! Every call goes through `ToolDef::check` (deny wins, no allow ⇒ denied) before a
//! process starts; output is returned with resolved secret values masked.
use crate::registry::{Registry, ToolDef};
use crate::run::{SecretSource, invoke};
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

pub const PROTOCOL_VERSION: &str = "2025-06-18";

pub struct Server {
    pub registry: Registry,
    pub profile: Option<String>,
    pub secrets: Box<dyn SecretSource>,
}

fn describe(t: &ToolDef) -> String {
    let mut d = t.purpose.clone();
    let list = |v: &[String]| v.join("`, `");
    if t.allow.is_empty() {
        d.push_str("\nNo argument patterns are allowed; every call is refused.");
    } else {
        d.push_str(&format!(
            "\nAllowed argv patterns (`*` = one non-flag arg; trailing `*` = any non-flag rest; trailing `**` = any rest incl. flags): `{}`.",
            list(&t.allow)
        ));
    }
    if !t.deny.is_empty() {
        d.push_str(&format!(
            "\nDenied (a flag in a deny pattern is denied anywhere in argv): `{}`.",
            list(&t.deny)
        ));
    }
    d.push_str(&format!(
        "\nRuns `{}` without a shell; pass each argument separately.",
        t.bin
    ));
    d
}

fn ok(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}
fn err(id: &Value, code: i64, msg: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": msg}})
}
fn text_result(text: String, is_error: bool) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

impl Server {
    fn tools(&self) -> Vec<&ToolDef> {
        self.registry
            .for_profile(self.profile.as_deref())
            .into_iter()
            .filter(|t| t.expose.mcp() && t.validate().is_ok())
            .collect()
    }

    pub fn list(&self) -> Value {
        let tools: Vec<Value> = self
            .tools()
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": describe(t),
                    "inputSchema": {
                        "type": "object",
                        "properties": {"args": {
                            "type": "array", "items": {"type": "string"},
                            "description": format!("Arguments after `{}`", t.bin)
                        }},
                        "required": ["args"],
                        "additionalProperties": false
                    }
                })
            })
            .collect();
        json!({ "tools": tools })
    }

    async fn call(&self, params: &Value) -> Result<Value, String> {
        let name = params["name"].as_str().ok_or("missing tool name")?;
        let t = self
            .tools()
            .into_iter()
            .find(|t| t.name == name)
            .ok_or_else(|| format!("unknown tool {name:?}"))?;
        let args: Vec<String> = match params["arguments"].get("args") {
            Some(Value::Array(a)) => a
                .iter()
                .map(|x| x.as_str().map(String::from).ok_or("args must be strings"))
                .collect::<Result<_, _>>()?,
            None if params["arguments"].is_null() || params["arguments"].is_object() => vec![],
            _ => return Err("args must be an array of strings".into()),
        };
        Ok(
            match invoke(t, &args, self.profile.as_deref(), self.secrets.as_ref()).await {
                Ok(o) => {
                    let mut s = format!(
                        "exit: {}\n",
                        o.code.map_or("none".into(), |c| c.to_string())
                    );
                    if !o.stdout.is_empty() {
                        s.push_str(&format!("--- stdout ---\n{}\n", o.stdout));
                    }
                    if !o.stderr.is_empty() {
                        s.push_str(&format!("--- stderr ---\n{}\n", o.stderr));
                    }
                    text_result(s, !o.ok())
                }
                Err(e) => text_result(e, true),
            },
        )
    }

    /// Handles one JSON-RPC message; `None` for notifications.
    pub async fn handle(&self, msg: &Value) -> Option<Value> {
        let id = msg.get("id")?.clone();
        let method = msg["method"].as_str().unwrap_or("");
        Some(match method {
            "initialize" => {
                let v = msg["params"]["protocolVersion"]
                    .as_str()
                    .unwrap_or(PROTOCOL_VERSION);
                ok(
                    &id,
                    json!({
                        "protocolVersion": v,
                        "capabilities": {"tools": {"listChanged": false}},
                        "serverInfo": {"name": crate::claude::SERVER, "version": env!("CARGO_PKG_VERSION")}
                    }),
                )
            }
            "ping" => ok(&id, json!({})),
            "tools/list" => ok(&id, self.list()),
            "tools/call" => match self.call(&msg["params"]).await {
                Ok(r) => ok(&id, r),
                Err(e) => err(&id, -32602, &e),
            },
            _ => err(&id, -32601, "method not found"),
        })
    }

    /// Serves until EOF.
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
