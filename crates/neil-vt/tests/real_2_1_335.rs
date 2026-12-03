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

#[test]
fn ask_user_question_with_descriptions_and_a_rule() {
    let d = anchored("askuserquestion_120x45.txt", 4);
    assert_eq!(d.question, "Do you prefer red or blue?");
    let labels: Vec<_> = d.options.iter().map(|o| o.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "1. Red",
            "2. Blue",
            "3. Type something.",
            "4. Chat about this"
        ]
    );
    let descs: Vec<_> = d.options.iter().map(|o| o.description.as_deref()).collect();
    assert_eq!(
        descs,
        [
            Some("A warm, bold, energetic color."),
            Some("A cool, calm, steady color."),
            None,
            None
        ]
    );
}

#[test]
fn a_rule_between_options_needs_a_known_footer() {
    let s = "Pick?\r\n❯ 1. Red\r\n  2. Blue\r\n────────────\r\n  3. Chat\r\n";
    let mut e = Vt100Engine::new(Size { rows: 20, cols: 60 });
    e.feed(s.as_bytes());
    assert!(probe(&e, &ProbePatterns::default()).decision.is_none());
    e.feed(
        b"Enter to select \xc2\xb7 \xe2\x86\x91/\xe2\x86\x93 to navigate \xc2\xb7 Esc to cancel",
    );
    let d = extract_vt(&e).unwrap();
    assert!(d.anchored && d.has_option(3), "{d:?}");
}

fn state(name: &str) -> ScreenState {
    screen_state(&engine(name))
}

#[test]
fn first_run_screens_are_blocked_not_decisions() {
    for (name, kind, summary) in [
        (
            "theme_100x35.txt",
            BlockedKind::ThemePicker,
            "Choose the text style that looks best with your terminal",
        ),
        (
            "security_notes_100x35.txt",
            BlockedKind::PressEnter,
            "Security notes: Press Enter to continue",
        ),
        (
            "trust_100x35.txt",
            BlockedKind::TrustFolder,
            "Trust this folder? /tmp/claude-0/-home-user-neil/cda4da07-aa4f-55e9-ba40-3f5f18bf49ad/scratchpad/work",
        ),
    ] {
        let (kind_now, _) = judge(name);
        assert_eq!(kind_now, None, "{name}");
        let s = state(name);
        assert_eq!(
            s.blocked,
            Some(Blocked {
                kind,
                summary: summary.to_string()
            }),
            "{name}"
        );
        assert!(!s.input_ready && !s.turn_idle && !s.working, "{name} {s:?}");
    }
}

