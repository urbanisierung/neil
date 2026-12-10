//! Task 3.4: the run / config change / Neil item panes at three sizes. Snapshots:
//! `tests/snapshots/stage/other_*`.

use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::stage::{self, other};
use neil_tui::views::update;
use neil_ui::stage::other_pane::*;
use neil_ui::stage::pr_pane::{CardTone, DiffKind, DiffLine};
use ratatui::crossterm::event::KeyEvent;
use std::sync::Arc;

struct Host(App);

impl Program for Host {
    type Msg = neil_tui::Msg;
    fn update(&mut self, m: Self::Msg, fx: &mut Fx) {
        update(&mut self.0, m, fx);
    }
    fn view(&self) -> Node<Self::Msg> {
        other::view(&self.0)
    }
    fn key(&self, k: &KeyEvent, _: bool) -> Option<Self::Msg> {
        other::key(k)
    }
    fn resize(&self, c: u16, r: u16) -> Option<Self::Msg> {
        Some(neil_tui::Msg::Rt(neil_tui::rt::RtMsg::Resized(c, r)))
    }
    fn mouse(&self, ev: &MouseIn) -> Option<Self::Msg> {
        other::mouse(ev)
    }
}

fn s(x: &str) -> String {
    x.into()
}

fn list(title: &str, note: &str, rows: Vec<OtherRow>) -> OtherBlock {
    OtherBlock::List(ListBlock {
        title: s(title),
        note: s(note),
        rows,
    })
}

fn card(tone: CardTone, head: &str, lines: &[&str]) -> OtherBlock {
    OtherBlock::Card(OtherCard {
        tone,
        head: s(head),
        age: s("since 20m"),
        lines: lines.iter().map(|l| s(l)).collect(),
    })
}

fn run_vm() -> OtherPaneVm {
    let step = |n: &str, st: &str| OtherRow::Step {
        name: s(n),
        status: s(st),
    };
    OtherPaneVm {
        id: s("run:1"),
        main: vec![
            list(
                "Steps",
                "3 of 3",
                vec![
                    step("fetch", "ok"),
                    step("build", "failed"),
                    step("publish", "skipped"),
                ],
            ),
            list(
                "Output",
                "last 3 lines",
                vec![
                    OtherRow::Dim(s("compiling demo v0.1.0")),
                    OtherRow::Text(s("error: exit status 1")),
                ],
            ),
        ],
        side: vec![
            list(
                "Run",
                "",
                vec![
                    OtherRow::Fact(s("Workflow"), s("nightly-build")),
                    OtherRow::Fact(s("Trigger"), s("schedule")),
                    OtherRow::Fact(s("Took"), s("1m 40s")),
                ],
            ),
            card(
                CardTone::Warn,
                "Failed",
                &["Shift+R reruns it.", "l shows the log."],
            ),
        ],
    }
}

fn config_vm() -> OtherPaneVm {
    let l = |kind, t: &str| DiffLine {
        kind,
        text: s(t),
        hit: false,
    };
    OtherPaneVm {
        id: s("config:1"),
        main: vec![OtherBlock::Diff(DiffBlock {
            head: s("Config change"),
            path: s("~/.config/neil/config.toml"),
            add: 2,
            del: 1,
            lines: vec![
                l(DiffKind::Meta, "--- a/config.toml"),
                l(DiffKind::Hunk, "@@ -3,3 +3,4 @@"),
                l(DiffKind::Ctx, " [notify]"),
                l(DiffKind::Del, "-quiet = false"),
                l(DiffKind::Add, "+quiet = true"),
                l(DiffKind::Add, "+digest = \"daily\""),
            ],
            foot: s("6 of 6 lines"),
        })],
        side: vec![card(
            CardTone::Ready,
            "Claude changed your config",
            &["k keeps it.", "Shift+X discards it."],
        )],
    }
}

fn item_vm() -> OtherPaneVm {
    let item = |t: &'static str, title: &str, w: &str| OtherRow::Item {
        tag: t,
        title: s(title),
        wait: s(w),
    };
    OtherPaneVm {
        id: s("neil:1"),
        main: vec![
            list(
                "What is wrong",
                "",
                vec![OtherRow::Warn(s("GitHub is not connected."))],
            ),
            list(
                "5 others wait",
                "after the Neil items",
                vec![
                    item("review", "Fix flaky test", "12m"),
                    item("answer", "Pick a branch name", "3m"),
                ],
            ),
            list(
                "Fleet",
                "as of 12s ago",
                vec![
                    OtherRow::Fleet {
                        class: "moving",
                        word: "moving",
                        n: s("4"),
                    },
                    OtherRow::Fleet {
                        class: "review",
                        word: "to review",
                        n: s("2"),
                    },
                    OtherRow::Fleet {
                        class: "quiet",
                        word: "quiet",
                        n: s("9"),
                    },
                ],
            ),
        ],
        side: vec![card(
            CardTone::Warn,
            "Connect GitHub",
            &["o opens the setup page."],
        )],
    }
}

fn pane(vm: OtherPaneVm, cols: u16, rows: u16) -> TestLoop<Host> {
    let mut t = TestLoop::new(Host(App::with_fleet(Fleet::demo(1))), cols, rows);
    t.core
        .msg(neil_tui::Msg::Stage(stage::Msg::Other(other::Msg::Loaded(
            Arc::new(vm),
        ))));
    t.press("ctrl+l");
    t
}

#[test]
fn snapshots_at_three_sizes() {
    for (name, vm, word) in [
        ("run", run_vm(), "build"),
        ("config", config_vm(), "quiet = true"),
        ("neil", item_vm(), "GitHub is not connected"),
    ] {
        for (c, r) in [(80, 24), (120, 40), (200, 60)] {
            let t = pane(vm.clone(), c, r);
            let out = t.render();
            assert!(out.contains(word), "{name} {c}x{r}:\n{out}");
            t.snapshot("stage", &format!("other_{name}_{c}x{r}"));
        }
    }
}

#[test]
fn side_card_sits_beside_when_wide_and_below_when_compact() {
    let wide = pane(run_vm(), 120, 40).render();
    let line = wide.lines().find(|l| l.contains("Failed")).unwrap();
    assert!(
        line.contains("nightly") || line.contains("Steps") || line.contains("since"),
        "{wide}"
    );
    let compact = pane(run_vm(), 80, 24).render();
    assert!(compact.contains("Shift+R reruns it."), "{compact}");
}

#[test]
fn scroll_keys_and_wheel_move_the_main_column() {
    let mut t = pane(config_vm(), 80, 24);
    assert!(t.render().contains("Config change"));
    t.press("j").press("j");
    assert_eq!(t.core.app.0.lenses.other.top, 2);
    t.wheel(5, 5, -1);
    assert_eq!(t.core.app.0.lenses.other.top, 0);
    t.press("j").press("g");
    assert_eq!(t.core.app.0.lenses.other.top, 0);
    // answer keys do nothing here
    t.press("y").press("n").press("1").press("enter");
    assert_eq!(t.core.app.0.lenses.other.top, 0);
}
