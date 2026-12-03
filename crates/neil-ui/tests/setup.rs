//! Setup view model (onboarding T10): plan, steps, review, undo, resume, hints.

use neil_core::{
    RepoSlug,
    config::{Config, load_str},
    onboard::{
        Answers, Detected, Field, FieldCheck, Probe, State, Step, StepState,
        detect::{Claude, Gh},
        write::{self, Mode},
    },
};
use neil_ui::{
    keymap::KeyChord,
    setup::{
        self, INSTALL_COMMAND, Screen, SetupCmd, SetupEvent, SetupUi, UNDO_MS, Validator, hints,
        plan, plan_view, reduce, review, step_view,
    },
    view::Tone,
};
use std::{
    path::{Path, PathBuf},
    str::FromStr,
    time::Duration,
};

/// A machine with a few folders and files.
struct Fake {
    dirs: Vec<&'static str>,
    files: Vec<&'static str>,
}

impl Probe for Fake {
    fn env(&self, k: &str) -> Option<String> {
        (k == "HOME").then(|| "/home/u".into())
    }
    fn is_file(&self, p: &Path) -> bool {
        self.files.iter().any(|f| Path::new(f) == p)
    }
    fn is_dir(&self, p: &Path) -> bool {
        self.dirs.iter().any(|f| Path::new(f) == p)
    }
    fn read_dir_names(&self, _: &Path, _: usize) -> Vec<String> {
        vec![]
    }
    fn which(&self, n: &str) -> Option<PathBuf> {
        self.files
            .iter()
            .find(|f| Path::new(f).file_name().and_then(|x| x.to_str()) == Some(n))
            .map(PathBuf::from)
    }
    fn run(&self, _: &Path, _: &[&str], _: Duration) -> Option<(i32, String)> {
        None
    }
}

fn fake() -> Fake {
    Fake {
        dirs: vec!["/home/u/src", "/home/u/work"],
        files: vec!["/home/u/tools/claude"],
    }
}

fn key(name: &str) -> SetupEvent {
    SetupEvent::Key(KeyChord::from_key_name(name, false, false, false))
}

fn back_tab() -> SetupEvent {
    SetupEvent::Key(KeyChord::from_key_name("Tab", false, true, false))
}

fn ui_with(det: Detected) -> SetupUi {
    SetupUi::new(det, &Config::default(), State::default())
}

/// Send an event and carry out `Check` commands against the fake machine, like a shell.
fn send(ui: &mut SetupUi, ev: SetupEvent) -> Vec<SetupCmd> {
    let cmds = reduce(ui, ev);
    let mut out = vec![];
    for c in cmds {
        if let SetupCmd::Check { field, text } = &c {
            let check = ui.answers.check(*field, text, &fake());
            out.extend(send(
                ui,
                SetupEvent::Checked {
                    field: *field,
                    text: text.clone(),
                    check,
                },
            ));
        }
        out.push(c);
    }
    out
}

