//! Demo connector `acme-tracker` (API v2): no network, no secret. Each poll reads the
//! built-in fixture (`fixture.json`, acme/widgets demo data) and emits the next two
//! issues after the cursor. Template for a real connector: swap `items()` for
//! `host::http_request` and declare `[http]` and `[[secret]]` in `plugin.toml`.
wit_bindgen::generate!({ path: "../../../crates/neil-plugin/wit-v2", world: "plugin" });

use neil::plugin::host;

const FIXTURE: &str = include_str!("../fixture.json");

/// `(id, title, url)` of each fixture line, in file order. The fixture is one JSON object
/// per line, so a tiny line parser is enough and keeps the component small.
fn items() -> Vec<(u64, String, String)> {
    let field = |l: &str, k: &str| -> Option<String> {
        let at = l.find(&format!("\"{k}\":"))? + k.len() + 3;
        let rest = l[at..].trim_start();
        match rest.strip_prefix('"') {
            Some(s) => Some(s[..s.find('"')?].to_string()),
            None => Some(rest[..rest.find([',', '}'])?].trim().to_string()),
        }
    };
    FIXTURE
        .lines()
        .filter_map(|l| {
            Some((
                field(l, "id")?.parse().ok()?,
                field(l, "title")?,
                field(l, "url")?,
            ))
        })
        .collect()
}

struct P;

impl Guest for P {
    fn on_event(_: Event) -> Result<(), String> {
        Ok(())
    }
    fn on_command(_: CommandContext) -> Result<(), String> {
        Ok(())
    }
    fn run_step(_: String, input_json: String) -> Result<String, String> {
        Ok(input_json)
    }
    fn poll(cursor: Option<String>) -> Result<Option<String>, String> {
        let after: u64 = cursor.and_then(|c| c.parse().ok()).unwrap_or(0);
        let mut last = after;
        for (id, title, url) in items().into_iter().filter(|i| i.0 > after).take(2) {
            let data = format!("{{\"title\":\"{title}\",\"url\":\"{url}\",\"id\":{id}}}");
            host::emit_event("acme-tracker.issue", &data).map_err(|e| format!("{e:?}"))?;
            last = id;
        }
        host::kv_set("last", &last.to_string()).map_err(|e| format!("{e:?}"))?;
        Ok(Some(last.to_string()))
    }
    fn on_action(_: ActionContext) -> Result<String, String> {
        Ok(String::new())
    }
}

export!(P);
