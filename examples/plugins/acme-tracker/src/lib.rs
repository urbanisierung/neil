//! Demo connector `acme-tracker` (API v2): no network, no secret. It reads the built-in
//! fixture (`fixture.json`, acme/widgets demo data) and
//! - emits the next two issues after the cursor on each poll (Feed events), and
//! - lists its tickets as activity rows (`list-items`, capability `activities`) and reports
//!   every ticket's state on each poll (an `acme-tracker.ticket` event per ticket).
//!
//! - runs two item actions (`close`, `assign-me`, under `.` on a ticket row). They write, so
//!   they need the `request-write` grant; the demo keeps the change in its kv store and
//!   answers with the ticket's new state, which Neil shows on the row at once.
//!
//! Template for a real connector: swap `items()` for `host::http_request` and declare
//! `[http]` and `[[secret]]` in `plugin.toml`.
wit_bindgen::generate!({ path: "../../../crates/neil-plugin/wit-v2", world: "plugin-activities" });

use neil::plugin::host;

const FIXTURE: &str = include_str!("../fixture.json");
const TICKET: &str = "acme-tracker.ticket";

/// One fixture line.
struct Line {
    id: u64,
    title: String,
    url: String,
    state: String,
}

/// The fixture lines, in file order. The fixture is one JSON object per line, so a tiny
/// line parser is enough and keeps the component small.
fn items() -> Vec<Line> {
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
            Some(Line {
                id: field(l, "id")?.parse().ok()?,
                title: field(l, "title")?,
                url: field(l, "url")?,
                state: field(l, "state").unwrap_or_else(|| "open".into()),
            })
        })
        .collect()
}

/// A kv value, or none (also without the `kv` grant).
fn kv(key: &str) -> Option<String> {
    host::kv_get(key).ok().flatten()
}

/// A ticket as Neil's item: the waiting one needs you. An action's change (kv) wins over
/// the fixture.
fn ticket(l: &Line) -> Item {
    let id = format!("T-{}", l.id);
    let state = kv(&format!("state:{id}")).unwrap_or_else(|| l.state.clone());
    let mine = kv(&format!("who:{id}")).is_some();
    Item {
        title: l.title.clone(),
        needs: state == "waiting",
        text: match state.as_str() {
            "waiting" => "waiting for your answer".into(),
            "done" if mine => "closed by you".into(),
            "done" => "closed by acme/widgets".into(),
            _ if mine => "assigned to you".into(),
            _ => "open in acme/widgets".into(),
        },
        url: Some(l.url.clone()),
        state,
        id,
    }
}

/// The `id` field of the action's args (`{"kind": .., "id": ..}`).
fn arg_id(args: &str) -> Option<String> {
    let at = args.find("\"id\":")? + 5;
    let rest = args[at..].trim_start().strip_prefix('"')?;
    Some(rest[..rest.find('"')?].to_string())
}

fn json(i: &Item) -> String {
    format!(
        "{{\"id\":\"{}\",\"title\":\"{}\",\"state\":\"{}\",\"needs\":{},\"text\":\"{}\",\"url\":\"{}\"}}",
        i.id,
        i.title,
        i.state,
        i.needs,
        i.text,
        i.url.as_deref().unwrap_or_default()
    )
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
        let all = items();
        for l in all.iter().filter(|i| i.id > after).take(2) {
            let data = format!(
                "{{\"title\":\"{}\",\"url\":\"{}\",\"id\":{}}}",
                l.title, l.url, l.id
            );
            host::emit_event("acme-tracker.issue", &data).map_err(|e| format!("{e:?}"))?;
            last = l.id;
        }
        // Every ticket's state, on every poll (Neil keeps the last one per row). Without
        // the `activities` grant the host refuses them; the issues still flow.
        for l in &all {
            if host::emit_event(TICKET, &json(&ticket(l))).is_err() {
                break;
            }
        }
        host::kv_set("last", &last.to_string()).map_err(|e| format!("{e:?}"))?;
        Ok(Some(last.to_string()))
    }
    /// `close` / `assign-me` on a ticket: stores the change and answers with the ticket.
    fn on_action(ctx: ActionContext) -> Result<String, String> {
        let id = arg_id(&ctx.args_json).ok_or("no ticket id")?;
        let line = items()
            .into_iter()
            .find(|l| format!("T-{}", l.id) == id)
            .ok_or_else(|| format!("no ticket {id}"))?;
        let (key, value) = match ctx.action.as_str() {
            "close" => (format!("state:{id}"), "done"),
            "assign-me" => (format!("who:{id}"), "me"),
            other => return Err(format!("no action {other}")),
        };
        host::kv_set(&key, value).map_err(|e| format!("{e:?}"))?;
        Ok(json(&ticket(&line)))
    }
    /// Tickets whose title or id contains the query (any case), in fixture order.
    fn list_items(kind: String, query: String) -> Result<Vec<Item>, String> {
        if kind != TICKET {
            return Err(format!("no kind {kind}"));
        }
        let q = query.trim().to_lowercase();
        Ok(items()
            .iter()
            .map(ticket)
            .filter(|t| {
                q.is_empty() || t.title.to_lowercase().contains(&q) || t.id.to_lowercase().contains(&q)
            })
            .collect())
    }
}

export!(P);
