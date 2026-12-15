//! Hub config additions (docs/design/hub-plan-3.md §4.3): `[ledger]`, `[diary]`,
//! `profiles.<p>.summarise`, `bind.view`, notify kind `budget_warn`.
use neil_core::{ConfigError, config::*};

fn ok(_: &str) -> Result<(), String> {
    Ok(())
}
const CEIL: GuardCeiling = GuardCeiling {
    verbs: &[],
    shapes: &[],
    fields: &[],
    overlay: &["pin", "mute", "note", "snooze"],
};
fn check(c: &Config) -> Result<(), Vec<ConfigError>> {
    validate(
        c,
        &ValidateCtx {
            ceiling: &CEIL,
            compile_expr: &ok,
        },
    )
}
fn errs(src: &str) -> Vec<String> {
    match check(&load_str(src).unwrap()) {
        Ok(()) => vec![],
        Err(v) => v.iter().map(|e| e.to_string()).collect(),
    }
}

#[test]
fn hub_sections_default() {
    let c = Config::default();
    assert!(c.ledger.show_usd);
    assert_eq!(c.ledger.daily_warn_usd, None);
    assert!(c.ledger.prices.is_empty());
    assert_eq!(c.diary.summary_model, "haiku");
    assert_eq!(c.config_agent.model, "haiku");
    assert_eq!(c.diary.summary_budget_usd, 0.02);
    assert_eq!(c.diary.summary_max_per_day, 50);
    check(&c).unwrap();
}

#[test]
fn hub_sections_parse_and_validate() {
    let c = load_str(
        r#"
[ledger]
show_usd = false
daily_warn_usd = 20.0
[ledger.prices."claude-opus-5"]
input = 15.0
output = 75.0
cache_read = 1.5
cache_write_5m = 18.75
cache_write_1h = 30.0
[diary]
summary_model = "sonnet"
summary_budget_usd = 0.05
summary_max_per_day = 10
[profiles.work]
summarise = true
[[bind]]
key = "s"
action = "prs.start"
view = "prs"
[notify.kinds.budget_warn]
enabled = true
"#,
    )
    .unwrap();
    check(&c).unwrap();
    assert!(!c.ledger.show_usd);
    assert_eq!(c.ledger.daily_warn_usd, Some(20.0));
    assert_eq!(c.ledger.prices["claude-opus-5"].output, 75.0);
    assert_eq!(c.diary.summary_model, "sonnet");
    assert_eq!(c.profiles["work"].summarise, Some(true));
    assert_eq!(c.bind[0].view.as_deref(), Some("prs"));
    assert!(NOTIFY_KINDS.contains(&"budget_warn"));
}

#[test]
fn hub_sections_reject_bad_values() {
    let e = errs("[[bind]]\nkey = \"s\"\naction = \"x\"\nview = \"nope\"\n");
    assert!(
        e.iter()
            .any(|m| m.contains("bind") && m.contains("nope") && m.contains("prs")),
        "{e:?}"
    );
    let e = errs("[ledger.prices.m]\ninput = -1.0\n");
    assert!(
        e.iter().any(|m| m.contains("ledger.prices.m.input")),
        "{e:?}"
    );
    for v in ["0.0", "-3.0"] {
        let e = errs(&format!("[ledger]\ndaily_warn_usd = {v}\n"));
        assert!(
            e.iter().any(|m| m.contains("ledger.daily_warn_usd")),
            "{v}: {e:?}"
        );
    }
    let e = errs("[diary]\nsummary_budget_usd = -0.1\n");
    assert!(
        e.iter().any(|m| m.contains("diary.summary_budget_usd")),
        "{e:?}"
    );
}

#[test]
fn hub_sections_are_documented_and_hot() {
    for p in [
        "ledger.show_usd",
        "ledger.daily_warn_usd",
        "ledger.prices.<model>.input",
        "ledger.prices.<model>.output",
        "ledger.prices.<model>.cache_read",
        "ledger.prices.<model>.cache_write_5m",
        "ledger.prices.<model>.cache_write_1h",
        "diary.summary_model",
        "diary.summary_budget_usd",
        "diary.summary_max_per_day",
        "config_agent.model",
        "profiles.<p>.summarise",
        "bind.view",
    ] {
        assert!(docs::get(p).is_some(), "no FieldDoc for {p}");
    }
    assert!(docs::get("ledger.prices.claude-opus-5.input").is_some());
    let a = Config::default();
    let b = load_str("[ledger]\ndaily_warn_usd = 5.0\n[diary]\nsummary_max_per_day = 3\n").unwrap();
    assert_eq!(hot::classify(&a, &b), hot::Reload::Hot);
}

