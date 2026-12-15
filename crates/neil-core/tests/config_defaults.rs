use neil_core::{ConfigError, config::*};

const CEIL: GuardCeiling = GuardCeiling {
    verbs: &["answer", "approve", "pin"],
    shapes: &["gh_pr_comment", "gh_pr_auto_merge"],
    fields: &["title", "light", "state", "repo", "pr"],
    overlay: &["pin", "mute", "note", "snooze"],
};
fn ok(_: &str) -> Result<(), String> {
    Ok(())
}
fn check(c: &Config) -> Result<(), Vec<ConfigError>> {
    validate(
        c,
        &ValidateCtx {
            ceiling: &CEIL,
            compile_expr: &ok,
        },
    )
}
fn paths(errs: &[ConfigError]) -> Vec<String> {
    errs.iter()
        .filter_map(|e| match e {
            ConfigError::Invalid { path, .. } => Some(path.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn default_config_validates() {
    check(&Config::default()).unwrap();
}

#[test]
fn empty_file_validates() {
    check(&load_str("").unwrap()).unwrap();
}

#[test]
fn explicit_envs_still_checked() {
    // one entry and no default: valid (the default names nothing an edit can remove)
    let c = load_str("[[environments]]\nid = \"a\"\n").unwrap();
    assert_eq!(c.global.default_environment, None);
    check(&c).unwrap();
    // an explicit default that is not in the list stays an error
    let c = load_str("[global]\ndefault_environment = \"default\"\n[[environments]]\nid = \"a\"\n")
        .unwrap();
    let errs = check(&c).unwrap_err();
    assert_eq!(paths(&errs), ["global.default_environment"]);
}

#[test]
fn repo_env_default_ok_without_envs() {
    let c = load_str("[[repos]]\nslug = \"o/r\"\n").unwrap();
    check(&c).unwrap();
    let c = load_str("[[repos]]\nslug = \"o/r\"\nenvironment = \"x\"\n").unwrap();
    let errs = check(&c).unwrap_err();
    assert_eq!(paths(&errs), ["repos[o/r].environment"]);
}

#[test]
fn environment_names_lists_implicit() {
    assert_eq!(environment_names(&Config::default()), ["default"]);
    let c = load_str("[[environments]]\nid = \"a\"\n").unwrap();
    assert_eq!(environment_names(&c), ["a"]);
}

#[test]
fn environment_lookup() {
    let c = Config::default();
    let e = environment(&c, DEFAULT_ENVIRONMENT).unwrap();
    assert!(e.cloud_env_id.is_empty() && e.prompt.is_empty());
    assert!(environment(&c, "x").is_none());
    let c = load_str("[[environments]]\nid = \"a\"\ncloud_env_id = \"e\"\n").unwrap();
    assert_eq!(environment(&c, "a").unwrap().cloud_env_id, "e");
    assert!(environment(&c, DEFAULT_ENVIRONMENT).is_none());
}

/// Retention deletes history, so it is opt-in: an upgrade never removes data on its own.
#[test]
fn retention_is_off_unless_enabled() {
    assert!(!RetentionCfg::default().enabled);
    let c: RetentionCfg = toml::from_str("archived_events_keep = 500").unwrap();
    assert!(!c.enabled);
    let c: RetentionCfg = toml::from_str("enabled = true").unwrap();
    assert!(c.enabled);
}
