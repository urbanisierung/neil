#![forbid(unsafe_code)]
//! Builds `docs/neil.schema.json`: the JSON Schema (draft 2020-12) of `neil.toml` with the
//! workflow file format under `$defs/Workflow`.
//!
//! The shape comes from the real serde types (schemars derives behind the `schema` features
//! of `neil-core` and `neil-workflow`), the copy from `neil_core::config::docs::FIELDS`,
//! and the examples below; every example is also parsed by the real loader in the tests.
//! Regenerate with `NEIL_BLESS=1 cargo test -p neil-schema`.

use neil_core::config::{
    Config,
    docs::{FIELDS, FieldKind, LAYER_ORDER, SECRET_RULE},
    spec,
};
use neil_workflow::Workflow;
use schemars::generate::SchemaSettings;
use serde_json::{Value, json};

/// Path of the committed schema, relative to the workspace root.
pub const SCHEMA_PATH: &str = "docs/neil.schema.json";

/// Examples, as TOML, placed on the node of `path` (see [`spec::lookup`]). A path whose
/// node is an array of tables takes the whole TOML array (`[[subscription]]` entries).
pub const EXAMPLES: &[(&str, &str)] = &[
    (
        "",
        r##"[global]
max_concurrent_sessions = 4
default_profile = "work"

[profiles.work]
label = "Work"
claude_config_dir = "~/.claude-work"
default_location = "local"
work_dirs = ["~/src"]

[[repos]]
slug = "acme/api"
path = "~/src/api"

[[source]]
id = "prs"
kind = "github_pr"
every_secs = 60

[[subscription]]
id = "acme-ci"
kind = "github"
repos = ["acme/api"]
events = ["ci_failed", "review_requested"]
"##,
    ),
    (
        "source",
        r##"[[source]]
id = "prs"
kind = "github_pr"
every_secs = 60
"##,
    ),
    (
        "subscription",
        r##"[[subscription]]
id = "acme-deploys"
kind = "github"
repos = ["acme/api", "acme/web"]
events = ["label_added", "ci_failed", "review_requested"]
labels = ["deploy"]
ignore_authors = ["dependabot[bot]"]
every_secs = 120
notify = true

[[subscription]]
id = "deploys-channel"
kind = "claude"
connector = "slack"
target = "#deploys"
model = "haiku"
every_secs = 900
max_budget_usd = 0.05
max_runs_per_day = 24
"##,
    ),
    (
        "profiles",
        r##"[profiles.work]
label = "Work"
claude_config_dir = "~/.claude-work"
default_location = "local"
work_dirs = ["~/src"]
permission_mode = "default"
notify = ["os"]

[profiles.personal]
claude_config_dir = "~/.claude"
default_location = "cloud"
"##,
    ),
    (
        "repos",
        r##"[[repos]]
slug = "acme/api"
path = "~/src/api"
environment = "default"
prompt = "Follow CONTRIBUTING.md."
"##,
    ),
    (
        "environments",
        r##"[[environments]]
id = "staging"
cloud_env_id = "env_0123"
"##,
    ),
    (
        "workflow",
        r##"name = "fix-ci"
description = "Ask Claude to fix the failing checks on a pull request"

[inputs.pr]
description = "owner/repo#number"
required = true

[inputs.repo]
description = "owner/repo"
default = ""

[[trigger]]
kind = "manual"

[[trigger]]
kind = "event"
event = "pr.checks_failed"
inputs = { pr = "${{ event.pr }}", repo = "${{ event.repo }}" }

[defaults]
timeout = "30m"

[[step]]
id = "fix"
kind = "claude"
repo = "${{ inputs.repo }}"
prompt = "CI fails on ${{ inputs.pr }}. Fix it and push."
timeout = "1h"

[[step]]
id = "tell"
kind = "notify"
if = "steps.fix.outputs.status == 'done'"
title = "fix-ci"
text = "Session ${{ steps.fix.outputs.session_id }} finished"
"##,
    ),
    (
        "workflow.schedule",
        r##"[schedule]
cron = "0 8 * * 1-5"
timezone = "Europe/Berlin"
profile = "work"
missed = "run-once"
"##,
    ),
    (
        "workflow.step",
        r##"[[step]]
id = "update"
kind = "run"
argv = ["cargo", "update"]
cwd = "~/src/api"
env = { RUST_LOG = "info", GH_TOKEN = { secret = "gh_token" } }

[[step]]
id = "settle"
kind = "wait"
for = "2m"

[[step]]
id = "checks"
kind = "gh"
action = "checks"
pr = "acme/api#42"
"##,
    ),
];

/// TOML text as JSON (the examples above are valid TOML; tests prove it).
pub fn toml_json(src: &str) -> Value {
    let t: toml::Table = toml::from_str(src).expect("example is TOML");
    serde_json::to_value(t).expect("TOML is JSON")
}

