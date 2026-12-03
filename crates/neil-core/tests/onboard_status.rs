//! The setup checklist (docs/design/setup-status.md): one pure evaluation over the config
//! text, its problems, detection and setup state.

use neil_core::ConfigError;
use neil_core::config::{Config, GuardCeiling, ValidateCtx, load_str, validate};
use neil_core::onboard::status::{
    Checklist, Feature, Fix, Inputs, Item, ItemState, Need, Page, evaluate, load,
};
use neil_core::onboard::write::render_repair;
use neil_core::onboard::{Detected, Gh, Probe, State, Step};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

const HOME: &str = "/home/u";
const FILE: &str = "/home/u/.config/neil/neil.toml";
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

/// Folders and files that exist; no process is ever run.
#[derive(Default)]
struct Fs {
    dirs: HashSet<PathBuf>,
    files: HashSet<PathBuf>,
}

impl Fs {
    fn with(dirs: &[&str]) -> Self {
        Self {
            dirs: dirs.iter().map(PathBuf::from).collect(),
            files: HashSet::new(),
        }
    }
}

impl Probe for Fs {
    fn env(&self, _: &str) -> Option<String> {
        None
    }
    fn is_file(&self, p: &Path) -> bool {
        self.files.contains(p)
    }
    fn is_dir(&self, p: &Path) -> bool {
        self.dirs.contains(p)
    }
    fn read_dir_names(&self, _: &Path, _: usize) -> Vec<String> {
        vec![]
    }
    fn which(&self, _: &str) -> Option<PathBuf> {
        None
    }
    fn run(&self, _: &Path, _: &[&str], _: Duration) -> Option<(i32, String)> {
        None
    }
}

struct Run<'a> {
    text: Option<&'a str>,
    det: Detected,
    state: State,
    fs: Fs,
    keys: Vec<String>,
}

impl<'a> Run<'a> {
    fn new(text: Option<&'a str>) -> Self {
        Self {
            text,
            det: Detected::fixture_all_found(),
            state: State::default(),
            fs: Fs::with(&["/home/u/src", "/home/u/src/api"]),
            keys: vec![],
        }
    }
    fn eval(&self) -> Checklist {
        let path = Path::new(FILE);
        let (cfg, problems) = match self.text {
            Some(t) => load(path, t, &full),
            None => (Some(Config::default()), vec![]),
        };
        evaluate(&Inputs {
            file: self.text.map(|t| (path, t)),
            problems: &problems,
            cfg: cfg.as_ref(),
            det: &self.det,
            state: &self.state,
            key_conflicts: &self.keys,
            probe: &self.fs,
            home: Some(Path::new(HOME)),
        })
    }
}

fn item<'a>(c: &'a Checklist, id: &str) -> &'a Item {
    c.items
        .iter()
        .find(|i| i.id == id)
        .unwrap_or_else(|| panic!("no {id} in {:#?}", ids(c)))
}

fn ids(c: &Checklist) -> Vec<(String, ItemState)> {
    c.items.iter().map(|i| (i.id.clone(), i.state)).collect()
}

/// The fix of an item, applied to `text` through the repair writer.
fn repair(c: &Checklist, id: &str, text: &str) -> String {
    match &item(c, id).fix {
        Some(Fix::Edit { edits, .. }) => render_repair(text, edits, &full).unwrap(),
        other => panic!("{id}: no edit fix: {other:?}"),
    }
}

#[test]
fn first_run_without_file() {
    let r = Run::new(None);
    let c = r.eval();
    assert_eq!(item(&c, "config.file").state, ItemState::Done);
    assert_eq!(item(&c, "agent.claude").state, ItemState::Done);
    assert_eq!(item(&c, "agent.login").state, ItemState::Done);
    assert_eq!(item(&c, "agent.git").state, ItemState::Done);
    assert_eq!(item(&c, "agent.opencode").state, ItemState::Optional);
    assert_eq!(item(&c, "profiles.default").state, ItemState::Done);
    assert_eq!(item(&c, "workdirs.set").state, ItemState::Optional);
    assert_eq!(item(&c, "repos.any").state, ItemState::Optional);
    assert_eq!(item(&c, "integrations.narro").state, ItemState::Optional);
    assert_eq!(item(&c, "notify.os").state, ItemState::Done);
    assert_eq!(item(&c, "keys.conflicts").state, ItemState::Done);
    assert!(!c.needs_attention());
    assert_eq!(c.incomplete(), 0);
    assert_eq!(c.first_open(), None);
    // Ordered by page.
    let pages: Vec<Page> = c.items.iter().map(|i| i.page).collect();
    let mut sorted = pages.clone();
    sorted.sort();
    assert_eq!(pages, sorted);
}

