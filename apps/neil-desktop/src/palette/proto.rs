//! Subset of the magic palette protocol v1 (JSON lines): what the neil plugin reads and writes.
//! Unknown fields are ignored; unknown `type`s are answered by the caller.

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// One host → plugin line. Every field but `type` is optional.
#[derive(Debug, Default, Deserialize)]
pub struct Req {
    #[serde(rename = "type", default)]
    pub ty: String,
    pub id: Option<u64>,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub main: bool,
    pub item: Option<String>,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
    #[serde(default)]
    pub caps: Vec<String>,
    #[serde(default)]
    pub dirs: Dirs,
}

#[derive(Debug, Default, Deserialize)]
pub struct Dirs {
    #[serde(default)]
    pub config: String,
}

pub fn parse(line: &str) -> Option<Req> {
    serde_json::from_str(line).ok()
}

pub fn ready() -> Value {
    json!({"type":"ready","v":1})
}

pub fn items(id: u64, items: Vec<Value>, empty_text: Option<&str>) -> Value {
    let mut v = json!({"type":"items","id":id,"items":items,"more":false});
    if let Some(t) = empty_text {
        v["empty_text"] = json!(t);
    }
    v
}

pub fn done(id: u64, toast: Option<&str>) -> Value {
    match toast {
        Some(t) => json!({"type":"done","id":id,"toast":t}),
        None => json!({"type":"done","id":id}),
    }
}

pub fn error(id: u64, message: &str) -> Value {
    json!({"type":"error","id":id,"message":message})
}

pub fn prompt(id: u64, title: &str, action: &str, item: Option<&str>, steps: Vec<Value>) -> Value {
    let mut v = json!({"type":"prompt","id":id,"title":title,"action":action,"steps":steps});
    if let Some(i) = item {
        v["item"] = json!(i);
    }
    v
}

pub fn step_text(name: &str, label: &str, value: Option<&str>) -> Value {
    let mut v = json!({"name":name,"label":label,"kind":"text"});
    if let Some(x) = value {
        v["value"] = json!(x);
    }
    v
}

pub fn step_choice(name: &str, label: &str, choices: &[(String, String)]) -> Value {
    let c: Vec<Value> = choices
        .iter()
        .map(|(id, title)| json!({"id":id,"title":title}))
        .collect();
    json!({"name":name,"label":label,"kind":"choice","choices":c})
}

pub fn step_confirm(name: &str, label: &str, word: &str) -> Value {
    json!({"name":name,"label":label,"kind":"confirm","word":word})
}

pub fn preview_kv(id: u64, item: &str, title: &str, kv: Vec<(String, String)>) -> Value {
    json!({"type":"preview","id":id,"item":item,"title":title,"format":"kv","text":"","kv":kv})
}

pub fn effect_terminal(argv: &[String]) -> Value {
    json!({"type":"effect","do":"run_terminal","argv":argv})
}

pub fn effect_copy(text: &str) -> Value {
    json!({"type":"effect","do":"copy","text":text})
}

#[cfg(test)]
/// Whether a line closes its request (see protocol.md "Requests, ids, terminal messages").
pub fn is_terminal(v: &Value) -> bool {
    match v["type"].as_str() {
        Some("done" | "prompt" | "preview" | "detail" | "error") => v.get("id").is_some(),
        Some("items") => v["more"] != json!(true),
        _ => false,
    }
}
