use neil_core::config::{Config, Source, load_str};
use neil_core::onboard::state::{ALL_STEPS, FILE, Step, StepState};
use neil_core::onboard::{
    Answers, Claude, Detected, Field, FieldCheck, Probe, State, should_show_plan,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

#[derive(Default)]
struct Env(HashMap<String, String>);
impl Probe for Env {
    fn env(&self, k: &str) -> Option<String> {
        self.0.get(k).cloned()
    }
    fn is_file(&self, p: &Path) -> bool {
        p == Path::new("/bin/claude")
    }
    fn is_dir(&self, p: &Path) -> bool {
        p == Path::new("/home/u/src")
    }
    fn read_dir_names(&self, _: &Path, _: usize) -> Vec<String> {
        vec![]
    }
    fn which(&self, n: &str) -> Option<PathBuf> {
        (n == "claude").then(|| "/bin/claude".into())
    }
    fn run(&self, _: &Path, _: &[&str], _: Duration) -> Option<(i32, String)> {
        None
    }
}

#[test]
fn fresh_state() {
    let s = State::default();
    assert!(!s.seen_plan);
    assert!(ALL_STEPS.iter().all(|x| s.step(*x) == StepState::Open));
}

#[test]
fn roundtrip() {
    let d = tempfile::tempdir().unwrap();
    let mut s = State::default();
    s.mark_done(Step::Repos);
    s.seen_plan = true;
    s.save(d.path()).unwrap();
    assert_eq!(State::load(d.path()), s);
    // unknown keys and unknown steps are ignored
    std::fs::write(
        d.path().join(FILE),
        "seen_plan = true\nfuture = 1\n[steps]\nrepos = \"done\"\nmoon = \"done\"\n",
    )
    .unwrap();
    let l = State::load(d.path());
    assert!(l.seen_plan);
    assert_eq!(l.step(Step::Repos), StepState::Done);
    // corrupt => fresh
    std::fs::write(d.path().join(FILE), "\u{1}{{ not toml").unwrap();
    assert_eq!(State::load(d.path()), State::default());
}

#[test]
fn step_transitions() {
    let mut s = State::default();
    assert_eq!(s.remaining(), 8);
    s.mark_skipped(Step::Gh);
    assert_eq!(s.step(Step::Gh), StepState::Skipped);
    assert_eq!(s.remaining(), 7);
    s.mark_done(Step::Gh);
    assert_eq!(s.step(Step::Gh), StepState::Done);
    s.mark_skipped(Step::Gh);
    assert_eq!(s.step(Step::Gh), StepState::Done);
    s.mark_done(Step::Claude);
    assert_eq!(s.remaining(), 7, "required step is not counted");
}

#[test]
fn answers_from_detected() {
    let det = Detected::fixture_all_found();
    let a = Answers::suggest(&det, &Config::default());
    assert_eq!(a.claude_bin, None, "plain PATH lookup needs no key");
    assert_eq!(a.location.map(|l| l.as_str()), Some("cloud"));
    assert_eq!(a.work_dirs, vec!["~/src"]);
    assert_eq!(a.repos, vec!["acme/api", "acme/web", "acme/infra"]);
    assert_eq!(a.notify, Some(true));

    let mut off_path = det.clone();
    off_path.claude = Claude::Found {
        path: "/opt/claude".into(),
        version: None,
        on_path: false,
    };
    assert_eq!(
        Answers::suggest(&off_path, &Config::default()).claude_bin,
        Some("/opt/claude".into())
    );

    let mut many = det;
    many.repos = (0..11)
        .map(|i| neil_core::ids::RepoSlug::from_str(&format!("o/r{i}")).unwrap())
        .collect();
    assert!(Answers::suggest(&many, &Config::default()).repos.is_empty());
}

#[test]
fn answers_from_config() {
    let cfg = load_str(
        "[global]\nclaude_bin = \"/x/claude\"\n[notify]\nenabled = false\n\
         [profiles.default]\ndefault_location = \"local\"\nwork_dirs = [\"/w\"]\n\
         [[repos]]\nslug = \"me/mine\"\n",
    )
    .unwrap();
    let a = Answers::suggest(&Detected::fixture_all_found(), &cfg);
    assert_eq!(a.claude_bin.as_deref(), Some("/x/claude"));
    assert_eq!(a.location.map(|l| l.as_str()), Some("local"));
    assert_eq!(a.work_dirs, vec!["/w"]);
    assert_eq!(a.repos, vec!["me/mine"]);
    assert_eq!(a.notify, Some(false));
}

#[test]
fn skip_removes_answers() {
    let mut a = Answers::suggest(&Detected::fixture_all_found(), &Config::default());
    assert!(!a.repos().is_empty());
    a.skip(Step::Repos);
    assert!(a.repos().is_empty());
    assert!(a.skipped.contains(&Step::Repos));
    assert!(a.to_edits().iter().all(|(k, _)| !k.contains("repos")));
    a.skip(Step::Location);
    assert!(
        a.to_edits()
            .iter()
            .all(|(k, _)| !k.starts_with("profiles."))
    );
}

#[test]
fn edits_and_web() {
    let mut a = Answers::suggest(&Detected::fixture_all_found(), &Config::default());
    a.web = Some(7341);
    let e = a.to_edits();
    let get = |k: &str| e.iter().find(|(x, _)| x == k).map(|(_, v)| v.clone());
    assert_eq!(
        get("profiles.default.work_dirs").unwrap().to_string(),
        "[\"~/src\"]"
    );
    assert_eq!(get("surface.web.port"), Some(toml::Value::Integer(7341)));
    assert_eq!(get("surface.web.enabled"), Some(toml::Value::Boolean(true)));
    assert_eq!(get("surface.web.verbs").unwrap().to_string(), "[\"view\"]");
}

#[test]
fn draft_persisted() {
    let d = tempfile::tempdir().unwrap();
    let mut s = State::default();
    let mut a = Answers::suggest(&Detected::fixture_all_found(), &Config::default());
    a.web = Some(8000);
    a.skip(Step::Notify);
    s.draft = Some(a.clone());
    s.save(d.path()).unwrap();
    assert_eq!(State::load(d.path()).draft, Some(a));
}

#[test]
fn no_setup_env() {
    let s = State::default();
    let none = Env::default();
    assert!(should_show_plan(&s, Source::Defaults, &none));
    assert!(!should_show_plan(&s, Source::Files, &none));
    let mut seen = State::default();
    seen.seen_plan = true;
    assert!(!should_show_plan(&seen, Source::Defaults, &none));
    let mut e = Env::default();
    e.0.insert("NEIL_NO_SETUP".into(), "1".into());
    assert!(!should_show_plan(&s, Source::Defaults, &e));
}

#[test]
fn claude_step_status() {
    let s = State::default();
    assert_eq!(
        s.status(Step::Claude, &Detected::fixture_all_found()),
        StepState::Done
    );
    assert_eq!(
        s.status(Step::Claude, &Detected::fixture_claude_missing()),
        StepState::Open
    );
}

#[test]
fn field_checks() {
    let a = Answers::default();
    let p = Env::default();
    assert!(a.check(Field::ClaudePath, "/bin/claude", &p).is_ok());
    match a.check(Field::ClaudePath, "/nope/claude", &p) {
        FieldCheck::Bad { suggestion, .. } => {
            assert_eq!(suggestion.as_deref(), Some("/bin/claude"))
        }
        FieldCheck::Ok => panic!(),
    }
    assert!(a.check(Field::Repo, "acme/api", &p).is_ok());
    assert!(!a.check(Field::Repo, "nonsense", &p).is_ok());
    assert!(!a.check(Field::Port, "80", &p).is_ok());
    assert!(a.check(Field::WorkDir, "/home/u/src", &p).is_ok());
}

#[test]
fn edits_drop_defaults() {
    use neil_core::onboard::Answers;
    let mut a = Answers {
        notify: Some(true),
        claude_bin: Some("claude".into()),
        location: Some("cloud".parse().unwrap()),
        ..Answers::default()
    };
    let e = a.edits();
    assert!(e.sets.is_empty(), "{:?}", e.sets);
    a.notify = Some(false);
    a.location = Some("local".parse().unwrap());
    let keys: Vec<String> = a.edits().sets.into_iter().map(|(k, _)| k).collect();
    assert_eq!(keys.len(), 2, "{keys:?}");
}

#[test]
fn scope_skipped_defaults_false_and_round_trips() {
    use neil_core::onboard::State;
    let dir = std::env::temp_dir().join(format!("neil-scope-skipped-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!State::load(&dir).scope_skipped);
    // An older file without the key loads as not skipped.
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("onboarding.toml"), "seen_plan = true\n").unwrap();
    let old = State::load(&dir);
    assert!(old.seen_plan && !old.scope_skipped);
    let mut st = old;
    st.scope_skipped = true;
    st.save(&dir).unwrap();
    let back = State::load(&dir);
    assert!(back.scope_skipped && back.seen_plan);
    let _ = std::fs::remove_dir_all(&dir);
}