// ---- Resolver (hub-plan-3 §4.4) -------------------------------------------------------

fn res(cfg: &Config, profile: &str, repo: Option<&str>) -> (String, Option<String>) {
    let p = profile_of(cfg, profile);
    let r = resolve_environment(cfg, &p, repo).unwrap();
    (r.id.to_string(), r.warning)
}
fn profile_of(cfg: &Config, name: &str) -> Profile {
    neil_core::config::profile(cfg, name).unwrap().into_owned()
}

/// The trap the user hit: default config + one `[[environments]]` entry.
#[test]
fn first_environment_entry_is_valid_and_used() {
    let c = load_str("[[environments]]\nid = \"staging\"\ncloud_env_id = \"env_abc\"\n").unwrap();
    check(&c).unwrap();
    assert_eq!(c.global.default_environment, None);
    assert_eq!(res(&c, "default", None), ("staging".into(), None));
    // what the orchestrator asks for a session with no repository
    assert_eq!(profile_of(&c, "default").default_environment(&c), "staging");
    assert!(warnings(&c).is_empty(), "{:?}", warnings(&c));
}

#[test]
fn implicit_environment_when_list_is_empty() {
    let c = Config::default();
    assert_eq!(res(&c, "default", None), ("default".into(), None));
    // explicit "default" keeps its meaning
    let c = load_str("[global]\ndefault_environment = \"default\"\n").unwrap();
    check(&c).unwrap();
    assert_eq!(res(&c, "default", None).0, "default");
}

const TWO: &str = "[[environments]]\nid = \"a\"\n[[environments]]\nid = \"b\"\n";

#[test]
fn resolution_order() {
    // repo → profile → global → id `default` → only → first (+warning)
    let c = load_str(&format!(
        "{TWO}[[environments]]\nid = \"c\"\n[global]\ndefault_environment = \"b\"\n\
         [profiles.p]\ndefault_environment = \"c\"\n[profiles.q]\n\
         [[repos]]\nslug = \"acme/api\"\nenvironment = \"a\"\n[[repos]]\nslug = \"acme/web\"\n"
    ))
    .unwrap();
    check(&c).unwrap();
    assert_eq!(res(&c, "p", Some("acme/api")).0, "a", "repo first");
    assert_eq!(res(&c, "p", Some("acme/web")).0, "c", "then profile");
    assert_eq!(res(&c, "p", None).0, "c");
    assert_eq!(res(&c, "q", None).0, "b", "then global");
    let c = load_str(&format!("{TWO}[[environments]]\nid = \"default\"\n")).unwrap();
    assert_eq!(
        res(&c, "default", None),
        ("default".into(), None),
        "then id default"
    );
    let c = load_str("[[environments]]\nid = \"solo\"\n").unwrap();
    assert_eq!(
        res(&c, "default", None),
        ("solo".into(), None),
        "then the only one"
    );
    let c = load_str(TWO).unwrap();
    check(&c).unwrap();
    let (id, w) = res(&c, "default", None);
    assert_eq!(id, "a", "then the first");
    let w = w.expect("warning");
    assert!(
        w.contains("several environments") && w.contains("\"a\""),
        "{w}"
    );
    assert!(
        warnings(&c)
            .iter()
            .any(|x| x.contains("several environments")),
        "a warning, not an error"
    );
}

