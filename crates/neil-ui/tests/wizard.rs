mod common;
use common::*;
use neil_ui::{WizardProgress, WizardRun};

#[test]
fn spawn_wizard() {
    let c = cfg();
    let w = &c.wizard[0];
    let mut r = WizardRun::start(w);
    let s = r.current(w, &c).unwrap();
    assert_eq!((s.prompt.as_str(), s.kind.as_str()), ("repo", "choice"));
    assert_eq!(s.choices, vec!["acme/api"]);
    assert!(r.submit(w, &c, "nope").is_err());
    assert!(matches!(
        r.submit(w, &c, "acme/api"),
        Ok(WizardProgress::Next)
    ));
    let s = r.current(w, &c).unwrap();
    assert_eq!((s.prompt.as_str(), s.kind.as_str()), ("where", "choice"));
    assert_eq!(s.choices, ["cloud", "local"]);
    assert!(r.submit(w, &c, "mars").is_err());
    assert!(matches!(r.submit(w, &c, "cloud"), Ok(WizardProgress::Next)));
    assert_eq!(r.current(w, &c).unwrap().kind, "text");
    assert!(r.submit(w, &c, "  ").is_err());
    match r.submit(w, &c, "fix bug").unwrap() {
        WizardProgress::Done(q) => {
            assert_eq!(q.repo.unwrap().as_str(), "acme/api");
            assert_eq!(q.task, "fix bug");
            assert_eq!(q.location, Some(neil_core::Location::Cloud));
            assert_eq!(q.dir, None);
        }
        _ => panic!(),
    }
    assert!(r.current(w, &c).is_none());
}

#[test]
fn cloud_session_on_a_found_repo_starts_in_its_checkout() {
    let c = cfg();
    let w = &c.wizard[0];
    let mut r = WizardRun::start(w);
    r.checkouts
        .insert("acme/api".into(), std::path::PathBuf::from("/work/api"));
    for a in ["acme/api", "cloud"] {
        assert!(matches!(r.submit(w, &c, a), Ok(WizardProgress::Next)));
    }
    match r.submit(w, &c, "fix bug").unwrap() {
        WizardProgress::Done(q) => {
            assert_eq!(q.location, Some(neil_core::Location::Cloud));
            assert_eq!(q.dir.as_deref(), Some(std::path::Path::new("/work/api")));
        }
        _ => panic!(),
    }
}

#[test]
fn unique_fragment_selects_choice() {
    let c = common::cfg();
    let w = &c.wizard[0];
    let mut run = neil_ui::WizardRun::start(w);
    assert!(run.submit(w, &c, "nope").is_err());
    assert!(matches!(
        run.submit(w, &c, "api"),
        Ok(neil_ui::WizardProgress::Next)
    ));
    assert_eq!(run.answers["repo"], "acme/api");
}

#[test]
fn spawn_local_wizard_asks_for_a_dir_and_spawns_locally() {
    let c = cfg();
    let w = c.wizard.iter().find(|w| w.id == "spawn-local").unwrap();
    assert!(neil_ui::wizard::is_local(w) && !neil_ui::wizard::is_local(&c.wizard[0]));
    assert_eq!(
        neil_ui::wizard::palette_label(w),
        "Spawn local session (this machine)…"
    );
    assert_eq!(
        neil_ui::wizard::palette_label(&c.wizard[0]),
        "Spawn session…"
    );
    let mut r = WizardRun::start(w);
    for a in ["acme/api", "fix bug"] {
        assert!(matches!(r.submit(w, &c, a), Ok(WizardProgress::Next)));
    }
    assert_eq!(r.current(w, &c).unwrap().prompt, "dir");
    assert!(r.submit(w, &c, " ").is_err(), "a directory is required");
    match r.submit(w, &c, "/work/api").unwrap() {
        WizardProgress::Done(q) => {
            assert_eq!(q.location, Some(neil_core::Location::Local));
            assert_eq!(q.dir.as_deref(), Some(std::path::Path::new("/work/api")));
        }
        _ => panic!(),
    }
}

#[test]
fn agent_step_offers_profile_default_first_and_sets_the_request() {
    let c = neil_core::config::load_str(
        "[global]\ndefault_profile = \"oc\"\n[profiles.oc]\ndefault_agent = \"opencode\"\ndefault_location = \"local\"\n[profiles.cc]\n\
         [[wizard]]\nid = \"spawn\"\nkey = \"ctrl+k\"\nrun = \"spawn\"\n\
         steps = [{ ask = \"agent\", kind = \"choice\", from = \"agents\" }, { ask = \"task\", kind = \"text\" }]\n",
    )
    .unwrap();
    let w = &c.wizard[0];
    let mut r = WizardRun::start(w);
    r.profile = Some("cc".into());
    assert_eq!(r.current(w, &c).unwrap().choices, ["claude", "opencode"]);
    r.profile = Some("oc".into());
    assert_eq!(r.current(w, &c).unwrap().choices, ["opencode", "claude"]);
    assert!(r.submit(w, &c, "codex").is_err());
    assert!(matches!(r.submit(w, &c, "open"), Ok(WizardProgress::Next)));
    match r.submit(w, &c, "fix bug").unwrap() {
        WizardProgress::Done(q) => assert_eq!(q.agent, Some(neil_core::Agent::Opencode)),
        _ => panic!("not done"),
    }
    // The built-in "New session" wizard asks for the agent.
    let b = neil_core::config::builtin_spawn_wizard(&c);
    assert!(b.steps.iter().any(|s| s.from.as_deref() == Some("agents")));
}
