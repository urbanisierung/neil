//! Manual shell terminals of a session (docs/design/session-terminals-eval.md, phase 1):
//! up to [`MAX_PER_SESSION`] plain shells per session, [`MAX_TOTAL`] in all (decision D8),
//! shown as tabs beside the agent's terminal. Pure: the GUI hosts the PTYs
//! (`gui/terminal.rs`); this is the state the views draw and the commands it asks for.
//!
//! The cloud hand-off's local terminal (roadmap-next 4.2) is one of these shells: the one
//! opened with a pre-filled command (decision D7, tied to the cloud session's id).
use crate::view::LocalCmd;
use crate::{Action, Cmd, Mode, Toast, UiState};
use neil_core::SessionId;
use std::collections::BTreeMap;

/// Shells one session may have open (D8).
pub const MAX_PER_SESSION: usize = 4;
/// Shells open in all (D8).
pub const MAX_TOTAL: usize = 16;

/// The tab shown in a session's terminal pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TermTab {
    /// The agent's own terminal.
    #[default]
    Agent,
    /// Manual shell number `n` (its label is `sh n`).
    Shell(u8),
    /// The command history of the session's shells (phase 2).
    History,
}

/// One manual shell of a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellTab {
    /// Number in the tab label (`sh 1`); never reused while the tab is open.
    pub n: u8,
    /// Working directory as shown (`~/src/app`); empty until the shell is up.
    pub dir: String,
    /// The command the hand-off pre-filled (empty for a plain shell).
    pub command: String,
    /// The shell is running (it starts on a blocking thread after the tab is added).
    pub up: bool,
    /// The shell ended (the tab stays until closed, its output can still be read).
    pub ended: bool,
    /// Commands typed here are recorded in the session's history (the dot on the tab).
    pub recording: bool,
}

impl ShellTab {
    pub fn label(&self) -> String {
        format!("sh {}", self.n)
    }
}

/// Every session's shells and selected tab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shells {
    pub open: BTreeMap<SessionId, Vec<ShellTab>>,
    pub tab: BTreeMap<SessionId, TermTab>,
}

impl Shells {
    /// `id` has at least one shell.
    pub fn has(&self, id: &SessionId) -> bool {
        self.open.get(id).is_some_and(|v| !v.is_empty())
    }

    pub fn tabs(&self, id: &SessionId) -> &[ShellTab] {
        self.open.get(id).map_or(&[], Vec::as_slice)
    }

    pub fn get(&self, id: &SessionId, n: u8) -> Option<&ShellTab> {
        self.tabs(id).iter().find(|t| t.n == n)
    }

    pub fn get_mut(&mut self, id: &SessionId, n: u8) -> Option<&mut ShellTab> {
        self.open.get_mut(id)?.iter_mut().find(|t| t.n == n)
    }

    pub fn total(&self) -> usize {
        self.open.values().map(Vec::len).sum()
    }

    /// The selected tab of `id` (a shell that is gone reads as the agent's).
    pub fn selected(&self, id: &SessionId) -> TermTab {
        match self.tab.get(id).copied().unwrap_or_default() {
            TermTab::Shell(n) if self.get(id, n).is_none() => TermTab::Agent,
            t => t,
        }
    }

    /// The shell whose screen and keys the pane uses now, if a shell tab is selected.
    pub fn active(&self, id: &SessionId) -> Option<u8> {
        match self.selected(id) {
            TermTab::Shell(n) => Some(n),
            _ => None,
        }
    }

    /// The shell carrying the hand-off command of `id`, if one is open.
    pub fn handoff(&self, id: &SessionId) -> Option<&ShellTab> {
        self.tabs(id).iter().find(|t| !t.command.is_empty())
    }

    /// Smallest free number of `id` (1-based).
    fn next_n(&self, id: &SessionId) -> u8 {
        (1..=u8::MAX)
            .find(|n| self.get(id, *n).is_none())
            .unwrap_or(u8::MAX)
    }

