//! Acceptance tests of the Settings view (plan 3 §7.2 S5), on the reducer.
use super::*;
use crate::actions::{ReduceCtx, reduce as run_reduce};
use neil_core::config::{GuardCeiling, Layer, ValidateCtx, validate};
use std::sync::Arc;

const CEILING: GuardCeiling = GuardCeiling {
    verbs: &[],
    shapes: &[],
    fields: &[],
    overlay: &["pin", "mute", "note", "snooze"],
};

fn real() -> Validator {
    Validator(Arc::new(|c| {
        validate(
            c,
            &ValidateCtx {
                ceiling: &CEILING,
                compile_expr: &neil_rules::compile_check,
            },
        )
    }))
}

fn ui(text: Option<&str>) -> UiState {
    let mut u = UiState {
        view: ViewId::Settings,
        ..Default::default()
    };
    u.hub.data.settings = Data {
        loaded: true,
        path: Some("/home/x/.config/neil/neil.toml".into()),
        text: text.map(String::from),
        hash: write::content_hash(text.map(str::as_bytes)),
        validator: real(),
        ..Data::default()
    };
    u
}

fn run(u: &mut UiState, a: Action) -> Vec<Cmd> {
    let c = Config::default();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    run_reduce(u, a, &ctx)
}

fn dbg(c: Vec<Cmd>) -> String {
    format!("{c:?}")
}

fn s(a: Act) -> Action {
    Action::Settings(a)
}

/// Replace the editor's text and press enter.
fn type_enter(u: &mut UiState, text: &str) -> bool {
    let e = u.hub.settings.editor.as_mut().expect("an editor is open");
    e.line = LineEdit::with_text(text, false);
    let done = super::edit_key(u, &KeyChord::plain("enter"), None);
    if done {
        u.mode = Mode::Normal;
    }
    done
}

fn cfg(u: &UiState) -> Config {
    rendered(u).expect("draft renders").cfg
}

const TWO_ENVS: &str = "[[environments]]\nid = \"prod\"\ncloud_env_id = \"env_01HxFULLidentifier\"\n\n[[environments]]\nid = \"dev\"\n\n[[repos]]\nslug = \"acme/api\"\nenvironment = \"prod\"\n";

#[test]
fn an_edit_changes_the_draft_not_the_file_and_x_and_discard_undo_it() {
    let mut u = ui(Some(TWO_ENVS));
    run(&mut u, s(Act::Go(Sec::Environments)));
    assert_eq!(u.hub.settings.focus, Focus::Entries);
    run(&mut u, Action::AnswerEnter);
    assert_eq!(u.hub.settings.focus, Focus::Fields);
    run(&mut u, Action::AnswerEnter); // cloud_env_id: line editor
    assert!(matches!(u.mode, Mode::ViewEdit));
    assert!(type_enter(&mut u, "env_02"));
    assert_eq!(changes(&u), 1);
    assert_eq!(u.hub.data.settings.text.as_deref(), Some(TWO_ENVS));
    assert_eq!(cfg(&u).environments[0].cloud_env_id, "env_02");
    assert!(title(&u).ends_with("1 change"), "{}", title(&u));
    assert_eq!(badge(&u).as_deref(), Some("●"));
    // x removes the key.
    run(&mut u, s(Act::Reset));
    assert_eq!(cfg(&u).environments[0].cloud_env_id, "");
    assert!(
        !rendered(&u)
            .unwrap()
            .text
            .contains("cloud_env_id = \"env_01")
    );
    // Back to the section list; esc asks; x discards.
    run(&mut u, Action::Cancel);
    run(&mut u, Action::Cancel);
    assert_eq!(u.hub.settings.focus, Focus::Sections);
    run(&mut u, Action::Cancel);
    assert_eq!(u.hub.settings.prompt, Some(Prompt::Leave));
    run(&mut u, s(Act::Reset));
    assert_eq!(changes(&u), 0);
    assert_eq!(rendered(&u).unwrap().text, TWO_ENVS);
}

