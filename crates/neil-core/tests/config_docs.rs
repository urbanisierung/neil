use neil_core::config::{
    Config,
    docs::{self, FIELDS, FieldKind, OPAQUE, Step},
    load_str,
    schema::NOTIFY_URGENCIES,
};
use neil_core::onboard::write::RefKind;
use std::collections::BTreeSet;

const EX: &str = include_str!("../../../examples/neil.toml");

/// Arrays of tables: an empty one is not a key of its own.
const ARRAY_TABLES: &[&str] = &[
    "environments",
    "repos",
    "source",
    "subscription",
    "state",
    "attention",
    "queue",
    "bind",
    "wizard",
    "web.view",
    "agent",
    "command",
    "project",
];

/// Keys absent from both walks: optional fields that are `None` in the example,
/// everything under `[profiles.*]`, and sections the example leaves out.
const HAND_LIST: &[&str] = &[
    "bridges.slack",
    "bridges.slack_threads",
    "global.browser",
    "keys.commit",
    "open.chrome_profile",
    "open.browser_cmd",
    "profiles.<p>.browser",
    "profiles.<p>.label",
    "profiles.<p>.claude_bin",
    "profiles.<p>.claude_config_dir",
    "profiles.<p>.gh_config_dir",
    "profiles.<p>.cloud_scope",
    "profiles.<p>.opencode_bin",
    "profiles.<p>.default_agent",
    "profiles.<p>.home",
    "profiles.<p>.data_dir",
    "profiles.<p>.default_environment",
    "profiles.<p>.environments",
    "profiles.<p>.repos",
    "repos.path",
    "repos.cloud_env",
    "repos.cloud_with",
    "repos.needs_secrets",
    "review_loop.channel",
    "profiles.<p>.default_location",
    "profiles.<p>.work_dirs",
    "profiles.<p>.permission_mode",
    "profiles.<p>.local_env",
    "profiles.<p>.agent_bin",
    "profiles.<p>.notify",
    "profiles.<p>.narro_hosts",
    "profiles.<p>.summarise",
    "bind.view",
    "ledger.daily_warn_usd",
    "ledger.prices.<model>.input",
    "ledger.prices.<model>.output",
    "ledger.prices.<model>.cache_read",
    "ledger.prices.<model>.cache_write_5m",
    "ledger.prices.<model>.cache_write_1h",
    "notify.quiet.utc_offset_minutes",
    "notify.kinds.<kind>.enabled",
    "notify.kinds.<kind>.sound",
    "notify.kinds.<kind>.sound_name",
    "notify.kinds.<kind>.sound_file",
    "notify.kinds.<kind>.urgency",
    "notify.rules.<n>",
    "surface.remote.port",
    "backup.dir",
    "notes.sync_dir",
    "backup.keep",
    "backup.interval_secs",
    "agent.name",
    "agent.label",
    "agent.bin",
    "agent.args",
    "agent.prompt",
    "agent.resume",
    "agent.resume_id",
    "agent.usage",
    "command.name",
    "command.argv",
    "command.project",
    "command.cwd",
    "command.kind",
    "command.parser",
    "command.ok",
    "command.fail",
    "command.every",
    "command.notify",
    "project.name",
    "project.url",
    "project.repos",
    "project.dirs",
];

fn walk(v: &toml::Value, path: &str, out: &mut BTreeSet<String>) {
    match v {
        toml::Value::Table(t) => {
            for (k, v) in t {
                let p = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                walk(v, &p, out);
            }
        }
        toml::Value::Array(a) if a.iter().any(toml::Value::is_table) => {
            for e in a {
                walk(e, path, out);
            }
        }
        toml::Value::Array(a) if a.is_empty() && ARRAY_TABLES.contains(&path) => {}
        _ => {
            out.insert(docs::normalize(path));
        }
    }
}

fn walked() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let d = toml::Value::try_from(Config::default()).unwrap();
    walk(&d, "", &mut out);
    let ex = toml::Value::try_from(load_str(EX).unwrap()).unwrap();
    walk(&ex, "", &mut out);
    out
}

fn documented() -> BTreeSet<&'static str> {
    FIELDS.iter().map(|d| d.path).collect()
}

#[test]
fn every_default_key_documented() {
    let doc = documented();
    let missing: Vec<_> = walked()
        .into_iter()
        .filter(|p| !doc.contains(p.as_str()))
        .collect();
    assert!(missing.is_empty(), "keys without a FieldDoc: {missing:?}");
}

#[test]
fn every_optional_none_key_documented() {
    let doc = documented();
    let found = walked();
    for k in HAND_LIST {
        assert!(doc.contains(k), "hand-list key {k} has no FieldDoc");
        assert!(
            !found.contains(*k),
            "hand-list key {k} is already found by the walk; remove it"
        );
    }
}

