//! Local and cloud sessions: the board drives them; the row shows the board's state.

use super::super::open::Target;
use super::super::{Op, local};
use super::{AddRow, Flow, KindView};
use crate::ui::{Node, Role};
use crate::views::status::{self, Badge};
use crate::{App, Msg as Root};
use neil_core::SessionId;
use neil_core::project::ProjectId;
use neil_storage::ActivityRow;

pub struct Session {
    cloud: bool,
}

pub static LOCAL: Session = Session { cloud: false };
pub static CLOUD: Session = Session { cloud: true };

const LOCAL_ADDS: &[AddRow] = &[
    AddRow {
        letter: 'l',
        label: "New local Claude session",
        mark: ("+", Role::Accent),
        flow: Flow::Open(|app, p, fx| local::update(app, local::Msg::Open(p), fx)),
    },
    AddRow {
        letter: 'o',
        label: "New opencode session",
        mark: ("◇", Role::Accent),
        flow: Flow::Open(|app, p, fx| {
            local::update(
                app,
                local::Msg::OpenAgent(p, neil_core::Agent::Opencode),
                fx,
            )
        }),
    },
];

const CLOUD_ADDS: &[AddRow] = &[AddRow {
    letter: 'c',
    label: "New cloud Claude session",
    mark: ("+", Role::Accent),
    flow: Flow::Field {
        label: "Prompt",
        preflight: true,
    },
}];

impl KindView for Session {
    fn role(&self) -> Role {
        if self.cloud { Role::Info } else { Role::Accent }
    }

    fn badge(&self, app: &App, x: &ActivityRow) -> Badge {
        let Ok(id) = x.key.parse::<SessionId>() else {
            return Badge::default();
        };
        match crate::views::stage::drive::view_of(app, &id) {
            Some(v) if v.facts.status == "queued" => {
                status::queued(&super::super::usage::queued_word(app))
            }
            Some(v) => status::session(&v.facts.state, v.facts.light, v.facts.unread),
            None => Badge::default(),
        }
    }

    fn details(&self, app: &App, x: &ActivityRow, out: &mut Vec<Node<Root>>) {
        super::super::view::session_details(app, x, !self.cloud, out);
    }

    fn target(&self, app: &App, x: &ActivityRow) -> Result<Target, &'static str> {
        if !self.cloud {
            return Ok(Target::Pane("Resumed in the terminal pane"));
        }
        let csid = (x.key.parse::<SessionId>().ok())
            .and_then(|id| crate::views::stage::drive::view_of(app, &id))
            .and_then(|v| v.cloud_session_id.clone());
        Ok(
            match csid.as_deref().and_then(neil_ui::ClaudeLink::session) {
                Some(l) => Target::Link(neil_ui::BrowserLink::Claude(l)),
                None => {
                    Target::Nothing("This session has no claude.ai page yet: it shows in Details")
                }
            },
        )
    }

    fn adds(&self) -> &'static [AddRow] {
        if self.cloud { CLOUD_ADDS } else { LOCAL_ADDS }
    }

    fn add_op(
        &self,
        project: ProjectId,
        _letter: char,
        text: &str,
        _repo: Option<String>,
    ) -> Result<Op, String> {
        let t = text.trim();
        if t.is_empty() {
            return Err("Type a prompt first".into());
        }
        Ok(Op::Start {
            project,
            prompt: t.into(),
            cloud: self.cloud,
        })
    }
}
