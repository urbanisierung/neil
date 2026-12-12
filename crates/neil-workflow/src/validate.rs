//! Whole-workflow checks. Every error is collected; any error ⇒ the workflow never runs.
use crate::{
    def::{Trigger, Workflow},
    dur,
    kinds::Registry,
    schedule::Spec,
    template,
};
use neil_core::sort::Gather;
use neil_rules::Expr;
use regex::Regex;
use std::{collections::BTreeSet, sync::LazyLock};

static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9-]{0,63}$").unwrap());
static IDENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_-]{0,63}$").unwrap());

pub const MAX_RETRIES: u32 = 10;

/// Which template roots may appear where.
fn path_ok(p: &str, inputs: &BTreeSet<&str>, earlier: &BTreeSet<&str>) -> Result<(), String> {
    let parts: Vec<&str> = p.split('.').collect();
    let ok = match parts[..] {
        ["inputs", name] => inputs.contains(name),
        ["steps", id, "status"] => earlier.contains(id),
        ["steps", id, "outputs", _, ..] => earlier.contains(id),
        ["event", _, ..] => true,
        ["run", "id"] | ["workflow", "name"] => true,
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!("unknown template value {p:?}"))
    }
}

pub fn validate(wf: &Workflow, reg: &Registry) -> Vec<String> {
    let mut errs = vec![];
    let mut e = |s: String| errs.push(s);
    if !NAME.is_match(&wf.name) {
        e(format!("name {:?} must match [a-z0-9][a-z0-9-]*", wf.name));
    }
    let inputs: BTreeSet<&str> = wf.inputs.keys().map(String::as_str).gather();
    for k in &inputs {
        if !IDENT.is_match(k) {
            e(format!("input name {k:?} is not an identifier"));
        }
    }
    if let Some(t) = &wf.defaults.timeout
        && let Err(x) = dur::parse(t)
    {
        e(format!("defaults.timeout: {x}"));
    }
    let required: Vec<&str> = wf
        .inputs
        .iter()
        .filter(|(_, i)| i.required && i.default.is_none())
        .map(|(k, _)| k.as_str())
        .collect();
    for (i, t) in wf.triggers.iter().enumerate() {
        match t {
            Trigger::Manual => {}
            Trigger::Cron { cron, .. } => e(format!(
                "trigger {i}: cron triggers were replaced by [schedule] (explicit timezone and profile): \
                 cron = {cron:?}, timezone = \"Europe/Berlin\", profile = \"default\" (see docs/WORKFLOWS.md)"
            )),
            Trigger::Event {
                event,
                cond,
                inputs: map,
            } => {
                if event.trim().is_empty() {
                    e(format!("trigger {i}: empty event"));
                }
                if let Some(c) = cond
                    && let Err(x) = Expr::compile(c)
                {
                    e(format!("trigger {i}: if: {x}"));
                }
                for (k, v) in map {
                    if !inputs.contains(k.as_str()) {
                        e(format!("trigger {i}: unknown input {k:?}"));
                    }
                    match template::paths(v) {
                        Err(x) => e(format!("trigger {i}: {x}")),
                        Ok(ps) => {
                            for p in ps {
                                if !(p.starts_with("event.") || p == "workflow.name") {
                                    e(format!("trigger {i}: {p:?} (only event.* here)"));
                                }
                            }
                        }
                    }
                }
                for r in &required {
                    if !map.contains_key(*r) {
                        e(format!("trigger {i}: required input {r:?} not mapped"));
                    }
                }
            }
        }
    }
    if let Some(s) = &wf.schedule {
        match Spec::compile(s) {
            Err(xs) => xs.into_iter().for_each(&mut e),
            Ok(sp) => {
                for k in sp.inputs.keys() {
                    if !inputs.contains(k.as_str()) {
                        e(format!("schedule: unknown input {k:?}"));
                    }
                }
                for r in &required {
                    if !sp.inputs.contains_key(*r) {
                        e(format!("schedule: required input {r:?} has no value"));
                    }
                }
            }
        }
    }
    if wf.steps.is_empty() {
        e("no steps".into());
    }
    let mut earlier: BTreeSet<&str> = BTreeSet::new();
    for s in &wf.steps {
        let at = format!("step {:?}", s.id);
        if !IDENT.is_match(&s.id) {
            e(format!("{at}: id must be an identifier"));
        }
        if earlier.contains(s.id.as_str()) {
            e(format!("{at}: duplicate id"));
        }
        for (what, d) in [("timeout", &s.timeout), ("backoff", &s.backoff)] {
            if let Some(d) = d
                && let Err(x) = dur::parse(d)
            {
                e(format!("{at}: {what}: {x}"));
            }
        }
        if let Some(c) = &s.cond
            && let Err(x) = Expr::compile(c)
        {
            e(format!("{at}: if: {x}"));
        }
        if s.retries > MAX_RETRIES {
            e(format!("{at}: retries above {MAX_RETRIES}"));
        }
        match reg.get(&s.kind) {
            None => e(format!(
                "{at}: unknown kind {:?} (known: {})",
                s.kind,
                reg.names().join(", ")
            )),
            Some(k) => {
                if let Err(x) = k.validate(&s.params) {
                    e(format!("{at}: {x}"));
                }
                if k.needs_confirm(&s.params)
                    && (wf.schedule.is_some()
                        || wf.triggers.iter().any(|t| !matches!(t, Trigger::Manual)))
                {
                    e(format!(
                        "{at}: approve never runs unattended: no [schedule] and no event trigger"
                    ));
                }
                if s.retries > 0 && k.is_write(&s.params) {
                    e(format!(
                        "{at}: retries are not allowed on a write (an unsure write is never repeated)"
                    ));
                }
                for st in template::strings(&s.params, k.raw_keys()) {
                    match template::paths(st) {
                        Err(x) => e(format!("{at}: {x}")),
                        Ok(ps) => {
                            for p in ps {
                                if let Err(x) = path_ok(&p, &inputs, &earlier) {
                                    e(format!("{at}: {x}"));
                                }
                            }
                        }
                    }
                }
            }
        }
        earlier.insert(&s.id);
    }
    errs
}

/// Non-fatal notices for a workflow that is valid: it still loads and runs as before.
pub fn warnings(wf: &Workflow) -> Vec<String> {
    let no_host = wf
        .schedule
        .as_ref()
        .is_some_and(|sc| sc.host.as_deref().is_none_or(|h| h.trim().is_empty()));
    let cloud = wf
        .steps
        .iter()
        .any(|s| s.params.get("where").and_then(|v| v.as_str()) == Some("cloud"));
    if no_host && cloud {
        vec![format!(
            "workflow {}: scheduled with a cloud step but no `host` in [schedule]; set it (a machine name) so machines sharing this file do not start the same cloud session together",
            wf.name
        )]
    } else {
        Vec::new()
    }
}
