//! Writer ops keyed by id and `write_user` (docs/design/hub-plan-3.md §4.5).
use neil_core::ConfigError;
use neil_core::config::{Config, GuardCeiling, ValidateCtx, load_str, validate};
use neil_core::onboard::write::{
    Edits, Mode, Op, Section, WriteError, content_hash, references, render, write_user,
};
use std::ffi::OsString;
use std::path::Path;

const EX: &str = include_str!("../../../examples/neil.toml");
const CEIL: GuardCeiling = GuardCeiling {
    verbs: &["answer", "approve", "pin"],
    shapes: &["gh_pr_comment", "gh_pr_auto_merge"],
    fields: &["title", "light", "state", "repo", "pr"],
    overlay: &["pin", "mute", "note", "snooze"],
};
fn full(c: &Config) -> Result<(), Vec<ConfigError>> {
    validate(
        c,
        &ValidateCtx {
            ceiling: &CEIL,
            compile_expr: &|_| Ok(()),
        },
    )
}
fn s(v: &str) -> toml::Value {
    toml::Value::String(v.into())
}
fn arr(v: &[&str]) -> toml::Value {
    toml::Value::Array(v.iter().map(|x| s(x)).collect())
}
fn ops(o: Vec<Op>) -> Edits {
    Edits {
        ops: o,
        ..Edits::default()
    }
}
fn run(text: &str, o: Vec<Op>) -> Result<String, WriteError> {
    render(Some(text), &ops(o), Mode::Edit, &full)
}
fn add(section: Section, id: &str, fields: Vec<(&str, toml::Value)>) -> Op {
    Op::Add {
        section,
        id: id.into(),
        fields: fields.into_iter().map(|(k, v)| (k.into(), v)).collect(),
    }
}
fn rename(section: Section, from: &str, to: &str) -> Op {
    Op::Rename {
        section,
        from: from.into(),
        to: to.into(),
    }
}
fn rm(section: Section, id: &str, reassign_to: Option<&str>) -> Op {
    Op::Remove {
        section,
        id: id.into(),
        reassign_to: reassign_to.map(String::from),
    }
}

/// An entry of `section` the class guard adds, with the fields it needs to validate.
fn new_entry(section: Section, id: &str) -> Op {
    match section {
        Section::Environments => add(section, id, vec![("cloud_env_id", s("env_x1"))]),
        Section::Repos => add(section, id, vec![]),
        Section::Subscription => add(
            section,
            id,
            vec![("kind", s("github")), ("repos", arr(&["acme/api"]))],
        ),
        Section::Profiles => add(section, id, vec![("label", s("Side"))]),
        Section::Source => add(section, id, vec![("kind", s("github_pr"))]),
        Section::State => add(section, id, vec![("light", s("blue"))]),
        Section::Attention => add(section, id, vec![("when", s("session.light == \"red\""))]),
        Section::Queue => add(section, id, vec![("filter", s("session.light == \"red\""))]),
        Section::Bind => add(section, id, vec![("action", s("next_needs_me"))]),
        Section::Wizard => add(
            section,
            id,
            vec![("key", s("ctrl+alt+w")), ("run", s("spawn"))],
        ),
        Section::WebView => add(
            section,
            id,
            vec![("title", s("Demo")), ("queue", s("demo-q"))],
        ),
    }
}