    /// Why no further shell can be opened for `id`, if one cannot.
    pub fn full(&self, id: &SessionId) -> Option<String> {
        if self.tabs(id).len() >= MAX_PER_SESSION {
            Some(format!(
                "{MAX_PER_SESSION} shells per session is the limit: close one first"
            ))
        } else if self.total() >= MAX_TOTAL {
            Some(format!(
                "{MAX_TOTAL} shells are open in all, the limit: close one first"
            ))
        } else {
            None
        }
    }

    /// Add a tab for a shell that is starting and select it; its number.
    fn add(&mut self, id: &SessionId, command: String) -> u8 {
        let n = self.next_n(id);
        self.open.entry(id.clone()).or_default().push(ShellTab {
            n,
            dir: String::new(),
            command,
            up: false,
            ended: false,
            recording: false,
        });
        self.tab.insert(id.clone(), TermTab::Shell(n));
        n
    }

    /// Drop shell `n` of `id`; the selection moves to the shell before it, else the agent.
    pub fn remove(&mut self, id: &SessionId, n: u8) -> bool {
        let Some(v) = self.open.get_mut(id) else {
            return false;
        };
        let Some(i) = v.iter().position(|t| t.n == n) else {
            return false;
        };
        v.remove(i);
        let next = i
            .checked_sub(1)
            .and_then(|j| v.get(j))
            .or_else(|| v.first())
            .map(|t| t.n);
        if v.is_empty() {
            self.open.remove(id);
        }
        if self.tab.get(id) == Some(&TermTab::Shell(n)) {
            match next {
                Some(m) => self.tab.insert(id.clone(), TermTab::Shell(m)),
                None => self.tab.remove(id),
            };
        }
        true
    }

    /// Drop every shell of `id`.
    pub fn remove_all(&mut self, id: &SessionId) -> bool {
        self.tab.remove(id);
        self.open.remove(id).is_some()
    }
}

/// Open a shell for the session of `v` (pre-filled with `command` for the hand-off), or a
/// toast saying why not. The tab is there at once; the GUI starts the shell.
pub fn open(st: &mut UiState, v: &neil_board::SessionView, command: String) -> Vec<Cmd> {
    let id = &v.facts.id;
    if let Some(why) = st.shells.full(id) {
        st.toast = Some(Toast::warn(why));
        return vec![];
    }
    let n = st.shells.add(id, command.clone());
    st.mode = Mode::Terminal { id: id.clone() };
    st.term_back = 0;
    vec![Cmd::Local(LocalCmd::Open {
        for_id: id.clone(),
        n,
        profile: v.profile.clone(),
        work_dir: v.work_dir.clone(),
        command,
    })]
}

/// Close shell `n` of `id` (focus ends if it was on).
pub fn close(st: &mut UiState, id: &SessionId, n: u8) -> Vec<Cmd> {
    if !st.shells.remove(id, n) {
        return vec![];
    }
    if matches!(&st.mode, Mode::Terminal { id: f } if f == id) {
        st.mode = Mode::Normal;
    }
    vec![Cmd::Local(LocalCmd::Close {
        for_id: id.clone(),
        n,
    })]
}

/// Close every shell of the sessions `ids` (terminate / archive, decision D3).
pub fn close_all<'a>(st: &mut UiState, ids: impl IntoIterator<Item = &'a SessionId>) -> Vec<Cmd> {
    let mut out = vec![];
    for id in ids {
        if st.shells.remove_all(id) {
            if matches!(&st.mode, Mode::Terminal { id: f } if f == id) {
                st.mode = Mode::Normal;
            }
            out.push(Cmd::Local(LocalCmd::CloseAll(id.clone())));
        }
    }
    out
}

