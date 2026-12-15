use neil_core::capabilities::{ALL, Ctx, Status, markdown_table, status};
use neil_core::config::{Config, docs::FIELDS, load_str};
use std::collections::BTreeSet;
use std::path::Path;

fn ctx(cfg: &Config) -> Ctx<'_> {
    Ctx {
        cfg,
        checklist: None,
        workflows: 0,
        tools: 0,
        plugins: 0,
    }
}

fn st(id: &str, cfg: &Config) -> Status {
    let c = ALL
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no capability {id}"));
    status(c, &ctx(cfg))
}

fn sections() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let d = toml::Value::try_from(Config::default()).unwrap();
    out.extend(d.as_table().unwrap().keys().cloned());
    out.extend(
        FIELDS
            .iter()
            .map(|f| f.path.split('.').next().unwrap().to_string()),
    );
    out
}

#[test]
fn every_section_has_a_capability() {
    let owned: BTreeSet<&str> = ALL
        .iter()
        .flat_map(|c| c.sections.iter().copied())
        .collect();
    for s in sections() {
        assert!(
            owned.contains(s.as_str()),
            "config section `{s}` belongs to no capability: register it in neil_core::capabilities::ALL"
        );
    }
}

#[test]
fn ids_unique_and_summaries_short() {
    let mut seen = BTreeSet::new();
    for c in ALL {
        assert!(seen.insert(c.id), "duplicate id {}", c.id);
        assert!(
            c.summary.chars().count() <= 90,
            "{}: summary too long",
            c.id
        );
        assert!(!c.title.is_empty());
    }
}

#[test]
fn docs_paths_exist() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for c in ALL {
        assert!(root.join(c.docs).is_file(), "{}: missing {}", c.id, c.docs);
    }
}

#[test]
fn committed_table_matches_generated() {
    let md = include_str!("../../../docs/CAPABILITIES.md");
    let begin = "<!-- capabilities:begin -->";
    let end = "<!-- capabilities:end -->";
    let from = md.find(begin).expect("begin marker") + begin.len();
    let to = md.find(end).expect("end marker");
    assert_eq!(
        md[from..to].trim(),
        markdown_table().trim(),
        "docs/CAPABILITIES.md is stale; regenerate the table between the markers \
         (cargo test -p neil-core --test capabilities print_table -- --ignored --nocapture)"
    );
}

#[test]
#[ignore]
fn print_table() {
    println!("<<<{}>>>", markdown_table());
}

#[test]
fn default_config_rules_are_default() {
    let cfg = Config::default();
    for id in [
        "rules.flow",
        "rules.queue",
        "rules.group",
        "rules.light",
        "rules.overlay",
        "rules.thresholds",
    ] {
        assert_eq!(st(id, &cfg), Status::Default, "{id}");
    }
    let base = Config::default();
    let loaded = neil_core::config::with_default_rules(&base);
    assert_eq!(st("rules.state", &loaded), Status::Default);
    assert_eq!(st("rules.attention", &loaded), Status::Default);
}

#[test]
fn source_makes_sources_ready() {
    assert_eq!(st("sources", &Config::default()), Status::Default);
    let cfg = load_str("[[source]]\nid = \"prs\"\nkind = \"github_pr\"\n").unwrap();
    assert_eq!(st("sources", &cfg), Status::Ready);
}

#[test]
fn web_surface_off_when_disabled() {
    let mut cfg = Config::default();
    cfg.surface.web.enabled = false;
    assert_eq!(st("surface.web", &cfg), Status::Off);
    cfg.surface.web.enabled = true;
    assert_eq!(st("surface.web", &cfg), Status::Ready);
}

#[test]
fn counts_come_from_the_caller() {
    let cfg = Config::default();
    let c = ALL.iter().find(|c| c.id == "workflows").unwrap();
    assert_eq!(status(c, &ctx(&cfg)), Status::Default);
    let with = Ctx {
        workflows: 3,
        ..ctx(&cfg)
    };
    assert_eq!(status(c, &with), Status::Ready);
}

#[test]
fn status_never_carries_secret_words() {
    let cfg = Config::default();
    for c in ALL {
        let s = format!("{:?}", status(c, &ctx(&cfg))).to_lowercase();
        assert!(!s.contains("sk-") && !s.contains("password"), "{}", c.id);
    }
}

#[test]
fn prompt_has_target_rules_and_only_item_sections() {
    use neil_core::capabilities::{claude_prompt, find};
    use neil_core::config::docs::schema_markdown;
    let c = find("notifications").unwrap();
    let target = Path::new("/home/u/.config/neil/neil.toml");
    let md = schema_markdown(Some(c.sections));
    let p = claude_prompt(Some(c), target, "user", &md, "notify.sound = true");
    assert!(p.contains("/home/u/.config/neil/neil.toml (user)"));
    assert!(p.contains("Goal: Notifications"));
    assert!(p.contains("neil secret set"));
    assert!(p.contains("neil config check /home/u/.config/neil/neil.toml"));
    assert!(p.contains("`notify.sound`"));
    assert!(!p.contains("`surface.web.enabled`"));
    let g = claude_prompt(None, target, "user", &schema_markdown(None), "");
    assert!(!g.contains("Goal:"));
    assert!(g.contains("`surface.web.enabled`"));
}

#[test]
fn schema_json_shape() {
    let v = neil_core::config::docs::schema_json();
    assert!(v["layer_order"].is_string());
    assert!(v["cwd_allowed"].as_array().unwrap().len() > 3);
    assert!(
        v["secret_rule"]
            .as_str()
            .unwrap()
            .contains("neil secret set")
    );
    let f = v["fields"].as_array().unwrap();
    assert_eq!(f.len(), FIELDS.len());
    let n = f.iter().find(|x| x["path"] == "notify.sound").unwrap();
    for k in ["summary", "default", "tier"] {
        assert!(n[k].is_string());
    }
}