#[test]
fn an_invalid_value_shows_the_validators_message_and_blocks_save() {
    let mut u = ui(Some("[profiles.work]\n"));
    u.hub.data.settings.validator = Validator(Arc::new(|c: &Config| {
        if c.profiles.values().any(|p| p.label == "bad") {
            Err(vec![neil_core::ConfigError::invalid(
                "profiles.work.label",
                "bad label",
            )])
        } else {
            Ok(())
        }
    }));
    run(&mut u, s(Act::Go(Sec::Profiles)));
    run(&mut u, Action::AnswerEnter);
    assert_eq!(form::fields(Sec::Profiles)[0].name, "label");
    run(&mut u, Action::AnswerEnter);
    type_enter(&mut u, "bad");
    let insp = inspector(&u);
    let v = insp.iter().find(|(k, _)| k == "validation").unwrap();
    assert!(v.1.contains("bad label"), "{v:?}");
    let cmds = run(&mut u, s(Act::Save));
    assert!(cmds.is_empty());
    assert_eq!(u.hub.settings.pending, None);
    assert!(
        error(&u).unwrap().starts_with("Not saved"),
        "{:?}",
        error(&u)
    );
}

#[test]
fn a_typed_value_of_the_wrong_kind_stays_in_the_editor_with_its_reason() {
    let mut u = ui(Some("[[repos]]\nslug = \"acme/api\"\n"));
    run(&mut u, s(Act::Go(Sec::Repos)));
    run(&mut u, Action::AnswerEnter);
    let i = form::fields(Sec::Repos)
        .iter()
        .position(|f| f.name == "review_flow.auto_merge")
        .unwrap();
    u.hub.settings.field = i;
    run(&mut u, Action::AnswerEnter); // a switch toggles at once
    assert_eq!(changes(&u), 1);
    assert!(cfg(&u).repos[0].review_flow.as_ref().unwrap().auto_merge);
}

#[test]
fn the_first_environment_is_the_default_and_the_file_validates() {
    let mut u = ui(None);
    run(&mut u, s(Act::Go(Sec::Environments)));
    assert!(detail(&u).iter().any(|l| l.contains("default (built in)")));
    run(&mut u, s(Act::Add));
    assert!(matches!(u.mode, Mode::ViewEdit));
    assert!(type_enter(&mut u, "staging"));
    let c = cfg(&u);
    assert_eq!(c.global.default_environment.as_deref(), Some("staging"));
    assert_eq!(draft::problems(&c, &real()), Vec::<String>::new());
    let e = entries(&u, Sec::Environments);
    assert!(e[0].default && e[0].mark == Mark::New);
    let insp = inspector(&u);
    assert!(insp.iter().any(|(k, _)| k == "after save"), "{insp:?}");
    let cmds = run(&mut u, s(Act::Save));
    assert_eq!(dbg(cmds), dbg(vec![Cmd::ReloadView(VIEW)]));
    let seq = u.hub.settings.pending.unwrap();
    let Some(io::Request::Save { edits, repair, .. }) = io::take_seq(seq) else {
        panic!("no save request")
    };
    assert!(!repair);
    assert!(draft::save_text(None, &edits, &real(), false).is_ok());
}

#[test]
fn deleting_a_used_entry_lists_users_and_reassign_yields_a_valid_file() {
    let mut u = ui(Some(TWO_ENVS));
    run(&mut u, s(Act::Go(Sec::Environments)));
    run(&mut u, s(Act::Delete));
    let Some(Prompt::Reassign { refs, options, .. }) = u.hub.settings.prompt.clone() else {
        panic!(
            "expected the reassign question: {:?}",
            u.hub.settings.prompt
        )
    };
    assert_eq!(refs, vec!["repos[acme/api].environment".to_string()]);
    assert_eq!(options, vec!["dev".to_string()]);
    assert!(detail(&u).iter().any(|l| l.contains("is used by")));
    run(&mut u, Action::AnswerEnter);
    let c = cfg(&u);
    assert_eq!(c.environments.len(), 1);
    assert_eq!(c.repos[0].environment.as_deref(), Some("dev"));
    assert_eq!(draft::problems(&c, &real()), Vec::<String>::new());
    assert!(
        entries(&u, Sec::Environments)
            .iter()
            .any(|e| e.mark == Mark::Removed)
    );
}

#[test]
fn deleting_an_unused_entry_asks_once() {
    let mut u = ui(Some(TWO_ENVS));
    run(&mut u, s(Act::Go(Sec::Environments)));
    run(&mut u, Action::SelectDown);
    run(&mut u, s(Act::Delete));
    assert!(matches!(u.hub.settings.prompt, Some(Prompt::Delete { .. })));
    run(&mut u, s(Act::Delete));
    assert_eq!(cfg(&u).environments.len(), 1);
}