#[test]
fn first_run_claude_missing() {
    let mut r = Run::new(None);
    r.det = Detected::fixture_claude_missing();
    let c = r.eval();
    let claude = item(&c, "agent.claude");
    assert_eq!(
        (claude.need, claude.state),
        (Need::Required, ItemState::Missing)
    );
    assert!(matches!(&claude.fix, Some(Fix::Command(s)) if s.contains("claude.ai/install")));
    assert_eq!(item(&c, "agent.login").state, ItemState::Optional);
    assert!(c.needs_attention());
    assert_eq!(c.incomplete(), 1);
    assert_eq!(c.first_open(), Some(Page::Agents));
    assert_eq!(c.page_state(Page::Agents), ItemState::Missing);
    assert_eq!(c.page_state(Page::Config), ItemState::Done);
}

#[test]
fn partial_config_asks_for_folders_and_checkouts() {
    let text = "# mine\n[profiles.default]\ndefault_location = \"local\" # local\n\n# repos\n[[repos]]\nslug = \"acme/api\"\n";
    let r = Run::new(Some(text));
    let c = r.eval();
    let wd = item(&c, "workdirs.set");
    // A local profile cannot start a session without a folder: required, not just a feature.
    assert_eq!((wd.need, wd.state), (Need::Required, ItemState::Missing));
    let rp = item(&c, "repos.path");
    assert_eq!(
        (rp.need, rp.state),
        (Need::Feature(Feature::Repos), ItemState::Missing)
    );
    assert_eq!(item(&c, "repos.any").state, ItemState::Done);
    assert_eq!(c.incomplete(), 2);
    assert!(
        c.needs_attention(),
        "a local profile without folders opens setup"
    );
    assert_eq!(c.first_open(), Some(Page::WorkDirs));

    // Resume: apply one fix at a time; the list shrinks and the rest of the file stays.
    let t1 = repair(&c, "workdirs.set", text);
    let c1 = Run::new(Some(&t1)).eval();
    assert_eq!(item(&c1, "workdirs.set").state, ItemState::Done);
    assert_eq!(item(&c1, "workdirs.exist").state, ItemState::Done);
    assert_eq!(c1.incomplete(), 1);
    let t2 = repair(&c1, "repos.path", &t1);
    let c2 = Run::new(Some(&t2)).eval();
    assert_eq!(item(&c2, "repos.path").state, ItemState::Done);
    assert_eq!(c2.incomplete(), 0);
    let cfg = load_str(&t2).unwrap();
    assert_eq!(cfg.profiles["default"].work_dirs, ["~/src"]);
    assert_eq!(cfg.repos[0].path.as_deref(), Some("~/src/api"));
    assert!(
        t2.starts_with("# mine\n[profiles.default]\ndefault_location = \"local\" # local\n"),
        "{t2}"
    );
    assert!(
        t2.contains("\n# repos\n[[repos]]\nslug = \"acme/api\"\n"),
        "{t2}"
    );
}

#[test]
fn missing_folder_and_checkout_are_broken() {
    let text = "[profiles.default]\ndefault_location = \"local\"\nwork_dirs = [\"~/src\", \"/gone\"]\n\n[[repos]]\nslug = \"acme/api\"\npath = \"~/old/api\"\n";
    let c = Run::new(Some(text)).eval();
    let we = item(&c, "workdirs.exist");
    assert_eq!(we.state, ItemState::Broken);
    assert!(we.detail.contains("/gone"), "{}", we.detail);
    assert_eq!(item(&c, "repos.path").state, ItemState::Broken);
    assert!(c.needs_attention());
    // Keeping only the folders that exist is offered as a repair.
    let t = repair(&c, "workdirs.exist", text);
    assert_eq!(
        load_str(&t).unwrap().profiles["default"].work_dirs,
        ["~/src"]
    );
}

const BROKEN: &str = "# top comment\n[global]\ndefault_profile = \"work\"\nmax_concurrent_sessions = 3 # keep me\nbogus = 1\n\n# work\n[profiles.work]\nlabel = \"Work\"\nnotify = [\"os\", \"slack\"] # bridges\n\n[profiles.home]\nlabel = \"Home\"\n";

