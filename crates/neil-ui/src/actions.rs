use crate::{
    keymap::Action,
    model::{Mode, Toast, UiState},
    wizard::{WizardProgress, WizardRun},
};
use neil_core::{SessionId, config::Config};
use neil_orchestrator::SpawnRequest;
use neil_runner::{Answer, PtyGuard};

#[derive(Debug)]
pub enum Cmd {
    Answer { guard: PtyGuard, a: Answer },
    SendLine { guard: PtyGuard, line: String },
    Compact { guard: PtyGuard },
    Spawn(SpawnRequest),
    Refresh,
}

pub struct ReduceCtx<'a> {
    pub cfg: &'a Config,
    /// Fresh guard for a session now (None = not live).
    pub guard: &'a dyn Fn(&SessionId) -> Option<PtyGuard>,
    /// Whether the session currently shows a decision prompt.
    pub has_decision: &'a dyn Fn(&SessionId) -> bool,
}

const NOT_LIVE: &str = "Terminal not attached here — nothing was sent";

fn flat(st: &UiState) -> Vec<SessionId> {
    crate::view::flat_ids(&st.board)
}

fn toast(st: &mut UiState, m: &str) -> Vec<Cmd> {
    st.toast = Some(Toast::warn(m));
    vec![]
}

/// Pure reducer: side effects are returned as commands.
pub fn reduce(st: &mut UiState, a: Action, ctx: &ReduceCtx) -> Vec<Cmd> {
    st.toast = None;
    match a {
        Action::OpenWizard(id) => match ctx.cfg.wizard.iter().find(|w| w.id == id) {
            Some(w) => {
                st.wizard = Some(WizardRun::start(w));
                st.input.clear();
                st.mode = Mode::Wizard;
                vec![]
            }
            None => toast(st, "unknown wizard"),
        },
        Action::NextNeedsMe => {
            if let Some(id) = st.board.next_needs_me(st.selected.as_ref()).cloned() {
                st.selected = Some(id);
            } else {
                st.toast = Some(Toast::ok("Nothing needs you — all clear"));
            }
            vec![]
        }
        Action::JumpLight(l) => {
            let rows = crate::view::fleet_rows(&st.board, None);
            let ids: Vec<_> = rows
                .iter()
                .filter(|r| r.light == l)
                .filter_map(|r| r.id.clone())
                .collect();
            let at = st
                .selected
                .as_ref()
                .and_then(|s| ids.iter().position(|x| x == s));
            match ids.get(at.map_or(0, |i| (i + 1) % ids.len().max(1))) {
                Some(id) => st.selected = Some(id.clone()),
                None => st.toast = Some(Toast::warn("no such session on the board")),
            }
            vec![]
        }
        Action::ToggleUnread => {
            st.filter.unread_only = !st.filter.unread_only;
            vec![Cmd::Refresh]
        }
        Action::ToggleArchived => {
            st.filter.show_archived = !st.filter.show_archived;
            vec![Cmd::Refresh]
        }
        Action::SelectUp | Action::SelectDown => {
            let v = flat(st);
            if v.is_empty() {
                return vec![];
            }
            let i = st
                .selected
                .as_ref()
                .and_then(|s| v.iter().position(|x| x == s));
            let n = match (i, a == Action::SelectDown) {
                (None, _) => 0,
                (Some(i), true) => (i + 1).min(v.len() - 1),
                (Some(i), false) => i.saturating_sub(1),
            };
            st.selected = Some(v[n].clone());
            vec![]
        }
        Action::AnswerYes | Action::AnswerNo | Action::AnswerEnter => {
            let ans = match a {
                Action::AnswerYes => Answer::Yes,
                Action::AnswerNo => Answer::No,
                _ => Answer::Enter,
            };
            let Some(id) = st.selected.clone() else {
                return toast(st, "No session selected");
            };
            if !(ctx.has_decision)(&id) {
                return toast(st, "No pending prompt on this session");
            }
            match (ctx.guard)(&id) {
                Some(guard) => vec![Cmd::Answer { guard, a: ans }],
                None => toast(st, NOT_LIVE),
            }
        }
        Action::LineInput => match st.selected.as_ref().and_then(|id| (ctx.guard)(id)) {
            Some(guard) => {
                st.mode = Mode::LineInput {
                    buf: String::new(),
                    guard,
                };
                vec![]
            }
            None => toast(st, NOT_LIVE),
        },
        Action::Compact => match st.selected.as_ref().and_then(|id| (ctx.guard)(id)) {
            Some(guard) => vec![Cmd::Compact { guard }],
            None => toast(st, NOT_LIVE),
        },
        Action::ToggleHelp => {
            st.help = !st.help;
            vec![]
        }
        Action::Select(id) => {
            if st.board.find(&id).is_some() {
                st.selected = Some(id);
            }
            vec![]
        }
        Action::Cancel => {
            st.help = false;
            st.mode = Mode::Normal;
            st.wizard = None;
            st.input.clear();
            vec![]
        }
        Action::Submit => match std::mem::take(&mut st.mode) {
            Mode::LineInput { buf, guard } => vec![Cmd::SendLine { guard, line: buf }],
            Mode::Wizard => {
                let input = std::mem::take(&mut st.input);
                let Some(mut run) = st.wizard.take() else {
                    return vec![];
                };
                let Some(w) = ctx.cfg.wizard.iter().find(|w| w.id == run.id) else {
                    return vec![];
                };
                match run.submit(w, ctx.cfg, &input) {
                    Ok(WizardProgress::Next) => {
                        st.wizard = Some(run);
                        st.mode = Mode::Wizard;
                        vec![]
                    }
                    Ok(WizardProgress::Done(r)) => vec![Cmd::Spawn(r)],
                    Err(e) => {
                        st.wizard = Some(run);
                        st.mode = Mode::Wizard;
                        st.toast = Some(Toast::warn(e));
                        vec![]
                    }
                }
            }
            Mode::Normal => vec![],
        },
    }
}

/// Text typed while in `LineInput` / `Wizard`.
pub fn type_text(st: &mut UiState, text: &str) {
    match &mut st.mode {
        Mode::LineInput { buf, .. } => buf.push_str(text),
        Mode::Wizard => st.input.push_str(text),
        Mode::Normal => {}
    }
}

pub fn backspace(st: &mut UiState) {
    match &mut st.mode {
        Mode::LineInput { buf, .. } => {
            buf.pop();
        }
        Mode::Wizard => {
            st.input.pop();
        }
        Mode::Normal => {}
    }
}