#[test]
fn plan_lines() {
    let det = Detected::fixture_all_found();
    let a = Answers::suggest(&det, &Config::default());
    let lines = plan(&det, &a);
    let titles: Vec<_> = lines.iter().map(|l| l.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Claude",
            "Where sessions run",
            "Repositories",
            "Notifications",
            "Pull requests"
        ]
    );
    assert_eq!(lines[0].value, "/usr/local/bin/claude");
    assert_eq!(lines[0].tag.text, "required · found");
    assert_eq!(lines[0].tag.tone, Tone::Good);
    assert!(
        lines[0].help.contains("Version 2.4.1, logged in"),
        "{}",
        lines[0].help
    );
    assert!(lines[0].required && lines[1..].iter().all(|l| !l.required));
    assert_eq!(lines[1].value, "Cloud, with local allowed in ~/src");
    assert_eq!(lines[1].tag.text, "optional · detected");
    assert_eq!(lines[2].value, "3 found under ~/src");
    assert_eq!(
        lines[3].value,
        "Desktop notifications when a session needs you"
    );
    assert_eq!(lines[3].tag.text, "optional · default");
    assert_eq!(lines[4].value, "gh is ready");
    for l in &lines {
        assert!(!l.help.is_empty() && !l.value.is_empty());
    }
    let ui = ui_with(det);
    let pv = plan_view(&ui);
    assert_eq!(pv.primary.label, "Use these settings");
    assert_eq!(pv.primary.keys, "Enter");
    assert_eq!(pv.lines, lines);

    // Claude missing: the required line is red and the primary action is "Fix".
    let det = Detected::fixture_claude_missing();
    let a = Answers::suggest(&det, &Config::default());
    let lines = plan(&det, &a);
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[0].value, "Not found");
    assert_eq!(lines[0].tag.text, "required · missing");
    assert_eq!(lines[0].tag.tone, Tone::Attention);
    assert!(lines[0].help.contains(INSTALL_COMMAND));
    let pv = plan_view(&ui_with(det));
    assert!(pv.primary.label.starts_with("Fix"), "{}", pv.primary.label);

    // gh not logged in.
    let det = Detected {
        gh: Gh::NotLoggedIn,
        ..Detected::fixture_all_found()
    };
    let l = &plan(&det, &a)[4];
    assert_eq!(l.value, "gh is installed but not logged in");
    assert!(l.help.contains("gh auth login"));
    assert_eq!(l.tag.text, "optional · off");
}

#[test]
fn enter_on_plan_goes_to_review() {
    let mut ui = ui_with(Detected::fixture_all_found());
    assert_eq!(ui.screen, Screen::Plan);
    assert!(send(&mut ui, key("Enter")).is_empty());
    assert_eq!(ui.screen, Screen::Review);
    assert!(ui.state.seen_plan);

    // Claude missing: Enter is "Fix" and opens the Claude step.
    let mut ui = ui_with(Detected::fixture_claude_missing());
    send(&mut ui, key("Enter"));
    assert_eq!(ui.screen, Screen::Step(Step::Claude));

    let mut ui = ui_with(Detected::fixture_all_found());
    send(&mut ui, key("c"));
    assert_eq!(ui.screen, Screen::Step(Step::Claude));

    let mut ui = ui_with(Detected::fixture_all_found());
    let cmds = send(&mut ui, key("Escape"));
    assert_eq!(cmds.last(), Some(&SetupCmd::Close));
    assert!(ui.state.seen_plan);
    assert!(cmds.contains(&SetupCmd::SaveState(Box::new(ui.state.clone()))));
    assert!(!cmds.iter().any(|c| matches!(c, SetupCmd::Write(_))));
    assert_eq!(ui.screen, Screen::Closed);
}

#[test]
fn step_nav() {
    let mut ui = ui_with(Detected::fixture_all_found());
    send(&mut ui, key("c"));
    send(&mut ui, key("Enter"));
    assert_eq!(ui.screen, Screen::Step(Step::Location));
    assert_eq!(ui.state.step(Step::Location), StepState::Open);
    send(&mut ui, key("Enter"));
    assert_eq!(ui.screen, Screen::Step(Step::Repos));
    assert_eq!(ui.state.step(Step::Location), StepState::Done);
    send(&mut ui, back_tab());
    assert_eq!(ui.screen, Screen::Step(Step::Location));
    send(&mut ui, key("Enter"));
    assert!(!ui.answers.repos.is_empty());
    send(&mut ui, key("s"));
    assert_eq!(ui.screen, Screen::Step(Step::Notify));
    assert_eq!(ui.state.step(Step::Repos), StepState::Skipped);
    assert!(ui.answers.repos.is_empty());
    assert!(ui.answers.skipped.contains(&Step::Repos));
    send(&mut ui, key("s"));
    assert_eq!(ui.screen, Screen::Review);
    assert_eq!(ui.answers.notify, None);
    // The skipped steps write nothing.
    let text = review(&ui).unwrap().text.unwrap();
    assert!(!text.contains("[[repos]]"), "{text}");
    assert!(!text.contains("notify"), "{text}");
    send(&mut ui, back_tab());
    assert_eq!(ui.screen, Screen::Step(Step::Notify));
    // Every optional step can be skipped with `s`; Back from the first step is the plan.
    for s in [Step::Location, Step::Repos, Step::Notify] {
        ui.open(Screen::Step(s));
        assert!(setup::hints(&ui).iter().any(|h| h.label == "skip step"));
    }
    ui.open(Screen::Step(Step::Claude));
    send(&mut ui, back_tab());
    assert_eq!(ui.screen, Screen::Plan);
}

