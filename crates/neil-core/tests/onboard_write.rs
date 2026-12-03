use neil_core::ConfigError;
use neil_core::config::{Config, docs, load_str};
use neil_core::onboard::write::{Edits, HEADER, Mode, WriteError, render, write};
use std::collections::BTreeSet;

fn ok(_: &Config) -> Result<(), Vec<ConfigError>> {
    Ok(())
}
fn s(v: &str) -> toml::Value {
    toml::Value::String(v.into())
}
fn lines(t: &str) -> BTreeSet<String> {
    t.lines().map(str::to_string).collect()
}
fn basic() -> Edits {
    Edits {
        sets: vec![
            ("profiles.default.default_location".into(), s("local")),
            (
                "profiles.default.work_dirs".into(),
                toml::Value::Array(vec![s("~/src")]),
            ),
        ],
        ..Edits::default()
    }
}

#[test]
fn new_file_only_non_defaults() {
    let t = render(None, &basic(), Mode::New, &ok).unwrap();
    for k in ["default_location", "work_dirs"] {
        let sum = docs::get(&format!("profiles.default.{k}")).unwrap().summary;
        let want = format!("# {sum}\n{k} = ");
        assert!(t.contains(&want), "{t}");
    }
    let non: Vec<_> = t
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .collect();
    assert_eq!(
        non,
        [
            "[profiles.default]",
            "default_location = \"local\"",
            "work_dirs = [\"~/src\"]"
        ]
    );
    load_str(&t).unwrap();
}

#[test]
fn all_defaults_is_header_only() {
    let t = render(None, &Edits::default(), Mode::New, &ok).unwrap();
    assert_eq!(t, HEADER);
    load_str(&t).unwrap();
}

#[test]
fn edit_keeps_comments_and_order() {
    let old = "# mine\n[global]\n  max_concurrent_sessions   =  2   # keep\n\n\n# notify\n[notify]\nenabled=true\n";
    let e = Edits {
        sets: vec![("notify.enabled".into(), toml::Value::Boolean(false))],
        ..Edits::default()
    };
    let t = render(Some(old), &e, Mode::Edit, &ok).unwrap();
    let a = lines(old);
    let b = lines(&t);
    let removed: Vec<_> = a.difference(&b).collect();
    assert!(removed.len() <= 1, "{removed:?}");
    assert!(t.contains("false"), "{t}");
    assert!(t.starts_with("# mine\n[global]\n  max_concurrent_sessions   =  2   # keep\n"));
    assert!(t.contains("\n\n\n# notify\n[notify]\n"));
}

#[test]
fn merge_adds_only_missing() {
    let old = "[notify]\nenabled = true\n";
    let e = Edits {
        sets: vec![
            ("notify.enabled".into(), toml::Value::Boolean(false)),
            ("notify.sound".into(), toml::Value::Boolean(false)),
        ],
        ..Edits::default()
    };
    let t = render(Some(old), &e, Mode::Merge, &ok).unwrap();
    let c = load_str(&t).unwrap();
    assert!(c.notify.enabled);
    assert!(!c.notify.sound);
}

#[test]
fn refuses_secret_like() {
    let e = Edits {
        sets: vec![("bridges.slack.bot_token".into(), s("x"))],
        ..Edits::default()
    };
    assert!(matches!(
        render(None, &e, Mode::New, &ok),
        Err(WriteError::Secret(_))
    ));
}

#[test]
fn result_is_validated() {
    let e = Edits {
        sets: vec![("global.default_environment".into(), s("nope"))],
        ..Edits::default()
    };
    let v = |_: &Config| {
        Err(vec![ConfigError::invalid(
            "global.default_environment",
            "unknown",
        )])
    };
    assert!(matches!(
        render(None, &e, Mode::New, &v),
        Err(WriteError::Invalid(_))
    ));
}

#[test]
fn atomic_and_backup() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a/b/neil.toml");
    write(&p, "# one\n").unwrap();
    assert!(!d.path().join("a/b/neil.toml.tmp").exists());
    assert!(!d.path().join("a/b/neil.toml.bak").exists());
    write(&p, "# two\n").unwrap();
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "# two\n");
    assert_eq!(
        std::fs::read_to_string(d.path().join("a/b/neil.toml.bak")).unwrap(),
        "# one\n"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn undo() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("neil.toml");
    let u = write(&p, "# one\n").unwrap();
    u.apply().unwrap();
    assert!(!p.exists());
    write(&p, "# one\n").unwrap();
    let u = write(&p, "# two\n").unwrap();
    u.apply().unwrap();
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "# one\n");
    assert!(d.path().join("neil.toml.bak").exists());
}

#[test]
fn render_is_pure() {
    let a = render(None, &basic(), Mode::New, &ok).unwrap();
    let b = render(None, &basic(), Mode::New, &ok).unwrap();
    assert_eq!(a, b);
}

#[test]
fn repos_array_of_tables() {
    let old = "[[repos]]\nslug = \"mine/handwritten\"\n";
    let e = Edits {
        add_repos: vec!["acme/api".into(), "acme/web".into()],
        ..Edits::default()
    };
    let t = render(Some(old), &e, Mode::Edit, &ok).unwrap();
    assert_eq!(t.matches("[[repos]]").count(), 3, "{t}");
    assert!(t.contains(docs::get("repos.slug").unwrap().summary));
    let e = Edits {
        remove_repos: vec!["acme/api".into(), "mine/handwritten".into()],
        ..Edits::default()
    };
    let t2 = render(Some(&t), &e, Mode::Edit, &ok).unwrap();
    let c = load_str(&t2).unwrap();
    let slugs: Vec<_> = c.repos.iter().map(|r| r.slug.as_str()).collect();
    assert_eq!(slugs, ["mine/handwritten", "acme/web"]);
}

#[test]
fn header_is_first_line() {
    use neil_core::onboard::write::{Edits, HEADER, Mode, render};
    let e = Edits {
        sets: vec![("notify.enabled".into(), toml::Value::Boolean(false))],
        add_repos: vec!["o/r".into()],
        remove_repos: vec![],
        repo_paths: vec![],
    };
    let t = render(None, &e, Mode::New, &|_| Ok(())).unwrap();
    assert!(t.starts_with(HEADER), "{t}");
}
