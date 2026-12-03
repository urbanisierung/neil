//! Screens captured from a real `claude` 2.1.335 session (`tests/screens/real-2.1.335/`).
//! `*.bin` files are raw PTY bytes, cut at a frame boundary and fed at the captured size
//! (`NAMExCOLSxROWS`); `*.txt` files are the rendered screen of the same size.
use neil_vt::decision::{Decision, extract_vt};
use neil_vt::*;

fn fixture(name: &str) -> Vec<u8> {
    let p = format!(
        "{}/tests/screens/real-2.1.335/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

/// `perm_bash_100x35.bin` → (cols 100, rows 35).
fn size_of(name: &str) -> Size {
    let dims = name.rsplit('_').next().unwrap().split('.').next().unwrap();
    let (c, r) = dims.split_once('x').unwrap();
    Size {
        cols: c.parse().unwrap(),
        rows: r.parse().unwrap(),
    }
}

/// The fixture on a fresh engine of its captured size. Text fixtures are fed line by line
/// (`\r\n`), leaving the cursor just below the last drawn line.
fn engine(name: &str) -> Vt100Engine {
    let mut e = Vt100Engine::new(size_of(name));
    let b = fixture(name);
    if name.ends_with(".txt") {
        let t = String::from_utf8(b).unwrap();
        e.feed(t.trim_end().replace('\n', "\r\n").as_bytes());
    } else {
        e.feed(&b);
    }
    e
}

fn judge(name: &str) -> (Option<DecisionKind>, Option<Decision>) {
    let e = engine(name);
    let kind = probe(&e, &ProbePatterns::default())
        .decision
        .map(|d| d.kind);
    (kind, extract_vt(&e))
}

fn anchored(name: &str, n: u8) -> Decision {
    let (kind, d) = judge(name);
    let d = d.unwrap_or_else(|| panic!("{name}: no prompt"));
    assert_eq!(kind, Some(DecisionKind::Numbered(n)), "{name} {d:#?}");
    assert!(d.pending && d.anchored, "{name} {d:#?}");
    assert!((1..=n).all(|k| d.has_option(k)) && !d.has_option(n + 1));
    assert_eq!(d.options.iter().filter(|o| o.current).count(), 1);
    assert!(d.options[0].current);
    d
}

const WORK: &str =
    "/tmp/claude-0/-home-user-neil/cda4da07-aa4f-55e9-ba40-3f5f18bf49ad/scratchpad/work";

#[test]
fn bash_permission_hard_broken_label_at_100_cols() {
    let d = anchored("perm_bash_100x35.bin", 4);
    assert_eq!(d.question, "Do you want to proceed?");
    assert_eq!(d.options[0].label, "1. Yes");
    assert_eq!(
        d.options[1].label,
        format!("2. Yes, and always allow access to {WORK} from this project")
    );
    assert_eq!(
        d.options[2].label,
        "3. Yes, and switch to auto mode · auto mode handles these prompts for you"
    );
    assert_eq!(d.options[3].label, "4. No");
}

#[test]
fn write_permission_hard_broken_label_at_120_cols() {
    let d = anchored("perm_write_120x40.bin", 3);
    assert_eq!(d.question, "Do you want to create notes.txt?");
    assert_eq!(
        d.options[1].label,
        "2. Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session; Yes, and always allow access to /tmp/claude-0/-home-user-neil-cda4da07-aa4f-55e9-ba40-3f5f18bf49ad-scratchpad/work for this session (shift+tab)"
    );
    assert_eq!(d.options[2].label, "3. No");
}

#[test]
fn bash_permission_unbroken_at_200_cols() {
    let d = anchored("perm_bash_200x40.bin", 4);
    assert_eq!(
        d.options[1].label,
        format!("2. Yes, and always allow access to {WORK} from this project")
    );
}

#[test]
fn hard_broken_menu_without_a_known_footer_is_not_pending() {
    // the same dialog with the footer replaced by content: aligned rows break the run again
    let mut e = engine("perm_bash_100x35.bin");
    e.feed(b"\x1b[35;1H\x1b[2Kuser@host:~$ ");
    let (kind, d) = (
        probe(&e, &ProbePatterns::default()).decision,
        extract_vt(&e),
    );
    assert!(kind.is_none(), "{d:?}");
    assert!(d.is_none_or(|d| !d.anchored));
}
