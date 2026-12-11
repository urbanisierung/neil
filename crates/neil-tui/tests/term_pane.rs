//! Plan 2.1: the terminal pane paints recorded demo byte streams; marks, cursor, hit area.
//! Snapshots: `tests/snapshots/term/`.

use neil_tui::rt::cursor::{Cursor, Shape};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, Program};
use neil_tui::term::Frame;
use neil_tui::term::pane::{Mark, MarkKind, PaneState, TermPane};
use neil_tui::ui::Node;
use neil_vt::grid::grid_trimmed;
use neil_vt::{Size, Vt100Engine, VtEngine};
use ratatui::layout::{Position, Rect};
use ratatui::style::Modifier;
use std::rc::Rc;
use std::sync::Arc;

struct Pane {
    frame: Frame,
    marks: Rc<[Mark]>,
    live_focus: bool,
    state: Rc<PaneState>,
}

impl Program for Pane {
    type Msg = ();
    fn update(&mut self, _: (), _: &mut Fx) {}
    fn view(&self) -> Node<()> {
        Node::leaf(
            "grow",
            TermPane {
                id: "term".into(),
                frame: self.frame.clone(),
                state: self.state.clone(),
                live_focus: self.live_focus,
                marks: self.marks.clone(),
                on_key: Rc::new(|_| None),
            },
        )
    }
}

fn frame(rows: u16, cols: u16, bytes: &[u8]) -> Frame {
    let mut vt = Vt100Engine::new(Size { rows, cols });
    vt.feed(bytes);
    Frame {
        grid: Arc::new(grid_trimmed(&vt)),
        cursor_visible: true,
        ..Frame::default()
    }
}

fn pane(rows: u16, cols: u16, bytes: &[u8], marks: &[Mark], live: bool) -> TestLoop<Pane> {
    let p = Pane {
        frame: frame(rows, cols, bytes),
        marks: marks.into(),
        live_focus: live,
        state: Rc::new(PaneState::default()),
    };
    TestLoop::new(p, cols, rows)
}

const PROMPT: &str = "\x1b[1;32mdemo@neil\x1b[0m:\x1b[1;34m~/projects/demo\x1b[0m$ ";

fn shell_prompt() -> String {
    format!(
        "{PROMPT}git status\r\nOn branch \x1b[36mmain\x1b[0m\r\nChanges not staged for commit:\r\n\
         \t\x1b[31mmodified:   src/lib.rs\x1b[0m\r\n\r\n{PROMPT}"
    )
}

fn ls_color() -> String {
    let mut s = format!("{PROMPT}ls --color\r\n");
    for (n, c) in [
        ("Cargo.lock", "0"),
        ("Cargo.toml", "0"),
        ("crates", "01;34"),
        ("docs", "01;34"),
        ("README.md", "0"),
        ("scripts", "01;34"),
        ("run.sh", "01;32"),
        ("target", "01;34"),
        ("link", "01;36"),
        ("archive.tar.gz", "01;31"),
    ] {
        s.push_str(&format!("\x1b[{c}m{n}\x1b[0m\r\n"));
    }
    s.push_str(PROMPT);
    s
}

fn box_ui() -> String {
    let w = 50;
    let bar = "─".repeat(w - 2);
    let edge = "\x1b[38;2;215;119;87m";
    // `sgr` styles the text; padding counts the visible text only
    let row = |sgr: &str, t: &str| {
        format!(
            "{edge}│\x1b[0m {sgr}{t:<0$}\x1b[0m{edge}│\x1b[0m\r\n",
            w - 3
        )
    };
    format!(
        "{edge}╭{bar}╮\x1b[0m\r\n{}{}{}{edge}╰{bar}╯\x1b[0m\r\n\r\n\
         \x1b[2m  Tips for getting started:\x1b[0m\r\n  1. Ask a question about the demo project\r\n\r\n\
         \x1b[38;5;244m╭{bar}╮\x1b[0m\r\n\x1b[38;5;244m│\x1b[0m > \x1b[7m \x1b[0m\r\n\
         \x1b[38;5;244m╰{bar}╯\x1b[0m\r\n  \x1b[2m? for shortcuts\x1b[0m",
        row("\x1b[1m", "✻ Welcome to the demo agent!"),
        row("", ""),
        row("\x1b[2m", "  cwd: /home/demo/projects/demo"),
    )
}