#[test]
fn inline_validation() {
    let mut ui = ui_with(Detected::fixture_claude_missing());
    send(&mut ui, key("Enter"));
    assert_eq!(ui.screen, Screen::Step(Step::Claude));
    assert!(ui.field.is_some());
    let cmds = send(&mut ui, SetupEvent::Input("~/tools/claud".into()));
    assert!(cmds.contains(&SetupCmd::Check {
        field: Field::ClaudePath,
        text: "~/tools/claud".into()
    }));
    let f = ui.field.clone().unwrap();
    assert!(f.problem.is_some(), "{f:?}");
    let sv = step_view(&ui).unwrap();
    assert_eq!(sv.input.as_ref().unwrap().problem, f.problem);
    // Enter is refused.
    assert!(send(&mut ui, key("Enter")).is_empty());
    assert_eq!(ui.screen, Screen::Step(Step::Claude));

    // A stale check result is ignored.
    reduce(
        &mut ui,
        SetupEvent::Checked {
            field: Field::ClaudePath,
            text: "other".into(),
            check: FieldCheck::Ok,
        },
    );
    assert!(ui.field.as_ref().unwrap().problem.is_some());

    // "Did you mean": Tab accepts the suggestion.
    reduce(
        &mut ui,
        SetupEvent::Checked {
            field: Field::ClaudePath,
            text: "~/tools/claud".into(),
            check: FieldCheck::Bad {
                message: "No program found at ~/tools/claud.".into(),
                suggestion: Some("~/tools/claude".into()),
            },
        },
    );
    assert!(hints(&ui).iter().any(|h| h.label == "accept suggestion"));
    send(&mut ui, key("Tab"));
    let f = ui.field.clone().unwrap();
    assert_eq!(f.text, "~/tools/claude");
    assert!(f.is_ok(), "{f:?}");
    send(&mut ui, key("Enter"));
    assert_eq!(ui.answers.claude_bin.as_deref(), Some("~/tools/claude"));
    assert_eq!(ui.screen, Screen::Step(Step::Location));

    // Adding a folder that does not exist.
    send(&mut ui, key("a"));
    send(&mut ui, SetupEvent::Input("~/nope".into()));
    assert!(ui.field.as_ref().unwrap().problem.is_some());
    send(&mut ui, key("Enter"));
    assert!(!ui.answers.work_dirs.contains(&"~/nope".to_string()));
    send(&mut ui, SetupEvent::Input("~/work".into()));
    send(&mut ui, key("Enter"));
    assert!(ui.field.is_none());
    assert!(ui.answers.work_dirs.contains(&"~/work".to_string()));
}

