//! `neil capabilities [--json]`: the capability registry with each item's status on this
//! machine (docs/design/discoverability.md). Counts of workflows, tools and plugins are
//! gathered here; the registry itself is pure.

use crate::{doctor, wire, workflows};
use neil_core::capabilities::{ALL, Category, Ctx, Status, note, status};
use neil_core::config::Config;
use serde_json::json;
use std::{path::PathBuf, process::ExitCode};

pub fn run(json: bool, paths: &[PathBuf]) -> ExitCode {
    // A config that does not load still lists everything: defaults, with the checklist
    // reporting why.
    let cfg = match wire::startup(paths) {
        wire::Startup::Ready(c, _) => c,
        wire::Startup::Safe(_) => Config::default(),
    };
    let list = doctor::report(paths).list;
    let wfs = neil_workflow::discover(
        &workflows::dirs(),
        &neil_workflow::Registry::builtin(),
        &|_| None,
    )
    .0
    .len();
    let tools = neil_tools::Registry::load(&neil_tools::Registry::default_path())
        .map(|r| r.tools.len())
        .unwrap_or(0);
    let plugins = neil_plugin::Registry::open(wire::data_dir(&cfg).join("plugins"))
        .list()
        .map(|v| v.len())
        .unwrap_or(0);
    let ctx = Ctx {
        cfg: &cfg,
        checklist: Some(&list),
        workflows: wfs,
        tools,
        plugins,
    };
    if json {
        let rows: Vec<_> = ALL
            .iter()
            .map(|c| {
                let mut v = serde_json::to_value(c).unwrap_or_default();
                v["status"] = serde_json::to_value(status(c, &ctx)).unwrap_or_default();
                v["note"] = json!(note(c, &ctx));
                v
            })
            .collect();
        println!("{}", json!({ "capabilities": rows }));
        return ExitCode::SUCCESS;
    }
    print!("{}", render(&ctx));
    ExitCode::SUCCESS
}

fn word(s: &Status) -> String {
    match s {
        Status::NeedsSetup(d) | Status::Unavailable(d) => format!("{} ({d})", s.word()),
        _ => s.word().to_string(),
    }
}

pub fn render(ctx: &Ctx) -> String {
    let mut out = String::new();
    for cat in Category::ALL {
        let rows: Vec<_> = ALL.iter().filter(|c| c.category == cat).collect();
        if rows.is_empty() {
            continue;
        }
        out.push_str(cat.title());
        out.push('\n');
        for c in rows {
            let extra = note(c, ctx).map(|n| format!(", {n}")).unwrap_or_default();
            out.push_str(&format!(
                "  {} - {}{extra}\n      {}\n      {}\n",
                c.title,
                word(&status(c, ctx)),
                c.summary,
                c.docs
            ));
        }
        out.push('\n');
    }
    out
}