fn wide() -> String {
    "漢字テスト: 東京 大阪\r\nemoji: 🚀 launch 😀 ok ✅\r\ncombining: e\u{301}clair cafe\u{301} n\u{303}\r\n\
     \x1b[33m警告\x1b[0m: 幅の広い文字\r\n"
        .to_string()
}

#[test]
fn demo_streams_at_three_sizes() {
    let streams: [(&str, String); 4] = [
        ("prompt", shell_prompt()),
        ("ls_color", ls_color()),
        ("box_ui", box_ui()),
        ("wide", wide()),
    ];
    for (name, bytes) in &streams {
        for (c, r) in [(80, 24), (120, 40), (200, 60)] {
            let t = pane(r, c, bytes.as_bytes(), &[], false);
            t.snapshot("term", &format!("{name}_{c}x{r}"));
        }
    }
    let t = pane(24, 80, wide().as_bytes(), &[], false);
    let s = t.render();
    assert!(s.contains("漢字テスト: 東京 大阪"), "{s}");
    assert!(s.contains("e\u{301}clair"), "{s}");
}

#[test]
fn tall_output_is_pinned_to_the_bottom() {
    // the engine is taller than the pane: the last rows show
    let mut bytes = String::new();
    for i in 0..30 {
        bytes.push_str(&format!("line {i:02}\r\n"));
    }
    bytes.push_str("end");
    let p = Pane {
        frame: frame(40, 80, bytes.as_bytes()),
        marks: Rc::from(Vec::new()),
        live_focus: false,
        state: Rc::new(PaneState::default()),
    };
    let t = TestLoop::new(p, 80, 24);
    let s = t.render();
    let lines: Vec<&str> = s.lines().collect();
    assert_eq!(lines[0], "line 07");
    assert_eq!(lines[23], "end");
    assert_eq!(t.core.app.state.area.get(), Rect::new(0, 0, 80, 24));
}

#[test]
fn wide_glyph_at_the_right_edge_is_blank() {
    // `漢` sits in columns 78-79 of a 80-column grid; a 79-column pane cuts it
    let bytes = format!("{}漢", "x".repeat(78));
    let p = Pane {
        frame: frame(24, 80, bytes.as_bytes()),
        marks: Rc::from(Vec::new()),
        live_focus: false,
        state: Rc::new(PaneState::default()),
    };
    let t = TestLoop::new(p, 79, 24);
    assert_eq!(t.buffer()[(78, 0)].symbol(), " ");
    let t = pane(24, 80, bytes.as_bytes(), &[], false);
    assert_eq!(t.buffer()[(78, 0)].symbol(), "漢");
}

#[test]
fn marks_are_applied() {
    let marks = [
        Mark {
            row: 0,
            c0: 0,
            c1: 4,
            kind: MarkKind::Selection,
        },
        Mark {
            row: 1,
            c0: 3,
            c1: 9,
            kind: MarkKind::Match,
        },
        Mark {
            row: 2,
            c0: 0,
            c1: 2,
            kind: MarkKind::Current,
        },
    ];
    let t = pane(24, 80, ls_color().as_bytes(), &marks, false);
    let b = t.buffer();
    assert!(b[(0, 0)].modifier.contains(Modifier::REVERSED));
    assert!(!b[(4, 0)].modifier.contains(Modifier::REVERSED));
    assert!(b[(3, 1)].modifier.contains(Modifier::UNDERLINED));
    assert_ne!(b[(3, 1)].bg, b[(2, 1)].bg);
    assert!(b[(0, 2)].modifier.contains(Modifier::BOLD));
    assert_ne!(b[(0, 2)].bg, b[(3, 1)].bg, "current differs from a match");
    t.snapshot("term", "marks_80x24");
}

#[test]
fn cursor_is_requested_only_with_live_focus() {
    let t = pane(24, 80, shell_prompt().as_bytes(), &[], false);
    assert_eq!(t.core.cursor(), None);
    let t = pane(24, 80, shell_prompt().as_bytes(), &[], true);
    let f = &t.core.app.frame;
    let (r, c) = f.grid.cursor.expect("cursor on a used row");
    assert_eq!(
        t.core.cursor(),
        Some(Cursor {
            at: Position::new(c, r),
            shape: Shape::Block
        })
    );
    // the application hid its cursor
    let mut p = Pane {
        frame: frame(24, 80, shell_prompt().as_bytes()),
        marks: Rc::from(Vec::new()),
        live_focus: true,
        state: Rc::new(PaneState::default()),
    };
    p.frame.cursor_visible = false;
    assert_eq!(TestLoop::new(p, 80, 24).core.cursor(), None);
}
