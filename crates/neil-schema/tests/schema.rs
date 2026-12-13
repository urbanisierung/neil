//! `docs/neil.schema.json` is generated, complete, and agrees with the real loaders.
use neil_core::config::{docs, spec};
use neil_schema::{EXAMPLES, SCHEMA_PATH, generate, generate_text, toml_json};
use serde_json::Value;
use std::path::PathBuf;

fn root_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Fails when the committed schema is stale. `NEIL_BLESS=1` rewrites it.
#[test]
fn committed_schema_is_current() {
    let path = root_dir().join(SCHEMA_PATH);
    let want = generate_text();
    if std::env::var_os("NEIL_BLESS").is_some() {
        std::fs::write(&path, &want).unwrap();
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        have == want,
        "{SCHEMA_PATH} is stale; regenerate it with: NEIL_BLESS=1 cargo test -p neil-schema"
    );
    // The binary embeds the same text.
    assert!(
        spec::SCHEMA_JSON == want,
        "rebuild neil-core after blessing"
    );
}

#[test]
fn every_documented_key_is_in_the_schema() {
    let s = generate();
    let missing: Vec<&str> = docs::FIELDS
        .iter()
        .map(|d| d.path)
        .filter(|p| spec::lookup(&s, p).is_none())
        .collect();
    assert!(missing.is_empty(), "not in the schema: {missing:?}");
}

/// Every key the types accept has a description (from FIELDS or a doc comment).
#[test]
fn every_key_is_described() {
    fn walk(root: &Value, ptr: &str, path: &str, out: &mut Vec<String>, depth: usize) {
        if depth > 8 {
            return;
        }
        for k in spec::children(root, ptr) {
            let p = if path.is_empty() {
                k.clone()
            } else {
                format!("{path}.{k}")
            };
            let Some(f) = spec::lookup(root, &p) else {
                out.push(format!("{p} (unresolvable)"));
                continue;
            };
            if spec::description(root, &f.pointer).is_none() {
                out.push(p.clone());
            }
            walk(root, &f.pointer, &p, out, depth + 1);
        }
    }
    let s = generate();
    let mut out = vec![];
    walk(&s, "", "", &mut out, 0);
    walk(
        &s,
        &format!("/$defs/{}", spec::WORKFLOW_DEF),
        "workflow",
        &mut out,
        0,
    );
    assert!(out.is_empty(), "keys without a description: {out:#?}");
}

fn validator(schema: &Value) -> (boon::Schemas, boon::SchemaIndex) {
    let mut c = boon::Compiler::new();
    c.add_resource("neil.schema.json", schema.clone()).unwrap();
    let mut ss = boon::Schemas::new();
    let i = c.compile("neil.schema.json", &mut ss).unwrap();
    (ss, i)
}

fn workflow_validator(schema: &Value) -> (boon::Schemas, boon::SchemaIndex) {
    let mut c = boon::Compiler::new();
    c.add_resource("neil.schema.json", schema.clone()).unwrap();
    let mut ss = boon::Schemas::new();
    let i = c
        .compile(
            &format!("neil.schema.json#/$defs/{}", spec::WORKFLOW_DEF),
            &mut ss,
        )
        .unwrap();
    (ss, i)
}

/// The schema accepts every example config and workflow in the repository, and the real
/// loaders accept every example in the schema.
#[test]
fn examples_agree_with_schema_and_loaders() {
    let s = generate();
    let (cs, ci) = validator(&s);
    let (ws, wi) = workflow_validator(&s);
    let ex = root_dir().join("examples");
    for f in ["neil.toml", "profiles.toml"] {
        let src = std::fs::read_to_string(ex.join(f)).unwrap();
        neil_core::config::load_str(&src).unwrap();
        if let Err(e) = cs.validate(&toml_json(&src), ci) {
            panic!("examples/{f}: {e:#}");
        }
    }
    for e in std::fs::read_dir(ex.join("workflows")).unwrap() {
        let p = e.unwrap().path();
        let src = std::fs::read_to_string(&p).unwrap();
        neil_workflow::Workflow::parse(&src).unwrap();
        if let Err(e) = ws.validate(&toml_json(&src), wi) {
            panic!("{}: {e:#}", p.display());
        }
    }
    let reg = neil_workflow::Registry::builtin();
    for (path, src) in EXAMPLES {
        if path.starts_with("workflow") {
            let full = if *path == "workflow" {
                src.to_string()
            } else {
                format!(
                    "name = \"x\"\n{src}\n[[step]]\nid = \"zz\"\nkind = \"notify\"\ntitle = \"t\"\n"
                )
            };
            let wf =
                neil_workflow::Workflow::parse(&full).unwrap_or_else(|e| panic!("{path}: {e}"));
            let errs: Vec<String> = neil_workflow::validate(&wf, &reg)
                .into_iter()
                .filter(|e| !e.contains("profile"))
                .collect();
            assert!(errs.is_empty(), "{path}: {errs:?}");
            if let Err(e) = ws.validate(&toml_json(&full), wi) {
                panic!("{path}: {e:#}");
            }
        } else {
            let cfg = neil_core::config::load_str(src).unwrap_or_else(|e| panic!("{path}: {e}"));
            for sub in &cfg.subscription {
                let e = neil_core::config::validate_subscription(sub);
                assert!(e.is_empty(), "{path}: {e:?}");
            }
            if let Err(e) = cs.validate(&toml_json(src), ci) {
                panic!("{path}: {e:#}");
            }
        }
    }
}

