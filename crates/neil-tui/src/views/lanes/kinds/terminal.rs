//! A terminal: a shell of a session, or one of its own; Details is the shell.

use super::super::Op;
use super::super::open::Target;
use super::{AddRow, Flow, KindView};
use crate::App;
use crate::ui::Role;
use neil_core::plan::Step;
use neil_core::project::ProjectId;
use neil_storage::ActivityRow;

pub struct Terminal;

pub static VIEW: Terminal = Terminal;

impl KindView for Terminal {
    fn target(&self, _app: &App, _x: &ActivityRow) -> Result<Target, &'static str> {
        Ok(Target::Pane("Terminal focused"))
    }

    fn adds(&self) -> &'static [AddRow] {
        &[AddRow {
            letter: 't',
            label: "New terminal",
            mark: ("+", Role::Accent),
            flow: Flow::Now,
        }]
    }

    fn add_op(
        &self,
        project: ProjectId,
        _letter: char,
        _text: &str,
        repo: Option<String>,
    ) -> Result<Op, String> {
        Ok(Op::Add(project, Step::OpenTerminal { repo }))
    }
}