#[test]
fn review_text() {
    let validate = Validator::new(|_| Ok(()));
    let mut ui = ui_with(Detected::fixture_all_found()).with_validator(validate.clone());
    send(&mut ui, key("Enter"));
    let want = write::render(None, &ui.answers.edits(), Mode::New, &|c| validate.check(c)).unwrap();
    let rv = review(&ui).unwrap();
    assert_eq!(rv.text.as_deref(), Some(want.as_str()));
    assert!(rv.new_file);
    assert!(rv.defaults_left > 0);
    load_str(&want).unwrap();
    let cmds = send(&mut ui, key("Enter"));
    assert_eq!(cmds, vec![SetupCmd::Write(want.clone())]);
    assert!(ui.writing);
    // No second write while one is in flight.
    assert!(send(&mut ui, key("Enter")).is_empty());

    // Editing an existing file renders an edit of it.
    let old = "# mine\n[global]\nmax_concurrent_sessions = 2\n";
    let mut ui = ui_with(Detected::fixture_all_found()).with_existing(old);
    send(&mut ui, key("Enter"));
    let want = write::render(Some(old), &ui.answers.edits(), Mode::Edit, &|_| Ok(())).unwrap();
    let rv = review(&ui).unwrap();
    assert_eq!(rv.text.as_deref(), Some(want.as_str()));
    assert!(!rv.new_file && want.starts_with("# mine"));

    // Esc closes without writing and keeps the answers.
    let cmds = send(&mut ui, key("Escape"));
    assert_eq!(cmds.last(), Some(&SetupCmd::Close));
    assert!(!cmds.iter().any(|c| matches!(c, SetupCmd::Write(_))));
    assert_eq!(ui.state.draft.as_ref(), Some(&ui.answers));

    // A validator that refuses: no text, Enter does nothing.
    let no = Validator::new(|_| Err(vec![neil_core::ConfigError::invalid("x", "no")]));
    let mut ui = ui_with(Detected::fixture_all_found()).with_validator(no);
    send(&mut ui, key("Enter"));
    let rv = review(&ui).unwrap();
    assert!(rv.text.is_none() && rv.error.is_some());
    assert!(send(&mut ui, key("Enter")).is_empty());
}

#[test]
fn undo_window() {
    let mut ui = ui_with(Detected::fixture_all_found());
    send(&mut ui, SetupEvent::Tick { now_ms: 1_000 });
    send(&mut ui, key("Enter"));
    send(&mut ui, key("Enter"));
    let cmds = send(&mut ui, SetupEvent::Written);
    assert!(cmds.contains(&SetupCmd::Close));
    assert_eq!(ui.state.draft, None);
    assert_eq!(ui.state.step(Step::Repos), StepState::Done);
    assert!(ui.toast.as_ref().unwrap().text.contains("undo"));
    send(&mut ui, SetupEvent::Tick { now_ms: 9_000 });
    assert_eq!(hints(&ui).len(), 1);
    assert_eq!(send(&mut ui, key("u")), vec![SetupCmd::Undo]);

    let mut ui = ui_with(Detected::fixture_all_found());
    send(&mut ui, SetupEvent::Tick { now_ms: 1_000 });
    send(&mut ui, key("Enter"));
    send(&mut ui, key("Enter"));
    send(&mut ui, SetupEvent::Written);
    send(
        &mut ui,
        SetupEvent::Tick {
            now_ms: 1_000 + UNDO_MS,
        },
    );
    assert!(send(&mut ui, key("u")).is_empty());
    assert!(hints(&ui).is_empty());
}

