//! Setup surface (onboarding T11): palette group, badge, empty states, safe mode.
mod common;
use common::*;
use neil_core::{
    ConfigError, Located,
    config::{Config, load_str},
    onboard::{
        Detected, State, Step,
        detect::{Claude, Gh},
        status::{Checklist, Item, ItemState, Need, Page},
    },
};
use neil_runner::PtyGuard;
use neil_ui::{
    Action, Cmd, Keymap, ReduceCtx, UiState,
    model::{FixEdit, SafeMode, SetupInfo},
    palette, reduce,
    view::{self, SetupEmpty},
};
use std::path::PathBuf;

fn found() -> Detected {
    Detected {
        claude: Claude::Found {
            path: "/usr/bin/claude".into(),
            version: Some("2.0".into()),
            on_path: true,
        },
        ..Default::default()
    }
}

fn missing() -> Detected {
    Detected {
        claude: Claude::Missing {
            searched: vec![],
            did_you_mean: None,
        },
        ..Default::default()
    }
}

fn info(state: State, detected: Detected) -> SetupInfo {
    SetupInfo {
        state,
        detected,
        dismissed: false,
        hidden: false,
        checklist: Some(checklist(&[
            (
                "agent.claude",
                Page::Agents,
                Need::Required,
                ItemState::Done,
            ),
            (
                "workdirs.set",
                Page::WorkDirs,
                Need::Feature(neil_core::onboard::Feature::Local),
                ItemState::Missing,
            ),
            (
                "repos.any",
                Page::Repos,
                Need::Optional,
                ItemState::Optional,
            ),
        ])),
    }
}

fn checklist(items: &[(&str, Page, Need, ItemState)]) -> Checklist {
    Checklist {
        items: items
            .iter()
            .map(|(id, page, need, state)| Item {
                id: (*id).into(),
                page: *page,
                need: *need,
                state: *state,
                title: (*id).into(),
                detail: String::new(),
                fix: None,
            })
            .collect(),
    }
}

fn with_setup(i: SetupInfo) -> UiState {
    UiState {
        setup: Some(i),
        ..Default::default()
    }
}

fn labels(st: &UiState, c: &Config) -> Vec<String> {
    palette::snapshot(st, c, None, None, 0)
        .into_iter()
        .map(|p| p.label)
        .collect()
}

#[test]
fn palette_has_setup_group() {
    let c = cfg();
    let st = with_setup(info(State::default(), found()));
    let all = palette::snapshot(&st, &c, None, None, 0);
    let l: Vec<&str> = all.iter().map(|p| p.label.as_str()).collect();
    for want in [
        "Setup",
        "Setup: Profiles",
        "Setup: Agents",
        "Setup: Work folders",
        "Setup: Repositories",
        "Setup: Integrations",
        "Setup: Notifications",
        "Setup: Keys",
        "Settings: open config file",
        "Settings: explain a setting…",
        "Settings: check config",
    ] {
        assert!(l.contains(&want), "missing {want}");
    }
    // The config page is listed only while the file has problems.
    assert!(!l.contains(&"Setup: Config file"));
    let setup = all.iter().find(|p| p.label == "Setup").unwrap();
    assert_eq!(setup.detail, "setup · 1 open");
    let wd = all
        .iter()
        .find(|p| p.label == "Setup: Work folders")
        .unwrap();
    assert!(wd.detail.contains("missing"), "{}", wd.detail);
    assert_eq!(wd.action, Action::OpenSetupPage(Page::WorkDirs));
    let agents = all.iter().find(|p| p.label == "Setup: Agents").unwrap();
    assert!(agents.detail.contains("done"));
}

#[test]
fn no_setup_info_no_setup_entries() {
    let c = cfg();
    let l = labels(&UiState::default(), &c);
    assert!(
        l.iter()
            .all(|x| !x.starts_with("Setup") && !x.starts_with("Settings"))
    );
}

#[test]
fn search_setup() {
    let c = cfg();
    let st = with_setup(info(State::default(), found()));
    let all = palette::snapshot(&st, &c, None, None, 0);
    let hits = palette::search(&all, "setup");
    let n = all.iter().filter(|p| p.label.starts_with("Setup")).count();
    assert!(n >= 8);
    assert!(hits.iter().take(n).all(|p| p.label.starts_with("Setup")));
}

