use neil_vt::*;

fn scr(s: &str) -> Box<dyn VtEngine> {
    let mut e = new_engine(Size { rows: 10, cols: 60 });
    e.feed(s.replace('\n', "\r\n").as_bytes());
    e
}
fn p(s: &str) -> Probe {
    probe(&*scr(s), &ProbePatterns::default())
}

#[test]
fn yes_no() {
    let d = p("Proceed? (y/n)").decision.unwrap();
    assert_eq!(d.kind, DecisionKind::YesNo);
}

#[test]
fn numbered_menu() {
    let d = p("Do you want to run it?\n❯ 1. Yes\n  2. No\n  3. Other")
        .decision
        .unwrap();
    assert_eq!(d.kind, DecisionKind::Numbered(3));
}

#[test]
fn context_pct() {
    assert_eq!(p("working...\n87% context left").context_pct, Some(87));
}

#[test]
fn no_false_positive() {
    let r = p("compiling foo\nfinished in 3s\n12 tests passed");
    assert!(r.decision.is_none());
    assert!(r.context_pct.is_none());
}

#[test]
fn fingerprint_stable() {
    assert_eq!(p("abc").fingerprint, p("abc").fingerprint);
    assert_ne!(p("abc").fingerprint, p("abd").fingerprint);
}
