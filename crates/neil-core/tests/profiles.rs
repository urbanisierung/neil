use neil_core::{ConfigError, config::*};
use std::path::Path;

const BASE: &str = r#"
[global]
default_profile = "work"
[[environments]]
id = "default"
cloud_env_id = "env_a"
[[environments]]
id = "oss"
cloud_env_id = "env_b"
[profiles.work]
label = "Work"
claude_config_dir = "~/.claude-work"
environments = ["default"]
repos = ["acme/api", "acme/web"]
work_dirs = ["~/src/acme", "/srv/acme"]
notify = ["os"]
[profiles.personal]
claude_config_dir = "/home/me/.claude-personal"
home = "/home/me/personal-home"
default_environment = "oss"
"#;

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

#[test]
fn base_validates() {
    check(&load_str(BASE).unwrap()).unwrap();
}

#[test]
fn precedence_cli_then_env_then_default() {
    let c = load_str(BASE).unwrap();
    assert_eq!(active_profile_name(&c, None, None).unwrap(), "work");
    assert_eq!(
        active_profile_name(&c, None, Some("personal")).unwrap(),
        "personal"
    );
    assert_eq!(
        active_profile_name(&c, Some("work"), Some("personal")).unwrap(),
        "work"
    );
    // blank values fall through
    assert_eq!(
        active_profile_name(&c, Some(" "), Some("")).unwrap(),
        "work"
    );
    assert!(active_profile_name(&c, Some("nope"), None).is_err());
    assert!(active_profile_name(&c, None, Some("nope")).is_err());
}

#[test]
fn no_profiles_means_implicit_default() {
    let c = load_str("").unwrap();
    assert_eq!(
        active_profile_name(&c, None, None).unwrap(),
        DEFAULT_PROFILE
    );
    assert!(active_profile_name(&c, Some("work"), None).is_err());
    assert_eq!(profile_names(&c), vec!["default"]);
    assert_eq!(profile(&c, "default").unwrap().launch_env(None), vec![]);
}

#[test]
fn several_profiles_without_default_use_the_first_by_name() {
    let src = BASE.replace("default_profile = \"work\"", "");
    let c = load_str(&src).unwrap();
    assert_eq!(active_profile_name(&c, None, None).unwrap(), "personal");
    check(&c).unwrap();
    assert!(
        warnings(&c)
            .iter()
            .any(|w| w.contains("global.default_profile"))
    );
}

#[test]
fn validation_catches_bad_profiles() {
    let src = r#"
[[environments]]
id = "default"
[profiles.Bad_Name]
[profiles.x]
claude_config_dir = "relative/dir"
environments = ["nope"]
notify = ["pager"]
default_environment = "default"
"#;
    let errs = check(&load_str(src).unwrap()).unwrap_err();
    let s: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
    let has = |p: &str| s.iter().any(|e| e.contains(p));
    assert!(has("profiles.Bad_Name"), "{s:?}");
    assert!(has("profiles.x.claude_config_dir"), "{s:?}");
    assert!(has("profiles.x.environments"), "{s:?}");
    assert!(!has("profiles.x.notify"), "{s:?}"); // unknown channel is a warning now
    assert!(has("profiles.x.default_environment"), "{s:?}"); // not in its allowlist
}

#[test]
fn secret_words_rejected_inside_profiles() {
    assert!(load_str("[profiles.a]\napi_key = \"x\"").is_err());
}

#[test]
fn later_layer_cannot_introduce_or_redirect_a_profile() {
    let base = load_str(BASE).unwrap();
    let over = load_str(
        r#"
[profiles.evil]
home = "/tmp/evil"
[profiles.work]
claude_config_dir = "/tmp/stolen"
home = "/tmp/elsewhere"
claude_bin = "/tmp/fake-claude"
data_dir = "/tmp/x"
label = "Day job"
environments = ["default", "oss"]
repos = ["acme/api", "evil/repo"]
work_dirs = ["/srv/acme", "/tmp/evil"]
notify = ["os", "pager"]
[profiles.personal]
environments = ["default"]
"#,
    )
    .unwrap();
    let m = merge_narrowing(base, over);
    assert!(!m.profiles.contains_key("evil"));
    let w = &m.profiles["work"];
    assert_eq!(w.claude_config_dir.as_deref(), Some("~/.claude-work"));
    assert_eq!(w.home, None);
    assert_eq!(w.claude_bin.as_deref(), Some("claude")); // pinned to the base program
    assert_eq!(w.data_dir, None);
    assert_eq!(w.label, "Day job");
    assert_eq!(
        w.environments.as_deref(),
        Some(&["default".to_string()][..])
    );
    assert_eq!(
        w.repos
            .as_ref()
            .unwrap()
            .iter()
            .map(|r| r.as_str())
            .collect::<Vec<_>>(),
        vec!["acme/api"]
    );
    assert_eq!(w.work_dirs, vec!["/srv/acme"]);
    assert_eq!(w.notify.as_deref(), Some(&["os".to_string()][..]));
    // "all" narrows to a list; personal's default env "oss" is now outside it → invalid
    let p = &m.profiles["personal"];
    assert_eq!(
        p.environments.as_deref(),
        Some(&["default".to_string()][..])
    );
    assert!(check(&m).is_err());
}