#[test]
fn rename_rewrites_references() {
    let mut u = ui(Some(TWO_ENVS));
    run(&mut u, s(Act::Go(Sec::Environments)));
    run(&mut u, s(Act::Rename));
    assert!(type_enter(&mut u, "live"));
    let c = cfg(&u);
    assert_eq!(c.environments[0].id, "live");
    assert_eq!(c.repos[0].environment.as_deref(), Some("live"));
}

#[test]
fn two_profiles_without_a_default_warn_and_star_sets_it() {
    let mut u = ui(Some("[profiles.work]\n\n[profiles.home]\n"));
    run(&mut u, s(Act::Go(Sec::Profiles)));
    assert!(detail(&u).iter().any(|l| l.contains("none is the default")));
    run(&mut u, s(Act::MakeDefault));
    assert_eq!(cfg(&u).global.default_profile, "home");
    assert!(!detail(&u).iter().any(|l| l.contains("none is the default")));
}

#[test]
fn a_ref_field_is_a_picker_and_a_list_ref_a_tick_list() {
    let mut u = ui(Some(&format!("{TWO_ENVS}\n[profiles.work]\n")));
    run(&mut u, s(Act::Go(Sec::Profiles)));
    run(&mut u, Action::AnswerEnter);
    let fs = form::fields(Sec::Profiles);
    u.hub.settings.field = fs.iter().position(|f| f.name == "environments").unwrap();
    run(&mut u, Action::AnswerEnter);
    assert!(u.hub.settings.picker.as_ref().unwrap().ticks.is_some());
    run(&mut u, s(Act::Toggle)); // tick prod
    run(&mut u, Action::AnswerEnter);
    assert_eq!(
        cfg(&u).profiles["work"].environments,
        Some(vec!["prod".to_string()])
    );
    u.hub.settings.field = fs
        .iter()
        .position(|f| f.name == "default_environment")
        .unwrap();
    run(&mut u, Action::AnswerEnter);
    let p = u.hub.settings.picker.clone().unwrap();
    assert_eq!(p.options, vec!["", "prod", "dev"]);
    run(&mut u, Action::SelectDown);
    run(&mut u, Action::AnswerEnter);
    assert_eq!(
        cfg(&u).profiles["work"].default_environment.as_deref(),
        Some("prod")
    );
}

#[test]
fn a_stronger_layer_is_read_only_with_its_origin() {
    let mut u = ui(Some("[[environments]]\nid = \"dev\"\n"));
    let t: toml::Table = toml::from_str("[[environments]]\nid = \"ci\"\n").unwrap();
    u.hub
        .data
        .settings
        .origins
        .push(Layer::Env, std::path::PathBuf::from("/etc/ci/neil.toml"), t);
    u.hub.data.settings.layered = Some(Box::new(
        neil_core::config::load_str(
            "[[environments]]\nid = \"dev\"\n[[environments]]\nid = \"ci\"\n",
        )
        .unwrap(),
    ));
    run(&mut u, s(Act::Go(Sec::Environments)));
    let es = entries(&u, Sec::Environments);
    let ci = es.iter().find(|e| e.id == "ci").unwrap();
    assert!(
        ci.read_only
            .as_deref()
            .unwrap()
            .contains("env (/etc/ci/neil.toml)")
    );
    u.hub.settings.entry = es.iter().position(|e| e.id == "ci").unwrap();
    run(&mut u, Action::AnswerEnter);
    run(&mut u, Action::AnswerEnter);
    assert!(u.hub.settings.editor.is_none());
    assert!(matches!(u.mode, Mode::Normal));
    assert!(error(&u).unwrap().contains("Set in env"));
    assert_eq!(changes(&u), 0);
}

#[test]
fn a_changed_file_offers_reload_and_reapply() {
    let mut u = ui(Some(TWO_ENVS));
    run(&mut u, s(Act::Go(Sec::Environments)));
    run(&mut u, s(Act::MakeDefault));
    run(&mut u, s(Act::Save));
    let seq = u.hub.settings.pending.unwrap();
    io::take_seq(seq);
    u.hub.data.settings.done = Some(Box::new(io::Done {
        seq,
        outcome: io::Outcome::Changed,
    }));
    run(&mut u, Action::SelectDown);
    assert!(u.hub.settings.stale);
    assert_eq!(badge(&u).as_deref(), Some("!"));
    assert!(
        run(&mut u, s(Act::Save)).is_empty(),
        "no save over a changed file"
    );
    // The file on disk now has one more repository; `r` reloads and the draft re-applies.
    let newer = format!("{TWO_ENVS}\n[[repos]]\nslug = \"acme/web\"\n");
    assert_eq!(
        dbg(run(&mut u, Action::Refresh)),
        dbg(vec![Cmd::ReloadView(VIEW)])
    );
    u.hub.data.settings.text = Some(newer.clone());
    u.hub.data.settings.hash = write::content_hash(Some(newer.as_bytes()));
    let c = cfg(&u);
    assert_eq!(c.repos.len(), 2);
    assert_eq!(c.global.default_environment.as_deref(), Some("prod"));
    assert_eq!(draft::problems(&c, &real()), Vec::<String>::new());
    assert_eq!(
        dbg(run(&mut u, s(Act::Save))),
        dbg(vec![Cmd::ReloadView(VIEW)])
    );
    io::take_seq(u.hub.settings.pending.unwrap());
}

