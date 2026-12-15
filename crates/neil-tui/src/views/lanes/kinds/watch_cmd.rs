//! A command run on an interval: Details is its live log; the keys there scroll it.

use super::super::open::Target;
use super::super::{Lane, Msg, Op};
use super::{AddRow, Flow, KindView};
use crate::ui::{Node, Role};
use crate::views::status::{self, Badge};
use crate::{App, Msg as Root};
use neil_core::plan::Step;
use neil_core::project::ProjectId;
use neil_storage::ActivityRow;
use ratatui::crossterm::event::{KeyCode, KeyEvent};

/// Interval of a command watch started from the picker.
pub const WATCH_SECS: u64 = 60;

/// Suggestions shown under the field.
const SUGGESTIONS: usize = 5;

pub struct WatchCmd;

pub static VIEW: WatchCmd = WatchCmd;

impl KindView for WatchCmd {
    fn role(&self) -> Role {
        Role::Warning
    }

    fn badge(&self, app: &App, x: &ActivityRow) -> Badge {
        status::command(app.home.snap.log(x.id), app.home.snap.now)
    }

    fn pane(&self, app: &App, x: &ActivityRow) -> Option<Vec<Node<Root>>> {
        Some(super::super::view::watch_pane(app, x))
    }

    fn target(&self, _app: &App, _x: &ActivityRow) -> Result<Target, &'static str> {
        Ok(Target::Pane("Showing the command's log"))
    }

    fn open_label(&self) -> &'static str {
        "Open log"
    }

    fn details_key(&self, app: &App, _x: &ActivityRow, k: &KeyEvent) -> Option<Root> {
        let page = i32::from(app.lanes.dlist.rows().max(2) - 1);
        let d = match k.code {
            KeyCode::Up | KeyCode::Char('k') => -1,
            KeyCode::Down | KeyCode::Char('j') => 1,
            KeyCode::PageUp => -page,
            KeyCode::PageDown | KeyCode::Char(' ') => page,
            KeyCode::Home | KeyCode::Char('g') => i32::MIN / 2,
            KeyCode::End | KeyCode::Char('G') => i32::MAX / 2,
            _ => return None,
        };
        Some(Root::Lanes(Msg::Scroll(Lane::Details, d)))
    }

    fn adds(&self) -> &'static [AddRow] {
        &[AddRow {
            letter: 'w',
            label: "Watch a command",
            mark: ("+", Role::Accent),
            flow: Flow::Field {
                label: "Command (e.g. cargo test)",
                preflight: false,
            },
        }]
    }

    fn add_op(
        &self,
        project: ProjectId,
        _letter: char,
        text: &str,
        _repo: Option<String>,
    ) -> Result<Op, String> {
        let argv: Vec<String> = text.split_whitespace().map(String::from).collect();
        if argv.is_empty() {
            return Err("Type a command first".into());
        }
        Ok(Op::Add(
            project,
            Step::WatchCommand {
                argv,
                every_secs: WATCH_SECS,
            },
        ))
    }

    /// The commands watched before, newest first, matched fuzzily (in memory: the snapshot).
    fn suggest(&self, app: &App, t: &str) -> Vec<String> {
        let mut acts: Vec<_> = (app.home.snap.acts.iter())
            .filter(|a| a.kind == neil_core::project::ActivityKind::WatchCmd)
            .filter(|a| !a.title.trim().is_empty())
            .collect();
        acts.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        let mut seen: Vec<String> = vec![];
        for a in acts {
            let c = a.title.trim().to_string();
            if !seen.contains(&c) {
                seen.push(c);
            }
        }
        let mut v = neil_core::onboard::pick::fuzzy_filter(t, seen);
        v.truncate(SUGGESTIONS);
        v
    }
}
