//! Round-2 "realistic chrome" shared by hybrid-grid and blitz-term (`CHROME=1`): a top bar,
//! a left list of 40 two-span rows, the terminal box (2115x931 px: 235 cols x 9 px, 49 rows
//! x 19 px) and a right pane of 30 text lines. Window 2720x1000. Static: it never changes
//! during the run, so every frame is a terminal-only change.
use dioxus::prelude::*;

pub const W: u32 = 2720;
pub const H: u32 = 1000;
/// Terminal box origin in the window (top bar 32 px; list 240 px + 1 px border).
pub const TERM_X: f64 = 241.0;
pub const TERM_Y: f64 = 32.0;
pub const TERM_W: u32 = 2115;
pub const TERM_H: u32 = 931;

pub fn enabled() -> bool {
    std::env::var("CHROME").is_ok_and(|v| v == "1")
}

pub const CSS: &str = "
.app{display:flex;flex-direction:column;width:2720px;height:1000px;font-family:sans-serif;font-size:13px;color:#c9ccd3;background:#1b1d23}
.top{display:flex;height:32px;align-items:center;gap:14px;padding:0 10px;background:#24272f;border-bottom:1px solid #333743;box-sizing:border-box}
.top span{padding:2px 8px;border-radius:4px;background:#2d313b}
.top .on{background:#3d5afe;color:#fff}
.main{display:flex;flex:1;min-height:0}
.list{width:240px;border-right:1px solid #333743;overflow:hidden}
.item{display:flex;justify-content:space-between;height:22px;align-items:center;padding:0 8px}
.item:nth-child(odd){background:#20232a}
.item .st{color:#8bc34a;font-size:11px}
.term{width:2115px;height:931px;overflow:hidden;flex:none}
.pane{flex:1;padding:6px 10px;overflow:hidden;border-left:1px solid #333743}
.pane p{margin:0;line-height:1.45}
";

pub fn chrome(term: Element) -> Element {
    let tabs = ["Line", "Sessions", "Fleet", "Lens", "Logs", "Diff", "Plan", "Settings", "Help", "neil 0.2.0"];
    rsx! {
        div { class: "app",
            div { class: "top",
                for (i , t) in tabs.iter().enumerate() {
                    span { key: "{i}", class: if i == 1 { "on" } else { "" }, "{t}" }
                }
            }
            div { class: "main",
                div { class: "list",
                    for i in 0..40 {
                        div { key: "{i}", class: "item",
                            span { "session-{i:02} feature/branch-{i}" }
                            span { class: "st", if i % 3 == 0 { "running" } else { "idle" } }
                        }
                    }
                }
                div { class: "term", {term} }
                div { class: "pane",
                    for i in 0..30 {
                        p { key: "{i}", "{i:02}: tool call read_file src/gui/terminal.rs ok ({i}0 ms)" }
                    }
                }
            }
        }
    }
}