/// The shell tab actions on the selected session.
pub fn reduce(st: &mut UiState, a: Action, ctx: &crate::ReduceCtx) -> Vec<Cmd> {
    let Some(id) = st.selected.clone() else {
        st.toast = Some(Toast::warn("No session selected"));
        return vec![];
    };
    match a {
        Action::ShellNew => match (ctx.view)(&id) {
            Some(v) => open(st, &v, String::new()),
            None => vec![],
        },
        Action::ShellClose => match st.shells.active(&id) {
            Some(n) => close(st, &id, n),
            None => {
                st.toast = Some(Toast::warn("No shell tab is selected"));
                vec![]
            }
        },
        // 1 = the agent, 2.. = the shells in tab order.
        Action::ShellTab(k) => {
            let tab = match k {
                0 | 1 => Some(TermTab::Agent),
                k => st
                    .shells
                    .tabs(&id)
                    .get(usize::from(k) - 2)
                    .map(|t| TermTab::Shell(t.n)),
            };
            if let Some(t) = tab {
                select(st, &id, t);
            }
            vec![]
        }
        Action::ShellHistory => {
            select(st, &id, TermTab::History);
            vec![]
        }
        _ => vec![],
    }
}

/// Show tab `t` of `id`; focus (typing) ends, the view returns to the live screen.
pub fn select(st: &mut UiState, id: &SessionId, t: TermTab) {
    if t == TermTab::Agent {
        st.shells.tab.remove(id);
    } else {
        st.shells.tab.insert(id.clone(), t);
    }
    if matches!(st.mode, Mode::Terminal { .. }) {
        st.mode = Mode::Normal;
    }
    st.term_back = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sid(n: u8) -> SessionId {
        format!("01890000-0000-7000-8000-0000000000{n:02}")
            .parse()
            .unwrap()
    }

    #[test]
    fn numbers_are_reused_only_once_free_and_selection_moves_left() {
        let mut s = Shells::default();
        let a = sid(1);
        assert_eq!(s.add(&a, String::new()), 1);
        assert_eq!(s.add(&a, String::new()), 2);
        assert_eq!(s.add(&a, String::new()), 3);
        assert_eq!(s.active(&a), Some(3));
        assert!(s.remove(&a, 2));
        assert_eq!(s.active(&a), Some(3), "another tab closed: selection stays");
        assert!(s.remove(&a, 3));
        assert_eq!(s.active(&a), Some(1));
        assert_eq!(s.add(&a, String::new()), 2);
        assert!(s.remove(&a, 1));
        assert!(s.remove(&a, 2));
        assert!(!s.has(&a));
        assert_eq!(s.selected(&a), TermTab::Agent);
    }

    #[test]
    fn limits_per_session_and_in_total() {
        let mut s = Shells::default();
        for _ in 0..MAX_PER_SESSION {
            assert!(s.full(&sid(1)).is_none());
            s.add(&sid(1), String::new());
        }
        assert!(s.full(&sid(1)).unwrap().contains("per session"));
        for i in 2..=4 {
            for _ in 0..MAX_PER_SESSION {
                s.add(&sid(i), String::new());
            }
        }
        assert_eq!(s.total(), MAX_TOTAL);
        assert!(s.full(&sid(9)).unwrap().contains("in all"));
    }

    #[test]
    fn a_gone_shell_reads_as_the_agent_tab() {
        let mut s = Shells::default();
        s.tab.insert(sid(1), TermTab::Shell(4));
        assert_eq!(s.selected(&sid(1)), TermTab::Agent);
        assert_eq!(s.active(&sid(1)), None);
    }

    #[test]
    fn terminate_and_archive_close_every_shell_of_the_session() {
        let mut st = UiState::default();
        st.shells.add(&sid(1), String::new());
        st.shells.add(&sid(1), String::new());
        st.shells.add(&sid(2), String::new());
        st.mode = Mode::Terminal { id: sid(1) };
        let out = close_all(&mut st, [&sid(1), &sid(3)]);
        assert!(matches!(&out[..], [Cmd::Local(LocalCmd::CloseAll(i))] if *i == sid(1)));
        assert!(!st.shells.has(&sid(1)) && st.shells.has(&sid(2)));
        assert!(matches!(st.mode, Mode::Normal));
    }
}