#[test]
fn recheck() {
    let mut ui = ui_with(Detected::fixture_claude_missing());
    assert_eq!(send(&mut ui, key("r")), vec![SetupCmd::Detect]);
    send(&mut ui, key("c"));
    send(&mut ui, SetupEvent::Input("/somewhere/claude".into()));
    assert_eq!(send(&mut ui, key("r")), vec![SetupCmd::Detect]);
    assert_eq!(
        send(&mut ui, key("y")),
        vec![SetupCmd::Copy(INSTALL_COMMAND.into())]
    );
    // While the Claude step is open, it re-checks by itself every 5 s.
    assert_eq!(
        send(&mut ui, SetupEvent::Tick { now_ms: 5_000 }),
        vec![SetupCmd::Detect]
    );
    assert!(send(&mut ui, SetupEvent::Tick { now_ms: 6_000 }).is_empty());

    // Typed answers survive a new detection.
    ui.answers.repos = vec!["me/mine".into()];
    ui.answers.work_dirs = vec!["~/work".into()];
    let det = Detected {
        claude: Claude::Found {
            path: "/opt/claude".into(),
            version: Some("2.5.0".into()),
            on_path: false,
        },
        ..Detected::fixture_all_found()
    };
    send(&mut ui, SetupEvent::Detected(Box::new(det)));
    assert_eq!(ui.answers.repos, ["me/mine"]);
    assert_eq!(ui.answers.work_dirs, ["~/work"]);
    assert_eq!(ui.answers.claude_bin.as_deref(), Some("/opt/claude"));
    assert!(ui.field.is_none());
    let lines = plan(&ui.detected, &ui.answers);
    assert_eq!(lines[0].tag.text, "required · found");
    assert_eq!(lines[0].value, "/opt/claude");
    let sv = step_view(&ui).unwrap();
    assert!(matches!(sv.claude, Some(setup::ClaudeView::Found { .. })));
}

#[test]
fn resume() {
    let mut state = State::default();
    state.seen_plan = true;
    state.mark_done(Step::Location);
    let draft = Answers {
        repos: vec!["me/mine".into()],
        work_dirs: vec!["~/work".into()],
        ..Answers::default()
    };
    state.draft = Some(draft.clone());
    let ui = SetupUi::new(Detected::fixture_all_found(), &Config::default(), state);
    assert_eq!(ui.screen, Screen::Step(Step::Repos));
    assert_eq!(ui.answers, draft);

    // Without a draft and with the plan seen: the first open step.
    let mut state = State::default();
    state.seen_plan = true;
    let ui = SetupUi::new(
        Detected::fixture_claude_missing(),
        &Config::default(),
        state,
    );
    assert_eq!(ui.screen, Screen::Step(Step::Claude));

    // Esc in a step, then reopen: same answers, same place.
    let mut ui = ui_with(Detected::fixture_all_found());
    send(&mut ui, key("c"));
    send(&mut ui, key("Enter"));
    send(&mut ui, key("2"));
    send(&mut ui, key("Enter"));
    let cmds = send(&mut ui, key("Escape"));
    let Some(SetupCmd::SaveState(saved)) = cmds.first().cloned() else {
        panic!("{cmds:?}")
    };
    let again = SetupUi::new(Detected::fixture_all_found(), &Config::default(), *saved);
    assert_eq!(again.screen, Screen::Step(Step::Repos));
    assert_eq!(again.answers, ui.answers);
    assert_eq!(again.answers.location, Some(neil_core::Location::Local));
}

/// Every hinted key acts (changes the model or emits a command); keys not hinted do nothing.
fn assert_hints_exact(ui: &SetupUi) {
    let groups: Vec<Vec<KeyChord>> = hints(ui).into_iter().map(|h| h.keys).collect();
    let hinted: Vec<KeyChord> = groups.iter().flatten().cloned().collect();
    for g in &groups {
        for k in g {
            // A choice key (`1`, `2`) may already be chosen: press a sibling first.
            let acts = std::iter::once(None)
                .chain(g.iter().filter(|o| *o != k).map(Some))
                .any(|first| {
                    let mut u = ui.clone();
                    if let Some(f) = first {
                        reduce(&mut u, SetupEvent::Key(f.clone()));
                    }
                    let before = format!("{u:?}");
                    let cmds = reduce(&mut u, SetupEvent::Key(k.clone()));
                    !cmds.is_empty() || format!("{u:?}") != before
                });
            assert!(acts, "{k:?} is hinted but does nothing on {:?}", ui.screen);
        }
    }
    let all = [
        "Enter",
        "Escape",
        "Tab",
        "Space",
        "ArrowUp",
        "ArrowDown",
        "a",
        "c",
        "r",
        "s",
        "t",
        "u",
        "y",
        "1",
        "2",
        "x",
    ]
    .map(|n| KeyChord::from_key_name(n, false, false, false))
    .into_iter()
    .chain([KeyChord::from_key_name("Tab", false, true, false)]);
    for k in all.filter(|k| !hinted.contains(k)) {
        let mut u = ui.clone();
        let before = format!("{:?}", u);
        let cmds = reduce(&mut u, SetupEvent::Key(k.clone()));
        assert!(
            cmds.is_empty() && format!("{u:?}") == before,
            "{k:?} is not hinted but acts on {:?}",
            ui.screen
        );
    }
}

