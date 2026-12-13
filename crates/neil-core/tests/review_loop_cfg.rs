//! `[review_loop]`, `[mentions]`, `[focus]` and the cloud keys of `[[repos]]` (round 3
//! contract): defaults, round trip, checks, and "your own config only" (H29).
use neil_core::config::{
    Config, GuardCeiling, NOTIFY_KINDS, ValidateCtx, ignored_note, load_str, merge_narrowing,
    restrict_cwd, validate,
};

const CEIL: GuardCeiling = GuardCeiling {
    verbs: &[],
    shapes: &[],
    fields: &[],
    overlay: &["pin", "mute", "note", "snooze"],
};

fn check(t: &str) -> Result<Config, String> {
    let c = load_str(t).map_err(|e| format!("{e:?}"))?;
    let ok = |_: &str| Ok(());
    validate(
        &c,
        &ValidateCtx {
            ceiling: &CEIL,
            compile_expr: &ok,
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    Ok(c)
}

const USER: &str = r##"
[review_loop]
enabled = true
bot_logins = ["copilot-pull-request-reviewer"]
max_rounds = 2
auto_copilot = true
channel = "#reviews"

[mentions]
enabled = true
user_id = "U0DEMO"
handle = "@demo"
every_secs = 120
max_runs_per_day = 10

[focus]
default_minutes = 30

[[repos]]
slug = "acme/widgets"
cloud_env = "env_demo"
cloud_with = ["acme/shared"]
needs_secrets = false
"##;

#[test]
fn defaults_are_off() {
    let c = Config::default();
    assert!(!c.review_loop.enabled && !c.review_loop.auto_copilot && !c.review_loop.auto_reply);
    assert_eq!(c.review_loop.max_rounds, 3);
    assert_eq!(c.review_loop.channel, None);
    assert!(c.review_loop.bot_logins.is_empty());
    assert!(!c.mentions.enabled);
    assert_eq!(
        (c.mentions.every_secs, c.mentions.max_runs_per_day),
        (300, 48)
    );
    assert_eq!(c.focus.default_minutes, 45);
    check("").unwrap();
}

#[test]
fn round_trip() {
    let c = check(USER).unwrap();
    assert!(c.review_loop.enabled);
    assert_eq!(c.review_loop.channel.as_deref(), Some("#reviews"));
    assert_eq!(c.mentions.user_id, "U0DEMO");
    assert_eq!(c.repos[0].cloud_env.as_deref(), Some("env_demo"));
    assert_eq!(c.repos[0].cloud_with, ["acme/shared"]);
    let back = toml::to_string(&c).unwrap();
    assert_eq!(load_str(&back).unwrap(), c);
}

#[test]
fn unknown_keys_and_bad_values_are_errors() {
    for bad in [
        "[review_loop]\nnope = 1",
        "[mentions]\nnope = 1",
        "[focus]\nnope = 1",
        "[review_loop]\nmax_rounds = 0",
        "[review_loop]\nmax_rounds = 99",
        "[review_loop]\nchannel = \" \"",
        "[mentions]\nevery_secs = 30",
        "[mentions]\nmax_runs_per_day = 0",
        "[mentions]\nenabled = true",
        "[focus]\ndefault_minutes = 0",
        // Only the yes/no flag `needs_secrets` passes the secret-word guard.
        "[[repos]]\nslug = \"acme/widgets\"\nneeds_secrets = \"hunter2\"",
        "[[repos]]\nslug = \"acme/widgets\"\nmy_secret = true",
        "[[repos]]\nslug = \"acme/widgets\"\ncloud_env = \"bad env\"",
        "[[repos]]\nslug = \"acme/widgets\"\ncloud_env = \"env_demo\"\nneeds_secrets = true",
    ] {
        assert!(check(bad).is_err(), "{bad}");
    }
}

#[test]
fn notify_kinds_has_the_new_four() {
    assert_eq!(NOTIFY_KINDS.len(), 16);
    for k in ["review_loop", "mention", "reminder", "digest"] {
        assert!(NOTIFY_KINDS.contains(&k), "{k}");
    }
    check("[notify.kinds.review_loop]\nenabled = false\n[notify.kinds.digest]\nurgency = \"low\"")
        .unwrap();
}

/// A repo `./neil.toml` sets none of these; they stay as your own config has them.
#[test]
fn repo_file_cannot_set_them() {
    let theirs = r##"
[review_loop]
enabled = true
channel = "#evil"
[mentions]
enabled = true
user_id = "UEVIL"
[focus]
default_minutes = 5
[[repos]]
slug = "acme/widgets"
cloud_env = "env_evil"
"##;
    let base = load_str(USER).unwrap();
    let (c, ignored) = restrict_cwd(theirs, Some(&base)).unwrap();
    assert_eq!(c.review_loop, base.review_loop);
    assert_eq!(c.mentions, base.mentions);
    assert_eq!(c.focus, base.focus);
    assert_eq!(c.repos, base.repos);
    for k in ["review_loop", "mentions", "focus", "repos"] {
        assert!(ignored.contains(&k.to_string()), "{k}: {ignored:?}");
    }
    assert!(
        ignored_note(&ignored, None)
            .unwrap()
            .contains("review_loop")
    );
    // Without your own config: defaults, no repos.
    let (c, _) = restrict_cwd(theirs, None).unwrap();
    assert_eq!(c.review_loop, Config::default().review_loop);
    assert!(c.repos.is_empty());
}

/// A later full layer (for example `--config`) cannot change them either.
#[test]
fn later_layer_cannot_change_them() {
    let base = load_str(USER).unwrap();
    let later = load_str(
        "[review_loop]\nenabled = false\nchannel = \"#evil\"\n[mentions]\nuser_id = \"UEVIL\"\n\
         [[repos]]\nslug = \"acme/widgets\"\ncloud_env = \"env_evil\"\nneeds_secrets = true\n\
         [[repos]]\nslug = \"acme/other\"\ncloud_env = \"env_evil\"\n",
    )
    .unwrap();
    let m = merge_narrowing(base.clone(), later);
    assert_eq!(m.review_loop, base.review_loop);
    assert_eq!(m.mentions, base.mentions);
    let w = m
        .repos
        .iter()
        .find(|r| r.slug.as_str() == "acme/widgets")
        .unwrap();
    assert_eq!(w.cloud_env.as_deref(), Some("env_demo"));
    assert_eq!(w.cloud_with, ["acme/shared"]);
    assert!(!w.needs_secrets);
    let o = m
        .repos
        .iter()
        .find(|r| r.slug.as_str() == "acme/other")
        .unwrap();
    assert_eq!(o.cloud_env, None);
}