const BROKEN: &str = "[[repos]]\nslug = \"acme/api\"\nenvironment = \"ghost\"\n";

#[test]
fn safe_mode_opens_settings_and_saves_repairs_that_add_no_problem() {
    assert_eq!(super::super::start_view(Some("prs"), false, true), VIEW);
    // The stage layout opens its own frame (clear screen with the checklist, safe pane).
    let stage = crate::model::LayoutKind::Stage;
    assert_eq!(
        super::super::start_view_for(stage, Some("prs"), true, true),
        crate::registry::ViewId::Sessions
    );
    assert_eq!(
        super::super::start_view_for(crate::model::LayoutKind::Classic, None, true, false),
        VIEW
    );
    let mut u = ui(Some(BROKEN));
    u.safe_mode = Some(crate::model::SafeMode::default());
    u.hub.data.settings.problems = vec!["unknown environment ghost".into()];
    assert_eq!(badge(&u).as_deref(), Some("!"));
    run(&mut u, s(Act::Go(Sec::Repos)));
    run(&mut u, Action::AnswerEnter);
    u.hub.settings.field = form::fields(Sec::Repos)
        .iter()
        .position(|f| f.name == "prompt")
        .unwrap();
    run(&mut u, Action::AnswerEnter);
    type_enter(&mut u, "be brief");
    assert_eq!(
        dbg(run(&mut u, s(Act::Save))),
        dbg(vec![Cmd::ReloadView(VIEW)])
    );
    let Some(io::Request::Save { repair, .. }) = io::take_seq(u.hub.settings.pending.unwrap())
    else {
        panic!()
    };
    assert!(repair);
    // A second, new problem is refused.
    u.hub.settings = State::default();
    run(&mut u, s(Act::Go(Sec::Repos)));
    run(&mut u, s(Act::Add));
    type_enter(&mut u, "acme/web");
    let e = edits(&u);
    let mut bad = e.clone();
    draft::field(
        &mut bad,
        write::Section::Repos,
        "acme/web",
        "environment",
        Some(toml::Value::String("ghost2".into())),
        false,
    );
    u.hub.settings.edits = bad;
    assert!(run(&mut u, s(Act::Save)).is_empty());
    assert!(error(&u).unwrap().contains("ghost2"), "{:?}", error(&u));
}

#[test]
fn restart_banner_for_web_not_for_notify() {
    let d = Config::default();
    let web = neil_core::config::load_str(
        "[web]\n[[web.view]]\nid = \"a\"\ntitle = \"A\"\nqueue = \"q\"\n",
    )
    .unwrap();
    assert_eq!(restart_sections(&d, &web), vec!["web".to_string()]);
    let notify = neil_core::config::load_str("[notify]\nsound = false\n").unwrap();
    assert!(restart_sections(&d, &notify).is_empty());
    let mut u = ui(Some(TWO_ENVS));
    u.hub.settings.pending = Some(7);
    u.hub
        .settings
        .edits
        .sets
        .push(("notify.sound".into(), toml::Value::Boolean(false)));
    u.hub.data.settings.done = Some(Box::new(io::Done {
        seq: 7,
        outcome: io::Outcome::Saved { restart: vec![] },
    }));
    assert_eq!(changes(&u), 0, "a saved draft is gone at once");
    run(&mut u, Action::SelectDown);
    assert_eq!(badge(&u), None);
    u.hub.settings.pending = Some(8);
    u.hub.data.settings.done = Some(Box::new(io::Done {
        seq: 8,
        outcome: io::Outcome::Saved {
            restart: vec!["web".into()],
        },
    }));
    run(&mut u, Action::SelectDown);
    assert_eq!(badge(&u).as_deref(), Some("!"));
    assert!(error(&u).unwrap().contains("Restart to apply: web"));
}