/// The schema rejects what the loader rejects: unknown keys, wrong enum values, a step of a
/// built-in kind with a foreign param.
#[test]
fn schema_rejects_mistakes() {
    let s = generate();
    let (cs, ci) = validator(&s);
    let (ws, wi) = workflow_validator(&s);
    for bad in [
        "[global]\nmax_sessions = 3\n",
        "[[subscription]]\nid = \"a\"\nkind = \"gitlab\"\n",
        "[[subscription]]\nid = \"a\"\nkind = \"github\"\nevents = [\"pushed\"]\n",
        "[profiles.w]\ndefault_location = \"moon\"\n",
    ] {
        assert!(
            cs.validate(&toml_json(bad), ci).is_err(),
            "schema accepted: {bad}"
        );
    }
    let wf =
        "name = \"x\"\n[[step]]\nid = \"a\"\nkind = \"notify\"\ntitle = \"t\"\nargv = [\"ls\"]\n";
    assert!(ws.validate(&toml_json(wf), wi).is_err());
}

#[test]
fn lookup_and_toml_examples() {
    let s = generate();
    let f = spec::lookup(&s, "subscription[gh].kind").unwrap();
    assert_eq!(
        spec::allowed(&s, &f.pointer).unwrap(),
        vec![
            Value::from("github"),
            Value::from("claude"),
            Value::from("plugin")
        ]
    );
    assert_eq!(
        spec::as_toml(&f.trail, &Value::from("github")).unwrap(),
        "[[subscription]]\nkind = \"github\"\n"
    );
    let f = spec::lookup(&s, "workflow.steps").unwrap();
    assert!(f.workflow);
    assert!(spec::lookup(&s, "workflow.step.prompt").is_some());
    assert!(spec::lookup(&s, "profiles.work.label").is_some());
    assert!(spec::lookup(&s, "global.nope").is_none());
}

/// Every TOML block of docs/AGENTS-CONFIG.md and the skill is accepted by the real loaders
/// and by the schema (a workflow block has `[[step]]`, a step-only block is wrapped).
#[test]
fn guide_examples_are_valid() {
    let s = generate();
    let (cs, ci) = validator(&s);
    let (ws, wi) = workflow_validator(&s);
    let reg = neil_workflow::Registry::builtin();
    for doc in ["docs/AGENTS-CONFIG.md", "docs/skills/neil-config/SKILL.md"] {
        let md = std::fs::read_to_string(root_dir().join(doc)).unwrap();
        let blocks: Vec<&str> = md
            .split("```toml\n")
            .skip(1)
            .map(|b| b.split("```").next().unwrap())
            .collect();
        assert!(!blocks.is_empty(), "{doc}: no toml blocks");
        for b in blocks {
            let is_step_only = b.trim_start().starts_with("[[step]]");
            if b.contains("[[step]]") {
                let full = if is_step_only {
                    format!("name = \"x\"\n{b}")
                } else {
                    b.to_string()
                };
                let wf = neil_workflow::Workflow::parse(&full)
                    .unwrap_or_else(|e| panic!("{doc}: {e}\n{b}"));
                let errs: Vec<String> = neil_workflow::validate(&wf, &reg)
                    .into_iter()
                    .filter(|e| !e.contains("profile"))
                    .collect();
                assert!(errs.is_empty(), "{doc}: {errs:?}\n{b}");
                if let Err(e) = ws.validate(&toml_json(&full), wi) {
                    panic!("{doc}: {e:#}\n{b}");
                }
            } else {
                let cfg =
                    neil_core::config::load_str(b).unwrap_or_else(|e| panic!("{doc}: {e}\n{b}"));
                for sub in &cfg.subscription {
                    let e = neil_core::config::validate_subscription(sub);
                    assert!(e.is_empty(), "{doc}: {e:?}\n{b}");
                }
                if let Err(e) = cs.validate(&toml_json(b), ci) {
                    panic!("{doc}: {e:#}\n{b}");
                }
            }
        }
    }
}

/// The review loop contract (round 3): its sections and `[[repos]]` keys are in the schema,
/// and the notify kinds list has the four new kinds.
#[test]
fn review_loop_contract_is_in_the_schema() {
    let v: Value = serde_json::from_str(&generate_text()).unwrap();
    let s = v.to_string();
    for k in [
        "review_loop",
        "mentions",
        "focus",
        "max_rounds",
        "max_runs_per_day",
        "default_minutes",
        "cloud_env",
        "cloud_with",
        "needs_secrets",
        "\"reminder\"",
        "\"digest\"",
    ] {
        assert!(s.contains(k), "schema lacks {k}");
    }
}
