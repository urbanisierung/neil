//! The new-session form (a centered dialog over the wizard engine): every field at once,
//! optional directory with recent + browse, multi-line prompt, start with defaults.
mod common;
use neil_core::config::{Config, load_outcome};
use neil_ui::{
    wizard::{self, RowState, browse},
    *,
};

fn guard(_: &neil_core::SessionId) -> Option<neil_runner::PtyGuard> {
    None
}

/// No agent program of the machine is used: the test must not depend on the dev's `PATH`.
fn cfg() -> Config {
    let mut c = load_outcome(&[]).unwrap().cfg;
    for n in ["codex", "gemini", "aider"] {
        c.agent.push(neil_core::config::schema::AgentEntry {
            name: n.into(),
            bin: Some("/nonexistent/neil-test-agent".into()),
            ..Default::default()
        });
    }
    c
}

fn ctx(c: &Config) -> ReduceCtx<'_> {
    ReduceCtx {
        cfg: c,
        guard: &guard,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 1000,
    }
}

fn open(c: &Config) -> UiState {
    let mut st = UiState::default();
    reduce(&mut st, Action::OpenWizard("spawn".into()), &ctx(c));
    assert!(matches!(st.mode, Mode::Wizard));
    st
}

fn typed(st: &mut UiState, t: &str) {
    st.input = t.into();
    st.choice = 0;
}

fn spawned(cmds: &[Cmd]) -> Option<neil_orchestrator::SpawnRequest> {
    cmds.iter().find_map(|c| match c {
        Cmd::Spawn(r) => Some(r.clone()),
        _ => None,
    })
}

#[test]
fn the_form_lists_every_field_with_the_open_one_active() {
    let c = cfg();
    let st = open(&c);
    let f = wizard::form_view(&st, &c).unwrap();
    let labels: Vec<_> = f.rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(
        labels,
        ["Repository", "Where", "Agent", "Directory", "Prompt"]
    );
    assert_eq!(f.rows[0].state, RowState::Active);
    assert!(f.rows[1..].iter().all(|r| r.state == RowState::Todo));
    // upcoming choice fields show the default they would take
    assert!(!f.rows[1].value.is_empty());
    assert_eq!(f.title, "New session");
    // outside the form there is none, and no bottom prompt carries it
    assert!(view::prompt_view(&st, &c).is_none());
    let mut st = st;
    st.mode = Mode::Normal;
    assert!(wizard::form_view(&st, &c).is_none());
}

#[test]
fn browse_lists_folders_by_prefix_and_keeps_the_typed_spelling() {
    let d = tempfile::tempdir().unwrap();
    for n in ["alpha", "Beta", "alps", ".hidden"] {
        std::fs::create_dir(d.path().join(n)).unwrap();
    }
    std::fs::write(d.path().join("file"), "x").unwrap();
    let base = format!("{}/", d.path().display());
    assert_eq!(
        browse(&base),
        [
            format!("{base}alpha"),
            format!("{base}alps"),
            format!("{base}Beta")
        ]
    );
    assert_eq!(browse(&format!("{base}al")).len(), 2);
    assert_eq!(browse(&format!("{base}.")), [format!("{base}.hidden")]);
    assert!(browse("/nonexistent-neil-dir/").is_empty());
    assert!(browse("").is_empty());
}

#[test]
fn the_directory_is_optional_and_a_cloud_session_never_asks_for_it() {
    let c = cfg();
    let d = tempfile::tempdir().unwrap();
    // local, directory left empty: no dir in the request
    let mut st = open(&c);
    for (input, _) in [("acme/api", 0), ("local", 0)] {
        typed(&mut st, input);
        reduce(&mut st, Action::Submit, &ctx(&c));
    }
    // agent is hidden when only claude can run; the directory is the open field
    let run = st.wizard.as_ref().unwrap();
    assert_eq!(run.current(&c.wizard[0], &c).unwrap().prompt, "dir");
    typed(&mut st, "");
    reduce(&mut st, Action::Submit, &ctx(&c));
    typed(&mut st, "fix the bug");
    let r = spawned(&reduce(&mut st, Action::Submit, &ctx(&c))).unwrap();
    assert_eq!(r.dir, None);
    assert_eq!(r.location, Some(neil_core::Location::Local));
    // local with a typed folder
    let mut st = open(&c);
    for input in ["acme/api", "local"] {
        typed(&mut st, input);
        reduce(&mut st, Action::Submit, &ctx(&c));
    }
    typed(&mut st, &d.path().display().to_string());
    reduce(&mut st, Action::Submit, &ctx(&c));
    typed(&mut st, "go");
    let r = spawned(&reduce(&mut st, Action::Submit, &ctx(&c))).unwrap();
    assert_eq!(r.dir.as_deref(), Some(d.path()));
    // cloud: the directory step is answered without asking
    let mut st = open(&c);
    for input in ["acme/api", "cloud"] {
        typed(&mut st, input);
        reduce(&mut st, Action::Submit, &ctx(&c));
    }
    let run = st.wizard.as_ref().unwrap();
    assert_eq!(run.current(&c.wizard[0], &c).unwrap().prompt, "task");
    let f = wizard::form_view(&st, &c).unwrap();
    assert_eq!(f.rows[3].state, RowState::Auto);
}

