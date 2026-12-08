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
    /// Whether a job runs in the shell. A view-model the terminal backend feeds; the stage
    /// reads it for `Alt+X` (stage-spec §10), never a PTY handle.
    pub job: Job,
}

/// What the terminal backend says about a shell's foreground job. Until it says
/// something the state is not known, and `Alt+X` asks as for a running job: one chord
/// never ends a job that may run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Job {
    /// Nothing was fed yet (no backend feeds it today).
    #[default]
    Unknown,
    /// The shell is idle at its prompt.
    Idle,
    /// A job runs in it.
    Running,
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
    /// The shell tab last shown per session (where a history re-run pastes).
    pub last: BTreeMap<SessionId, u8>,
    /// The history list shown (one at a time: the selected session's).
    pub history: HistoryList,
}

/// One recorded command, as the history view shows it (already redacted when stored).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryRow {
    pub id: i64,
    /// Shell number it was typed in.
    pub term: u8,
    /// Unix milliseconds.
    pub ts_start: i64,
    pub ts_end: i64,
    pub cwd: Option<String>,
    pub cmd: String,
    pub exit: Option<i32>,
    /// A secret was masked in this line.
    pub redacted: bool,
}

/// The loaded history of one session, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryList {
    pub for_id: Option<SessionId>,
    pub rows: Vec<HistoryRow>,
    /// The search the rows were read for (the terminal search box).
    pub query: String,
    /// "Clear" was pressed once: the next press deletes every row of the session.
    pub confirm_clear: bool,
}

/// One access to the stored history (the app owns the database and the redactor).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellDb {
    /// Newest first, at most [`HISTORY_LIMIT`] rows; `query` empty = all.
    List {
        session: String,
        query: String,
    },
    /// One row of `session` (a row of another session is left alone).
    Delete {
        session: String,
        id: i64,
    },
    Clear(String),
    /// Store one finished command of shell `term` (the app redacts it first; a busy
    /// database drops it).
    Record {
        session: String,
        term: u8,
        rec: neil_vt::shellmarks::Record,
    },
}

/// Rows one history read loads (export and search work on these).
pub const HISTORY_LIMIT: usize = 500;
/// Rows the History tab draws (no scroll containers: the search narrows the rest).
pub const HISTORY_SHOWN: usize = 40;

/// What a click in the history view asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryAct {
    Copy(i64),
    /// Paste the command into the last shell (never run: no Enter).
    Rerun(i64),
    Delete(i64),
    Clear,
    Export(ExportKind),
    /// Pause or resume recording in shell `n`.
    Pause(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportKind {
    Markdown,
    Shell,
}

impl ExportKind {
    pub fn ext(self) -> &'static str {
        match self {
            ExportKind::Markdown => "md",
            ExportKind::Shell => "sh",
        }
    }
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
            job: Job::Unknown,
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
    st.shells.last.insert(id.clone(), n);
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
            vec![load(st, &id)]
        }
        Action::ShellHistoryAct(h) => history_act(st, &id, h),
        _ => vec![],
    }
}

