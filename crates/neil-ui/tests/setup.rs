//! Setup pages on the setup status model (docs/design/setup-status.md): navigation, skip,
//! the edits each page writes on empty, partial and invalid configs, resume, repair from
//! safe mode, and key binding conflicts.

use neil_core::{
    config::{Bind, Config, GuardCeiling, ValidateCtx, load_str, validate},
    onboard::{
        Detected, Probe, State,
        detect::Claude,
        status::{ItemState, Page},
    },
};
use neil_ui::{
    keymap::{self, KeyChord},
    setup::{
        self, Screen, SetupCmd, SetupEvent, SetupUi, Snapshot, UNDO_MS, Validator, page_view,
        reduce,
    },
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const FILE: &str = "/home/u/.config/neil/neil.toml";

/// A machine with a few folders.
struct Fake;

impl Probe for Fake {
    fn env(&self, k: &str) -> Option<String> {
        (k == "HOME").then(|| "/home/u".into())
    }
    fn is_file(&self, _: &Path) -> bool {
        false
    }
    fn is_dir(&self, p: &Path) -> bool {
        [
            "/home/u/src",
            "/home/u/src/api",
            "/home/u/src/web",
            "/home/u/work",
        ]
        .iter()
        .any(|d| Path::new(d) == p)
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

const CEIL: GuardCeiling = GuardCeiling {
    verbs: &["answer", "approve", "pin"],
    shapes: &["gh_pr_comment", "gh_pr_auto_merge"],
    fields: &["title", "light", "state", "repo", "pr"],
    overlay: &["pin", "mute", "note", "snooze"],
};

fn validator() -> Validator {
    Validator::new(|c| {
        validate(
            c,
            &ValidateCtx {
                ceiling: &CEIL,
                compile_expr: &|_| Ok(()),
            },
        )
    })
}

fn snap(text: Option<&str>, det: &Detected, state: &State) -> Snapshot {
    setup::snapshot(
        text.map(|t| (Path::new(FILE), t)),
        &[],
        &validator(),
        det,
        state,
        &Fake,
        Some(Path::new("/home/u")),
    )
}

fn open(text: Option<&str>, det: Detected, state: State) -> SetupUi {
    let s = snap(text, &det, &state);
    SetupUi::new(det, state, s, true).with_validator(validator())
}

fn key(name: &str) -> SetupEvent {
    SetupEvent::Key(KeyChord::from_key_name(name, false, false, false))
}

fn back_tab() -> SetupEvent {
    SetupEvent::Key(KeyChord::from_key_name("Tab", false, true, false))
}

fn written(cmds: &[SetupCmd]) -> Option<String> {
    cmds.iter().find_map(|c| match c {
        SetupCmd::Write(t) => Some(t.clone()),
        _ => None,
    })
}

/// Like a shell: the write lands, then the status of the new file arrives.
fn land(ui: &mut SetupUi, text: &str) -> Vec<SetupCmd> {
    let cmds = reduce(ui, SetupEvent::Written);
    assert!(cmds.contains(&SetupCmd::Refresh), "{cmds:?}");
    let s = snap(Some(text), &ui.detected.clone(), &ui.state.clone());
    reduce(ui, SetupEvent::Status(Box::new(s)));
    cmds
}

fn page(ui: &SetupUi) -> Page {
    match ui.screen {
        Screen::Page(p) => p,
        s => panic!("not on a page: {s:?}"),
    }
}

#[test]
fn first_run_plan_then_pages_in_order() {
    let mut ui = open(None, Detected::fixture_all_found(), State::default());
    assert_eq!(ui.screen, Screen::Plan);
    let pv = setup::plan_view(&ui);
    assert!(pv.lines.iter().any(|l| l.title == "Claude"));
    reduce(&mut ui, key("Enter"));
    assert!(ui.state.seen_plan);
    // No problems: the config page is not shown.
    assert_eq!(
        ui.pages(),
        [
            Page::Profiles,
            Page::Agents,
            Page::WorkDirs,
            Page::Repos,
            Page::Integrations,
            Page::Notify,
            Page::Keys,
            Page::Review
        ]
    );
    assert_eq!(page(&ui), Page::Profiles);
    // The built-in profile, unchanged: nothing to write, on to the next page.
    let cmds = reduce(&mut ui, key("Enter"));
    assert!(written(&cmds).is_none());
    assert_eq!(page(&ui), Page::Agents);
    reduce(&mut ui, back_tab());
    assert_eq!(page(&ui), Page::Profiles);
    reduce(&mut ui, SetupEvent::GoTo(Page::Keys));
    assert_eq!(page(&ui), Page::Keys);
    let v = page_view(&ui).unwrap();
    assert!(v.rail.iter().any(|r| r.page == Page::Keys && r.current));
    assert_eq!(
        v.empty.as_deref(),
        Some("No binding replaces a built-in key.")
    );
    // The summary closes setup.
    reduce(&mut ui, key("Enter"));
    assert_eq!(page(&ui), Page::Review);
    let cmds = reduce(&mut ui, key("Enter"));
    assert_eq!(ui.screen, Screen::Closed);
    assert!(cmds.contains(&SetupCmd::Close));
}

#[test]
fn empty_config_writes_page_by_page() {
    let det = Detected::fixture_all_found();
    let mut ui = open(None, det, State::default());
    reduce(&mut ui, key("Enter")); // plan -> profiles
    reduce(&mut ui, key("2")); // local
    let v = page_view(&ui).unwrap();
    assert_eq!(v.pending, ["profiles.default.default_location = \"local\""]);
    let cmds = reduce(&mut ui, key("Enter"));
    let t = written(&cmds).expect("profiles write");
    assert!(t.starts_with(neil_core::onboard::write::HEADER));
    assert_eq!(
        load_str(&t).unwrap().profiles["default"].default_location,
        Some(neil_core::Location::Local)
    );
    let cmds = land(&mut ui, &t);
    assert!(
        cmds.iter()
            .any(|c| matches!(c, SetupCmd::SaveState(s) if !s.page_skipped(Page::Profiles)))
    );
    assert_eq!(page(&ui), Page::Agents);
    assert!(ui.undo_live());
    // No restart is asked for.
    assert!(!ui.toast.as_ref().unwrap().text.contains("restart"));
    reduce(&mut ui, key("Enter"));
    assert_eq!(page(&ui), Page::WorkDirs);
    // A local profile without folders: the best detected folder is prefilled.
    assert_eq!(ui.work_dirs, ["~/src"]);
    let t2 = written(&reduce(&mut ui, key("Enter"))).expect("work folders write");
    assert!(t2.contains(&t), "the first write is kept");
    assert_eq!(
        load_str(&t2).unwrap().profiles["default"].work_dirs,
        ["~/src"]
    );
    land(&mut ui, &t2);
    assert_eq!(page(&ui), Page::Repos);
    assert_eq!(
        ui.snap.checklist.page_state(Page::WorkDirs),
        ItemState::Done
    );
}

const PARTIAL: &str = "# mine\n[profiles.work]\nlabel = \"Work\" # shown in the bar\ndefault_location = \"local\"\n\n# the api\n[[repos]]\nslug = \"acme/api\"\n";

#[test]
fn partial_config_asks_only_for_what_is_missing() {
    let mut ui = open(
        Some(PARTIAL),
        Detected::fixture_all_found(),
        State::default(),
    );
    // A file exists: no plan; the first open page.
    assert_eq!(page(&ui), Page::WorkDirs);
    assert_eq!(ui.profile, "work");
    let v = page_view(&ui).unwrap();
    assert_eq!(v.profile, "Profile: work");
    assert_eq!(v.pending, ["profiles.work.work_dirs = [\"~/src\"]"]);
    // Profiles page: prefilled, nothing changed, nothing written.
    reduce(&mut ui, SetupEvent::GoTo(Page::Profiles));
    assert_eq!(ui.profiles[0].label, "Work");
    assert!(ui.page_edits(Page::Profiles).sets.is_empty());
    reduce(&mut ui, SetupEvent::GoTo(Page::WorkDirs));
    let t = written(&reduce(&mut ui, key("Enter"))).unwrap();
    // Only the folders were added; comments and the rest stay byte for byte.
    assert!(t.starts_with("# mine\n[profiles.work]\nlabel = \"Work\" # shown in the bar\n"));
    assert!(t.contains("# the api\n[[repos]]\nslug = \"acme/api\"\n"));
    assert!(!t.contains("notify"));
    land(&mut ui, &t);
    // Repositories: the clone found is filled in as the path of the existing entry.
    assert_eq!(page(&ui), Page::Repos);
    let e = ui.page_edits(Page::Repos);
    assert_eq!(
        e.sets,
        [(
            "repos[0].path".to_string(),
            toml::Value::String("~/src/api".into())
        )]
    );
    // Only the configured entry is checked; ticking a detected one adds it with its checkout.
    assert!(e.add_repos.is_empty());
    let at = ui
        .filtered_repos()
        .iter()
        .position(|r| r == "acme/web")
        .unwrap();
    reduce(&mut ui, SetupEvent::Click(at));
    let e = ui.page_edits(Page::Repos);
    assert_eq!(e.add_repos, ["acme/web"]);
    assert!(
        e.repo_paths
            .contains(&("acme/web".into(), "~/src/web".into()))
    );
    // The hand-written entry cannot be unticked.
    let at = ui
        .filtered_repos()
        .iter()
        .position(|r| r == "acme/api")
        .unwrap();
    reduce(&mut ui, SetupEvent::Click(at));
    assert!(ui.repos.contains(&"acme/api".to_string()));
    let t = written(&reduce(&mut ui, key("Enter"))).unwrap();
    let c = load_str(&t).unwrap();
    assert_eq!(c.repos[0].path.as_deref(), Some("~/src/api"));
    assert!(t.contains("# the api\n"));
    land(&mut ui, &t);
    assert_eq!(ui.snap.checklist.page_state(Page::Repos), ItemState::Done);
    // A repository setup wrote can be unticked again.
    reduce(&mut ui, SetupEvent::GoTo(Page::Repos));
    let at = ui
        .filtered_repos()
        .iter()
        .position(|r| r == "acme/web")
        .unwrap();
    reduce(&mut ui, SetupEvent::Click(at));
    assert_eq!(ui.page_edits(Page::Repos).remove_repos, ["acme/web"]);
}

#[test]
fn reopen_resumes_at_the_first_open_page() {
    let det = Detected::fixture_all_found();
    let text = PARTIAL.to_string();
    let mut ui = open(Some(&text), det.clone(), State::default());
    let t = written(&reduce(&mut ui, key("Enter"))).unwrap();
    land(&mut ui, &t);
    let cmds = reduce(&mut ui, key("Esc"));
    let st = cmds
        .iter()
        .find_map(|c| match c {
            SetupCmd::SaveState(s) => Some((**s).clone()),
            _ => None,
        })
        .unwrap();
    // Reopened later: work folders stay done, setup lands on repositories.
    let ui = open(Some(&t), det, st);
    assert_eq!(page(&ui), Page::Repos);
    let rail = setup::rail(&ui);
    let wd = rail.iter().find(|r| r.page == Page::WorkDirs).unwrap();
    assert_eq!(wd.status, "done");
}

#[test]
fn skip_marks_optional_pages_only() {
    let mut ui = open(
        Some(PARTIAL),
        Detected::fixture_claude_missing(),
        State::default(),
    );
    // Claude is missing: the agents page comes first and cannot be skipped.
    assert_eq!(page(&ui), Page::Agents);
    assert!(!ui.skippable(Page::Agents));
    // The Claude box is empty: `s` would be text, but as a key it does nothing here.
    reduce(&mut ui, SetupEvent::GoTo(Page::Repos));
    let cmds = reduce(&mut ui, key("s"));
    assert!(ui.state.page_skipped(Page::Repos));
    assert!(cmds.contains(&SetupCmd::Refresh));
    assert_eq!(page(&ui), Page::Integrations);
    // The status follows: the page's optional items are skipped.
    let s = snap(Some(PARTIAL), &ui.detected.clone(), &ui.state.clone());
    reduce(&mut ui, SetupEvent::Status(Box::new(s)));
    assert_eq!(
        ui.snap.checklist.page_state(Page::Repos),
        ItemState::Skipped
    );
    // Saving the page later unskips it.
    reduce(&mut ui, SetupEvent::GoTo(Page::Repos));
    reduce(&mut ui, key("Enter"));
    reduce(&mut ui, SetupEvent::Written);
    assert!(!ui.state.page_skipped(Page::Repos));
}

#[test]
fn claude_missing_path_is_written() {
    let mut ui = open(None, Detected::fixture_claude_missing(), {
        let mut s = State::default();
        s.seen_plan = true;
        s
    });
    assert_eq!(page(&ui), Page::Agents);
    assert!(ui.field.is_some());
    let cmds = reduce(&mut ui, SetupEvent::Input("/opt/claude".into()));
    assert!(matches!(&cmds[..], [SetupCmd::Check { .. }]));
    reduce(
        &mut ui,
        SetupEvent::Checked {
            field: neil_core::onboard::Field::ClaudePath,
            text: "/opt/claude".into(),
            check: neil_core::onboard::FieldCheck::Ok,
        },
    );
    let t = written(&reduce(&mut ui, key("Enter"))).unwrap();
    assert_eq!(load_str(&t).unwrap().global.claude_bin, "/opt/claude");
    // Undo while the toast lives.
    reduce(&mut ui, SetupEvent::Written);
    assert_eq!(reduce(&mut ui, key("u")), [SetupCmd::Undo]);
    reduce(
        &mut ui,
        SetupEvent::Tick {
            now_ms: UNDO_MS + 1,
        },
    );
    assert!(!ui.undo_live());
}

#[test]
fn profiles_add_default_and_opencode() {
    let mut det = Detected::fixture_all_found();
    let mut ui = open(Some(PARTIAL), det.clone(), State::default());
    reduce(&mut ui, SetupEvent::GoTo(Page::Profiles));
    // opencode is not offered when it was not found.
    reduce(&mut ui, key("4"));
    assert_eq!(ui.profiles[0].agent, neil_core::Agent::Claude);
    reduce(&mut ui, key("a"));
    for t in ["h", "ho", "home"] {
        reduce(&mut ui, SetupEvent::Input(t.into()));
    }
    reduce(&mut ui, key("Enter"));
    assert_eq!(ui.profiles.len(), 2);
    // Then its own Claude login folder, `~/.claude-home` by default.
    assert_eq!(ui.field.as_ref().unwrap().text, "~/.claude-home");
    reduce(&mut ui, key("Enter"));
    assert_eq!(ui.profiles[1].config_dir.as_deref(), Some("~/.claude-home"));
    assert_eq!(ui.default_profile.as_deref(), Some("work"));
    reduce(&mut ui, key("d")); // the new one, highlighted, becomes the default
    let e = ui.page_edits(Page::Profiles);
    let keys: Vec<&str> = e.sets.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        [
            "profiles.home.claude_config_dir",
            "profiles.home.default_location",
            "global.default_profile"
        ]
    );
    let t = written(&reduce(&mut ui, key("Enter"))).unwrap();
    let c = load_str(&t).unwrap();
    assert_eq!(c.global.default_profile, "home");
    assert!(c.profiles.contains_key("home"));
    assert_eq!(
        c.profiles["home"].claude_config_dir.as_deref(),
        Some("~/.claude-home")
    );
    // With opencode found, choosing it forces local sessions.
    det.opencode = Some("/usr/bin/opencode".into());
    let mut ui = open(None, det, State::default());
    reduce(&mut ui, SetupEvent::GoTo(Page::Profiles));
    reduce(&mut ui, key("4"));
    assert_eq!(ui.profiles[0].agent, neil_core::Agent::Opencode);
    assert_eq!(ui.profiles[0].location, neil_core::Location::Local);
    let cmds = reduce(&mut ui, key("1"));
    assert!(matches!(&cmds[..], [SetupCmd::Notice(_)]));
    assert_eq!(ui.profiles[0].location, neil_core::Location::Local);
}

const BROKEN: &str = "# top comment\n[global]\nmax_concurrent_sessions = 3 # keep me\nbogus = 1\n\n# work\n[profiles.work]\nlabel = \"Work\"\nnotify = [\"os\", \"slack\"] # bridges\nwork_dirs = [\"~/src\"]\n";

#[test]
fn invalid_config_is_repaired_from_safe_mode() {
    let det = Detected::fixture_all_found();
    let mut st = State::default();
    st.seen_plan = true;
    let mut ui = open(Some(BROKEN), det, st);
    // The safe-mode panel's "Fix in setup".
    ui.open(Page::Config);
    assert_eq!(page(&ui), Page::Config);
    assert!(ui.pages().contains(&Page::Config));
    let v = page_view(&ui).unwrap();
    assert_eq!(v.rows.len(), 1);
    assert_eq!(v.rows[0].action.as_deref(), Some("Remove global.bogus"));
    // Other pages wait for the file to parse.
    assert_eq!(
        ui.snap.checklist.page_state(Page::WorkDirs),
        ItemState::Blocked
    );
    let t1 = written(&reduce(&mut ui, key("Enter"))).unwrap();
    assert_eq!(t1, BROKEN.replace("bogus = 1\n", ""));
    // `slack` is only a warning now: the file is valid and the entry stays.
    land(&mut ui, &t1);
    // Valid now: the config page goes away and setup moves on.
    assert!(!ui.pages().contains(&Page::Config));
    assert_ne!(page(&ui), Page::Config);
    assert!(!ui.snap.checklist.needs_attention());
}

#[test]
fn page_edits_on_an_invalid_file_repair_without_new_problems() {
    // The file stays invalid (an unknown environment) but a page can still save.
    let text = "[profiles.work]\nenvironments = [\"nope\"]\ndefault_location = \"local\"\n";
    let mut st = State::default();
    st.seen_plan = true;
    let mut ui = open(Some(text), Detected::fixture_all_found(), st);
    assert_eq!(page(&ui), Page::Config);
    reduce(&mut ui, SetupEvent::GoTo(Page::WorkDirs));
    let t = written(&reduce(&mut ui, key("Enter"))).unwrap();
    assert!(t.contains("work_dirs = [\"~/src\"]"));
    assert!(t.contains("environments = [\"nope\"]"));
}

#[test]
fn should_open_rules() {
    let det = Detected::fixture_claude_missing();
    let s = snap(None, &det, &State::default());
    assert!(s.checklist.needs_attention());
    assert!(setup::should_open(false, &s.checklist, false, false));
    assert!(!setup::should_open(false, &s.checklist, true, false));
    assert!(setup::should_open(false, &s.checklist, true, true));
    let ok = snap(None, &Detected::fixture_all_found(), &State::default());
    assert!(!setup::should_open(false, &ok.checklist, false, false));
    assert!(setup::should_open(true, &ok.checklist, false, false));
    let _ = Claude::Unknown;
}

#[test]
fn keys_page_lists_conflicts_with_lines() {
    let text = "[[bind]]\nkey = \"g\"\naction = \"palette\"\n\n[[bind]]\nkey = \"ctrl+p\"\naction = \"palette\"\n\n[[bind]]\nkey = \"ctrl+alt+x\"\naction = \"inbox\"\n";
    let mut ui = open(Some(text), Detected::fixture_all_found(), State::default());
    assert_eq!(ui.snap.binds.len(), 1);
    assert_eq!(ui.snap.binds[0].line, Some(1));
    assert_eq!(ui.snap.checklist.page_state(Page::Keys), ItemState::Missing);
    reduce(&mut ui, SetupEvent::GoTo(Page::Keys));
    let cmds = reduce(&mut ui, key("e"));
    assert_eq!(
        cmds,
        [SetupCmd::OpenFile {
            path: Some(FILE.into()),
            line: Some(1)
        }]
    );
}

#[test]
fn conflicts_name_the_shadowed_default() {
    let b = |k: &str, a: &str| Bind {
        key: k.into(),
        action: a.into(),
        view: None,
    };
    let c = keymap::conflicts(&[
        b("g", "palette"),
        b("ctrl+p", "palette"),
        b("ctrl+alt+q", "inbox"),
        b("bad+", "inbox"),
        b("3", "inbox"),
    ]);
    assert_eq!(c.len(), 2, "{c:?}");
    assert_eq!(c[0], "g = palette replaces the built-in g (next_needs_me)");
    assert!(c[1].starts_with("3 = inbox replaces the built-in 3"));
    assert!(keymap::conflicts(&[]).is_empty());
}

#[test]
fn hub_and_mouse() {
    let mut ui = open(
        Some(PARTIAL),
        Detected::fixture_all_found(),
        State::default(),
    );
    reduce(&mut ui, SetupEvent::GoTo(Page::Integrations));
    let cmds = reduce(
        &mut ui,
        SetupEvent::Key(KeyChord::from_key_name(",", true, false, false)),
    );
    assert!(cmds.contains(&SetupCmd::OpenHub));
    assert_eq!(ui.screen, Screen::Closed);
    // Clicking a folder row toggles it.
    let mut ui = open(
        Some(PARTIAL),
        Detected::fixture_all_found(),
        State::default(),
    );
    assert_eq!(page(&ui), Page::WorkDirs);
    let before = ui.work_dirs.clone();
    reduce(&mut ui, SetupEvent::Click(0));
    assert_ne!(ui.work_dirs, before);
    // Every footer key does something (the buttons carry their chords).
    let v = page_view(&ui).unwrap();
    assert!(v.buttons.iter().any(|b| b.primary));
    let _ = Config::default();
}

#[test]
fn repo_window_keeps_the_cursor_in_view() {
    use neil_ui::setup::window_start;
    assert_eq!(window_start(0, 3, 8), 0);
    assert_eq!(window_start(0, 30, 8), 0);
    assert_eq!(window_start(7, 30, 8), 0);
    assert_eq!(window_start(8, 30, 8), 1);
    assert_eq!(window_start(29, 30, 8), 22);
    assert_eq!(window_start(40, 30, 8), 22);
}

#[test]
fn missing_required_item_opens_setup_at_its_page() {
    let det = Detected::fixture_all_found();
    // Valid file, local profile, no work folders, and an optional gap (no repos) before it.
    let text = "[profiles.default]\ndefault_location = \"local\"\n";
    let s = snap(Some(text), &det, &State::default());
    assert!(s.problems.is_empty());
    assert!(s.checklist.needs_attention());
    assert!(setup::should_open(false, &s.checklist, false, false));
    assert_eq!(s.checklist.first_attention(), Some(Page::WorkDirs));
    // Only optional / feature gaps: badge, no auto-open.
    let ok = snap(
        Some(
            "[profiles.default]\ndefault_location = \"local\"\nwork_dirs = [\"~/src\"]\n\n[[repos]]\nslug = \"a/b\"\n",
        ),
        &det,
        &State::default(),
    );
    assert!(!ok.checklist.needs_attention());
    assert!(!setup::should_open(false, &ok.checklist, false, false));
}

#[test]
fn config_warnings_toast_text() {
    use neil_core::onboard::status::{Checklist, Item, ItemState, Need};
    let mk = |detail: &str| Checklist {
        items: vec![Item {
            id: "config.warnings".into(),
            page: Page::Config,
            need: Need::Optional,
            state: ItemState::Optional,
            title: "Config warnings".into(),
            detail: detail.into(),
            fix: None,
        }],
    };
    assert_eq!(
        setup::config_warnings_toast(&Checklist { items: vec![] }),
        None
    );
    assert_eq!(
        setup::config_warnings_toast(&mk("unknown channel x")).unwrap(),
        "Config warning: unknown channel x (Setup > Config)"
    );
    let t = setup::config_warnings_toast(&mk("a\nb")).unwrap();
    assert!(t.starts_with("2 config warnings, first: a"), "{t}");
}

/// A new profile gets its own Claude login folder; two profiles never share one, and
/// claude's own `~/.claude` stays with the profile that has no folder set.
#[test]
fn a_new_profile_has_its_own_login_folder_and_a_sign_in_line() {
    let mut ui = open(
        Some(PARTIAL),
        Detected::fixture_all_found(),
        State::default(),
    );
    reduce(&mut ui, SetupEvent::GoTo(Page::Profiles));
    reduce(&mut ui, key("a"));
    reduce(&mut ui, SetupEvent::Input("home".into()));
    reduce(&mut ui, key("Enter"));
    // `~/.claude` belongs to `work` (no folder set): refused, and so is another's folder.
    for t in ["~/.claude", "~/.claude/"] {
        reduce(&mut ui, SetupEvent::Input(t.into()));
        let f = ui.field.as_ref().unwrap();
        assert!(
            !f.is_ok() && f.problem.as_deref().unwrap().contains("work"),
            "{t}"
        );
    }
    reduce(&mut ui, SetupEvent::Input("relative".into()));
    assert!(!ui.field.as_ref().unwrap().is_ok());
    reduce(&mut ui, SetupEvent::Input("~/.claude-two".into()));
    let cmds = reduce(&mut ui, key("Enter"));
    assert!(matches!(&cmds[..], [SetupCmd::LoginCheck { dir }] if dir == "~/.claude-two"));
    // The line to copy, and what the login check found (file presence only).
    let v = page_view(&ui).unwrap();
    assert!(
        v.notes
            .iter()
            .any(|n| n.contains("CLAUDE_CONFIG_DIR=~/.claude-two claude") && n.contains("/login")),
        "{:?}",
        v.notes
    );
    assert!(
        v.rows
            .iter()
            .any(|r| r.detail.contains("login ~/.claude-two"))
    );
    reduce(
        &mut ui,
        SetupEvent::LoginChecked {
            dir: "~/.claude-two".into(),
            present: true,
        },
    );
    assert!(
        page_view(&ui)
            .unwrap()
            .notes
            .iter()
            .any(|n| n == "Already signed in here.")
    );
    let cmds = reduce(&mut ui, key("y"));
    assert!(
        matches!(&cmds[..], [SetupCmd::Copy(t)] if t == "CLAUDE_CONFIG_DIR=~/.claude-two claude")
    );
    // Esc in the folder box takes the new profile back.
    reduce(&mut ui, key("a"));
    reduce(&mut ui, SetupEvent::Input("third".into()));
    reduce(&mut ui, key("Enter"));
    reduce(&mut ui, key("Esc"));
    assert!(ui.profiles.iter().all(|p| p.name != "third"));
}
