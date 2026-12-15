//! wasm bindings: the host calls (http, kv, emit) around [`crate::logic`].
wit_bindgen::generate!({ path: "../../../crates/neil-plugin/wit-v2", world: "plugin" });

use crate::logic;
use neil::plugin::host;
use neil::plugin::types::{Header, HttpReq};

const SEEN_KEY: &str = "seen";

struct Linear;

fn host_err(what: &str, e: impl std::fmt::Debug) -> String {
    format!("{what}: {e:?}")
}

impl Guest for Linear {
    fn on_event(_ev: Event) -> Result<(), String> {
        Ok(())
    }

    fn on_command(ctx: CommandContext) -> Result<(), String> {
        Err(format!("unknown command {}", ctx.command))
    }

    fn run_step(kind: String, _input_json: String) -> Result<String, String> {
        Err(format!("unknown step {kind}"))
    }

    fn poll(cursor: Option<String>) -> Result<Option<String>, String> {
        let resp = host::http_request(&HttpReq {
            method: "POST".into(),
            url: "https://api.linear.app/graphql".into(),
            headers: vec![
                Header {
                    name: "Content-Type".into(),
                    value: "application/json".into(),
                },
                Header {
                    name: "Accept".into(),
                    value: "application/json".into(),
                },
            ],
            body: Some(logic::request_body(cursor.as_deref()).into_bytes()),
            secret: Some("linear".into()),
        })
        .map_err(|e| host_err("http", e))?;
        let body = String::from_utf8_lossy(&resp.body);
        // Linear answers GraphQL errors with a 4xx and a JSON body: show the message.
        if resp.status != 200 && !body.contains("\"errors\"") {
            return Err(format!("linear: http status {}", resp.status));
        }
        let seen = host::kv_get(SEEN_KEY)
            .map_err(|e| host_err("kv", e))?
            .map(|s| logic::seen_from_json(&s))
            .unwrap_or_default();
        let out = logic::process(&body, cursor.as_deref(), seen)?;
        for ev in &out.events {
            host::emit_event(ev.kind, &ev.data.to_string()).map_err(|e| host_err("emit", e))?;
        }
        host::kv_set(SEEN_KEY, &logic::seen_to_json(&out.seen)).map_err(|e| host_err("kv", e))?;
        Ok(out.cursor)
    }

    fn on_action(ctx: ActionContext) -> Result<String, String> {
        Err(format!("unknown action {}", ctx.action))
    }
}

export!(Linear);
