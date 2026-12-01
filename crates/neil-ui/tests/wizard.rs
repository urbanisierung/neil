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
    assert!(r.submit(w, &c, "nope/x").is_err());
    assert!(matches!(
        r.submit(w, &c, "acme/api"),
        Ok(WizardProgress::Next)
    ));
    assert_eq!(r.current(w, &c).unwrap().kind, "text");
    assert!(r.submit(w, &c, "  ").is_err());
    match r.submit(w, &c, "fix bug").unwrap() {
        WizardProgress::Done(q) => {
            assert_eq!(q.repo.unwrap().as_str(), "acme/api");
            assert_eq!(q.task, "fix bug");
        }
        _ => panic!(),
    }
    assert!(r.current(w, &c).is_none());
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