#[test]
fn keys_footer() {
    let mut ui = ui_with(Detected::fixture_all_found());
    let labels: Vec<_> = hints(&ui).iter().map(|h| h.hint().keys).collect();
    assert_eq!(labels, ["Enter", "c", "r", "Esc"]);
    assert_hints_exact(&ui);
    send(&mut ui, key("c"));
    assert_hints_exact(&ui);
    for s in [Step::Location, Step::Repos, Step::Notify] {
        ui.open(Screen::Step(s));
        assert_hints_exact(&ui);
    }
    ui.open(Screen::Step(Step::Location));
    send(&mut ui, key("a"));
    assert_hints_exact(&ui);
    ui.open(Screen::Review);
    assert_hints_exact(&ui);
    let sv = {
        ui.open(Screen::Step(Step::Location));
        step_view(&ui).unwrap()
    };
    assert_eq!(sv.badge, "Setup · 2 of 4");
    assert!(sv.hints.iter().any(|h| h.keys == "Shift+Tab"));
    assert!(sv.keys.iter().any(|k| k.key == "profiles.<p>.work_dirs"));

    let mut ui = ui_with(Detected::fixture_claude_missing());
    assert_hints_exact(&ui);
    send(&mut ui, key("Enter"));
    assert_hints_exact(&ui);
    send(&mut ui, SetupEvent::Input("~/tools/claud".into()));
    assert_hints_exact(&ui);
}

#[test]
fn repos_filter() {
    let mut ui = ui_with(Detected::fixture_all_found());
    // Three repositories found: all preselected.
    assert_eq!(ui.answers.repos.len(), 3);
    ui.open(Screen::Step(Step::Repos));
    send(&mut ui, SetupEvent::Input("WEB".into()));
    let sv = step_view(&ui).unwrap();
    let labels: Vec<_> = sv.checklist.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["acme/web"]);
    assert!(sv.checklist[0].on && sv.checklist[0].cursor);
    send(&mut ui, key("Space"));
    assert!(!ui.answers.repos.contains(&"acme/web".to_string()));
    assert!(!step_view(&ui).unwrap().checklist[0].on);
    send(&mut ui, key("Space"));
    assert!(ui.answers.repos.contains(&"acme/web".to_string()));
    send(&mut ui, SetupEvent::Input("zzz".into()));
    let sv = step_view(&ui).unwrap();
    assert!(sv.checklist.is_empty() && sv.empty.is_some());

    // More than ten found: none preselected; the list shows at most 50.
    let many: Vec<RepoSlug> = (0..60)
        .map(|i| RepoSlug::from_str(&format!("acme/r{i}")).unwrap())
        .collect();
    let det = Detected {
        repos: many,
        ..Detected::fixture_all_found()
    };
    let mut ui = ui_with(det);
    assert!(ui.answers.repos.is_empty());
    ui.open(Screen::Step(Step::Repos));
    assert_eq!(step_view(&ui).unwrap().checklist.len(), 50);
    send(&mut ui, key("ArrowDown"));
    send(&mut ui, key("Space"));
    assert_eq!(ui.answers.repos, ["acme/r1"]);
}

// --- §12: picking folders and repositories ---------------------------------------------