/// Class guard: from the default config and from the example, "add one entry", "rename one
/// entry" and "remove one unreferenced entry" in every keyed section all give a valid file.
#[test]
fn class_guard_every_section_every_op_validates() {
    let cases = [
        (Section::Environments, "staging", "prod"),
        (Section::Repos, "acme/side", "acme/other"),
        (Section::Subscription, "watch", "watch2"),
        (Section::Profiles, "side", "side2"),
        (Section::Source, "demo-src", "demo-src2"),
        (Section::State, "demo_state", "demo_state2"),
        (Section::Attention, "demo_att", "demo_att2"),
        (Section::Queue, "demo-q2", "demo-q3"),
        (Section::Bind, "ctrl+alt+d", "ctrl+alt+e"),
        (Section::Wizard, "demo-wiz", "demo-wiz2"),
        (Section::WebView, "demo-tab", "demo-tab2"),
    ];
    // web views name a queue: both bases carry `demo-q`
    let q = "\n[[queue]]\nname = \"demo-q\"\nfilter = 'session.light == \"red\"'\n";
    let ex = format!("{EX}{q}");
    for (name, base) in [("default", q), ("example", ex.as_str())] {
        for (sec, id, to) in cases {
            let ctx = format!("{name}/{sec:?}");
            let a =
                run(base, vec![new_entry(sec, id)]).unwrap_or_else(|e| panic!("{ctx} add: {e}"));
            let r = run(&a, vec![rename(sec, id, to)])
                .unwrap_or_else(|e| panic!("{ctx} rename: {e}\n{a}"));
            let d = run(&r, vec![rm(sec, to, None)])
                .unwrap_or_else(|e| panic!("{ctx} remove: {e}\n{r}"));
            full(&load_str(&d).unwrap()).unwrap();
        }
    }
    // renaming the example's referenced entries rewrites their references
    let t = run(EX, vec![rename(Section::Environments, "default", "main")]).unwrap();
    let c = load_str(&t).unwrap();
    assert_eq!(c.global.default_environment.as_deref(), Some("main"));
    assert_eq!(c.repos[0].environment.as_deref(), Some("main"));
    let t = run(EX, vec![rename(Section::Repos, "acme/api", "acme/core")]).unwrap();
    assert_eq!(load_str(&t).unwrap().repos[0].slug.as_str(), "acme/core");
    let t = run(EX, vec![rename(Section::Subscription, "acme-deploys", "d")]).unwrap();
    assert_eq!(load_str(&t).unwrap().subscription[0].id, "d");
}

const REFS: &str = r#"# my config
[global]
default_environment = "staging" # the usual
default_profile = "work"

[[environments]]
id = "staging"
cloud_env_id = "env_s"

[[environments]]
id = "prod"

[[repos]]
slug = "acme/api"
environment = "staging"

[profiles.work]
default_environment = "staging"
environments = ["staging", "prod"]
repos = ["acme/api"]

[profiles.home]
environments = ["prod"]
"#;

#[test]
fn rename_rewrites_every_reference_path() {
    let t = run(
        REFS,
        vec![rename(Section::Environments, "staging", "stage")],
    )
    .unwrap();
    let c = load_str(&t).unwrap();
    assert_eq!(c.environments[0].id, "stage");
    assert_eq!(c.global.default_environment.as_deref(), Some("stage"));
    assert_eq!(c.repos[0].environment.as_deref(), Some("stage"));
    let w = &c.profiles["work"];
    assert_eq!(w.default_environment.as_deref(), Some("stage"));
    assert_eq!(w.environments.as_deref().unwrap(), ["stage", "prod"]);
    assert!(t.starts_with("# my config\n"), "{t}");
    assert!(t.contains("# the usual"), "comment kept: {t}");

    let t = run(REFS, vec![rename(Section::Profiles, "work", "job")]).unwrap();
    let c = load_str(&t).unwrap();
    assert_eq!(c.global.default_profile, "job");
    assert!(c.profiles.contains_key("job") && !c.profiles.contains_key("work"));
    assert_eq!(
        c.profiles["job"].default_environment.as_deref(),
        Some("staging")
    );
    // table order kept: job is still before home
    assert!(
        t.find("[profiles.job]").unwrap() < t.find("[profiles.home]").unwrap(),
        "{t}"
    );

    let t = run(REFS, vec![rename(Section::Repos, "acme/api", "acme/core")]).unwrap();
    let c = load_str(&t).unwrap();
    assert_eq!(c.repos[0].slug.as_str(), "acme/core");
    assert_eq!(
        c.profiles["work"].repos.as_ref().unwrap()[0].as_str(),
        "acme/core"
    );

    let refs = references(REFS, Section::Environments, "staging").unwrap();
    assert_eq!(
        refs,
        [
            "global.default_environment",
            "repos[acme/api].environment",
            "profiles.work.default_environment",
            "profiles.work.environments",
        ]
    );
    let refs = references(REFS, Section::Profiles, "work").unwrap();
    assert_eq!(refs, ["global.default_profile"]);
    let refs = references(REFS, Section::Repos, "acme/api").unwrap();
    assert_eq!(refs, ["profiles.work.repos"]);
}

