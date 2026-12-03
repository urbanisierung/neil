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