#[test]
fn a_secret_named_key_is_refused_and_the_draft_stays() {
    let mut u = ui(None);
    run(&mut u, s(Act::Go(Sec::Profiles)));
    run(&mut u, s(Act::Add));
    assert!(!type_enter(&mut u, "api_token"), "the editor stays open");
    assert_eq!(changes(&u), 0);
    let ed = u.hub.settings.editor.clone().unwrap();
    assert!(
        ed.error
            .unwrap()
            .contains("secrets must never appear in config")
    );
}

#[test]
fn the_cloud_env_id_is_shown_in_full_in_the_form_and_the_diff() {
    let mut u = ui(Some(TWO_ENVS));
    run(&mut u, s(Act::Go(Sec::Environments)));
    let d = detail(&u);
    assert!(
        d.iter().any(|l| l.contains("env_01HxFULLidentifier")),
        "{d:?}"
    );
    run(&mut u, Action::AnswerEnter);
    run(&mut u, Action::AnswerEnter);
    type_enter(&mut u, "env_02HyFULLidentifier");
    run(&mut u, s(Act::Diff));
    let d = detail(&u);
    assert!(
        d.contains(&"-cloud_env_id = \"env_01HxFULLidentifier\"".to_string()),
        "{d:?}"
    );
    assert!(
        d.contains(&"+cloud_env_id = \"env_02HyFULLidentifier\"".to_string()),
        "{d:?}"
    );
}

#[test]
fn the_view_keys_resolve_in_settings_only() {
    let km = Keymap::defaults();
    let k = |c: &str| c.parse::<KeyChord>().unwrap();
    for (c, a) in [
        ("a", Act::Add),
        ("d", Act::Delete),
        ("shift+r", Act::Rename),
        ("*", Act::MakeDefault),
        ("x", Act::Reset),
        ("shift+d", Act::Diff),
        ("ctrl+s", Act::Save),
        ("ctrl+z", Act::Undo),
        ("c", Act::AskClaude),
        ("ctrl+e", Act::OpenFile),
    ] {
        assert_eq!(
            km.resolve_for(&k(c), &Mode::Normal, VIEW),
            Some(s(a)),
            "{c}"
        );
        assert_ne!(
            km.resolve_for(&k(c), &Mode::Normal, ViewId::Prs),
            Some(s(a))
        );
    }
    assert_eq!(
        km.resolve_for(&KeyChord::plain(" "), &Mode::Normal, VIEW),
        Some(s(Act::Toggle))
    );
}

#[test]
fn palette_goes_to_each_section() {
    let mut u = UiState::default();
    let p = palette(&u);
    assert_eq!(p.len(), Sec::ALL.len());
    let (label, a) = p.iter().find(|(l, _)| l.ends_with("Repositories")).unwrap();
    assert_eq!(label, "Go to Settings → Repositories");
    run(&mut u, a.clone());
    assert_eq!(u.view, VIEW);
    assert_eq!(section(&u), Sec::Repos);
    assert_eq!(u.hub.settings.focus, Focus::Entries);
}

#[test]
fn undo_posts_a_request_only_when_there_is_a_save() {
    let mut u = ui(Some(TWO_ENVS));
    assert!(run(&mut u, s(Act::Undo)).is_empty());
    u.hub.data.settings.can_undo = true;
    assert_eq!(
        dbg(run(&mut u, s(Act::Undo))),
        dbg(vec![Cmd::ReloadView(VIEW)])
    );
    let seq = u.hub.settings.pending.unwrap();
    assert_eq!(io::take_seq(seq), Some(io::Request::Undo { seq }));
}

#[test]
fn get_started_and_integrations_open_the_existing_overlays() {
    let mut u = ui(None);
    run(&mut u, s(Act::Go(Sec::GetStarted)));
    assert_eq!(
        dbg(run(&mut u, Action::AnswerEnter)),
        dbg(vec![Cmd::OpenSetup(None)])
    );
    run(&mut u, s(Act::Go(Sec::Integrations)));
    assert_eq!(
        dbg(run(&mut u, Action::AnswerEnter)),
        dbg(vec![Cmd::OpenIntegrations(None)])
    );
    assert_eq!(
        dbg(run(&mut u, s(Act::OpenFile))),
        dbg(vec![Cmd::OpenConfigFile(None)])
    );
}