#[test]
fn remove_refuses_while_referenced_and_reassigns() {
    let e = run(REFS, vec![rm(Section::Environments, "staging", None)]).unwrap_err();
    match &e {
        WriteError::Referenced { id, refs } => {
            assert_eq!(id, "staging");
            assert_eq!(refs.len(), 4, "{refs:?}");
        }
        e => panic!("{e:?}"),
    }
    assert!(e.to_string().contains("repos[acme/api].environment"), "{e}");
    let t = run(
        REFS,
        vec![rm(Section::Environments, "staging", Some("prod"))],
    )
    .unwrap();
    let c = load_str(&t).unwrap();
    assert_eq!(c.environments.len(), 1);
    assert_eq!(c.global.default_environment.as_deref(), Some("prod"));
    assert_eq!(c.repos[0].environment.as_deref(), Some("prod"));
    // a list reference does not end up with the same id twice
    assert_eq!(
        c.profiles["work"].environments.as_deref().unwrap(),
        ["prod"]
    );
    assert!(t.contains("environments = [\"prod\"]"), "{t}");
    // reassigning to an unknown id is caught by validation
    assert!(
        run(
            REFS,
            vec![rm(Section::Environments, "staging", Some("nope"))]
        )
        .is_err()
    );
    // unreferenced: fine
    let t = run(REFS, vec![rm(Section::Profiles, "home", None)]).unwrap();
    assert!(!load_str(&t).unwrap().profiles.contains_key("home"));
    // unknown id
    assert!(matches!(
        run(REFS, vec![rm(Section::Repos, "x/y", None)]),
        Err(WriteError::Conflict(..))
    ));
}

#[test]
fn update_sets_and_unsets_fields() {
    let t = run(
        REFS,
        vec![Op::Update {
            section: Section::Repos,
            id: "acme/api".into(),
            set: vec![("prompt".into(), s("be brief"))],
            unset: vec!["environment".into()],
        }],
    )
    .unwrap();
    let c = load_str(&t).unwrap();
    assert_eq!(c.repos[0].prompt, "be brief");
    assert_eq!(c.repos[0].environment, None);
}

#[test]
fn typed_ops_refuse_secret_like_keys() {
    for op in [
        add(Section::Environments, "e", vec![("api_key", s("x"))]),
        add(Section::Profiles, "my_token", vec![]),
        rename(Section::Profiles, "home", "secret-home"),
        Op::Update {
            section: Section::Profiles,
            id: "work".into(),
            set: vec![("password".into(), s("x"))],
            unset: vec![],
        },
        add(
            Section::Subscription,
            "w",
            vec![
                ("kind", s("github")),
                (
                    "extra",
                    toml::Value::Table({
                        let mut t = toml::map::Map::new();
                        t.insert("gh_token".into(), s("x"));
                        t
                    }),
                ),
            ],
        ),
    ] {
        let e = run(REFS, vec![op.clone()]).unwrap_err();
        assert!(matches!(e, WriteError::Secret(_)), "{op:?}: {e:?}");
    }
}