#[test]
fn allowlist_filters_every_step() {
    // global default `a` is not allowed for profile p: skipped, p's only allowed entry wins
    let c = load_str(&format!(
        "{TWO}[global]\ndefault_environment = \"a\"\n[profiles.p]\nenvironments = [\"b\"]\n"
    ))
    .unwrap();
    check(&c).unwrap();
    assert_eq!(res(&c, "p", None), ("b".into(), None));
    // an entry with id `default` the profile may not use is skipped too
    let c = load_str(&format!(
        "{TWO}[[environments]]\nid = \"default\"\n[profiles.p]\nenvironments = [\"b\", \"a\"]\n"
    ))
    .unwrap();
    let (id, w) = res(&c, "p", None);
    assert_eq!(id, "a", "first allowed in configured order");
    assert!(w.is_some());
    // a repo's explicit environment the profile may not use stays an error
    let c = load_str(&format!(
        "{TWO}[profiles.p]\nenvironments = [\"b\"]\n[[repos]]\nslug = \"acme/api\"\nenvironment = \"a\"\n"
    ))
    .unwrap();
    let p = profile_of(&c, "p");
    let e = resolve_environment(&c, &p, Some("acme/api"))
        .unwrap_err()
        .to_string();
    assert!(e.contains("\"a\"") && e.contains("\"b\""), "{e}");
}

#[test]
fn unknown_references_name_the_value_and_the_defined_ones() {
    for (src, path) in [
        (
            "[global]\ndefault_environment = \"prod\"\n",
            "global.default_environment",
        ),
        (
            "[[repos]]\nslug = \"acme/api\"\nenvironment = \"prod\"\n",
            "repos[acme/api].environment",
        ),
        (
            "[profiles.p]\ndefault_environment = \"prod\"\n",
            "profiles.p.default_environment",
        ),
        (
            "[profiles.p]\nenvironments = [\"prod\"]\n",
            "profiles.p.environments",
        ),
    ] {
        let e = errs(&format!("{TWO}{src}"));
        assert!(
            e.iter().any(|m| m.contains(path)
                && m.contains("\"prod\"")
                && m.contains("\"a\"")
                && m.contains("\"b\"")),
            "{path}: {e:?}"
        );
    }
    // with no list, the implicit one is named
    let e = errs("[global]\ndefault_environment = \"prod\"\n");
    assert!(
        e.iter()
            .any(|m| m.contains("\"prod\"") && m.contains("\"default\"")),
        "{e:?}"
    );
}

#[test]
fn several_profiles_without_default_warn_and_pick_first_by_name() {
    let c = load_str("[profiles.zeta]\n[profiles.alpha]\n").unwrap();
    check(&c).unwrap();
    assert_eq!(active_profile_name(&c, None, None).unwrap(), "alpha");
    assert!(
        warnings(&c)
            .iter()
            .any(|w| w.contains("default_profile") && w.contains("alpha")),
        "{:?}",
        warnings(&c)
    );
    let e = errs("[global]\ndefault_profile = \"nope\"\n[profiles.zeta]\n[profiles.alpha]\n");
    assert!(
        e.iter()
            .any(|m| m.contains("\"nope\"") && m.contains("\"alpha\"") && m.contains("\"zeta\"")),
        "{e:?}"
    );
    let e = active_profile_name(&c, Some("nope"), None)
        .unwrap_err()
        .to_string();
    assert!(e.contains("\"nope\"") && e.contains("\"alpha\""), "{e}");
}

#[test]
fn cloud_env_id_shape() {
    check(&load_str("[[environments]]\nid = \"a\"\ncloud_env_id = \"env_01AbC-x_y\"\n").unwrap())
        .unwrap();
    let e = errs("[[environments]]\nid = \"a\"\ncloud_env_id = \"env 1; rm\"\n");
    assert!(
        e.iter().any(|m| m.contains("environments[a].cloud_env_id")),
        "{e:?}"
    );
}

#[test]
fn pr_watch_source_needs_label_repos_and_a_sane_interval() {
    let bad = r#"[[environments]]
id="default"
cloud_env_id="e"
[[source]]
id="w"
kind="pr_watch"
label="-x"
every_secs=5
"#;
    let e = check(&neil_core::config::load_str(bad).unwrap()).unwrap_err();
    let t = format!("{e:?}");
    assert!(
        t.contains("label") && t.contains("repos") && t.contains("every_secs"),
        "{t}"
    );
    let ok = r#"[[environments]]
id="default"
cloud_env_id="e"
[[source]]
id="w"
kind="pr_watch"
repos=["acme/api"]
label="ready to merge"
"#;
    check(&neil_core::config::load_str(ok).unwrap()).unwrap();
}