#[test]
fn invalid_config_is_repaired_step_by_step() {
    let text = BROKEN.to_string();
    let r = Run::new(Some(&text));
    let c = r.eval();
    // Parse failure: one config item, every config-dependent item blocked.
    let p = item(&c, "config.parse");
    assert_eq!(p.state, ItemState::Broken);
    assert!(p.detail.contains("bogus"), "{}", p.detail);
    assert_eq!(item(&c, "profiles.default").state, ItemState::Blocked);
    assert_eq!(item(&c, "workdirs.set").state, ItemState::Blocked);
    assert_eq!(item(&c, "repos.any").state, ItemState::Blocked);
    assert_eq!(item(&c, "notify.os").state, ItemState::Blocked);
    assert_eq!(item(&c, "agent.claude").state, ItemState::Done);
    assert!(c.needs_attention());
    assert_eq!(c.first_open(), Some(Page::Config));

    let t1 = repair(&c, "config.parse", &text);
    assert_eq!(t1, text.replace("bogus = 1\n", ""));
    let c1 = Run::new(Some(&t1)).eval();
    let n = c1
        .items
        .iter()
        .find(|i| i.page == Page::Config && i.state == ItemState::Broken)
        .unwrap_or_else(|| panic!("{:#?}", ids(&c1)));
    assert!(n.detail.contains("slack"), "{}", n.detail);
    assert_eq!(item(&c1, "profiles.default").state, ItemState::Done);
    let id = n.id.clone();
    let t2 = repair(&c1, &id, &t1);
    assert_eq!(
        t2,
        t1.replace(
            "notify = [\"os\", \"slack\"] # bridges",
            "notify = [\"os\"] # bridges"
        )
    );
    full(&load_str(&t2).unwrap()).unwrap();
    let c2 = Run::new(Some(&t2)).eval();
    assert!(!c2.needs_attention(), "{:#?}", ids(&c2));
    assert_eq!(item(&c2, "config.file").state, ItemState::Done);
}

#[test]
fn unknown_key_in_array_of_tables() {
    let text = "[[repos]]\nslug = \"a/b\"\n\n[[repos]]\nslug = \"acme/api\"\npath = \"~/src/api\"\nbranch = \"main\" # typo\n";
    let c = Run::new(Some(text)).eval();
    match &item(&c, "config.parse").fix {
        Some(Fix::Edit { edits, label }) => {
            assert_eq!(edits.remove, ["repos[1].branch"]);
            assert!(label.contains("repos[1].branch"), "{label}");
        }
        f => panic!("{f:?}"),
    }
    let t = repair(&c, "config.parse", text);
    assert_eq!(t, text.replace("branch = \"main\" # typo\n", ""));
}

#[test]
fn syntax_error_opens_the_file() {
    let c = Run::new(Some("[global\n")).eval();
    match &item(&c, "config.parse").fix {
        Some(Fix::OpenFile { path, line }) => {
            assert_eq!(path.as_deref(), Some(Path::new(FILE)));
            assert_eq!(*line, Some(1));
        }
        f => panic!("{f:?}"),
    }
}

#[test]
fn several_profiles_need_a_default() {
    let text = "[profiles.a]\n[profiles.b]\n";
    let c = Run::new(Some(text)).eval();
    let cfg_item = c
        .items
        .iter()
        .find(|i| i.page == Page::Config && i.state == ItemState::Broken)
        .unwrap();
    assert_eq!(cfg_item.fix, Some(Fix::Page(Page::Profiles)));
    let d = item(&c, "profiles.default");
    assert_eq!((d.need, d.state), (Need::Required, ItemState::Missing));
    assert!(c.needs_attention());
}

#[test]
fn opencode_profile_needs_the_program() {
    let text = "[profiles.default]\ndefault_location = \"local\"\ndefault_agent = \"opencode\"\nwork_dirs = [\"~/src\"]\n";
    let c = Run::new(Some(text)).eval();
    let o = item(&c, "agent.opencode");
    assert_eq!(
        (o.need, o.state),
        (Need::Feature(Feature::Opencode), ItemState::Missing)
    );
    assert_eq!(item(&c, "profiles.location").state, ItemState::Done);
}

#[test]
fn opencode_on_cloud_is_inconsistent() {
    let text = "[profiles.default]\ndefault_agent = \"opencode\"\n";
    let c = Run::new(Some(text)).eval();
    let l = item(&c, "profiles.location");
    assert_eq!(l.state, ItemState::Broken);
    let t = repair(&c, "profiles.location", text);
    let cfg = load_str(&t).unwrap();
    full(&cfg).unwrap();
}