#[test]
fn where_step_groups_folders_and_browse_adds_a_pick() {
    let mut ui = ui_with(Detected::fixture_all_found());
    ui.open(Screen::Step(Step::Location));
    let sv = step_view(&ui).unwrap();
    assert_eq!(sv.profile, "Profile: default");
    assert!(sv.browse);
    let groups: Vec<_> = sv.checklist.iter().map(|c| c.group.as_str()).collect();
    assert_eq!(
        groups,
        [
            "Work folders",
            "Work folders",
            "Recent repositories",
            "Recent repositories"
        ]
    );
    assert!(sv.hints.iter().any(|h| h.label == "browse"));
    let cmds = reduce(&mut ui, key("b"));
    assert_eq!(cmds, [SetupCmd::PickFolder]);
    reduce(&mut ui, SetupEvent::Picked(Some("~/clients/acme".into())));
    assert!(ui.answers.work_dirs.contains(&"~/clients/acme".to_string()));
    let sv = step_view(&ui).unwrap();
    let last = sv.checklist.last().unwrap();
    assert_eq!(
        (last.label.as_str(), last.group.as_str()),
        ("~/clients/acme", "Added by you")
    );
    assert!(last.on && last.cursor);
    // The same pick again: a notice, no duplicate.
    let cmds = reduce(&mut ui, SetupEvent::Picked(Some("~/clients/acme".into())));
    assert_eq!(cmds, [SetupCmd::Notice("Already in the list.".into())]);
    assert_eq!(
        ui.answers
            .work_dirs
            .iter()
            .filter(|d| *d == "~/clients/acme")
            .count(),
        1
    );
    // Cancel changes nothing; no picker says so.
    let before = ui.answers.clone();
    assert!(reduce(&mut ui, SetupEvent::Picked(None)).is_empty());
    assert_eq!(ui.answers, before);
    assert!(
        matches!(&reduce(&mut ui, SetupEvent::NoPicker)[..], [SetupCmd::Notice(m)] if m.contains("press a"))
    );
}

#[test]
fn folder_box_completes_with_tab_and_arrows() {
    let mut ui = ui_with(Detected::fixture_all_found());
    ui.open(Screen::Step(Step::Location));
    reduce(&mut ui, key("a"));
    let cmds = reduce(&mut ui, SetupEvent::Input("~/s".into()));
    assert!(cmds.contains(&SetupCmd::Complete { text: "~/s".into() }));
    // Completions for older text are ignored.
    reduce(
        &mut ui,
        SetupEvent::Completed {
            text: "~/".into(),
            items: vec!["~/x/".into()],
        },
    );
    assert!(ui.completions.is_empty());
    reduce(
        &mut ui,
        SetupEvent::Completed {
            text: "~/s".into(),
            items: vec!["~/scratch/".into(), "~/src/".into()],
        },
    );
    let iv = step_view(&ui).unwrap().input.unwrap();
    assert_eq!(iv.completions, ["~/scratch/", "~/src/"]);
    assert_eq!(iv.problem, None);
    assert_eq!(iv.completion, 0);
    assert!(hints(&ui).iter().any(|h| h.hint().label == "complete"));
    reduce(&mut ui, key("ArrowDown"));
    assert_eq!(ui.completion_cursor, 1);
    let cmds = reduce(&mut ui, key("Tab"));
    assert_eq!(ui.field.as_ref().unwrap().text, "~/src/");
    assert!(cmds.contains(&SetupCmd::Complete {
        text: "~/src/".into()
    }));
    // Checked OK: Enter adds it without the trailing slash.
    reduce(
        &mut ui,
        SetupEvent::Checked {
            field: Field::WorkDir,
            text: "~/src/".into(),
            check: FieldCheck::Ok,
        },
    );
    reduce(&mut ui, key("Enter"));
    assert!(ui.field.is_none());
    assert!(ui.answers.work_dirs.contains(&"~/src".to_string()));
}