#[test]
fn a_path_that_is_not_a_folder_is_refused_inline_and_the_form_stays_open() {
    let c = cfg();
    let mut st = open(&c);
    for input in ["acme/api", "local"] {
        typed(&mut st, input);
        reduce(&mut st, Action::Submit, &ctx(&c));
    }
    typed(&mut st, "/nonexistent-neil-dir/x");
    let f = wizard::form_view(&st, &c).unwrap();
    assert_eq!(
        f.problem.as_deref(),
        Some("'/nonexistent-neil-dir/x' is not a folder")
    );
    reduce(&mut st, Action::Submit, &ctx(&c));
    assert!(matches!(st.mode, Mode::Wizard));
    assert_eq!(st.input, "/nonexistent-neil-dir/x");
    assert_eq!(st.wizard.as_ref().unwrap().step, 3);
}

#[test]
fn right_arrow_opens_the_highlighted_folder() {
    let c = cfg();
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("proj/src")).unwrap();
    let mut st = open(&c);
    for input in ["acme/api", "local"] {
        typed(&mut st, input);
        reduce(&mut st, Action::Submit, &ctx(&c));
    }
    typed(&mut st, &format!("{}/pr", d.path().display()));
    reduce(&mut st, Action::WizardDescend, &ctx(&c));
    assert_eq!(st.input, format!("{}/proj/", d.path().display()));
    // a click on a row takes it; Enter on the typed path keeps it
    let f = wizard::form_view(&st, &c).unwrap();
    assert_eq!(
        f.active.choices,
        [format!("{}/proj/src", d.path().display())]
    );
}

#[test]
fn the_prompt_takes_line_breaks_and_only_the_prompt() {
    let c = cfg();
    let km = Keymap::defaults();
    let shift_enter: KeyChord = "shift+enter".parse().unwrap();
    assert_eq!(
        km.resolve(&shift_enter, &Mode::Wizard),
        Some(Action::WizardNewline)
    );
    assert_eq!(
        km.resolve(&"enter".parse().unwrap(), &Mode::Wizard),
        Some(Action::Submit)
    );
    assert_eq!(
        km.resolve(&"ctrl+enter".parse().unwrap(), &Mode::Wizard),
        Some(Action::WizardStart)
    );
    assert_eq!(km.resolve(&shift_enter, &Mode::Normal), None);
    let mut st = open(&c);
    // the repository field is single-line: no break
    typed(&mut st, "acme/api");
    reduce(&mut st, Action::WizardNewline, &ctx(&c));
    assert_eq!(st.input, "acme/api");
    for input in ["acme/api", "cloud"] {
        typed(&mut st, input);
        reduce(&mut st, Action::Submit, &ctx(&c));
    }
    typed(&mut st, "first");
    reduce(&mut st, Action::WizardNewline, &ctx(&c));
    st.input.insert_text("second");
    assert_eq!(st.input, "first\nsecond");
    assert!(wizard::form_view(&st, &c).unwrap().multiline);
    let r = spawned(&reduce(&mut st, Action::Submit, &ctx(&c))).unwrap();
    assert_eq!(r.task, "first\nsecond");
}

#[test]
fn ctrl_enter_starts_with_defaults_and_stops_where_typing_is_needed() {
    let c = cfg();
    let mut st = open(&c);
    // nothing typed for the repository: it says so and stays open
    let cmds = reduce(&mut st, Action::WizardStart, &ctx(&c));
    assert!(cmds.is_empty());
    assert!(matches!(st.mode, Mode::Wizard));
    // repository chosen: where / agent / directory take their defaults, the prompt stops it
    typed(&mut st, "acme/api");
    let cmds = reduce(&mut st, Action::WizardStart, &ctx(&c));
    assert!(cmds.is_empty());
    assert_eq!(wizard::form_view(&st, &c).unwrap().at, 4);
    assert!(st.toast.is_some());
    // with the prompt typed it starts
    typed(&mut st, "do it");
    let r = spawned(&reduce(&mut st, Action::WizardStart, &ctx(&c))).unwrap();
    assert_eq!(r.task, "do it");
    assert!(matches!(st.mode, Mode::Normal));
}

#[test]
fn esc_closes_the_form_and_nothing_is_started() {
    let c = cfg();
    let mut st = open(&c);
    typed(&mut st, "acme/api");
    let cmds = reduce(&mut st, Action::Cancel, &ctx(&c));
    assert!(cmds.is_empty() && matches!(st.mode, Mode::Normal));
    assert!(st.wizard.is_none());
}

#[test]
fn a_spawned_directory_is_offered_first_next_time() {
    let c = cfg();
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().display().to_string();
    let mut st = open(&c);
    for input in ["acme/api", "local"] {
        typed(&mut st, input);
        reduce(&mut st, Action::Submit, &ctx(&c));
    }
    typed(&mut st, &dir);
    reduce(&mut st, Action::Submit, &ctx(&c));
    typed(&mut st, "go");
    reduce(&mut st, Action::Submit, &ctx(&c));
    let mut st2 = UiState {
        recent_dirs: st.recent_dirs.clone(),
        ..UiState::default()
    };
    reduce(&mut st2, Action::OpenWizard("spawn".into()), &ctx(&c));
    assert_eq!(st2.wizard.as_ref().unwrap().recent_dirs.first(), Some(&dir));
}