#[test]
fn badge() {
    // The setup chip became the Settings tab's `!` badge (plan 3 §3.1); the model's badge
    // text still says what is open.
    let badge = |st: &UiState| {
        view::top_bar_for(st)
            .tabs
            .into_iter()
            .find(|t| t.view == neil_ui::registry::ViewId::Settings)
            .and_then(|t| t.badge)
    };
    let st = with_setup(info(State::default(), found()));
    assert!(
        view::top_bar_for(&st)
            .filters
            .iter()
            .all(|p| !p.label.starts_with("Setup"))
    );
    let b = badge(&st).expect("badge while something is incomplete");
    assert_eq!(b, "!");
    assert_eq!(
        st.setup.as_ref().and_then(|s| s.badge()).as_deref(),
        Some("Setup incomplete · 1")
    );

    // dismissed
    let mut i = info(State::default(), found());
    i.dismissed = true;
    assert!(badge(&with_setup(i)).is_none());
    // NEIL_NO_SETUP (a flag on the model)
    let mut i = info(State::default(), found());
    i.hidden = true;
    assert!(badge(&with_setup(i)).is_none());
    // nothing incomplete (optional items do not count)
    let mut i = info(State::default(), found());
    i.checklist = Some(checklist(&[
        (
            "agent.claude",
            Page::Agents,
            Need::Required,
            ItemState::Done,
        ),
        (
            "repos.any",
            Page::Repos,
            Need::Optional,
            ItemState::Optional,
        ),
    ]));
    let done = with_setup(i);
    assert!(badge(&done).is_none());
    // and then the bar is exactly the bar of a UI that knows nothing of setup
    assert_eq!(
        view::top_bar_for(&done),
        view::top_bar_for(&UiState::default())
    );
    assert!(badge(&UiState::default()).is_none());
}

#[test]
fn empty_fleet_variants() {
    let c = cfg();
    let km = Keymap::defaults().with_config(&c.bind, &c.wizard).unwrap();
    let key = |k| view::setup_empty(k, &km, &c).hints[0].keys.clone();
    let text = |k| view::setup_empty(k, &km, &c).body;
    assert_eq!(text(SetupEmpty::Fleet), "No sessions yet.");
    assert_eq!(key(SetupEmpty::Fleet), "Ctrl+K");
    assert_eq!(
        text(SetupEmpty::FleetClaudeMissing),
        "Neil cannot start sessions yet: Claude Code was not found."
    );
    assert_eq!(key(SetupEmpty::FleetClaudeMissing), "Enter");
    assert_eq!(key(SetupEmpty::PickerNoRepos), "Tab");
    assert!(text(SetupEmpty::PickerNoRepos).starts_with("No repositories listed."));
    assert_eq!(key(SetupEmpty::LocalNoWorkDirs), "Enter");
    assert!(text(SetupEmpty::LocalNoWorkDirs).contains("anywhere in your home folder"));
    assert_eq!(key(SetupEmpty::PrNotReady), "y");
    assert!(text(SetupEmpty::PrNotReady).contains("gh"));
    assert_eq!(key(SetupEmpty::NotifyDenied), "Enter");
    assert_eq!(
        text(SetupEmpty::NotifyDenied),
        "The system blocks notifications from Neil."
    );
    assert_eq!(
        SetupEmpty::FleetClaudeMissing.action(&c),
        Action::OpenSetup(Some(Step::Claude))
    );
    assert_eq!(
        SetupEmpty::PickerNoRepos.action(&c),
        Action::OpenSetup(Some(Step::Repos))
    );

    // Claude missing replaces the fleet text; Claude found leaves the old text alone.
    let st = with_setup(info(State::default(), missing()));
    let e = view::empty_fleet_setup(&st, &km, &c).unwrap();
    assert!(e.body.contains("Claude Code was not found"));
    let st = with_setup(info(State::default(), found()));
    assert!(view::empty_fleet_setup(&st, &km, &c).is_none());
    assert!(view::empty_fleet_setup(&UiState::default(), &km, &c).is_none());
    let _ = Gh::Ready;
}

fn loc(line: Option<usize>, err: ConfigError) -> Located {
    Located {
        file: Some(PathBuf::from("/home/u/.config/neil/neil.toml")),
        line,
        col: Some(1),
        err,
    }
}

fn unknown_key() -> Located {
    loc(
        Some(3),
        ConfigError::Parse {
            line: 3,
            col: 1,
            msg: "unknown field `max_sessions`, expected one of `max_concurrent_sessions` (did you mean max_concurrent_sessions?)".into(),
        },
    )
}

fn dangling() -> Located {
    loc(
        None,
        ConfigError::invalid("global.default_environment", "unknown environment"),
    )
}

