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

fn fake_bin(dir: &std::path::Path) -> String {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join("opencode");
    std::fs::write(&p, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p.display().to_string()
}

fn agent_cfg(bin: &str) -> neil_core::config::Config {
    // The other agents point at a missing program: no dependence on the dev's `PATH`.
    let gone: String = ["codex", "gemini", "aider"]
        .iter()
        .map(|n| format!("[[agent]]\nname = \"{n}\"\nbin = \"/nonexistent/neil-test-agent\"\n"))
        .collect();
    neil_core::config::load_str(&format!(
        "[global]\ndefault_profile = \"oc\"\nopencode_bin = {bin:?}\n[profiles.oc]\ndefault_agent = \"opencode\"\ndefault_location = \"local\"\n[profiles.cc]\n\
         [[wizard]]\nid = \"spawn\"\nkey = \"ctrl+k\"\nrun = \"spawn\"\n\
         steps = [{{ ask = \"agent\", kind = \"choice\", from = \"agents\" }}, {{ ask = \"task\", kind = \"text\" }}]\n{gone}"
    ))
    .unwrap()
}

#[test]
fn agent_step_offers_profile_default_first_and_sets_the_request() {
    let t = tempfile::tempdir().unwrap();
    let c = agent_cfg(&fake_bin(t.path()));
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

#[test]
fn agent_step_is_hidden_without_opencode_and_uses_claude() {
    let t = tempfile::tempdir().unwrap();
    let c = agent_cfg(&t.path().join("missing").display().to_string());
    let mut c = c;
    c.wizard[0].steps.insert(
        0,
        neil_core::config::WizardStep {
            ask: "title".into(),
            kind: "text".into(),
            from: None,
        },
    );
    let w = &c.wizard[0];
    let mut r = WizardRun::start(w);
    r.profile = Some("oc".into());
    assert!(matches!(r.submit(w, &c, "t"), Ok(WizardProgress::Next)));
    // agent step skipped: now at the task step
    assert_eq!(r.current(w, &c).unwrap().prompt, "task");
    assert_eq!(r.back(w).as_deref(), Some("t"));
    assert_eq!(r.step, 0);
    r.submit(w, &c, "t").unwrap();
    match r.submit(w, &c, "fix").unwrap() {
        WizardProgress::Done(q) => assert_eq!(q.agent, Some(neil_core::Agent::Claude)),
        _ => panic!("not done"),
    }
}

#[test]
fn agent_step_is_hidden_for_cloud_sessions() {
    let t = tempfile::tempdir().unwrap();
    let mut c = agent_cfg(&fake_bin(t.path()));
    c.wizard[0].steps.insert(
        0,
        neil_core::config::WizardStep {
            ask: "where".into(),
            kind: "choice".into(),
            from: Some("locations".into()),
        },
    );
    let w = &c.wizard[0];
    let mut r = WizardRun::start(w);
    r.profile = Some("cc".into());
    r.submit(w, &c, "cloud").unwrap();
    assert_eq!(r.current(w, &c).unwrap().prompt, "task");
}