#[test]
fn idle_input_box_is_ready() {
    for name in [
        "main_idle_100x35.txt",
        "long_output_idle_120x45.txt",
        "context_120x45.txt",
        "context_idle_120x45.bin",
        "turn_done_120x45.bin",
    ] {
        let s = state(name);
        assert!(s.input_ready && s.turn_idle && !s.working, "{name} {s:?}");
        assert_eq!(s.blocked, None, "{name}");
    }
    let done = Some("✻ Cooked for 1s · done 11:59 AM".to_string());
    assert_eq!(state("long_output_idle_120x45.txt").turn_done, done);
    assert_eq!(state("turn_done_120x45.bin").turn_done, done);
    assert_eq!(state("main_idle_100x35.txt").turn_done, None);
    let text = std::fs::read_to_string(format!(
        "{}/tests/screens/real-2.1.335/main_idle_100x35.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert!(screen::input_ready(&text) && screen::turn_idle(&text));
    assert!(!screen::working(&text) && screen::blocked(&text).is_none());
}

#[test]
fn a_running_turn_is_working_not_idle() {
    let s = state("working_120x45.bin");
    assert!(s.working && s.input_ready && !s.turn_idle, "{s:?}");
    assert_eq!(s.turn_done, None);
}

#[test]
fn dialogs_are_neither_ready_nor_blocked() {
    for name in [
        "perm_bash_100x35.bin",
        "perm_write_120x40.bin",
        "perm_bash_200x40.bin",
        "askuserquestion_120x45.txt",
    ] {
        let s = state(name);
        assert!(!s.input_ready && !s.turn_idle, "{name} {s:?}");
        assert_eq!(s.blocked, None, "{name}");
    }
}

#[test]
fn quoted_first_run_words_in_a_transcript_do_not_block() {
    let mut e = engine("main_idle_100x35.txt");
    e.feed(b"\x1b[11;1H\x1b[2K  Press Enter to continue");
    let s = screen_state(&e);
    assert_eq!(s.blocked, None);
    assert!(s.turn_idle);
}

fn ctx(text: &str) -> Option<u8> {
    let mut e = Vt100Engine::new(Size {
        rows: 24,
        cols: 100,
    });
    e.feed(text.replace('\n', "\r\n").as_bytes());
    probe(&e, &ProbePatterns::default()).context_pct
}

#[test]
fn context_until_auto_compact_and_the_bottom_most_figure() {
    let footer = "────────\n❯ \n────────\n  ⏸ manual mode on · 12% until auto-compact";
    assert_eq!(ctx(footer), Some(88));
    assert_eq!(ctx("x\n  ⏵⏵ auto mode on · auto-compact next"), Some(100));
    // an old figure in the transcript above the live footer does not win
    assert_eq!(
        ctx("the log said 41% context used yesterday\n...\n  3% until auto-compact"),
        Some(97)
    );
    assert_eq!(ctx("87% context left\nlater\n41% context used"), Some(41));
}

#[test]
fn context_report_of_2_1_335() {
    for name in ["context_120x45.txt", "context_idle_120x45.bin"] {
        let e = engine(name);
        let c = neil_vt::context::parse_context_usage(&e.screen_text())
            .unwrap_or_else(|| panic!("{name}"));
        assert_eq!(c.model.as_deref(), Some("claude-sonnet-5-5"), "{name}");
        assert_eq!((c.used, c.max, c.pct), (28_000, 400_000, 7), "{name}");
        let labels: Vec<_> = c.rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "System prompt",
                "System tools",
                "MCP server instructions",
                "Skills",
                "Messages",
                "Free space",
                "Autocompact buffer"
            ],
            "{name}"
        );
        assert_eq!(c.rows[2].tokens, 39);
        assert!((c.rows[2].pct - 0.1).abs() < 1e-6);
        assert_eq!(c.rows[4].tokens, 10);
        assert_eq!(
            probe(&e, &ProbePatterns::default()).context_report_pct,
            Some(7)
        );
    }
}

#[test]
fn a_url_wrapped_at_the_terminal_width_reads_whole_unwrapped() {
    let url = "https://claude.ai/code/session_0123456789abcdefABCDEFGH";
    let mut e = Vt100Engine::new(Size { rows: 10, cols: 80 });
    // starts at column 60: the terminal wraps it after 20 characters
    let line = format!("{}{url} done", "x".repeat(59));
    e.feed(format!("first line\r\n{line}\r\nlast").as_bytes());
    assert!(!e.screen_text().contains(url));
    let u = e.screen_text_unwrapped();
    assert!(u.contains(url), "{u}");
    assert_eq!(u, format!("first line\n{line}\nlast"));
    // a wrap that falls on a space keeps the space
    let mut e = Vt100Engine::new(Size { rows: 10, cols: 20 });
    e.feed(format!("{} tail", "y".repeat(19)).as_bytes());
    assert_eq!(
        e.screen_text_unwrapped(),
        format!("{} tail", "y".repeat(19))
    );
    // a full row that ends with a real newline is not joined
    let mut e = Vt100Engine::new(Size { rows: 10, cols: 20 });
    e.feed(format!("{}\r\nnext", "z".repeat(20)).as_bytes());
    assert_eq!(
        e.screen_text_unwrapped(),
        format!("{}\nnext", "z".repeat(20))
    );
}