#[test]
fn safe_mode_banner() {
    let mut sm = SafeMode::new(vec![
        unknown_key(),
        dangling(),
        loc(
            Some(9),
            ConfigError::Parse {
                line: 9,
                col: 1,
                msg: "unknown field `zzz`".into(),
            },
        ),
    ]);
    sm.environments = vec!["prod".into()];
    let v = view::safe_mode_view(&sm);
    assert!(v.banner.starts_with("Safe mode"));
    assert!(v.banner.contains("3 problems"));
    assert_eq!(v.rows.len(), 3);
    assert_eq!(v.rows[0].location, "/home/u/.config/neil/neil.toml:3");
    assert_eq!(v.rows[0].key.as_deref(), Some("max_sessions"));
    let why = v.rows[0].explanation.as_deref().expect("explained");
    assert!(!why.is_empty());
    // Unknown key with one close match: rename. Dangling reference with one candidate: set.
    let f0 = v.rows[0].fix.as_ref().unwrap();
    assert_eq!(f0.summary, "rename max_sessions to max_concurrent_sessions");
    let f1 = v.rows[1].fix.as_ref().unwrap();
    assert_eq!(
        f1.edit,
        FixEdit::SetValue {
            path: "global.default_environment".into(),
            value: "prod".into()
        }
    );
    // No close match: no fix.
    assert!(v.rows[2].fix.is_none());
    // Two candidates: no fix.
    sm.environments.push("staging".into());
    assert!(view::safe_mode_view(&sm).rows[1].fix.is_none());
    // Keys.
    assert!(v.hints.iter().any(|h| h.keys == "1-9"));
    assert!(v.hints.iter().all(|h| h.keys != "b"));
    sm.has_backup = true;
    assert!(
        view::safe_mode_view(&sm)
            .hints
            .iter()
            .any(|h| h.keys == "b")
    );
}

type Check = fn(&[Cmd]) -> bool;

fn guard(_: &neil_core::SessionId) -> Option<PtyGuard> {
    None
}

fn ctx<'a>(c: &'a Config) -> ReduceCtx<'a> {
    ReduceCtx {
        cfg: c,
        guard: &guard,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    }
}

#[test]
fn safe_mode_blocks_spawn() {
    let c = load_str(&format!(
        "{}\n[[bind]]\nkey = \"n\"\naction = \"open_wizard:spawn\"\n",
        include_str!("../../../examples/neil.toml")
    ))
    .unwrap();
    let km = Keymap::defaults().with_config(&c.bind, &c.wizard).unwrap();
    let mut st = UiState {
        safe_mode: Some(SafeMode::new(vec![unknown_key()])),
        ..Default::default()
    };
    let chord = "n".parse().unwrap();
    let a = km.resolve_in(&chord, &st, false).expect("n is bound");
    let cmds = reduce(&mut st, a, &ctx(&c));
    assert!(cmds.iter().all(|c| !matches!(c, Cmd::Spawn(_))));
    assert!(cmds.is_empty());
    let t = st.toast.as_ref().expect("a toast");
    assert!(t.text.contains("max_sessions"), "{}", t.text);
    assert!(t.text.contains("neil.toml:3"), "{}", t.text);
    assert!(st.wizard.is_none());
    // The same without safe mode opens the wizard.
    let mut ok = UiState::default();
    reduce(&mut ok, Action::OpenWizard("spawn".into()), &ctx(&c));
    assert!(ok.wizard.is_some());
    // Follow-up is blocked too.
    let cmds = reduce(&mut st, Action::FollowUp, &ctx(&c));
    assert!(cmds.is_empty() && st.wizard.is_none());
}