/// The example value for `path`: the TOML under the last key of the path (or all of it).
pub fn example_value(path: &str, src: &str) -> Value {
    let v = toml_json(src);
    match path.rsplit('.').next().filter(|_| !path.is_empty()) {
        Some(_) if path == "workflow" => v,
        Some(k) => v.get(k).cloned().unwrap_or(v),
        None => v,
    }
}

fn enum_values(k: &FieldKind) -> Option<(bool, &'static [&'static str])> {
    match k {
        FieldKind::Enum(v) => Some((false, v)),
        FieldKind::List(FieldKind::Enum(v)) => Some((true, v)),
        _ => None,
    }
}

/// Put `values` as `enum` on a string node (keeping `null` when the node allows it).
fn set_enum(node: &mut Value, values: &[&str]) {
    let nullable = match node.get("type") {
        Some(Value::Array(a)) => a.iter().any(|t| t == "null"),
        _ => false,
    };
    let mut e: Vec<Value> = values.iter().map(|v| json!(v)).collect();
    if nullable {
        e.push(Value::Null);
    }
    if let Some(o) = node.as_object_mut() {
        o.insert("enum".into(), Value::Array(e));
    }
}

/// The schema, as written to [`SCHEMA_PATH`].
pub fn generate() -> Value {
    let mut g = SchemaSettings::draft2020_12().into_generator();
    let wf = g.subschema_for::<Workflow>();
    let mut root = g.into_root_schema_for::<Config>().to_value();
    assert_eq!(
        wf.get("$ref").and_then(Value::as_str),
        Some(format!("#/$defs/{}", spec::WORKFLOW_DEF).as_str())
    );
    let o = root.as_object_mut().expect("root is an object");
    o.insert(
        "$id".into(),
        json!("https://github.com/urbanisierung/neil/blob/main/docs/neil.schema.json"),
    );
    o.insert("title".into(), json!("neil.toml"));
    o.insert(
        "description".into(),
        json!(format!(
            "Neil's config file. Layer order (weakest first): {LAYER_ORDER}. {SECRET_RULE} \
             Workflow files (`<config dir>/workflows/*.toml`) follow `#/$defs/{}`. \
             Generated from the code; see docs/AGENTS-CONFIG.md.",
            spec::WORKFLOW_DEF
        )),
    );

    // Copy and closed value sets from the docs table.
    for d in FIELDS {
        let Some(found) = spec::lookup(&root, d.path) else {
            continue; // the tests report missing paths
        };
        let Some(node) = root.pointer_mut(&found.pointer) else {
            continue;
        };
        if let Some(o) = node.as_object_mut() {
            o.insert("description".into(), json!(d.summary));
            o.insert("x-neil-default".into(), json!(d.default));
            o.insert("x-neil-tier".into(), json!(d.tier.word()));
        }
        match enum_values(&d.kind) {
            Some((false, v)) => set_enum(node, v),
            Some((true, v)) => {
                if let Some(items) = node.get_mut("items") {
                    set_enum(items, v);
                } else if let Some(arr) = node.get_mut("anyOf").and_then(Value::as_array_mut) {
                    for b in arr.iter_mut().filter_map(|b| b.get_mut("items")) {
                        set_enum(b, v);
                    }
                }
            }
            None => {}
        }
    }
    // `[notify.kinds.<kind>]` keys are a closed set.
    if let Some(f) = spec::lookup(&root, "notify.kinds") {
        let (dp, _) = spec::deref(&root, f.pointer.clone());
        if let Some(n) = root.pointer_mut(&dp).and_then(Value::as_object_mut) {
            n.insert(
                "propertyNames".into(),
                json!({ "enum": neil_core::config::NOTIFY_KINDS }),
            );
        }
    }

    // The tag of each trigger variant.
    if let Some(arr) = root
        .pointer_mut("/$defs/Trigger/oneOf")
        .and_then(Value::as_array_mut)
    {
        for b in arr {
            if let Some(k) = b
                .pointer_mut("/properties/kind")
                .and_then(Value::as_object_mut)
            {
                k.insert(
                    "description".into(),
                    json!("Trigger kind: `manual` (palette, `neil wf run`) or `event` (a Neil event); `cron` is removed, use `[schedule]`."),
                );
            }
        }
    }

    for (path, src) in EXAMPLES {
        let ptr = if path.is_empty() {
            String::new()
        } else {
            let f = spec::lookup(&root, path).unwrap_or_else(|| panic!("example path {path}"));
            if *path == "workflow" {
                format!("/$defs/{}", spec::WORKFLOW_DEF)
            } else {
                f.pointer
            }
        };
        let v = example_value(path, src);
        if let Some(o) = root.pointer_mut(&ptr).and_then(Value::as_object_mut) {
            o.insert("examples".into(), json!([v]));
        }
    }
    root
}

/// [`generate`] as committed text (pretty, newline at the end).
pub fn generate_text() -> String {
    let mut s = serde_json::to_string_pretty(&generate()).expect("schema serialises");
    s.push('\n');
    s
}
