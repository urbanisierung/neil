//! Example neil plugin: a fleet digest.
//!
//! - `on-event` (`session.*`): counts lifecycle events; a `session.failed` posts a notice.
//! - `on-command` `digest`: reads the fleet and adds an inbox item with counts by light.
//! - `run-step` `fleet-count`: the same counts as JSON for a workflow.
//!
//! State lives in the instance between calls; neil may rebuild the instance (after a
//! trap or a restart), so treat it as a cache.
wit_bindgen::generate!({ path: "../../../crates/neil-plugin/wit", world: "plugin" });

use neil::plugin::host;
use std::{cell::RefCell, collections::BTreeMap};

thread_local! {
    static COUNTS: RefCell<BTreeMap<String, u64>> = const { RefCell::new(BTreeMap::new()) };
}

struct FleetDigest;

fn by_light() -> Result<(usize, BTreeMap<String, usize>), String> {
    let fleet = host::fleet().map_err(|e| format!("fleet: {e:?}"))?;
    let mut m = BTreeMap::new();
    for s in &fleet {
        *m.entry(s.light.clone()).or_default() += 1;
    }
    Ok((fleet.len(), m))
}

impl Guest for FleetDigest {
    fn on_event(ev: Event) -> Result<(), String> {
        COUNTS.with(|c| *c.borrow_mut().entry(ev.kind.clone()).or_default() += 1);
        if ev.kind == "session.failed" {
            host::notify("Session failed", &format!("session {}", ev.session_id))
                .map_err(|e| format!("notify: {e:?}"))?;
        }
        Ok(())
    }

    fn on_command(ctx: CommandContext) -> Result<(), String> {
        if ctx.command != "digest" {
            return Err(format!("unknown command {}", ctx.command));
        }
        let (total, lights) = by_light()?;
        let lights: Vec<String> = lights.iter().map(|(l, n)| format!("{n} {l}")).collect();
        let events: Vec<String> =
            COUNTS.with(|c| c.borrow().iter().map(|(k, n)| format!("{k}: {n}")).collect());
        let body = format!(
            "{total} sessions ({}). Since start: {}.",
            lights.join(", "),
            if events.is_empty() { "no events".into() } else { events.join(", ") }
        );
        host::add_inbox_item(ctx.session_id.as_deref(), "Fleet digest", &body)
            .map_err(|e| format!("inbox: {e:?}"))
    }

    fn run_step(kind: String, _input_json: String) -> Result<String, String> {
        if kind != "fleet-count" {
            return Err(format!("unknown step {kind}"));
        }
        let (total, lights) = by_light()?;
        let parts: Vec<String> = lights.iter().map(|(l, n)| format!("\"{l}\":{n}")).collect();
        Ok(format!("{{\"total\":{total},\"by_light\":{{{}}}}}", parts.join(",")))
    }
}

export!(FleetDigest);