#[test]
fn repos_step_loads_github_in_background_and_filters_before_the_cap() {
    let mut ui = ui_with(Detected::fixture_all_found());
    ui.open(Screen::Step(Step::Location));
    let cmds = reduce(&mut ui, key("Enter"));
    assert_eq!(ui.screen, Screen::Step(Step::Repos));
    assert!(cmds.contains(&SetupCmd::LoadGhRepos));
    let sv = step_view(&ui).unwrap();
    assert!(sv.notes.iter().any(|n| n == "Loading GitHub repositories…"));
    assert!(sv.checklist[0].detail.starts_with("local · "));
    let checked_before = ui.answers.repos.clone();
    let mut gh: Vec<String> = (0..60).map(|i| format!("acme/gh{i}")).collect();
    gh.push("acme/api".into());
    reduce(&mut ui, SetupEvent::GhRepos(Some(gh)));
    // Arrival moves neither checks nor cursor; GitHub rows are not preselected.
    assert_eq!(ui.answers.repos, checked_before);
    assert_eq!(ui.cursor, 0);
    let sv = step_view(&ui).unwrap();
    assert_eq!(sv.checklist.len(), 50);
    assert!(sv.notes.iter().any(|n| n.starts_with("Showing 50 of 63")));
    // acme/api shows once, as local.
    assert_eq!(
        sv.checklist
            .iter()
            .filter(|c| c.label == "acme/api")
            .count(),
        1
    );
    // Row 59 is reachable by filtering.
    reduce(&mut ui, SetupEvent::Input("gh59".into()));
    let sv = step_view(&ui).unwrap();
    assert_eq!(sv.checklist[0].label, "acme/gh59");
    assert_eq!(sv.checklist[0].detail, "GitHub");
    // Esc clears the filter first, then leaves.
    reduce(&mut ui, key("Escape"));
    assert!(ui.filter.is_empty());
    assert_eq!(ui.screen, Screen::Step(Step::Repos));
}

#[test]
fn repos_step_without_gh_says_how_to_sign_in() {
    let det = Detected {
        gh: Gh::NotLoggedIn,
        ..Detected::fixture_all_found()
    };
    let mut ui = ui_with(det);
    ui.open(Screen::Step(Step::Repos));
    let cmds = reduce(&mut ui, SetupEvent::Tick { now_ms: 10 });
    assert!(!cmds.contains(&SetupCmd::LoadGhRepos));
    let sv = step_view(&ui).unwrap();
    assert!(sv.notes.iter().any(|n| n.contains("gh auth login")));
    reduce(&mut ui, key("ArrowDown"));
    assert_eq!(ui.cursor, 1);
}

#[test]
fn picks_join_an_existing_profile_allow_list_only() {
    let cfg = load_str("[profiles.work]\nrepos = [\"acme/api\"]\n").unwrap();
    let det = Detected::fixture_all_found();
    let mut a = Answers::suggest(&det, &cfg);
    a.repos = vec!["acme/api".into(), "acme/web".into()];
    let e = a.edits();
    let list = e
        .sets
        .iter()
        .find(|(k, _)| k == "profiles.work.repos")
        .map(|(_, v)| v.to_string());
    assert_eq!(list.as_deref(), Some(r#"["acme/api", "acme/web"]"#));
    // No allow-list: none is created.
    let mut b = Answers::suggest(&det, &Config::default());
    b.repos = vec!["acme/web".into()];
    assert!(!b.edits().sets.iter().any(|(k, _)| k.ends_with(".repos")));
}

#[test]
fn written_repos_carry_their_local_checkout() {
    let mut ui = ui_with(Detected::fixture_all_found());
    ui.open(Screen::Review);
    let text = ui.render().unwrap();
    assert!(
        text.contains("slug = \"acme/api\"\npath = \"~/src/api\""),
        "{text}"
    );
    let cfg = load_str(&text).unwrap();
    assert_eq!(cfg.repos[0].path.as_deref(), Some("~/src/api"));
}