/// A `[[x]]` block of any array section is appended after the last one (or at the end),
/// nested keys (`web.view`) included; comments stay; a duplicate id is refused.
#[test]
fn add_appends_array_blocks_keeping_comments() {
    let base = "# mine\n[global]\nmax_concurrent_sessions = 3 # keep\n\n[[queue]]\nname = \"q\"\nfilter = 'session.light == \"red\"'\n";
    let t = run(
        base,
        vec![
            add(
                Section::WebView,
                "tab",
                vec![("title", s("Tab")), ("queue", s("q"))],
            ),
            add(
                Section::Queue,
                "q2",
                vec![("filter", s("session.light == \"red\""))],
            ),
        ],
    )
    .unwrap();
    assert!(
        t.starts_with("# mine\n[global]\nmax_concurrent_sessions = 3 # keep\n"),
        "{t}"
    );
    assert!(t.contains("[[web.view]]\nid = \"tab\"\n"), "{t}");
    assert!(t.contains("[[queue]]\nname = \"q2\""), "{t}");
    let c = load_str(&t).unwrap();
    assert_eq!((c.web.view.len(), c.queue.len()), (1, 2));
    let e = run(&t, vec![add(Section::WebView, "tab", vec![])]).unwrap_err();
    assert!(matches!(e, WriteError::Conflict(..)), "{e:?}");
    let e = run(
        &t,
        vec![add(Section::Source, "s", vec![("my_secret", s("x"))])],
    )
    .unwrap_err();
    assert!(matches!(e, WriteError::Secret(_)), "{e:?}");
    // removing the last web view leaves no empty table behind
    let d = run(&t, vec![rm(Section::WebView, "tab", None)]).unwrap();
    assert!(!d.contains("web"), "{d}");
    assert_eq!(Section::parse("web.view"), Some(Section::WebView));
}

#[test]
fn add_refuses_a_duplicate_id() {
    let e = run(REFS, vec![add(Section::Environments, "prod", vec![])]).unwrap_err();
    assert!(matches!(e, WriteError::Conflict(..)), "{e:?}");
}

fn env_with(home: &Path) -> impl Fn(&str) -> Option<OsString> + '_ {
    move |k| match k {
        "XDG_CONFIG_HOME" => Some(home.join("cfg").into_os_string()),
        "HOME" => Some(home.into()),
        _ => None,
    }
}

#[test]
fn write_user_writes_only_the_user_file() {
    let t = tempfile::tempdir().unwrap();
    let env = env_with(t.path());
    let path = t.path().join("cfg/neil/neil.toml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text =
        "# mine\n[thresholds]\npoll_secs = 7 # keep\n\n[[state]]\nname = \"x\"\nlight = \"red\"\n";
    std::fs::write(&path, text).unwrap();
    let base = content_hash(Some(text.as_bytes()));
    let e = ops(vec![new_entry(Section::Environments, "staging")]);
    let undo = write_user(&env, &e, &base, &full).unwrap();
    let out = std::fs::read_to_string(&path).unwrap();
    assert!(
        out.starts_with("# mine\n[thresholds]\npoll_secs = 7 # keep\n"),
        "{out}"
    );
    assert!(
        out.contains("[[state]]\nname = \"x\""),
        "untouched keys survive: {out}"
    );
    assert_eq!(load_str(&out).unwrap().environments[0].id, "staging");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    // the file changed after `base` was taken
    let e2 = ops(vec![new_entry(Section::Environments, "other")]);
    assert!(matches!(
        write_user(&env, &e2, &base, &full),
        Err(WriteError::Changed)
    ));
    undo.apply().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

#[test]
fn write_user_creates_a_missing_file_and_needs_a_user_path() {
    let t = tempfile::tempdir().unwrap();
    let env = env_with(t.path());
    let e = ops(vec![new_entry(Section::Environments, "staging")]);
    write_user(&env, &e, &content_hash(None), &full).unwrap();
    assert!(t.path().join("cfg/neil/neil.toml").exists());
    // no user-level path at all: refused, nothing else is written
    let none = |_: &str| None::<OsString>;
    assert!(matches!(
        write_user(&none, &e, &content_hash(None), &full),
        Err(WriteError::NotUserConfig(_))
    ));
}

#[test]
fn write_user_to_refuses_any_other_path() {
    let t = tempfile::tempdir().unwrap();
    let env = env_with(t.path());
    let other = t.path().join("neil.toml");
    let e = ops(vec![new_entry(Section::Environments, "staging")]);
    let r = neil_core::onboard::write::write_user_to(&env, &other, &e, &content_hash(None), &full);
    assert!(matches!(r, Err(WriteError::NotUserConfig(_))), "{r:?}");
    assert!(!other.exists());
}