/// Show tab `t` of `id`; focus (typing) ends, the view returns to the live screen.
pub fn select(st: &mut UiState, id: &SessionId, t: TermTab) {
    if let TermTab::Shell(n) = t {
        st.shells.last.insert(id.clone(), n);
    }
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

/// Read the history of `id` for the current search.
pub fn load(st: &mut UiState, id: &SessionId) -> Cmd {
    let query = st.search.as_str().trim().to_string();
    if st.shells.history.for_id.as_ref() != Some(id) {
        st.shells.history = HistoryList {
            for_id: Some(id.clone()),
            ..Default::default()
        };
    }
    st.shells.history.confirm_clear = false;
    Cmd::Local(LocalCmd::History {
        for_id: id.clone(),
        query,
    })
}

/// A click in the history view of `id`.
pub fn history_act(st: &mut UiState, id: &SessionId, a: HistoryAct) -> Vec<Cmd> {
    let row = |st: &UiState, rid: i64| st.shells.history.rows.iter().find(|r| r.id == rid).cloned();
    if !matches!(a, HistoryAct::Clear) {
        st.shells.history.confirm_clear = false;
    }
    match a {
        HistoryAct::Copy(rid) => row(st, rid)
            .map(|r| Cmd::CopyText(r.cmd))
            .into_iter()
            .collect(),
        HistoryAct::Rerun(rid) => {
            let Some(r) = row(st, rid) else { return vec![] };
            let n = st
                .shells
                .last
                .get(id)
                .copied()
                .filter(|n| st.shells.get(id, *n).is_some_and(|t| t.up && !t.ended))
                .or_else(|| {
                    st.shells
                        .tabs(id)
                        .iter()
                        .find(|t| t.up && !t.ended)
                        .map(|t| t.n)
                });
            let Some(n) = n else {
                st.toast = Some(Toast::warn("Open a shell first (Alt+T), then re-run"));
                return vec![];
            };
            select(st, id, TermTab::Shell(n));
            st.mode = Mode::Terminal { id: id.clone() };
            vec![Cmd::Local(LocalCmd::Paste {
                for_id: id.clone(),
                n,
                text: r.cmd,
            })]
        }
        HistoryAct::Delete(rid) => {
            st.shells.history.rows.retain(|r| r.id != rid);
            vec![Cmd::Local(LocalCmd::HistoryDelete {
                for_id: id.clone(),
                id: rid,
            })]
        }
        HistoryAct::Clear if !st.shells.history.confirm_clear => {
            st.shells.history.confirm_clear = true;
            vec![]
        }
        HistoryAct::Clear => {
            st.shells.history.confirm_clear = false;
            st.shells.history.rows.clear();
            vec![Cmd::Local(LocalCmd::HistoryClear(id.clone()))]
        }
        HistoryAct::Export(kind) => {
            if st.shells.history.rows.is_empty() {
                st.toast = Some(Toast::warn("Nothing recorded to export"));
                return vec![];
            }
            let short: String = id
                .to_string()
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .take(8)
                .collect();
            vec![Cmd::Local(LocalCmd::Export {
                name: format!("neil-shell-{short}.{}", kind.ext()),
                text: export(&st.shells.history.rows, kind),
            })]
        }
        HistoryAct::Pause(n) => {
            let Some(t) = st.shells.get_mut(id, n) else {
                return vec![];
            };
            t.recording = !t.recording;
            let on = t.recording;
            vec![Cmd::Local(LocalCmd::Recording {
                for_id: id.clone(),
                n,
                on,
            })]
        }
    }
}

/// The rows (newest first, as listed) as a file, oldest first: Markdown with a code block per
/// command, or a shell script with the cwd and exit code as comments. Commands only.
pub fn export(rows: &[HistoryRow], kind: ExportKind) -> String {
    let mut out = String::new();
    match kind {
        ExportKind::Markdown => out.push_str("# Shell history\n"),
        ExportKind::Shell => out.push_str(
            "#!/bin/sh\n# Shell history exported by Neil. Read before running.\nexit 0\n",
        ),
    }
    for r in rows.iter().rev() {
        let exit = r.exit.map_or_else(|| "?".to_string(), |e| e.to_string());
        let cwd = r.cwd.as_deref().unwrap_or("?");
        match kind {
            ExportKind::Markdown => {
                let fence = if r.cmd.contains("```") { "~~~~" } else { "```" };
                out.push_str(&format!(
                    "\n`{cwd}` · exit {exit}\n\n{fence}sh\n{}\n{fence}\n",
                    r.cmd
                ));
            }
            ExportKind::Shell => {
                let one = |s: &str| s.replace('\n', " ");
                out.push_str(&format!("\n# cwd: {} · exit {exit}\n{}\n", one(cwd), r.cmd));
            }
        }
    }
    out
}

/// `now`, `5 min ago`, `3 h ago`, `2 d ago` (unix milliseconds).
pub fn ago(now_ms: i64, ts_ms: i64) -> String {
    match (now_ms - ts_ms).max(0) / 1000 {
        s if s < 60 => "now".into(),
        s if s < 3600 => format!("{} min ago", s / 60),
        s if s < 86_400 => format!("{} h ago", s / 3600),
        s => format!("{} d ago", s / 86_400),
    }
}

/// `3.2 s`, `410 ms`, `2 min`.
pub fn duration(ms: i64) -> String {
    match ms.max(0) {
        m if m < 1000 => format!("{m} ms"),
        m if m < 60_000 => format!("{:.1} s", m as f64 / 1000.0),
        m => format!("{} min", m / 60_000),
    }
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

    fn row(id: i64, cmd: &str) -> HistoryRow {
        HistoryRow {
            id,
            term: 1,
            ts_start: 0,
            ts_end: 1200,
            cwd: Some("/w".into()),
            cmd: cmd.into(),
            exit: Some(0),
            redacted: false,
        }
    }

    #[test]
    fn history_rerun_pastes_into_the_last_shell_and_never_runs() {
        let mut st = UiState::default();
        let a = sid(1);
        st.shells.history.rows = vec![row(7, "make test")];
        assert!(history_act(&mut st, &a, HistoryAct::Rerun(7)).is_empty());
        assert!(st.toast.as_ref().unwrap().text.contains("Open a shell"));
        st.shells.add(&a, String::new());
        st.shells.get_mut(&a, 1).unwrap().up = true;
        select(&mut st, &a, TermTab::History);
        let out = history_act(&mut st, &a, HistoryAct::Rerun(7));
        assert!(
            matches!(&out[..], [Cmd::Local(LocalCmd::Paste { n: 1, text, .. })] if text == "make test")
        );
        assert_eq!(st.shells.selected(&a), TermTab::Shell(1));
        assert!(matches!(st.mode, Mode::Terminal { .. }));
    }

    #[test]
    fn clear_asks_twice_and_delete_drops_the_row_at_once() {
        let mut st = UiState::default();
        let a = sid(1);
        st.shells.history.rows = vec![row(1, "a"), row(2, "b")];
        let out = history_act(&mut st, &a, HistoryAct::Delete(1));
        assert!(matches!(
            &out[..],
            [Cmd::Local(LocalCmd::HistoryDelete { id: 1, .. })]
        ));
        assert_eq!(st.shells.history.rows.len(), 1);
        assert!(history_act(&mut st, &a, HistoryAct::Clear).is_empty());
        assert!(st.shells.history.confirm_clear);
        let out = history_act(&mut st, &a, HistoryAct::Clear);
        assert!(matches!(&out[..], [Cmd::Local(LocalCmd::HistoryClear(_))]));
        assert!(st.shells.history.rows.is_empty());
    }

    #[test]
    fn pause_flips_recording_of_that_shell() {
        let mut st = UiState::default();
        let a = sid(1);
        st.shells.add(&a, String::new());
        st.shells.get_mut(&a, 1).unwrap().recording = true;
        let out = history_act(&mut st, &a, HistoryAct::Pause(1));
        assert!(matches!(
            &out[..],
            [Cmd::Local(LocalCmd::Recording {
                n: 1,
                on: false,
                ..
            })]
        ));
        assert!(!st.shells.get(&a, 1).unwrap().recording);
    }

    #[test]
    fn export_is_oldest_first_commands_only() {
        let rows = vec![row(2, "second"), row(1, "first\nline2")];
        let md = export(&rows, ExportKind::Markdown);
        assert!(md.find("first").unwrap() < md.find("second").unwrap());
        assert!(md.contains("```sh\nfirst\nline2\n```"));
        let sh = export(&rows, ExportKind::Shell);
        assert!(sh.starts_with("#!/bin/sh\n"));
        assert!(sh.contains("exit 0\n"), "the script runs nothing by itself");
        assert!(sh.contains("# cwd: /w · exit 0\nfirst"));
        let mut st = UiState::default();
        assert!(history_act(&mut st, &sid(1), HistoryAct::Export(ExportKind::Shell)).is_empty());
        st.shells.history.rows = rows;
        let out = history_act(&mut st, &sid(1), HistoryAct::Export(ExportKind::Markdown));
        assert!(
            matches!(&out[..], [Cmd::Local(LocalCmd::Export { name, .. })] if name.starts_with("neil-shell-") && name.ends_with(".md"))
        );
    }

    #[test]
    fn durations_and_ages_read_short() {
        assert_eq!(duration(410), "410 ms");
        assert_eq!(duration(3200), "3.2 s");
        assert_eq!(duration(180_000), "3 min");
        assert_eq!(ago(10_000, 9_000), "now");
        assert_eq!(ago(4_000_000, 0), "1 h ago");
    }
}