#[test]
fn summaries_are_short() {
    for d in FIELDS {
        let s = d.summary;
        assert!(
            s.chars().count() <= 90,
            "{}: too long ({})",
            d.path,
            s.len()
        );
        assert!(s.ends_with('.'), "{}: no final period", d.path);
        assert!(!s.contains(". "), "{}: more than one sentence", d.path);
        let low = s.to_lowercase();
        for w in ["token", "secret", "password"] {
            assert!(!low.contains(w), "{}: mentions {w}", d.path);
        }
    }
}

#[test]
fn no_orphans() {
    let found = walked();
    let hand: BTreeSet<&str> = HAND_LIST.iter().copied().collect();
    for d in FIELDS {
        assert!(
            found.contains(d.path) || hand.contains(d.path),
            "{} matches no schema key",
            d.path
        );
    }
    let all: BTreeSet<_> = FIELDS.iter().map(|d| d.path).collect();
    assert_eq!(all.len(), FIELDS.len(), "duplicate paths");
}

#[test]
fn lookup() {
    let d = docs::get("profiles.work.work_dirs").unwrap();
    assert_eq!(d.path, "profiles.<p>.work_dirs");
    assert_eq!(docs::get("repos.0.slug").unwrap().path, "repos.slug");
    assert_eq!(
        docs::get("flow.pr.stage.review.when").unwrap().path,
        "flow.<n>.stage.<s>.when"
    );
    assert!(docs::get("nope.nothing").is_none());
}

#[test]
fn steps_and_table() {
    assert!(docs::for_step(Step::Claude).any(|d| d.path == "global.claude_bin"));
    for s in [
        Step::Claude,
        Step::Location,
        Step::Repos,
        Step::Notify,
        Step::Gh,
        Step::Narro,
        Step::Web,
        Step::Backup,
        Step::Profile,
    ] {
        assert!(docs::for_step(s).next().is_some(), "{s:?} has no keys");
    }
    assert_eq!(serde_json::to_string(&Step::Gh).unwrap(), "\"gh\"");
    let t = docs::markdown_table();
    assert!(t.starts_with("| Key | Explanation | Default |\n|---|---|---|\n"));
    assert_eq!(t.lines().count(), FIELDS.len() + 2);
}

/// The table committed in `docs/CONFIG.md` is the generated one.
#[test]
fn committed_table_matches_generated() {
    let md = include_str!("../../../docs/CONFIG.md");
    let begin = "<!-- config-docs:begin -->";
    let end = "<!-- config-docs:end -->";
    let from = md.find(begin).expect("begin marker") + begin.len();
    let to = md.find(end).expect("end marker");
    assert_eq!(
        md[from..to].trim(),
        docs::markdown_table().trim(),
        "docs/CONFIG.md is stale; regenerate the table between the markers"
    );
}

/// Prints the table: `cargo test -p neil-core --test config_docs print_table -- --ignored --nocapture`.
#[test]
#[ignore]
fn print_table() {
    println!("<<<{}>>>", docs::markdown_table());
}

#[test]
fn opaque_list_matches_fields() {
    for d in FIELDS.iter().filter(|d| d.kind == FieldKind::Opaque) {
        assert!(
            OPAQUE.iter().any(|(p, _)| *p == d.path),
            "{} is opaque but not in OPAQUE",
            d.path
        );
    }
    for (p, why) in OPAQUE {
        assert!(!why.trim().is_empty(), "{p}: empty reason");
        let d = docs::get(p).unwrap_or_else(|| panic!("{p} in OPAQUE is not a field"));
        assert_eq!(d.kind, FieldKind::Opaque, "{p} in OPAQUE is not opaque");
    }
}

#[test]
fn schema_json_has_kind_everywhere() {
    let v = docs::schema_json();
    let fields = v["fields"].as_array().unwrap();
    assert!(!fields.is_empty());
    for f in fields {
        let k = f["kind"].as_str().unwrap_or("");
        assert!(!k.is_empty(), "{} has no kind", f["path"]);
    }
}

#[test]
fn kind_spot_checks() {
    let kind = |p: &str| docs::get(p).unwrap_or_else(|| panic!("no {p}")).kind;
    assert_eq!(
        kind("global.default_environment"),
        FieldKind::Ref(RefKind::Environment)
    );
    assert_eq!(kind("environments.cloud_env_id"), FieldKind::Text);
    match kind("notify.urgency") {
        FieldKind::Enum(v) => assert_eq!(v, &NOTIFY_URGENCIES[..]),
        k => panic!("notify.urgency is {k:?}"),
    }
    match kind("profiles.<p>.environments") {
        FieldKind::List(inner) => assert_eq!(*inner, FieldKind::Ref(RefKind::Environment)),
        k => panic!("environments is {k:?}"),
    }
}