#[test]
fn actions() {
    let c = cfg();
    // Bindable.
    assert_eq!(Action::parse("open_setup"), Some(Action::OpenSetup(None)));
    assert_eq!(
        Action::parse("open_setup:narro"),
        Some(Action::OpenSetup(Some(Step::Narro)))
    );
    assert_eq!(Action::parse("open_setup:nope"), None);
    let c2 = load_str(&format!(
        "{}\n[[bind]]\nkey = \"ctrl+s\"\naction = \"open_setup\"\n",
        include_str!("../../../examples/neil.toml")
    ))
    .unwrap();
    let km = Keymap::defaults()
        .with_config(&c2.bind, &c2.wizard)
        .unwrap();
    assert_eq!(
        km.key_for(&Action::OpenSetup(None)).as_deref(),
        Some("Ctrl+S")
    );

    // Each resolves from the palette and ends as a command.
    let mut st = with_setup(info(State::default(), found()));
    let want: [(&str, Check); 5] = [
        ("Setup: Work folders", |c| {
            matches!(c, [Cmd::OpenSetupPage(Page::WorkDirs)])
        }),
        ("Setup", |c| matches!(c, [Cmd::OpenSetup(None)])),
        ("Settings: open config file", |c| {
            matches!(c, [Cmd::OpenConfigFile(None)])
        }),
        ("Settings: explain a setting", |c| {
            matches!(c, [Cmd::ExplainSetting])
        }),
        ("Settings: check config", |c| {
            matches!(c, [Cmd::CheckConfig])
        }),
    ];
    for (label, ok) in want {
        let all = palette::snapshot(&st, &c, None, Some(&km), 0);
        let hit = all
            .into_iter()
            .find(|p| p.label.starts_with(label))
            .unwrap();
        let cmds = reduce(&mut st, hit.action, &ctx(&c));
        assert!(ok(&cmds), "{label}: {cmds:?}");
    }
    // Dismiss hides the badge and tells the shell.
    let hit = palette::snapshot(&st, &c, None, None, 0)
        .into_iter()
        .find(|p| p.action == Action::DismissSetup)
        .unwrap();
    let cmds = reduce(&mut st, hit.action, &ctx(&c));
    assert!(matches!(cmds.as_slice(), [Cmd::DismissSetup]));
    assert!(
        view::top_bar_for(&st)
            .filters
            .iter()
            .all(|p| !p.label.starts_with("Setup"))
    );
}

const FILE: &str = "# my config\n[global]\nmax_sessions = 5 # cap\ndefault_environment = \"gone\"\n\n[[repos]]\nslug = \"acme/api\"\nenvironment = \"gone\"\n";

#[test]
fn quick_fix_preview() {
    let mut sm = SafeMode::new(vec![
        unknown_key(),
        dangling(),
        loc(
            None,
            ConfigError::invalid("repos[acme/api].environment", "unknown environment"),
        ),
    ]);
    sm.environments = vec!["prod".into()];
    // Fixes are previews: the input is untouched, the output keeps comments.
    let f = sm.fix_at(1).unwrap();
    // A stale line number is refused, never guessed.
    let shifted = FILE.replace("[global]\n", "[global]\n\n");
    assert!(f.render(&shifted).is_err());
    let out = f.render(FILE).unwrap();
    assert!(out.contains("max_concurrent_sessions = 5 # cap"));
    assert!(!out.contains("max_sessions"));
    assert!(out.starts_with("# my config\n"));

    let out = sm.fix_at(2).unwrap().render(FILE).unwrap();
    assert!(out.contains("default_environment = \"prod\""));
    assert!(out.contains("[[repos]]\nslug = \"acme/api\"\nenvironment = \"gone\""));
    let out = sm.fix_at(3).unwrap().render(FILE).unwrap();
    assert!(out.contains("[[repos]]\nslug = \"acme/api\"\nenvironment = \"prod\""));
    assert!(out.contains("default_environment = \"gone\""));
    // Missing table: appended.
    let out = sm.fix_at(2).unwrap().render("# empty\n").unwrap();
    assert_eq!(out, "# empty\n\n[global]\ndefault_environment = \"prod\"\n");
    // Applying needs a confirm.
    let c = cfg();
    let mut st = UiState {
        safe_mode: Some(sm),
        ..Default::default()
    };
    let cmds = reduce(&mut st, Action::QuickFix(1), &ctx(&c));
    assert!(cmds.is_empty(), "asking never writes");
    assert!(
        st.toast
            .as_ref()
            .unwrap()
            .text
            .contains("rename max_sessions")
    );
    let v = view::safe_mode_view(st.safe_mode.as_ref().unwrap());
    assert!(v.confirm.unwrap().contains("rename max_sessions"));
    let cmds = reduce(&mut st, Action::ConfirmFix, &ctx(&c));
    match cmds.as_slice() {
        [Cmd::ApplyQuickFix(f)] => {
            assert_eq!(f.summary, "rename max_sessions to max_concurrent_sessions")
        }
        o => panic!("{o:?}"),
    }
    // Nothing waits any more; Esc after a question cancels.
    assert!(reduce(&mut st, Action::ConfirmFix, &ctx(&c)).is_empty());
    reduce(&mut st, Action::QuickFix(2), &ctx(&c));
    assert!(reduce(&mut st, Action::Cancel, &ctx(&c)).is_empty());
    assert!(st.safe_mode.as_ref().unwrap().pending.is_none());
    // A row without a certain fix is refused.
    reduce(&mut st, Action::QuickFix(9), &ctx(&c));
    assert!(st.toast.as_ref().unwrap().text.contains("no certain fix"));
}