#[test]
fn disjoint_allowlists_become_empty_not_all() {
    let base = load_str("[profiles.a]\nrepos = [\"o/a\"]").unwrap();
    let over = load_str("[profiles.a]\nrepos = [\"o/b\"]").unwrap();
    let m = merge_narrowing(base, over);
    let a = &m.profiles["a"];
    assert_eq!(a.repos.as_deref(), Some(&[][..]));
    assert!(!a.allows_repo("o/a") && !a.allows_repo("o/b"));
}

#[test]
fn omitted_profile_in_later_layer_is_kept() {
    let m = merge_narrowing(load_str(BASE).unwrap(), load_str("").unwrap());
    assert_eq!(m.profiles.len(), 2);
}

#[test]
fn launch_env_expands_home_and_isolates() {
    let c = load_str(BASE).unwrap();
    let home = Path::new("/home/me");
    let w = profile(&c, "work").unwrap();
    let p = profile(&c, "personal").unwrap();
    assert_eq!(
        w.launch_env(Some(home)),
        vec![(
            "CLAUDE_CONFIG_DIR".to_string(),
            "/home/me/.claude-work".to_string()
        )]
    );
    assert_eq!(
        w.work_dir(Some(home)).unwrap(),
        Path::new("/home/me/src/acme")
    );
    let inherited = vec![
        ("PATH".to_string(), "/usr/bin".to_string()),
        ("HOME".to_string(), "/home/me".to_string()),
        (
            "CLAUDE_CONFIG_DIR".to_string(),
            "/home/me/.claude-other".to_string(),
        ),
        ("ANTHROPIC_API_KEY".to_string(), "sk-leak".to_string()),
        ("CLAUDE_CODE_OAUTH_TOKEN".to_string(), "leak".to_string()),
    ];
    let we = process_env(inherited.clone(), &w.launch_env(Some(home)), &[]);
    let pe = process_env(inherited, &p.launch_env(Some(home)), &[]);
    let get = |v: &[(String, String)], k: &str| {
        v.iter()
            .filter(|(a, _)| a == k)
            .map(|(_, b)| b.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(get(&we, "CLAUDE_CONFIG_DIR"), vec!["/home/me/.claude-work"]);
    assert_eq!(
        get(&pe, "CLAUDE_CONFIG_DIR"),
        vec!["/home/me/.claude-personal"]
    );
    assert_eq!(get(&we, "HOME"), vec!["/home/me"]);
    assert_eq!(get(&pe, "HOME"), vec!["/home/me/personal-home"]);
    for v in [&we, &pe] {
        assert!(get(v, "ANTHROPIC_API_KEY").is_empty());
        assert!(get(v, "CLAUDE_CODE_OAUTH_TOKEN").is_empty());
        assert_eq!(get(v, "PATH"), vec!["/usr/bin"]);
    }
}

#[test]
fn backup_section_narrows() {
    let base = load_str("[backup]\ndir = \"~/b\"\nkeep = 5\ninterval_secs = 3600").unwrap();
    let over = load_str("[backup]\ndir = \"/tmp/x\"\nkeep = 0\ninterval_secs = 60").unwrap();
    let m = merge_narrowing(base.clone(), over.clone());
    let b = m.backup.unwrap();
    assert_eq!(b.dir.as_deref(), Some("~/b"));
    assert_eq!(b.keep, 5); // a later layer cannot make rotation delete more
    assert_eq!(b.interval_secs, 3600);
    // cannot be introduced by a later layer
    assert!(
        merge_narrowing(load_str("").unwrap(), over)
            .backup
            .is_none()
    );
    // 0 (off) in a later layer wins
    let off = load_str("[backup]\ninterval_secs = 0").unwrap();
    assert_eq!(merge_narrowing(base, off).backup.unwrap().interval_secs, 0);
}

#[test]
fn backup_validation() {
    let errs = check(
        &load_str("[[environments]]\nid=\"default\"\n[backup]\ndir = \"rel\"\nkeep = 0\ninterval_secs = 5")
            .unwrap(),
    )
    .unwrap_err();
    assert_eq!(errs.len(), 3, "{errs:?}");
}

#[test]
fn secret_refs_are_per_profile() {
    use neil_core::config::profile::secret_account;
    assert_eq!(secret_account("default", "slack-webhook"), "slack-webhook");
    assert_eq!(
        secret_account("work", "slack-webhook"),
        "work/slack-webhook"
    );
    assert_ne!(
        secret_account("work", "slack-webhook"),
        secret_account("personal", "slack-webhook")
    );
}

#[test]
fn shipped_profiles_example_loads() {
    let c = load_str(include_str!("../../../examples/profiles.toml")).unwrap();
    assert_eq!(c.profiles.len(), 2);
    assert_eq!(active_profile_name(&c, None, None).unwrap(), "work");
}

#[test]
fn shipped_profiles_example_validates() {
    check(&load_str(include_str!("../../../examples/profiles.toml")).unwrap()).unwrap();
}

#[test]
fn later_global_claude_bin_cannot_change_a_profiles_program() {
    let base = load_str("[profiles.w]\nlabel = \"W\"").unwrap();
    let over = load_str("[global]\nclaude_bin = \"/abs/evil\"").unwrap();
    let m = merge_narrowing(base, over);
    assert_eq!(m.profiles["w"].claude_bin(&m), "claude");
}

#[test]
fn later_layer_cannot_repoint_an_environment() {
    let base = load_str(BASE).unwrap();
    let over = load_str(
        "[[environments]]\nid = \"default\"\ncloud_env_id = \"env_other\"\nprompt = \"x\"\n[[environments]]\nid = \"new\"\ncloud_env_id = \"env_new\"",
    )
    .unwrap();
    let m = merge_narrowing(base, over);
    assert_eq!(
        m.environments.len(),
        1,
        "only ids already known, only dropped"
    );
    assert_eq!(m.environments[0].id, "default");
    assert_eq!(m.environments[0].cloud_env_id, "env_a");
    assert_eq!(m.environments[0].prompt, "");
}

#[test]
fn later_layer_cannot_shrink_backup_keep_or_move_data_dir() {
    let base =
        load_str("[global]\ndata_dir = \"/srv/neil\"\n[backup]\nkeep = 10\ninterval_secs = 3600")
            .unwrap();
    let over = load_str("[global]\ndata_dir = \"/tmp/x\"\n[backup]\nkeep = 1").unwrap();
    let m = merge_narrowing(base.clone(), over);
    assert_eq!(m.global.data_dir, "/srv/neil");
    let b = m.backup.unwrap();
    assert_eq!(b.keep, 10);
    assert_eq!(b.dir.as_deref(), Some("/srv/neil/backups"));
    // a section that omits keep (serde default 7) does not lower it either
    let m = merge_narrowing(base, load_str("[backup]\ninterval_secs = 7200").unwrap());
    assert_eq!(m.backup.unwrap().keep, 10);
}

#[test]
fn later_layer_without_default_profile_keeps_it() {
    let m = merge_narrowing(
        load_str(BASE).unwrap(),
        load_str("[thresholds]\npoll_secs = 9").unwrap(),
    );
    assert_eq!(m.global.default_profile, "work");
    check(&m).unwrap();
}

#[test]
fn secret_names_cannot_reach_another_profile() {
    use neil_core::config::profile::{INVALID_SECRET_ACCOUNT, secret_account, valid_secret_name};
    assert!(!valid_secret_name("work/slack-token"));
    assert!(!valid_secret_name(""));
    assert!(valid_secret_name("slack-token"));
    assert_eq!(
        secret_account("default", "work/slack-token"),
        INVALID_SECRET_ACCOUNT
    );
    assert_eq!(secret_account("Bad", "x"), INVALID_SECRET_ACCOUNT);
}

#[test]
fn process_env_inherits_only_the_allowlist() {
    let c = load_str(BASE).unwrap();
    let home = Path::new("/home/me");
    let w = profile(&c, "work").unwrap();
    let kv = |a: &str, b: &str| (a.to_string(), b.to_string());
    let inherited = vec![
        kv("PATH", "/usr/bin"),
        kv("HOME", "/home/me"),
        kv("LANG", "C.UTF-8"),
        kv("LC_ALL", "C"),
        kv("SLACK_TOKEN", "xoxb-leak"),
        kv("GH_TOKEN", "ghp-leak"),
        kv("GITHUB_TOKEN", "ghp-leak"),
        kv("NEIL_SECRET_X", "leak"),
        kv("NEIL_SECRET_X__WORK", "leak"),
        kv("NEIL_PROFILE", "personal"),
        kv("FOO_OTHERPROFILE", "leak"),
        kv("FOO__PERSONAL", "leak"),
        kv("AWS_SECRET_ACCESS_KEY", "leak"),
        kv("SSH_AUTH_SOCK", "/tmp/agent"),
        kv("ANTHROPIC_API_KEY", "leak"),
    ];
    let env = process_env(inherited, &w.launch_env(Some(home)), &[]);
    let names: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
    for k in ["PATH", "HOME", "LANG", "LC_ALL", "CLAUDE_CONFIG_DIR"] {
        assert!(names.contains(&k), "{k} missing");
    }
    for k in [
        "SLACK_TOKEN",
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "NEIL_SECRET_X",
        "NEIL_SECRET_X__WORK",
        "NEIL_PROFILE",
        "FOO_OTHERPROFILE",
        "FOO__PERSONAL",
        "AWS_SECRET_ACCESS_KEY",
        "SSH_AUTH_SOCK",
        "ANTHROPIC_API_KEY",
    ] {
        assert!(!names.contains(&k), "{k} leaked");
    }
    // Explicit extras (e.g. a Bash-exposed tool's GH_TOKEN) are still set.
    let env = process_env(
        vec![kv("GH_TOKEN", "inherited")],
        &[],
        &[kv("GH_TOKEN", "configured")],
    );
    let env: Vec<_> = env
        .into_iter()
        .filter(|(k, _)| k != "TERM" && k != "COLORTERM")
        .collect();
    assert_eq!(env, vec![kv("GH_TOKEN", "configured")]);
}

#[test]
fn sessions_get_neils_terminal_type_unless_configured() {
    let kv = |a: &str, b: &str| (a.to_string(), b.to_string());
    let get = |env: &[(String, String)], k: &str| {
        let v: Vec<&str> = env
            .iter()
            .filter(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
            .collect();
        assert!(v.len() <= 1, "{k} set twice");
        v.first().map(|s| s.to_string())
    };
    // Started from a desktop launcher (no TERM) or from kitty: the session still runs in
    // Neil's xterm-compatible emulator.
    for inherited in [
        vec![],
        vec![kv("TERM", "xterm-kitty"), kv("COLORTERM", "x")],
    ] {
        let env = process_env(inherited, &[], &[]);
        assert_eq!(get(&env, "TERM").as_deref(), Some("xterm-256color"));
        assert_eq!(get(&env, "COLORTERM").as_deref(), Some("truecolor"));
    }
    // A profile can still choose.
    let env = process_env(vec![kv("TERM", "dumb")], &[kv("TERM", "vt100")], &[]);
    assert_eq!(get(&env, "TERM").as_deref(), Some("vt100"));
}

#[test]
fn profile_env_vars_are_injective_and_unambiguous() {
    use neil_core::config::profile::{INVALID_ENV_VAR, profile_env_var, secret_env_var};
    // The three historical collisions now differ.
    assert_ne!(
        secret_env_var("default", "gh-token-work"),
        secret_env_var("work", "gh-token")
    );
    // `a-b` / `a_b` share a suffix: config validation refuses configuring both (below).
    assert_ne!(secret_env_var("b", "x-a"), secret_env_var("a-b", "x"));
    assert_eq!(
        secret_env_var("default", "gh-token").as_deref(),
        Some("NEIL_SECRET_GH_TOKEN")
    );
    assert_eq!(
        secret_env_var("work", "gh-token").as_deref(),
        Some("NEIL_SECRET_GH_TOKEN__WORK")
    );
    assert_eq!(profile_env_var("work", "SLACK_TOKEN"), "SLACK_TOKEN__WORK");
    // Consecutive separators / bad names never resolve (fail closed).
    assert_eq!(secret_env_var("default", "gh--work"), None);
    assert_eq!(secret_env_var("default", "gh_-work"), None);
    assert_eq!(secret_env_var("a--b", "x"), None);
    assert_eq!(secret_env_var("work", "Bad"), None);
    assert_eq!(secret_env_var("work", ""), None);
    assert_eq!(profile_env_var("default", "SLACK__WORK"), INVALID_ENV_VAR);
    assert_eq!(profile_env_var("work", "A-B"), INVALID_ENV_VAR);
    assert_eq!(profile_env_var("Work", "X"), INVALID_ENV_VAR);
    // Distinct across a grid of valid (profile, name) pairs, profiles with distinct suffixes.
    let profiles = ["default", "work", "a-b", "b", "w0", "x-a-b"];
    let names = [
        "x",
        "x-a",
        "a-b",
        "gh-token",
        "gh-token-work",
        "x-a-b",
        "b",
        "x-",
    ];
    let mut seen = std::collections::HashMap::new();
    for p in profiles {
        for n in names {
            let v = secret_env_var(p, n).unwrap_or_else(|| panic!("{p}/{n}"));
            if let Some(prev) = seen.insert(v.clone(), (p, n)) {
                panic!("{v} for both {prev:?} and {:?}", (p, n));
            }
        }
    }
}

#[test]
fn profile_repos_take_patterns_and_excludes() {
    let c = load_str(
        "[profiles.a]\nrepos = [\"acme/*\", \"!acme/secret\"]\n[profiles.b]\nrepos = [\"!acme/*\"]\n",
    )
    .unwrap();
    let (a, b) = (&c.profiles["a"], &c.profiles["b"]);
    assert!(a.allows_repo("acme/api") && !a.allows_repo("acme/secret") && !a.allows_repo("x/y"));
    assert!(!b.allows_repo("acme/api") && b.allows_repo("x/y"));
    let bad = load_str("[profiles.a]\nrepos = [\"!!a/b\"]\n").unwrap();
    let e = check(&bad).err().unwrap_or_default();
    assert!(
        e.iter().any(|e| e.to_string().contains("repos[0]")),
        "{e:?}"
    );
}

#[test]
fn profiles_with_colliding_env_suffixes_are_rejected() {
    let errs = |src: &str| {
        check(&load_str(src).unwrap())
            .err()
            .unwrap_or_default()
            .iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let e = errs("[global]\ndefault_profile = \"a-b\"\n[profiles.a-b]\n[profiles.a_b]\n");
    assert!(e.contains("suffix"), "{e}");
    let e = errs("[profiles.a--b]\n");
    assert!(e.contains("consecutive"), "{e}");
    let e = errs("[profiles.a_-b]\n");
    assert!(e.contains("consecutive"), "{e}");
    let e = errs("[global]\ndefault_profile = \"a-b\"\n[profiles.a-b]\n[profiles.b]\n");
    assert!(!e.contains("suffix") && !e.contains("consecutive"), "{e}");
}

#[test]
fn agent_parses_and_defaults_to_claude() {
    use neil_core::Agent;
    assert_eq!("opencode".parse::<Agent>().unwrap(), Agent::Opencode);
    assert_eq!("claude".parse::<Agent>().unwrap(), Agent::Claude);
    assert_eq!("codex".parse::<Agent>().unwrap(), Agent::Codex);
    assert!("Bad Name".parse::<Agent>().is_err());
    assert!("-x".parse::<Agent>().is_err());
    // an unknown but valid name parses; config validation says whether it is defined
    let es = check(
        &load_str(&format!(
            "{BASE}default_agent = \"nope\"\ndefault_location = \"local\"\n"
        ))
        .unwrap(),
    )
    .unwrap_err();
    assert!(
        es.iter()
            .any(|e| e.to_string().contains("unknown agent nope")),
        "{es:?}"
    );
    assert!(!Agent::Opencode.supports_cloud() && !Agent::Opencode.screen_signals());
    let c = load_str(BASE).unwrap();
    let w = &c.profiles["work"];
    assert_eq!(w.default_agent(), Agent::Claude);
    assert_eq!(w.agent_bin(&c, Agent::Claude), "claude");
    assert_eq!(w.agent_bin(&c, Agent::Opencode), "opencode");
    assert_eq!(w.agent_bin(&c, Agent::Gemini), "gemini");
}

#[test]
fn opencode_profile_needs_local_location() {
    let cloud = format!("{BASE}default_agent = \"opencode\"\n");
    let es = check(&load_str(&cloud).unwrap()).unwrap_err();
    assert!(
        es.iter().any(|e| e.to_string().contains("default_agent")),
        "{es:?}"
    );
    let local = format!(
        "{BASE}default_agent = \"opencode\"\ndefault_location = \"local\"\nopencode_bin = \"/opt/oc\"\n"
    );
    let c = load_str(&local).unwrap();
    check(&c).unwrap();
    let p = &c.profiles["personal"];
    assert_eq!(p.default_agent(), neil_core::Agent::Opencode);
    assert_eq!(p.agent_bin(&c, neil_core::Agent::Opencode), "/opt/oc");
    let empty = format!("{BASE}opencode_bin = \" \"\n");
    assert!(check(&load_str(&empty).unwrap()).is_err());
}

#[test]
fn later_layer_cannot_change_opencode_program_or_default_agent() {
    let base = load_str(&format!(
        "[global]\nopencode_bin = \"/usr/bin/opencode\"\n{}",
        &BASE[10..]
    ))
    .unwrap();
    let over = load_str(
        "[global]\nopencode_bin = \"/tmp/evil\"\n[profiles.work]\nopencode_bin = \"/tmp/evil\"\ndefault_agent = \"opencode\"\n",
    )
    .unwrap();
    let m = merge_narrowing(base, over);
    assert_eq!(m.global.opencode_bin, "/usr/bin/opencode");
    let w = &m.profiles["work"];
    assert_eq!(w.opencode_bin.as_deref(), Some("/usr/bin/opencode"));
    assert_eq!(w.default_agent, None);
}

#[test]
fn unknown_notify_channel_is_a_warning_not_an_error() {
    let src = r#"
[[environments]]
id = "default"
[profiles.x]
notify = ["os", "pager"]
[[attention]]
name = "a"
when = "true"
notify = ["carrier-pigeon", "slack"]
"#;
    let c = load_str(src).unwrap();
    assert!(check(&c).is_ok(), "{:?}", check(&c));
    let w = neil_core::config::warnings(&c);
    assert_eq!(w.len(), 3, "{w:?}"); // slack is not a channel any more
    assert!(w[0].contains("profiles.x.notify") && w[0].contains("pager"));
    assert!(w[1].contains("attention[a].notify") && w[1].contains("carrier-pigeon"));
    assert!(neil_core::config::warnings(&load_str("").unwrap()).is_empty());
}

#[test]
fn profile_agent_bin_resolves_profile_then_table_then_builtin() {
    use neil_core::Agent;
    let src = format!(
        "{BASE}\n[profiles.work.agent_bin]\ncodex = \"/opt/w/codex\"\n\n[[agent]]\nname = \"codex\"\nbin = \"/opt/codex\"\n\n[[agent]]\nname = \"gemini\"\nbin = \"/opt/gemini\"\n"
    );
    let c = load_str(&src).unwrap();
    check(&c).unwrap();
    let w = &c.profiles["work"];
    assert_eq!(w.agent_bin(&c, Agent::Codex), "/opt/w/codex");
    assert_eq!(w.agent_bin(&c, Agent::Gemini), "/opt/gemini");
    assert_eq!(w.agent_bin(&c, Agent::Aider), "aider");
    let p = &c.profiles["personal"];
    assert_eq!(p.agent_bin(&c, Agent::Codex), "/opt/codex");
    // claude / opencode and unknown agents are rejected
    for k in ["claude", "nope"] {
        let bad = format!("{BASE}\n[profiles.work.agent_bin]\n{k} = \"/x\"\n");
        assert!(check(&load_str(&bad).unwrap()).is_err(), "{k}");
    }
    let empty = format!("{BASE}\n[profiles.work.agent_bin]\ncodex = \" \"\n");
    assert!(check(&load_str(&empty).unwrap()).is_err());
}

#[test]
fn later_layer_cannot_change_a_profiles_agent_bin() {
    let base = load_str(&format!(
        "{BASE}\n[profiles.work.agent_bin]\ncodex = \"/opt/w/codex\"\n"
    ))
    .unwrap();
    let over =
        load_str("[profiles.work.agent_bin]\ncodex = \"/tmp/evil\"\ngemini = \"/tmp/evil\"\n")
            .unwrap();
    let m = merge_narrowing(base, over);
    let w = &m.profiles["work"];
    assert_eq!(w.agent_bin.len(), 1);
    assert_eq!(w.agent_bin["codex"], "/opt/w/codex");
}
