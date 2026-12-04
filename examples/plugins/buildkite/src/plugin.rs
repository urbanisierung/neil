//! wasm bindings: the host calls (http, emit) around [`crate::logic`].
wit_bindgen::generate!({ path: "../../../crates/neil-plugin/wit-v2", world: "plugin" });

use crate::logic;
use neil::plugin::host;
use neil::plugin::types::{Header, HttpReq};

struct Buildkite;

fn host_err(what: &str, e: impl std::fmt::Debug) -> String {
    format!("{what}: {e:?}")
}

impl Guest for Buildkite {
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
            method: "GET".into(),
            url: logic::request_url(cursor.as_deref()),
            headers: vec![Header {
                name: "Accept".into(),
                value: "application/json".into(),
            }],
            body: None,
            secret: Some("buildkite".into()),
        })
        .map_err(|e| host_err("http", e))?;
        let body = String::from_utf8_lossy(&resp.body);
        // An error answer is a JSON object with a message; `process` reports it.
        if resp.status != 200 && !body.trim_start().starts_with('{') {
            return Err(format!("buildkite: http status {}", resp.status));
        }
        let out = logic::process(&body, cursor.as_deref())?;
        for ev in &out.events {
            host::emit_event(ev.kind, &ev.data.to_string()).map_err(|e| host_err("emit", e))?;
        }
        Ok(out.cursor)
    }

    fn on_action(ctx: ActionContext) -> Result<String, String> {
        Err(format!("unknown action {}", ctx.action))
    }
}

export!(Buildkite);