#[test]
fn integrations_and_notify() {
    let text = "[integrations.narro]\nenabled = true\n\n[notify]\nenabled = false\n\n[[source]]\nid = \"prs\"\nkind = \"github_pr\"\n";
    let mut r = Run::new(Some(text));
    r.det.gh = Gh::NotLoggedIn;
    let c = r.eval();
    let n = item(&c, "integrations.narro");
    assert_eq!(n.state, ItemState::Broken);
    assert_eq!(n.fix, Some(Fix::Hub));
    let g = item(&c, "integrations.gh");
    assert_eq!(
        (g.need, g.state),
        (Need::Feature(Feature::Github), ItemState::Missing)
    );
    assert_eq!(g.fix, Some(Fix::Command("gh auth login".into())));
    assert_eq!(item(&c, "notify.os").state, ItemState::Done);
    r.det.narro = Some("/usr/bin/narro".into());
    assert_eq!(item(&r.eval(), "integrations.narro").state, ItemState::Done);
}

#[test]
fn skipped_pages_and_key_conflicts() {
    let mut r = Run::new(None);
    r.keys = vec!["ctrl+k: palette and your bind".into()];
    let c = r.eval();
    assert_eq!(item(&c, "keys.conflicts").state, ItemState::Missing);
    assert!(!c.needs_attention());
    r.state.mark_skipped(Step::Repos);
    r.state.skip_page(Page::Keys);
    let c = r.eval();
    assert_eq!(item(&c, "repos.any").state, ItemState::Skipped);
    assert_eq!(item(&c, "keys.conflicts").state, ItemState::Skipped);
    assert_eq!(c.page_state(Page::Keys), ItemState::Skipped);
    // Required items are never skipped.
    r.det = Detected::fixture_claude_missing();
    r.state.skip_page(Page::Agents);
    assert_eq!(item(&r.eval(), "agent.claude").state, ItemState::Missing);
}

#[test]
fn skipped_pages_survive_a_round_trip() {
    let d = tempfile::tempdir().unwrap();
    let mut s = State::default();
    s.skip_page(Page::Keys);
    s.save(d.path()).unwrap();
    assert!(State::load(d.path()).page_skipped(Page::Keys));
    // An old file without the field still loads.
    std::fs::write(d.path().join("onboarding.toml"), "seen_plan = true\n").unwrap();
    let s = State::load(d.path());
    assert!(s.seen_plan && !s.page_skipped(Page::Keys));
}

#[test]
fn complete_config_needs_nothing() {
    let text = "[profiles.default]\ndefault_location = \"local\"\nwork_dirs = [\"~/src\"]\n\n[[repos]]\nslug = \"acme/api\"\npath = \"~/src/api\"\n";
    let c = Run::new(Some(text)).eval();
    assert!(!c.needs_attention(), "{:#?}", ids(&c));
    assert_eq!(c.incomplete(), 0);
    assert_eq!(c.first_open(), None);
    assert!(
        c.items
            .iter()
            .all(|i| matches!(i.state, ItemState::Done | ItemState::Optional))
    );
}

#[test]
fn page_state_is_the_worst() {
    let mut r = Run::new(Some("[global\n"));
    r.det = Detected::fixture_claude_missing();
    let c = r.eval();
    assert_eq!(c.page_state(Page::Config), ItemState::Broken);
    assert_eq!(c.page_state(Page::Agents), ItemState::Missing);
    assert_eq!(c.page_state(Page::Repos), ItemState::Blocked);
    assert_eq!(c.page_state(Page::Review), ItemState::Done);
}

#[test]
fn unknown_keys_anywhere_map_to_their_path() {
    for (text, want) in [
        ("# c\n[bogus]\nx = 1\n", "bogus"),
        (
            "[profiles.work]\nlabel = \"W\"\nfoo = 1\n",
            "profiles.work.foo",
        ),
        ("notify.nope = true\n", "notify.nope"),
        (
            "[notify]\nquiet = { start = \"22:00\", bad = 1 }\n",
            "notify.quiet.bad",
        ),
    ] {
        let c = Run::new(Some(text)).eval();
        match &item(&c, "config.parse").fix {
            Some(Fix::Edit { edits, .. }) => assert_eq!(edits.remove, [want], "{text}"),
            f => panic!("{text}: {f:?}"),
        }
        let t = repair(&c, "config.parse", text);
        assert!(load_str(&t).is_ok(), "{text} -> {t}");
    }
}
