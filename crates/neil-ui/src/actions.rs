use crate::lineedit::LineEdit;
use crate::{
    bulk::Batch,
    keymap::Action,
    model::{AnuAct, ClaudeLink, Confirm, ConfirmKind, Mode, PrLink, Toast, UiState},
    palette,
    wizard::{WizardProgress, WizardRun},
};
use neil_board::{Board, SessionView};
use neil_core::{SessionId, config::Config};
use neil_orchestrator::{OverlayEdit, SpawnRequest};
use neil_runner::{Answer, MenuDigit, PtyGuard};
use std::collections::BTreeSet;

/// What follows a [`Cmd::CloneCheckout`] once the clone is there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloneThen {
    /// `Cmd::FollowCloud` (teleport, from a PR).
    Follow(neil_orchestrator::CloudFollow),
    /// `Cmd::Alongside` on this cloud branch.
    Alongside(String),
}

#[derive(Debug)]
pub enum Cmd {
    /// GitHub's own pull request form for a branch (brief "create PR…"): nothing is written.
    OpenCompare(crate::model::CompareLink),
    /// `claude --resume` for a session left by a restart.
    Resume(SessionId),
    /// Follow an ended cloud session again: attach live or teleport it here.
    FollowCloud(SessionId, neil_orchestrator::CloudFollow),
    /// A claude.ai session link the user pasted: make its row, tag its project, then keep it
    /// as a cloud row or teleport it (`Orchestrator::follow_thread`, off the UI thread).
    FollowThread {
        csid: String,
        how: neil_orchestrator::ThreadHow,
        hint: neil_orchestrator::ThreadHint,
    },
    /// One message to a cloud session (`claude -p "<message>" --cloud <id>`); the reply is
    /// shown when it comes (`UiState::cloud_reply`).
    SendCloud {
        id: SessionId,
        message: String,
    },
    /// A new local claude next to a cloud session, in its own worktree on a new local branch
    /// cut from the given cloud branch (nothing pushed, the cloud session untouched).
    Alongside(SessionId, String),
    /// Clone the repository of a cloud session that has no checkout here (`git clone`
    /// into the profile's work folder, off the UI thread, cancellable), then do `then` in
    /// it. A failed or cancelled clone leaves no folder behind.
    CloneCheckout {
        id: SessionId,
        then: CloneThen,
    },
    /// Stop the clone running for this session.
    CancelClone(SessionId),
    /// Open Settings → Repositories with this repository's slug in the filter.
    OpenSetupRepo(String),
    /// The local terminal of the cloud hand-off (the GUI hosts it).
    Local(crate::view::LocalCmd),
    Answer {
        guard: PtyGuard,
        a: Answer,
    },
    SendLine {
        guard: PtyGuard,
        line: String,
    },
    Compact {
        guard: PtyGuard,
    },
    /// Keys the person chose to send, as the terminal encodes them (`send F1 to the
    /// terminal`, stage `send_f1`): written as they are, to the terminal the pane shows.
    SendKeys {
        id: SessionId,
        bytes: Vec<u8>,
    },
    Spawn(SpawnRequest),
    Archive(SessionId),
    /// Bring an archived session back to the fleet (local, reversible, no terminal).
    Unarchive(SessionId),
    Terminate(SessionId),
    /// Personal overlay edit (pin / mute / snooze / note); never reaches a terminal.
    Overlay {
        id: SessionId,
        edit: OverlayEdit,
    },
    /// Pin, mute or snooze of a queue item that is no session (stage-spec §12.3, task
    /// 14.5): the reducer already wrote the store (`stage::item_overlay`). The shell
    /// stores it off the UI thread (the stage state file) and makes the queue again.
    /// Housekeeping: never from a typed word (§14.1).
    ItemOverlay {
        key: crate::stage::queue::ItemKey,
        edit: crate::stage::item_overlay::ItemEdit,
    },
    /// Edit the user groups of the rail (create, rename, fold, move, delete, assign).
    Group(neil_orchestrator::GroupEdit),
    OpenPr(PrLink),
    /// Approve these watched pull requests (each pinned to its head; the app writes off the
    /// UI thread and answers with a toast). Only from the confirm dialog.
    /// PRs to approve, and marked ones skipped before the write (`repo#n: reason`).
    ApprovePrs(Vec<crate::views::prs::PrTarget>, Vec<String>),
    /// Enable auto-merge on one of the user's own watched pull requests (confirm dialog only).
    AutoMergePr(crate::views::prs::PrTarget),
    /// Hand a claude.ai artifact page to the browser of `profile` (never rendered in Neil).
    OpenArtifact {
        link: crate::artifacts::ArtifactLink,
        profile: String,
    },
    /// Read the failing check / the review threads of this PR (the app does it off the UI
    /// thread, read-only) and answer with `pr_task_ready`.
    PrTask {
        kind: crate::views::prs::TaskKind,
        repo: String,
        number: u64,
    },
    /// Hand a claude.ai page to the browser. `profile` is the label the toast names: the
    /// session's own profile, or the active one for the claude.ai home page.
    OpenClaude {
        link: ClaudeLink,
        profile: String,
        /// The profile's configured name: it picks the browser (`profiles.<p>.browser`).
        by: String,
    },
    /// New sessions run under this (configured) profile; an in-memory orchestrator
    /// setting, validated again there. Running sessions keep theirs.
    SwitchProfile(String),
    /// An anu.network act (use identity / preview / post). `Post` only comes from Enter
    /// in `Mode::AnuPreview`; the app runs it off the UI thread and answers with a toast.
    Anu(AnuAct),
    /// Browser check through Narro, on the URL the user typed / confirmed (gated, checked
    /// against the host allowlist and run by the orchestrator).
    Narro {
        id: SessionId,
        kind: neil_narro::CheckKind,
        url: String,
    },
    /// The same per-session orchestrator verb for several sessions (bulk archive / overlay,
    /// undo of an archive). Each session is gated and checked on its own.
    Batch(Batch),
    /// Copy the terminal page `back` lines up from the live bottom to the system clipboard
    /// (plain text, read-only on the terminal; the shell does the work and reports).
    CopyTerm {
        id: SessionId,
        back: usize,
    },
    /// Copy the pending question of this session, redacted as displayed (read-only; the
    /// shell reads the screen, the text never travels in the command or a log).
    CopyQuestion(SessionId),
    /// Copy the one line of the terminal history the search match at `back` sits on.
    CopyMatch {
        id: SessionId,
        back: usize,
    },
    /// Hand a palette command to a plugin (queued, never waited on; the plugin can only
    /// ask for effects, it never writes).
    Plugin {
        plugin: String,
        command: String,
        session: Option<SessionId>,
    },
    Refresh,
    /// One check of the cloud list now (stage layout: `r` on a watched object, a window
    /// focus gain). The app hands it to the cloud source's own task; nothing is read on
    /// the UI thread. The stage reducer emits it at most once per
    /// `stage::CLOUD_CHECK_MS` (stage-spec §11, I20).
    CloudCheck,
    /// Start a workflow (the shell runs it through the workflow engine; trust and
    /// validation are checked there, fail closed).
    RunWorkflow(String),
    /// Act on a workflow's schedule (the shell checks trust, validation and the profile).
    Schedule(String, crate::model::ScheduleOp),
    SubPause(String, bool),
    /// A diary write (topic, learning, decision); the app redacts and stores it.
    Diary(crate::views::diary::DiaryCmd),
    /// Copy this text to the clipboard (a learning).
    CopyText(String),
    /// Open this file with the OS opener (`CLAUDE.md`).
    OpenPath(String),
    /// Open the memory overlay of this session's repo (the shell reads the folders).
    OpenMemory(SessionId),
    /// Stage files for this session's next message: from the OS file picker (`false`) or
    /// the clipboard's image (`true`). The shell copies them off the UI thread.
    Attach(SessionId, bool),
    /// Open setup at this step (`None`: where it left off). The shell builds the `SetupUi`.
    OpenSetup(Option<neil_core::onboard::Step>),
    /// Open setup on this page (the safe-mode panel's "Fix in setup", the rail checklist).
    OpenSetupPage(neil_core::onboard::Page),
    /// Open the config file in the editor, at this line when known.
    OpenConfigFile(Option<usize>),
    /// Ask which setting to explain, then show its `config::docs` entry.
    ExplainSetting,
    /// Load the config again and report (`neil config check`).
    CheckConfig,
    /// Show the config file and log file paths.
    ShowPaths,
    /// The badge and rail checklist were dismissed: the shell remembers it.
    DismissSetup,
    /// Open the integrations hub, on this integration's card when given. The shell runs
    /// the re-check off the UI thread.
    OpenIntegrations(Option<neil_core::integrations::Id>),
    /// Open the hub on the "Add a tool" form.
    OpenAddTool,
    /// Open "What can I do" (the shell builds it from the registry).
    OpenCapabilities,
    /// Open the feedback dialog (the shell gathers the environment facts off the UI thread).
    OpenFeedback,
    /// Open the feedback dialog on the agent draft with this id.
    OpenFeedbackDraft(String),
    /// Open a Home page of the Stage by name (`projects`, `plan`, `accounts`, `prompts`).
    OpenHome(&'static str),
    /// Open the charts overlay (the shell fills it).
    OpenCharts,
    /// Open the "Organize sessions" overlay (the shell fills it).
    OpenOrganize,
    /// Open the "Post to Slack thread" dialog, prefilled from the selected session.
    OpenSlackThread(crate::slack_thread::Prefill),
    /// Open the "Try cloud discovery" guide (the shell runs its checks off the UI thread).
    OpenCloudGuide,
    /// "Configure with Claude" for one capability or (`None`) everything. Slice 5 starts the
    /// session; until then the shell shows the command line to run.
    ConfigureWithClaude(Option<&'static str>),
    /// "Configure with agent": the config guide loaded in a local session in the config dir.
    ConfigureWithAgent,
    /// Load view `ViewId`'s data again (`r`; the shell calls the view's loader).
    ReloadView(crate::registry::ViewId),
    /// Remember one view setting in `ui_kv` (key, value); the shell stores it off the UI
    /// thread. Only for small view state such as the Feed's read watermark.
    HubKv(String, String),
    /// One audit event of the hand-off (`local_request.*`: lengths only, no text). The window
    /// writes it off the UI thread.
    Record(neil_core::NewEvent),
    /// The decision on a change Claude made to the config (stage layout, `stage::other_pane`).
    /// The shell does what classic's bar does: keep, discard (its Undo) or ask again.
    Config(crate::stage::other_pane::ConfigEdit),
    /// The Allow rules lens (improve 12.4): read the suggestions, or write a rule into the
    /// user config / take it out. The shell runs it on its runtime and answers with
    /// `stage::Input::Allow`. A write only comes from the confirm, by `Ctrl+S`.
    Allow(crate::stage::allow_lens::AllowCmd),
    /// Safe mode: apply this fix after the confirm. The shell reads the file, calls
    /// `QuickFix::render`, writes with `write::write` (backup, atomic) and reloads.
    ApplyQuickFix(crate::model::QuickFix),
}

pub struct ReduceCtx<'a> {
    pub cfg: &'a Config,
    /// Fresh guard for a session now (None = not live).
    pub guard: &'a dyn Fn(&SessionId) -> Option<PtyGuard>,
    /// Whether the session currently shows a decision prompt.
    pub has_decision: &'a dyn Fn(&SessionId) -> bool,
    /// Current view of a session (status, overlay, PRs).
    pub view: &'a dyn Fn(&SessionId) -> Option<SessionView>,
    /// Current terminal text of a session hosted here.
    pub screen: &'a dyn Fn(&SessionId) -> Option<String>,
    pub now: i64,
}

fn overlay_allowed(cfg: &Config, kind: &str) -> bool {
    cfg.overlay.allow.iter().any(|a| a == kind)
}

/// The selected session's view, or a toast saying why there is none.
fn selected_view(st: &mut UiState, ctx: &ReduceCtx) -> Option<SessionView> {
    let v = st.selected.as_ref().and_then(|id| (ctx.view)(id));
    if v.is_none() {
        st.toast = Some(Toast::warn("No session selected"));
    }
    v
}

/// The Slack dialog's start text from the selected session (nothing private: the title and
/// PR numbers only, never a local path). Empty without a session.
pub(crate) fn slack_prefill(v: Option<&SessionView>) -> crate::slack_thread::Prefill {
    let Some(v) = v else {
        return Default::default();
    };
    let title: String = v
        .title
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    let mut thread = format!("Session: {title}\n");
    for p in v.prs.iter().take(5) {
        thread.push_str(&format!("PR: {}#{} ({})\n", p.repo, p.number, p.stage));
    }
    crate::slack_thread::Prefill {
        channel: String::new(),
        root: format!("@Claude {title}"),
        thread: thread.trim_end().to_string(),
    }
}

fn active(status: &str) -> bool {
    matches!(status, "queued" | "spawning" | "running")
}

/// One overlay edit for the selected session, refused in words when config disallows it.
fn overlay(
    st: &mut UiState,
    ctx: &ReduceCtx,
    edit: impl FnOnce(&SessionView) -> OverlayEdit,
) -> Vec<Cmd> {
    let Some(v) = selected_view(st, ctx) else {
        return vec![];
    };
    let edit = edit(&v);
    if !overlay_allowed(ctx.cfg, edit.kind()) {
        return toast(
            st,
            &format!(
                "“{}” is switched off in config (overlay.allow)",
                edit.kind()
            ),
        );
    }
    vec![Cmd::Overlay {
        id: v.facts.id.clone(),
        edit,
    }]
}

const NOT_LIVE: &str = "Terminal not attached here — nothing was sent";

fn flat(st: &UiState) -> Vec<SessionId> {
    crate::view::visible_ids(st)
}

/// Unfold the group a session sits in, so a selection made by a jump is on screen.
fn reveal(st: &mut UiState, id: &SessionId) {
    if let Some(key) = crate::view::group_of(&st.board, id) {
        st.collapsed.remove(&key);
    }
    let mut at = id.clone();
    while let Some(p) = crate::view::parent_of(&st.board, &at) {
        st.folded.remove(&p);
        at = p;
    }
}

/// Number of visible sessions above the header of a folded group that hides the selection.
fn hidden_at(st: &UiState) -> Option<usize> {
    let id = st.selected.as_ref()?;
    let key = crate::view::group_of(&st.board, id)?;
    let mut seen = 0;
    for r in crate::view::fleet_rows_with(&st.board, None, &st.collapsed, &st.folded) {
        if r.id.is_none() && r.key == key {
            return Some(seen);
        }
        seen += usize::from(r.id.is_some());
    }
    None
}

fn select(st: &mut UiState, id: SessionId) {
    reveal(st, &id);
    st.rail_stop = None;
    st.selected = Some(id);
}

/// `Enter` on a table (WP7).
fn table_enter(st: &mut UiState, ctx: &ReduceCtx) -> Vec<Cmd> {
    use crate::table::Primary;
    match crate::table::for_state(st).and_then(|t| t.primary) {
        Some(Primary::Archive(ids)) => {
            // The table follows the marks; without marks it marks what it takes.
            if st.marked.is_empty() {
                st.marked = ids.into_iter().collect();
            }
            reduce_inner(st, Action::Archive, ctx)
        }
        Some(Primary::Open(id)) => {
            select(st, id);
            vec![]
        }
        Some(Primary::Prs) => reduce_inner(st, Action::GoView(crate::registry::ViewId::Prs), ctx),
        None => vec![],
    }
}

/// `j` / `k` on the round-3 rail: sessions and the selectable lines (§4).
fn rail_move(st: &mut UiState, by: i64) {
    use crate::rail::Entry;
    let v = crate::view::rail_entries(st);
    if v.is_empty() {
        return;
    }
    let cur = match (st.rail_stop_active(), &st.selected) {
        (Some(s), _) => v.iter().position(|e| *e == Entry::Stop(s.clone())),
        (None, Some(id)) => v.iter().position(|e| *e == Entry::Session(id.clone())),
        _ => None,
    };
    let n = match cur {
        Some(i) => (i as i64 + by).clamp(0, v.len() as i64 - 1) as usize,
        None => 0,
    };
    match v[n].clone() {
        Entry::Session(id) => {
            st.rail_stop = None;
            st.selected = Some(id);
        }
        // No session stays selected behind a table: session keys have nothing to act on.
        Entry::Stop(s) => {
            st.rail_stop = Some(s);
            st.selected = None;
        }
    }
}

/// Select a session from another view (a row that belongs to it): its group and parents
/// unfold, as for any selection.
pub(crate) fn select_session(st: &mut UiState, id: SessionId) {
    select(st, id);
}

fn toast(st: &mut UiState, m: &str) -> Vec<Cmd> {
    st.toast = Some(Toast::warn(m));
    vec![]
}

/// Pure reducer: side effects are returned as commands.
pub fn reduce(st: &mut UiState, a: Action, ctx: &ReduceCtx) -> Vec<Cmd> {
    reduce_from(st, a, ctx, false)
}

/// [`reduce`]; `palette`: the action was picked in the palette (a session command picked
/// there runs from any view).
fn reduce_from(st: &mut UiState, a: Action, ctx: &ReduceCtx, palette: bool) -> Vec<Cmd> {
    // Stage is the only layout and keeps its focus in `stage_vm`: a classic action (the
    // palette, the menu's session commands) acts on the session the stage has in focus.
    // Without this every such action saw no selection ("No session selected", "Only a cloud
    // session … can be followed", "Claude commands need a live Claude session") even with a
    // session on screen.
    if let Some(id) = crate::stage::session_in_focus(st) {
        st.selected = Some(id);
    }
    let was = st.selected.clone();
    let cmds = match crate::views::reduce(st, &a, ctx, palette) {
        Some(cmds) => cmds,
        None => reduce_inner(st, a, ctx),
    };
    // WP10: the first move by an action ends the start view ("since you left", start pick).
    if st.selected != was {
        st.start_settled = true;
        st.since_left = None;
        on_selection_changed(st);
    }
    crate::textfield::sync(st, ctx.cfg);
    cmds
}

/// Another session is selected (by a key, a click or a repair the app made): its terminal
/// starts at the live tail, the rail follows it, and a search — which belongs to the
/// session it was typed for — is gone.
fn on_selection_changed(st: &mut UiState) {
    st.pick = None;
    st.term_back = 0;
    st.fleet_top = None;
    st.insp_top = 0;
    st.search = LineEdit::default();
    st.search_jump = false;
    st.search_matches.clear();
    st.search_hit = 0;
}

/// Marked sessions that still exist, in board order.
fn marked(st: &UiState) -> Vec<SessionId> {
    crate::view::flat_ids(&st.all)
        .into_iter()
        .filter(|id| st.marked.contains(id))
        .collect()
}

/// Archived sessions below `root` (children, grandchildren, ...), by walking parent links.
fn archived_below(st: &UiState, ctx: &ReduceCtx, root: &SessionId) -> Vec<SessionId> {
    st.archived
        .iter()
        .filter(|id| *id != root)
        .filter(|id| {
            let mut at = (ctx.view)(id).and_then(|v| v.parent);
            for _ in 0..64 {
                match at {
                    Some(p) if &p == root => return true,
                    Some(p) => at = (ctx.view)(&p).and_then(|v| v.parent),
                    None => return false,
                }
            }
            false
        })
        .cloned()
        .collect()
}

/// Safe mode: a session cannot start while the config does not load. The wizard is never
/// opened (and a wizard already open never submits) - the toast names the problem instead.
/// `None` lets the action through.
fn safe_mode_gate(st: &mut UiState, a: &Action) -> Option<Vec<Cmd>> {
    let sm = st.safe_mode.as_mut()?;
    match a {
        Action::OpenWizard(_) | Action::FollowUp => {
            let msg = format!(
                "Safe mode: sessions cannot start until the config is fixed. {}",
                sm.first_line()
            );
            st.toast = Some(Toast::error(msg));
            if matches!(st.mode, Mode::Wizard) {
                st.mode = Mode::Normal;
                st.wizard = None;
            }
            Some(vec![])
        }
        Action::Submit if matches!(st.mode, Mode::Wizard) => {
            let msg = format!(
                "Safe mode: sessions cannot start until the config is fixed. {}",
                sm.first_line()
            );
            st.toast = Some(Toast::error(msg));
            st.mode = Mode::Normal;
            st.wizard = None;
            Some(vec![])
        }
        Action::QuickFix(n) => {
            if sm.pick(usize::from(*n)) {
                let what = sm.pending_fix().map(|f| f.summary).unwrap_or_default();
                st.toast = Some(Toast::warn(format!(
                    "Fix: {what}. Enter applies it, Esc keeps the file as it is."
                )));
            } else {
                st.toast = Some(Toast::warn(format!(
                    "Problem {n} has no certain fix: edit the file (e)"
                )));
            }
            Some(vec![])
        }
        Action::ConfirmFix => match sm.pending_fix() {
            Some(f) => {
                sm.pending = None;
                Some(vec![Cmd::ApplyQuickFix(f)])
            }
            None => {
                st.toast = Some(Toast::warn("No fix is waiting for a confirm"));
                Some(vec![])
            }
        },
        Action::Cancel if sm.pending.is_some() => {
            sm.pending = None;
            st.toast = Some(Toast::ok("Nothing was changed"));
            Some(vec![])
        }
        Action::OpenConfigFile => Some(vec![Cmd::OpenConfigFile(
            sm.problems.iter().find_map(|p| p.line),
        )]),
        _ => None,
    }
}

/// Directories the form offers first: those of earlier new sessions, then the checkouts
/// of the configured repositories and the active profile's working directories.
fn recent_dirs(st: &UiState, cfg: &Config) -> Vec<String> {
    let profile_dirs = neil_core::config::profile(cfg, &st.profile)
        .map(|p| p.work_dirs.clone())
        .unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    for d in st
        .recent_dirs
        .iter()
        .cloned()
        .chain(cfg.repos.iter().filter_map(|r| r.path.clone()))
        .chain(profile_dirs)
    {
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// A form for `w` as the active profile (or `profile`) sees it: only what that profile
/// allows is offered, with its recent repositories and the folders of earlier sessions.
fn fresh_run(
    st: &UiState,
    cfg: &Config,
    w: &neil_core::config::Wizard,
    profile: Option<String>,
) -> WizardRun {
    let mut run = WizardRun::start(w);
    let p = profile.unwrap_or_else(|| st.profile.clone());
    run.profile = Some(p.clone()).filter(|p| !p.is_empty());
    run.recent = crate::recents::for_profile(&st.recent_repos, &p);
    // Configured checkouts: a local session on that repository starts there.
    run.checkouts = cfg
        .repos
        .iter()
        .filter_map(|r| Some((r.slug.to_string(), r.path.clone()?.into())))
        .collect();
    run.recent_dirs = recent_dirs(st, cfg);
    run
}

fn spawn_wizard_id(cfg: &Config) -> String {
    cfg.wizard
        .iter()
        .find(|w| w.run == "spawn")
        .map_or_else(|| "spawn".into(), |w| w.id.clone())
}

/// After an answer was issued for `cur`: go on to the next session that needs you, longest
/// waiting first. The app moved the selection, so answers are held for a moment (`jumped`):
/// a key repeat or a double press cannot answer a prompt nobody has looked at.
fn advance_after(st: &mut UiState, cur: &SessionId) {
    if !(st.advance || matches!(st.mode, Mode::Inbox)) {
        return;
    }
    let order = crate::inbox::order(st);
    if let Some(next) = crate::inbox::next_after(&order, cur).filter(|n| n != cur) {
        select(st, next);
        st.mark_jumped();
        st.advanced_from = Some(cur.clone());
    }
}

/// The session is a row of the queue's "also waiting" section: a cloud session that asks to
/// run something locally. It stays highlighted although no prompt is pending.
fn local_row(st: &UiState, id: &SessionId) -> bool {
    st.cloud_loop.request_of(id).is_some()
        && st.all.find(id).is_some_and(|n| n.state == "cloud_waiting")
}

/// In the inbox an answer only goes to the highlighted row: the selected session, which
/// must be one of the listed ones (its question is the one on screen).
fn inbox_row_is_selected(st: &UiState) -> bool {
    if !matches!(st.mode, Mode::Inbox) {
        return true;
    }
    let order = crate::inbox::order(st);
    st.selected.as_ref().is_some_and(|s| order.contains(s))
}

/// Pin / mute / snooze for every marked session, each through its own `set_overlay`.
fn bulk_overlay(
    st: &mut UiState,
    ctx: &ReduceCtx,
    kind: &str,
    edit: impl FnOnce(&[SessionView]) -> OverlayEdit,
) -> Vec<Cmd> {
    if !overlay_allowed(ctx.cfg, kind) {
        return toast(
            st,
            &format!("“{kind}” is switched off in config (overlay.allow)"),
        );
    }
    let ids = marked(st);
    let views: Vec<SessionView> = ids.iter().filter_map(|id| (ctx.view)(id)).collect();
    if views.is_empty() {
        return toast(st, "No marked session is on the board any more");
    }
    let ids = views.iter().map(|v| v.facts.id.clone()).collect();
    let edit = edit(&views);
    vec![Cmd::Batch(Batch::Overlay { ids, edit })]
}

/// `a` with marks: unarchive when every marked session is archived, else archive the
/// ended ones after one question that also says how many are skipped.
fn bulk_archive(st: &mut UiState, ctx: &ReduceCtx) -> Vec<Cmd> {
    let ids = marked(st);
    let views: Vec<SessionView> = ids.iter().filter_map(|id| (ctx.view)(id)).collect();
    if !views.is_empty() && views.iter().all(|v| v.archived) {
        st.marked.clear();
        return views
            .into_iter()
            .map(|v| Cmd::Unarchive(v.facts.id))
            .collect();
    }
    let ended: Vec<SessionId> = views
        .iter()
        .filter(|v| !v.archived && !active(&v.facts.status))
        .map(|v| v.facts.id.clone())
        .collect();
    let Some(first) = ended.first().cloned() else {
        return toast(
            st,
            "None of the marked sessions has ended — terminate them before archiving",
        );
    };
    st.mode = Mode::Confirm(Confirm {
        kind: ConfirmKind::ArchiveMany,
        id: first,
        ids: ended,
    });
    vec![]
}

fn reduce_inner(st: &mut UiState, a: Action, ctx: &ReduceCtx) -> Vec<Cmd> {
    // The undo offer lives as long as its toast: moving about does not end it, anything
    // else does.
    let offer = st
        .toast
        .as_ref()
        .map(|t| t.undo.clone())
        .unwrap_or_default();
    let keep = !offer.is_empty()
        && matches!(
            a,
            Action::SelectUp | Action::SelectDown | Action::SelectBy(_) | Action::ScrollTerm(_)
        );
    if !keep {
        st.toast = None;
    }
    if st.safe_mode.is_some()
        && let Some(out) = safe_mode_gate(st, &a)
    {
        return out;
    }
    // Round 3: a selected rail line shows its table. `Enter` runs the table's first action
    // (an archive goes through the existing confirm); answers have no session to go to.
    if st.rail_stop_active().is_some() {
        match a {
            Action::AnswerEnter => return table_enter(st, ctx),
            Action::AnswerYes | Action::AnswerNo | Action::AnswerOption(_) => return vec![],
            _ => {}
        }
    }
    // The app just moved the selection: an answer now could hit a session nobody looked at.
    if st.jumped
        && matches!(
            a,
            Action::AnswerYes
                | Action::AnswerNo
                | Action::AnswerEnter
                | Action::AnswerOption(_)
                | Action::LineInput
                | Action::TermFocus
                | Action::Compact
                | Action::Slash(_)
                | Action::SlashLine(_)
                | Action::RefreshContext
        )
    {
        return toast(
            st,
            "The selection just changed — check the session, then answer",
        );
    }
    // History on screen may show an old prompt; an answer would go to the live one.
    if st.term_back > 0
        && matches!(
            a,
            Action::AnswerYes
                | Action::AnswerNo
                | Action::AnswerEnter
                | Action::AnswerOption(_)
                | Action::LineInput
                | Action::Compact
                | Action::Slash(_)
                | Action::SlashLine(_)
                | Action::RefreshContext
        )
    {
        return toast(
            st,
            "The terminal is scrolled back — return to live (End) before answering",
        );
    }
    match a {
        // Handled by `views::reduce` before this; nothing reaches here.
        Action::GoView(_)
        | Action::OpenHit(..)
        | Action::ViewNext
        | Action::ViewPrev
        | Action::ViewBack
        | Action::ListMode
        | Action::Prs(_)
        | Action::Feed(_)
        | Action::Ledger(_)
        | Action::Diary(_)
        | Action::Settings(_) => vec![],
        Action::Refresh => vec![Cmd::Refresh],
        Action::OpenWizard(id) => match ctx.cfg.wizard.iter().find(|w| w.id == id) {
            Some(w) => {
                let run = fresh_run(st, ctx.cfg, w, None);
                st.wizard = Some(run);
                st.input = LineEdit::default();
                st.follow_note.clear();
                // The highlight is this wizard's own: never one left by another list.
                st.choice = 0;
                st.mode = Mode::Wizard;
                vec![]
            }
            None => toast(st, "unknown wizard"),
        },
        // Setup steps that are an integration open its card in the hub (when there is one).
        Action::OpenSetup(Some(step))
            if st.integrations.is_some() && crate::integrations::step_card(step).is_some() =>
        {
            vec![Cmd::OpenIntegrations(crate::integrations::step_card(step))]
        }
        Action::OpenSetup(step) => vec![Cmd::OpenSetup(step)],
        Action::OpenSetupPage(p) => vec![Cmd::OpenSetupPage(p)],
        // The terminal shell opens its own scope wizard layer before it reaches here.
        Action::OpenScopeSetup => vec![],
        // The terminal shell opens its own config sync layer before it reaches here.
        Action::OpenConfigSync => vec![],
        Action::OpenIntegrations(id) => vec![Cmd::OpenIntegrations(id)],
        Action::OpenCharts => vec![Cmd::OpenCharts],
        Action::OpenHome => vec![Cmd::OpenHome("projects")],
        Action::NewProject => vec![Cmd::OpenHome("plan")],
        Action::OpenAccounts => vec![Cmd::OpenHome("accounts")],
        Action::OpenPrompts => vec![Cmd::OpenHome("prompts")],
        Action::OpenOrganize => vec![Cmd::OpenOrganize],
        Action::OpenSlackThread => {
            let v = st.selected.as_ref().and_then(|id| (ctx.view)(id));
            vec![Cmd::OpenSlackThread(slack_prefill(v.as_ref()))]
        }
        Action::OpenCapabilities => {
            st.help = false;
            vec![Cmd::OpenCapabilities]
        }
        Action::OpenCloudGuide => {
            st.help = false;
            st.capabilities = None;
            vec![Cmd::OpenCloudGuide]
        }
        Action::SpawnWithPrompt(text) => {
            let id = spawn_wizard_id(ctx.cfg);
            let Some(w) = ctx.cfg.wizard.iter().find(|w| w.id == id) else {
                return toast(st, "No new-session wizard is configured");
            };
            let run = fresh_run(st, ctx.cfg, w, None);
            st.wizard = Some(run);
            st.input.clear();
            // The text lands in the task step when it is reached, and counts as the task.
            st.follow_task.clone_from(&text);
            st.follow_note = text;
            st.choice = 0;
            st.mode = Mode::Wizard;
            vec![]
        }
        Action::SendFeedback => {
            st.help = false;
            vec![Cmd::OpenFeedback]
        }
        Action::OpenFeedbackDraft(id) => {
            if !st.feedback_drafts.iter().any(|d| d.id == id) {
                return toast(st, "That feedback draft is gone");
            }
            st.mode = Mode::Normal;
            st.help = false;
            vec![Cmd::OpenFeedbackDraft(id)]
        }
        Action::CopyAgentGuide => vec![Cmd::CopyText(crate::configure::AGENT_GUIDE.to_string())],
        Action::OpenHelp => {
            st.capabilities = None;
            st.help = true;
            st.help_query = LineEdit::default();
            st.help_page = 0;
            vec![]
        }
        Action::ConfigureWithClaude(id) => vec![Cmd::ConfigureWithClaude(id)],
        Action::ConfigureWithAgent => vec![Cmd::ConfigureWithAgent],
        Action::OpenDocs(p) => toast(st, &format!("Documented in {p}")),
        Action::AddTool if st.integrations.is_some() => vec![Cmd::OpenAddTool],
        Action::AddTool => toast(st, "Integrations are not available here"),
        Action::OpenConfigFile => vec![Cmd::OpenConfigFile(None)],
        Action::ExplainSetting => vec![Cmd::ExplainSetting],
        Action::CheckConfig => vec![Cmd::CheckConfig],
        Action::ShowPaths => vec![Cmd::ShowPaths],
        Action::DismissSetup => {
            if let Some(s) = st.setup.as_mut() {
                s.dismissed = true;
            }
            st.toast = Some(Toast::ok(
                "Setup hidden. It stays in the palette (Ctrl+P, type setup)",
            ));
            vec![Cmd::DismissSetup]
        }
        Action::QuickFix(_) | Action::ConfirmFix => {
            toast(st, "Quick fixes exist only in safe mode")
        }
        Action::NextNeedsMe => {
            // A filter must never hide something that needs you: drop it and jump.
            if st.board.needs_me.is_empty() && !st.all.needs_me.is_empty() {
                set_query(st, String::new());
            }
            let next = if st.rail.is_empty() {
                st.board.next_needs_me(st.selected.as_ref()).cloned()
            } else {
                // round 3: what needs you, then what is stuck
                crate::rail::next_attention(&st.board.needs_me, &st.rail, st.selected.as_ref())
            };
            if let Some(id) = next {
                select(st, id);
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
                Some(id) => select(st, id.clone()),
                None => st.toast = Some(Toast::warn("no such session on the board")),
            }
            vec![]
        }
        Action::SwitchProfile(_) | Action::ProfilePicker if st.profile_pinned => {
            toast(st, crate::profiles::PINNED_TIP)
        }
        Action::SwitchProfile(name) => {
            if !neil_core::config::profile_names(ctx.cfg).contains(&name) {
                return toast(st, &format!("No profile named “{name}” in config"));
            }
            if name == st.profile {
                let l = crate::profiles::label_of(st, &name);
                st.toast = Some(Toast::ok(format!("New sessions already run as {l}")));
                return vec![];
            }
            vec![Cmd::SwitchProfile(name)]
        }
        Action::ProfilePicker => {
            if !crate::profiles::multi(st) {
                return toast(st, "Only one profile is configured — nothing to switch");
            }
            let cmds = reduce_inner(st, Action::Palette, ctx);
            st.input = crate::profiles::PICKER_QUERY.into();
            cmds
        }
        Action::ToggleProfileFilter => {
            if !crate::profiles::multi(st) {
                return toast(st, "Only one profile is configured — nothing to filter");
            }
            st.profile_only = !st.profile_only;
            vec![Cmd::Refresh]
        }
        Action::OpenClaude => {
            let Some(v) = selected_view(st, ctx) else {
                return vec![];
            };
            match crate::profiles::session_link(&v) {
                Some(link) => vec![Cmd::OpenClaude {
                    link,
                    profile: crate::profiles::label_of(st, &v.profile),
                    by: v.profile.clone(),
                }],
                None => toast(st, crate::profiles::NO_LINK),
            }
        }
        Action::OpenLink(link) => vec![Cmd::OpenClaude {
            link,
            profile: crate::profiles::active_label(st),
            by: st.profile.clone(),
        }],
        Action::OpenClaudeHome => vec![Cmd::OpenClaude {
            link: ClaudeLink::home(),
            profile: crate::profiles::active_label(st),
            by: st.profile.clone(),
        }],
        Action::ToggleUnread => {
            st.filter.unread_only = !st.filter.unread_only;
            vec![Cmd::Refresh]
        }
        Action::ToggleArchived => {
            st.filter.show_archived = !st.filter.show_archived;
            vec![Cmd::Refresh]
        }
        Action::CycleWhere => {
            st.where_filter = st.where_filter.next();
            vec![Cmd::Refresh]
        }
        Action::CycleGroupBy => {
            if st.relevance.is_none() {
                st.toast = Some(Toast::ok("Sidebar groups need rail.relevance = true"));
                return vec![];
            }
            st.group_by = st.group_by.next();
            st.group_by_chosen = true;
            // a group or fold stop of the other mode is gone
            if matches!(
                st.rail_stop,
                Some(crate::rail::Stop::Group(_) | crate::rail::Stop::Fold(_))
            ) {
                st.rail_stop = None;
            }
            st.fleet_top = None;
            st.toast = Some(Toast::ok(format!(
                "Sidebar: grouped by {}",
                st.group_by.word()
            )));
            vec![]
        }
        Action::SelectUp | Action::SelectDown | Action::SelectBy(_) if !st.rail.is_empty() => {
            let by = match a {
                Action::SelectDown => 1,
                Action::SelectUp => -1,
                Action::SelectBy(n) => i64::from(n),
                _ => 0,
            };
            rail_move(st, by);
            vec![]
        }
        Action::SelectUp | Action::SelectDown | Action::SelectBy(_) => {
            let v = flat(st);
            if v.is_empty() {
                return vec![];
            }
            let by = match a {
                Action::SelectDown => 1,
                Action::SelectUp => -1,
                Action::SelectBy(n) => i64::from(n),
                _ => 0,
            };
            let i = st
                .selected
                .as_ref()
                .and_then(|s| v.iter().position(|x| x == s));
            let n = match i {
                Some(i) => (i as i64 + by).clamp(0, v.len() as i64 - 1) as usize,
                None => match hidden_at(st) {
                    // Selection folded away: move from the group header's place.
                    Some(k) if by > 0 => (k as i64 + by - 1).clamp(0, v.len() as i64 - 1) as usize,
                    Some(k) if by < 0 => (k as i64 + by).clamp(0, v.len() as i64 - 1) as usize,
                    _ => 0,
                },
            };
            st.selected = Some(v[n].clone());
            vec![]
        }
        Action::AnswerOption(n) => {
            let Some(id) = st.selected.clone() else {
                return toast(st, "No session selected");
            };
            if !(ctx.has_decision)(&id) {
                return toast(st, "No pending prompt on this session");
            }
            if !inbox_row_is_selected(st) {
                return toast(st, "Pick a session in the list first");
            }
            // Only a number the prompt on screen offers; the orchestrator checks again.
            let offered = (ctx.screen)(&id)
                .and_then(|s| crate::decision::extract(&s))
                .is_some_and(|d| d.has_option(n));
            let Some(digit) = MenuDigit::new(n).filter(|_| offered) else {
                return toast(st, &format!("This prompt has no option {n}"));
            };
            // D1: a digit selects; `Enter` sends what is selected.
            let _ = digit;
            match (ctx.guard)(&id) {
                Some(_) => {
                    st.pick = Some((id, crate::brief::Pick::Option(n)));
                    vec![]
                }
                None => toast(st, NOT_LIVE),
            }
        }
        Action::Palette => {
            st.help = false;
            st.mode = Mode::Palette;
            st.input = LineEdit::default();
            st.choice = 0;
            let sel = st.selected.as_ref().and_then(|id| (ctx.view)(id));
            st.palette = palette::snapshot(st, ctx.cfg, sel.as_ref(), None, ctx.now);
            st.palette_for = st.selected.clone();
            st.search_hits.clear();
            st.search_for.clear();
            vec![]
        }
        Action::Archive if !st.marked.is_empty() => bulk_archive(st, ctx),
        Action::Archive | Action::Terminate => {
            let Some(v) = selected_view(st, ctx) else {
                return vec![];
            };
            let (id, running) = (v.facts.id.clone(), active(&v.facts.status));
            let kind = match a {
                // Unarchiving loses nothing and is undone with the same key: no question.
                Action::Archive if v.archived => {
                    // Archived children come back with it, or stay: ask which.
                    let kids = archived_below(st, ctx, &id);
                    if kids.is_empty() {
                        return vec![Cmd::Unarchive(id)];
                    }
                    st.mode = Mode::Confirm(Confirm {
                        kind: ConfirmKind::Unarchive,
                        id,
                        ids: kids,
                    });
                    return vec![];
                }
                Action::Archive if running => {
                    return toast(st, "Still running — terminate it before archiving");
                }
                Action::Archive => ConfirmKind::Archive,
                _ if !running => return toast(st, "This session has already ended"),
                // A running session can only be stopped by the window that hosts it.
                _ if v.facts.status == "running" && (ctx.guard)(&id).is_none() => {
                    return toast(
                        st,
                        "Terminal not attached here — it cannot be stopped from this window",
                    );
                }
                _ => ConfirmKind::Terminate,
            };
            st.mode = Mode::Confirm(Confirm {
                kind,
                id,
                ids: vec![],
            });
            vec![]
        }
        Action::TogglePin if !st.marked.is_empty() => bulk_overlay(st, ctx, "pin", |vs| {
            OverlayEdit::Pin(!vs.iter().all(|v| v.overlay.pinned))
        }),
        Action::ToggleMute if !st.marked.is_empty() => bulk_overlay(st, ctx, "mute", |vs| {
            OverlayEdit::Mute(!vs.iter().all(|v| v.overlay.muted))
        }),
        Action::Snooze if !st.marked.is_empty() => {
            let now = ctx.now;
            bulk_overlay(st, ctx, "snooze", |vs| {
                let asleep = |v: &SessionView| v.overlay.snooze_until.is_some_and(|t| t > now);
                OverlayEdit::Snooze((!vs.iter().all(asleep)).then_some(3600))
            })
        }
        Action::TogglePin => overlay(st, ctx, |v| OverlayEdit::Pin(!v.overlay.pinned)),
        Action::ToggleMute => overlay(st, ctx, |v| OverlayEdit::Mute(!v.overlay.muted)),
        Action::Snooze => {
            let now = ctx.now;
            overlay(st, ctx, |v| {
                let asleep = v.overlay.snooze_until.is_some_and(|t| t > now);
                OverlayEdit::Snooze((!asleep).then_some(3600))
            })
        }
        Action::SnoozeFor(secs) => overlay(st, ctx, |_| OverlayEdit::Snooze(Some(secs))),
        Action::SnoozeCustom => {
            let Some(v) = selected_view(st, ctx) else {
                return vec![];
            };
            if !overlay_allowed(ctx.cfg, "snooze") {
                return toast(st, "“snooze” is switched off in config (overlay.allow)");
            }
            st.choice = 1;
            // With marks the typed duration applies to every marked session.
            st.bulk_snooze = marked(st);
            // The prompt names its target: with marks, a marked session, not the selected one.
            let id = st
                .bulk_snooze
                .first()
                .cloned()
                .unwrap_or(v.facts.id.clone());
            st.mode = Mode::Snooze {
                buf: LineEdit::default(),
                id,
            };
            vec![]
        }
        Action::FoldTree | Action::UnfoldTree if st.rail_stop_active().is_some() => {
            use crate::rail::Stop;
            let unfold = matches!(a, Action::UnfoldTree);
            match st.rail_stop_active().cloned() {
                // `l` opens the quiet fold for this run; `h` closes it again.
                Some(Stop::Fold(k)) if unfold => {
                    st.rail_open.insert(k);
                }
                // Relevance rail: groups start collapsed; an opened one is remembered.
                Some(Stop::Group(k)) if st.relevance.is_some() => {
                    let h = crate::rail::key_hash(&k);
                    if unfold {
                        st.rail_kept.insert(h);
                    } else if !st.rail_kept.remove(&h) {
                        st.rail_open.remove(&k);
                    }
                }
                Some(Stop::Group(k)) if unfold => {
                    st.collapsed.remove(&k);
                    st.rail_open.insert(k);
                }
                Some(Stop::Group(k)) if !st.rail_open.remove(&k) => {
                    st.collapsed.insert(k);
                }
                _ => {}
            }
            vec![]
        }
        Action::FoldTree | Action::UnfoldTree => {
            let Some(id) = st.selected.clone() else {
                return vec![];
            };
            let group = crate::view::group_of(&st.board, &id);
            let hidden = group.as_ref().is_some_and(|k| st.collapsed.contains(k));
            let kids: Vec<SessionId> = st
                .board
                .find(&id)
                .map(|n| n.children.iter().map(|c| c.id.clone()).collect())
                .unwrap_or_default();
            let folded = st.folded.contains(&id) && !kids.is_empty();
            match a {
                Action::FoldTree if hidden => {}
                Action::FoldTree if !kids.is_empty() && !folded => {
                    st.folded.insert(id);
                }
                Action::FoldTree => match crate::view::parent_of(&st.board, &id) {
                    Some(p) => st.selected = Some(p),
                    None => st.collapsed.extend(group),
                },
                _ if hidden => {
                    if let Some(k) = group {
                        st.collapsed.remove(&k);
                    }
                }
                _ if folded => {
                    st.folded.remove(&id);
                }
                _ => {
                    if let Some(c) = kids.into_iter().next() {
                        st.selected = Some(c);
                    }
                }
            }
            vec![]
        }
        Action::ToggleMark => {
            let Some(id) = st.selected.clone() else {
                return toast(st, "No session selected");
            };
            if !st.marked.remove(&id) {
                st.marked.insert(id);
            }
            // Space walks down the rail, so a run of sessions is marked without `j`.
            reduce_inner(st, Action::SelectDown, ctx)
        }
        Action::ToggleInbox => {
            if matches!(st.mode, Mode::Inbox) {
                st.mode = Mode::Normal;
                return vec![];
            }
            // Only from the plain view: never over a prompt, a wizard or a line being typed.
            if !matches!(st.mode, Mode::Normal) {
                return vec![];
            }
            // A filter must never hide something that needs you (as with `g`).
            if st.board.needs_me.is_empty() && !st.all.needs_me.is_empty() {
                set_query(st, String::new());
            }
            let order = crate::inbox::order(st);
            // Nothing is asking a question, but something else may wait: the queue opens on
            // it (its cloud session first, when it asks to run something locally).
            let extras = crate::needs::extras(st, &|id| (ctx.view)(id), st.hub.data.feed.now);
            let first = order
                .first()
                .cloned()
                .or_else(|| extras.iter().find_map(|x| x.session.clone()));
            let Some(first) = first.or_else(|| st.selected.clone().filter(|_| !extras.is_empty()))
            else {
                return toast(st, "Nothing needs you — all clear");
            };
            st.help = false;
            // Answers go to the live screen: no history, no search while the list is open.
            st.term_back = 0;
            st.search = LineEdit::default();
            st.search_matches.clear();
            st.search_hit = 0;
            st.mode = Mode::Inbox;
            // The list always opens on its top row, the session that waited longest (the
            // header says so). Opening is always held like a move the app made (`jumped`):
            // the overlay just came up over the screen (possibly from `--inbox`, possibly
            // over history that was scrolled back), so no answer lands before it was read.
            if st.selected.as_ref() != Some(&first) {
                select(st, first);
            }
            st.mark_jumped();
            vec![]
        }
        // Skip: on to the next waiting session, nothing is answered. An app-driven move:
        // the full answer hold starts again and the terminal is back at live.
        Action::InboxSkip => {
            if !matches!(st.mode, Mode::Inbox) {
                return vec![];
            }
            st.term_back = 0;
            let order = crate::inbox::order(st);
            let next = match st.selected.as_ref() {
                Some(cur) => crate::inbox::next_after(&order, cur),
                None => order.first().cloned(),
            };
            match next {
                Some(n) => {
                    select(st, n);
                    st.mark_jumped();
                    vec![]
                }
                None => toast(st, "Nothing else is waiting"),
            }
        }
        // Snooze the highlighted row for an hour through the gated overlay verb (the same
        // command `z` issues), then go on like after an answer. Never an answer itself.
        Action::InboxSnooze => {
            if !matches!(st.mode, Mode::Inbox) {
                return vec![];
            }
            // Inside the hold the highlight just moved: a second press would snooze a row
            // nobody has looked at.
            if st.jumped {
                return toast(
                    st,
                    "The selection just changed — check the session, then snooze",
                );
            }
            if !inbox_row_is_selected(st) {
                return toast(st, "Pick a session in the list first");
            }
            let cmds = overlay(st, ctx, |_| OverlayEdit::Snooze(Some(3600)));
            if let (false, Some(cur)) = (cmds.is_empty(), st.selected.clone()) {
                st.term_back = 0;
                let order = crate::inbox::order(st);
                if let Some(n) = crate::inbox::next_after(&order, &cur) {
                    select(st, n);
                    st.mark_jumped();
                }
            }
            cmds
        }
        Action::CopyQuestion => {
            if !matches!(st.mode, Mode::Inbox) {
                return vec![];
            }
            match st.selected.clone().filter(|_| inbox_row_is_selected(st)) {
                Some(id) => vec![Cmd::CopyQuestion(id)],
                None => toast(st, "Pick a session in the list first"),
            }
        }
        Action::CopyMatch => {
            let hit = st.search_matches.get(st.search_hit).copied();
            match (st.selected.clone(), hit) {
                (Some(id), Some(back)) if !st.search.is_empty() => {
                    vec![Cmd::CopyMatch { id, back }]
                }
                _ => toast(st, "No search match to copy"),
            }
        }
        Action::InboxMove(by) => {
            let order = crate::inbox::order(st);
            st.term_back = 0;
            if let Some(id) = crate::inbox::step(&order, st.selected.as_ref(), by) {
                select(st, id);
            }
            vec![]
        }
        Action::RunPlugin { plugin, command } => {
            vec![Cmd::Plugin {
                plugin,
                command,
                session: st.selected.clone(),
            }]
        }
        Action::ToggleNotifyMute => {
            let m = !neil_core::notify_rt::muted();
            neil_core::notify_rt::set_muted(m);
            st.notify_muted = m;
            st.toast = Some(Toast::ok(if m {
                "Desktop notifications muted until restart ([notify] in the config sets it for good)"
            } else {
                "Desktop notifications on"
            }));
            vec![]
        }
        Action::ToggleFocus => {
            let line = if neil_core::focus::until(ctx.now).is_some() {
                match neil_core::focus::stop() {
                    Some(s) => format!("Focus ended. {}: {}", s.title, s.body),
                    None => "Focus ended".to_string(),
                }
            } else {
                let m = ctx.cfg.focus.default_minutes;
                neil_core::focus::start(ctx.now, m);
                format!("Focus for {m} min: only questions get through")
            };
            st.toast = Some(Toast::ok(line));
            vec![]
        }
        Action::TogglePerf => {
            let on = !crate::perf::enabled();
            crate::perf::set_enabled(on);
            st.perf = None;
            st.toast = Some(Toast::ok(if on {
                "Performance overlay on"
            } else {
                "Performance overlay off"
            }));
            vec![]
        }
        Action::ToggleAdvance => {
            st.advance = !st.advance;
            st.toast = Some(Toast::ok(if st.advance {
                "After an answer: go on to the next session that needs you"
            } else {
                "After an answer: stay on the session"
            }));
            vec![]
        }
        Action::FollowUp => {
            let Some(v) = selected_view(st, ctx) else {
                return vec![];
            };
            if active(&v.facts.status) {
                return toast(st, "Follow-up is for sessions that have ended");
            }
            let Some(repo) = v.facts.repo.clone() else {
                return toast(st, "This session has no repository to continue in");
            };
            match crate::next_steps::prefilled_wizard(ctx.cfg, &repo, Some(v.location)) {
                Some(mut run) => {
                    // A follow-up runs as the ended session's profile (same login, same
                    // repository) while that profile is still configured; else the active one.
                    let own = neil_core::config::profile(ctx.cfg, &v.profile).is_some();
                    run.profile = Some(if own {
                        v.profile.clone()
                    } else {
                        st.profile.clone()
                    })
                    .filter(|p| !p.is_empty());
                    // At the task step the input starts with a note on what this follows:
                    // plain text the user sees, edits or deletes before Enter.
                    let at_task = ctx
                        .cfg
                        .wizard
                        .iter()
                        .find(|w| w.id == run.id)
                        .is_some_and(|w| {
                            w.steps
                                .get(run.step)
                                .is_some_and(|s| s.ask == "task" && s.kind != "choice")
                        });
                    st.wizard = Some(run);
                    st.input = LineEdit::default();
                    st.follow_note.clear();
                    if at_task {
                        st.follow_note = crate::next_steps::follow_up_note(&v);
                        st.input = LineEdit::with_text(&st.follow_note, false);
                    }
                    st.choice = 0;
                    st.mode = Mode::Wizard;
                    vec![]
                }
                // A repository the wizard does not list is not carried over: the plain
                // wizard opens instead, to pick one.
                None => {
                    let reduced =
                        reduce_inner(st, Action::OpenWizard(spawn_wizard_id(ctx.cfg)), ctx);
                    st.toast = Some(Toast::warn(format!(
                        "“{repo}” is not in the spawn wizard's list — pick a repository"
                    )));
                    reduced
                }
            }
        }
        Action::OpenPrNum(repo, number) => {
            let Some(v) = selected_view(st, ctx) else {
                return vec![];
            };
            // Only a pull request this session tracks, and only a valid github pull URL.
            let tracked = v.prs.iter().any(|p| p.repo == repo && p.number == number);
            match PrLink::new(&repo, number).filter(|_| tracked) {
                Some(l) => vec![Cmd::OpenPr(l)],
                None => toast(st, "No such pull request on this session"),
            }
        }
        Action::MarkDown | Action::MarkUp => {
            let Some(id) = st.selected.clone() else {
                return toast(st, "No session selected");
            };
            // A range grows: moving never unmarks (Space toggles).
            st.marked.insert(id);
            let step = if a == Action::MarkDown {
                Action::SelectDown
            } else {
                Action::SelectUp
            };
            reduce_inner(st, step, ctx)
        }
        Action::Undo => {
            // The offer is the toast on screen, nothing older.
            if offer.is_empty() {
                return toast(st, "Nothing to undo");
            }
            st.toast = None;
            vec![Cmd::Batch(Batch::Unarchive(offer))]
        }
        Action::SubmitAlt => match std::mem::take(&mut st.mode) {
            // "This one only": the existing single unarchive.
            Mode::Confirm(c) if c.kind == ConfirmKind::Unarchive => vec![Cmd::Unarchive(c.id)],
            other => {
                st.mode = other;
                vec![]
            }
        },
        Action::ToggleNotices => {
            if matches!(st.mode, Mode::Notices) {
                st.mode = Mode::Normal;
                return vec![];
            }
            st.help = false;
            st.mode = Mode::Notices;
            st.choice = 0;
            st.notices_seen = st.notices.iter().map(|n| n.at).max().unwrap_or(0);
            vec![]
        }
        Action::ToggleUpdates => {
            st.help = false;
            crate::updates::toggle(st);
            vec![]
        }
        Action::ToggleArtifacts => {
            st.help = false;
            crate::artifacts::toggle(st);
            vec![]
        }
        // Only an artifact loaded for the active profile, only its rebuilt claude.ai URL.
        Action::OpenArtifact(id) => match crate::artifacts::link_for(st, &id) {
            Some((link, profile)) => vec![Cmd::OpenArtifact { link, profile }],
            None => toast(st, "No such artifact for this profile"),
        },
        Action::ResumeSession(id) => vec![Cmd::Resume(id)],
        a @ (Action::LocalRun
        | Action::LocalSkip
        | Action::LocalResult
        | Action::LocalReturn
        | Action::LocalPreviewClose
        | Action::LocalClose) => crate::view::reduce_local(st, a, ctx),
        a @ (Action::ShellNew
        | Action::ShellClose
        | Action::ShellTab(_)
        | Action::ShellHistory
        | Action::ShellHistoryAct(_)) => crate::shells::reduce(st, a, ctx),
        Action::CloudAttach | Action::CloudTeleport => {
            let Some(v) = selected_view(st, ctx) else {
                return vec![];
            };
            if v.location != neil_core::Location::Cloud || v.cloud_session_id.is_none() {
                return toast(
                    st,
                    "Only a cloud session with a known claude.ai id can be followed",
                );
            }
            if active(&v.facts.status) || v.archived {
                return toast(st, "The session is still running here (or archived)");
            }
            if matches!(a, Action::CloudAttach) && st.attach_unavailable.contains(&v.profile) {
                return toast(
                    st,
                    "Attaching to a cloud session is not enabled for this account: open it on claude.ai or teleport it",
                );
            }
            if matches!(a, Action::CloudAttach) {
                // claude refuses `--cloud <id>` without `-p`: ask for a message to send.
                st.mode = Mode::CloudSend {
                    buf: LineEdit::default(),
                    id: v.facts.id,
                };
                return vec![];
            }
            vec![Cmd::FollowCloud(
                v.facts.id,
                neil_orchestrator::CloudFollow::Teleport,
            )]
        }
        Action::RunWorkflow(name) => {
            st.wf_log_open = true;
            vec![Cmd::RunWorkflow(name)]
        }
        Action::SubPause(id, p) => vec![Cmd::SubPause(id, p)],
        Action::Schedule(name, op) => {
            if op == crate::model::ScheduleOp::RunNow {
                st.wf_log_open = true;
            }
            vec![Cmd::Schedule(name, op)]
        }
        Action::ToggleWfLog => {
            st.wf_log_open = !st.wf_log_open;
            vec![]
        }
        Action::AnuComposeOpen => {
            if st.anu.is_empty() {
                return toast(st, ANU_OFF);
            }
            st.help = false;
            st.mode = Mode::AnuCompose {
                buf: LineEdit::new(true),
            };
            vec![]
        }
        Action::AnuUse(name) => vec![Cmd::Anu(AnuAct::Use(name))],
        Action::AnuNewline => {
            if let Mode::AnuCompose { buf } = &mut st.mode {
                buf.multiline = true;
                buf.insert_text("\n");
            }
            vec![]
        }
        Action::ToolInfo(name) => {
            let line = st.tools.iter().find(|t| t.name == name);
            let text = match line {
                Some(t) => format!(
                    "{}: {} · health check: neil tools test {}",
                    t.name, t.detail, t.name
                ),
                None => format!("{name} is no longer registered"),
            };
            st.toast = Some(Toast {
                ttl_ms: 8000,
                ..Toast::ok(text)
            });
            vec![]
        }
        Action::ToggleTheme => {
            st.light_theme = !st.light_theme;
            vec![]
        }
        Action::ScrollTerm(by) => {
            // Behind the help overlay these keys page the help, nothing else.
            if st.help && matches!(st.mode, Mode::Normal) {
                st.help_page = if -by > 0 {
                    st.help_page.saturating_add(1)
                } else {
                    st.help_page.saturating_sub(1)
                };
                return vec![];
            }
            // The shell clamps to what the terminal actually keeps (`TermSnap::max_back`).
            st.term_back = (st.term_back as i64 + i64::from(by)).clamp(0, 100_000) as usize;
            vec![]
        }
        Action::TermLive => {
            st.term_back = 0;
            vec![]
        }
        Action::EditNote => {
            let Some(v) = selected_view(st, ctx) else {
                return vec![];
            };
            if !overlay_allowed(ctx.cfg, "note") {
                return toast(st, "“note” is switched off in config (overlay.allow)");
            }
            st.mode = Mode::Note {
                buf: LineEdit::with_text(&v.overlay.note.clone().unwrap_or_default(), false),
                id: v.facts.id.clone(),
            };
            vec![]
        }
        Action::AssignTopic | Action::AddLearning => {
            let Some(v) = selected_view(st, ctx) else {
                return vec![];
            };
            let kind = if matches!(a, Action::AssignTopic) {
                crate::model::DiaryInput::Topic
            } else {
                crate::model::DiaryInput::Learning
            };
            let buf = match kind {
                crate::model::DiaryInput::Topic => {
                    crate::views::diary::sessions::topic_line(st, v.facts.id.as_str())
                        .map(|t| t.trim_end_matches(" ?").to_string())
                        .unwrap_or_default()
                }
                _ => String::new(),
            };
            st.mode = Mode::Diary {
                kind,
                buf: LineEdit::with_text(&buf, false),
                id: Some(v.facts.id.clone()),
            };
            vec![]
        }
        Action::OpenMemory => match selected_view(st, ctx) {
            Some(v) => vec![Cmd::OpenMemory(v.facts.id.clone())],
            None => vec![],
        },
        Action::NarroTest | Action::NarroShot => {
            let Some(v) = selected_view(st, ctx) else {
                return vec![];
            };
            if !ctx
                .cfg
                .integrations
                .narro
                .as_ref()
                .is_some_and(|n| n.enabled)
            {
                return toast(
                    st,
                    "Browser checks are off (integrations.narro in neil.toml)",
                );
            }
            let kind = if matches!(a, Action::NarroTest) {
                neil_narro::CheckKind::UiTest
            } else {
                neil_narro::CheckKind::Screenshot
            };
            let id = v.facts.id.clone();
            st.mode = Mode::Narro {
                buf: LineEdit::with_text(
                    &st.narro_url.get(&id).cloned().unwrap_or_default(),
                    false,
                ),
                id,
                kind,
            };
            vec![]
        }
        Action::OpenPr => {
            let Some(v) = selected_view(st, ctx) else {
                return vec![];
            };
            match v.prs.first().and_then(|p| PrLink::new(&p.repo, p.number)) {
                Some(l) => vec![Cmd::OpenPr(l)],
                None => toast(st, "No pull request tracked for this session"),
            }
        }
        Action::ToggleCollapse => {
            let key = st.selected.as_ref().and_then(|id| {
                match (st.group_by, st.relevance, st.rail.get(id)) {
                    (crate::rail::GroupBy::Status, Some(_), Some(f)) => {
                        Some(crate::rail::status_key(f, st.rail_now).to_string())
                    }
                    _ => crate::view::group_of(&st.board, id),
                }
            });
            match key {
                Some(k) => reduce(st, Action::ToggleGroup(k), ctx),
                None => vec![],
            }
        }
        Action::ToggleGroup(key) if st.relevance.is_some() && !st.rail.is_empty() => {
            let h = crate::rail::key_hash(&key);
            if !st.rail_kept.remove(&h) {
                st.rail_kept.insert(h);
            }
            vec![]
        }
        Action::ToggleGroup(key) => {
            let on = !st.collapsed.remove(&key);
            if on {
                st.collapsed.insert(key.clone());
            }
            crate::groups::stored_fold(&key, on)
        }
        Action::GroupNew => crate::groups::new_group(st),
        Action::GroupRename => crate::groups::rename(st),
        Action::GroupDelete => crate::groups::delete(st),
        Action::GroupMoveTo => crate::groups::move_to(st),
        Action::MoveUp => crate::groups::step(st, -1),
        Action::MoveDown => crate::groups::step(st, 1),
        Action::DragArm(id) => {
            crate::groups::arm(st, id);
            vec![]
        }
        Action::DragArmGroup(key) => {
            crate::groups::arm_group(st, key);
            vec![]
        }
        Action::DragOver(t) => {
            crate::groups::over(st, t);
            vec![]
        }
        Action::DragDrop => crate::groups::drop_it(st),
        Action::DragCancel => {
            crate::groups::cancel(st);
            vec![]
        }
        Action::ToggleStable => {
            st.stable = !st.stable;
            rederive(st);
            st.moved.clear();
            st.toast = Some(Toast::ok(if st.stable {
                "Order: by name — rows stay put when a light changes"
            } else {
                "Order: by urgency — what needs you rises to the top"
            }));
            vec![]
        }
        Action::ToggleWhy => {
            st.why = !st.why;
            vec![]
        }
        Action::ToggleInfo => {
            st.info = !st.info;
            vec![]
        }
        Action::WizardBack => {
            let Some(run) = st.wizard.as_mut() else {
                return vec![];
            };
            let Some(w) = ctx.cfg.wizard.iter().find(|w| w.id == run.id) else {
                return vec![];
            };
            let prev = run.back(w).unwrap_or_default();
            // A choice step comes back with the old pick highlighted; text comes back as typed.
            let picks = run.matches(w, ctx.cfg, "");
            st.choice = picks.iter().position(|p| *p == prev).unwrap_or(0);
            st.input = LineEdit::with_text(if picks.is_empty() { &prev } else { "" }, false);
            vec![]
        }
        Action::WizardNewline => {
            let text_step = st
                .wizard
                .as_ref()
                .and_then(|r| Some((r, ctx.cfg.wizard.iter().find(|w| w.id == r.id)?)))
                .and_then(|(r, w)| r.current(w, ctx.cfg))
                .is_some_and(|v| v.kind != "choice");
            if text_step && st.input.as_str().chars().count() < crate::wizard::MAX_TEXT + 1 {
                st.input.multiline = true;
                st.input.insert_text("\n");
            }
            vec![]
        }
        // Right arrow on the directory field: the highlighted folder, ready for the next
        // part of the path.
        Action::WizardDescend => {
            let on_dir = st
                .wizard
                .as_ref()
                .and_then(|r| Some((r, ctx.cfg.wizard.iter().find(|w| w.id == r.id)?)))
                .is_some_and(|(r, w)| crate::wizard::is_dir_step(w, r.step));
            if on_dir {
                let picks = wizard_matches(st, ctx.cfg);
                if let Some(p) = picks.get(st.choice.min(picks.len().saturating_sub(1))) {
                    st.input = LineEdit::with_text(&format!("{}/", p.trim_end_matches('/')), false);
                    st.choice = 0;
                }
            }
            vec![]
        }
        Action::WizardProfile => {
            if st.profiles.len() < 2 {
                return toast(st, "Only one profile is configured");
            }
            let Some(cur) = st.wizard.as_ref().and_then(|r| r.profile.clone()) else {
                return vec![];
            };
            let i = st.profiles.iter().position(|p| p.name == cur).unwrap_or(0);
            let next = st.profiles[(i + 1) % st.profiles.len()].clone();
            let Some(w) = st
                .wizard
                .as_ref()
                .and_then(|r| ctx.cfg.wizard.iter().find(|w| w.id == r.id))
            else {
                return vec![];
            };
            // What a profile allows differs: the answers start over under the new one.
            st.wizard = Some(fresh_run(st, ctx.cfg, w, Some(next.name.clone())));
            st.input = LineEdit::default();
            st.choice = 0;
            toast(st, &format!("Runs as {}", next.label))
        }
        // The commit key (Ctrl+S): every field still open takes its default (the highlighted choice);
        // the first that needs typing stops it and says so.
        Action::WizardStart => {
            let mut cmds = vec![];
            for _ in 0..16 {
                let Some((step, kind)) = st.wizard.as_ref().and_then(|r| {
                    let w = ctx.cfg.wizard.iter().find(|w| w.id == r.id)?;
                    Some((r.step, r.current(w, ctx.cfg)?.kind))
                }) else {
                    break;
                };
                let optional = st.wizard.as_ref().is_some_and(|r| {
                    ctx.cfg
                        .wizard
                        .iter()
                        .find(|w| w.id == r.id)
                        .is_some_and(|w| r.optional(w, step))
                });
                if kind != "choice" && st.input.as_str().trim().is_empty() && !optional {
                    if let Some(m) = crate::wizard::check_state(st, ctx.cfg).message() {
                        st.toast = Some(Toast::warn(m));
                    }
                    break;
                }
                cmds.extend(reduce_inner(st, Action::Submit, ctx));
                let moved = st.wizard.as_ref().is_none_or(|r| r.step != step);
                if !matches!(st.mode, Mode::Wizard) || !moved {
                    break;
                }
            }
            cmds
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
            // A cloud session that asks you to run something locally: Enter opens it.
            if !(ctx.has_decision)(&id)
                && matches!(ans, Answer::Enter)
                && crate::view::local_card_for(st, ctx).is_some()
            {
                return crate::view::reduce_local(st, Action::LocalRun, ctx);
            }
            if !(ctx.has_decision)(&id) && matches!(ans, Answer::Enter) {
                return brief_enter(st, &id, ctx);
            }
            if !(ctx.has_decision)(&id) {
                return toast(st, "No pending prompt on this session");
            }
            if !inbox_row_is_selected(st) {
                return toast(st, "Pick a session in the list first");
            }
            // D1: the first `Enter` selects (the option under the prompt's cursor, else the
            // default); the second sends what is selected.
            if matches!(ans, Answer::Enter) {
                use crate::brief::Pick;
                let Some(guard) = (ctx.guard)(&id) else {
                    return toast(st, NOT_LIVE);
                };
                return match crate::brief::pick_for(&st.pick, Some(&id)) {
                    None => {
                        let d = (ctx.screen)(&id).and_then(|s| crate::decision::extract(&s));
                        let n = d.as_ref().and_then(|d| {
                            d.options
                                .iter()
                                .find(|o| o.current)
                                .or(d.options.first())
                                .map(|o| o.number)
                                .filter(|n| (1..=9).contains(n))
                        });
                        st.pick = Some((id, n.map_or(Pick::Default, Pick::Option)));
                        vec![]
                    }
                    Some(p) => {
                        st.pick = None;
                        let a = match p {
                            Pick::Option(n) => match MenuDigit::new(n).filter(|_| {
                                (ctx.screen)(&id)
                                    .and_then(|s| crate::decision::extract(&s))
                                    .is_some_and(|d| d.has_option(n))
                            }) {
                                Some(d) => Answer::Option(d),
                                None => {
                                    return toast(st, &format!("This prompt has no option {n}"));
                                }
                            },
                            Pick::Default => Answer::Enter,
                        };
                        advance_after(st, &id);
                        vec![Cmd::Answer { guard, a }]
                    }
                };
            }
            // A numbered menu is answered by its numbers (the card offers no yes / no
            // there, and the orchestrator would refuse): say so, send and move nothing.
            if !matches!(ans, Answer::Enter) {
                // No screen to read the prompt from: nothing is sent (fail closed).
                let Some(screen) = (ctx.screen)(&id) else {
                    return toast(st, NOT_LIVE);
                };
                if crate::decision::extract(&screen).is_some_and(|d| !d.options.is_empty()) {
                    return toast(
                        st,
                        "This prompt is a numbered menu — answer with its number or Enter",
                    );
                }
            }
            match (ctx.guard)(&id) {
                Some(guard) => {
                    advance_after(st, &id);
                    vec![Cmd::Answer { guard, a: ans }]
                }
                None => toast(st, NOT_LIVE),
            }
        }
        // Opening only checks that the terminal is hosted here; the guard that carries the
        // line is issued at Enter (a guard taken now would be stale by then).
        // Behind the inbox both only act on the highlighted row, like an answer.
        Action::LineInput
        | Action::TermFocus
        | Action::Compact
        | Action::Slash(_)
        | Action::SlashLine(_)
        | Action::RefreshContext
            if !inbox_row_is_selected(st) =>
        {
            toast(st, "Pick a session in the list first")
        }
        Action::LineInput => match st.selected.clone().filter(|id| (ctx.guard)(id).is_some()) {
            Some(id) => {
                st.mode = Mode::LineInput {
                    buf: LineEdit::default(),
                    id,
                };
                vec![]
            }
            None => toast(st, NOT_LIVE),
        },
        // Terminal focus: keys go to the terminal as typed (the shell encodes and sends
        // them); the live screen is shown, never history.
        Action::TermFocus => match st
            .selected
            .clone()
            .filter(|id| (ctx.guard)(id).is_some() || st.shells.has(id))
        {
            // A shell tab types into that shell; no agent terminal here: the first shell.
            Some(id) if st.shells.selected(&id) == crate::shells::TermTab::History => {
                toast(st, "The history is a list: pick a terminal tab to type")
            }
            Some(id) => {
                if (ctx.guard)(&id).is_none() && st.shells.active(&id).is_none() {
                    let n = st.shells.tabs(&id)[0].n;
                    st.shells
                        .tab
                        .insert(id.clone(), crate::shells::TermTab::Shell(n));
                }
                st.mode = Mode::Terminal { id };
                st.term_back = 0;
                st.help = false;
                vec![]
            }
            None => toast(st, NOT_LIVE),
        },
        Action::TermLeave => {
            if matches!(st.mode, Mode::Terminal { .. }) {
                st.mode = Mode::Normal;
            }
            vec![]
        }
        Action::Compact => match st.selected.as_ref().and_then(|id| (ctx.guard)(id)) {
            Some(guard) => vec![Cmd::Compact { guard }],
            None => toast(st, NOT_LIVE),
        },
        Action::SlashPicker => open_slash_picker(st, ctx),
        Action::Slash(name) => slash_command(st, ctx, &name),
        Action::SlashLine(line) => slash_line(st, ctx, line),
        Action::RefreshContext => match st.selected.as_ref().and_then(|id| (ctx.guard)(id)) {
            Some(guard) => vec![Cmd::SendLine {
                guard,
                line: "/context".into(),
            }],
            None => toast(st, NOT_LIVE),
        },
        Action::Filter => {
            st.mode = Mode::Filter;
            vec![]
        }
        Action::ClearFilter => {
            set_query(st, String::new());
            vec![]
        }
        Action::ChoiceNext | Action::ChoicePrev => {
            let n = match st.mode {
                Mode::Palette => palette_hits(st).len(),
                Mode::Snooze { .. } => crate::duration::SNOOZE_PRESETS.len(),
                Mode::Notices => st.notices.len(),
                Mode::MoveTo { .. } => crate::groups::move_dests(st).len(),
                _ => wizard_matches(st, ctx.cfg).len(),
            };
            if n > 0 {
                let step = if a == Action::ChoiceNext { 1 } else { n - 1 };
                st.choice = (st.choice.min(n - 1) + step) % n;
            }
            vec![]
        }
        Action::PickChoice(c) => match st.mode {
            Mode::Wizard => {
                st.input = LineEdit::with_text(&c, false);
                st.choice = 0;
                reduce_inner(st, Action::Submit, ctx)
            }
            // A preset chip of the snooze prompt.
            Mode::Snooze { ref mut buf, .. } => {
                *buf = LineEdit::with_text(&c, false);
                reduce_inner(st, Action::Submit, ctx)
            }
            // A row of "Move to group…": picked by its label, as the picker draws them.
            Mode::MoveTo { .. } => {
                let Some(i) = crate::groups::move_dests(st)
                    .iter()
                    .position(|(l, _)| *l == c)
                else {
                    return vec![];
                };
                st.choice = i;
                reduce_inner(st, Action::Submit, ctx)
            }
            _ => vec![],
        },
        // A palette row is picked by its place in the list that is on screen, never by
        // its text (a session may be titled like a command).
        Action::PickHit(i) if matches!(st.mode, Mode::Notices) => {
            st.choice = i;
            reduce_inner(st, Action::Submit, ctx)
        }
        Action::PickHit(i) => {
            if !matches!(st.mode, Mode::Palette) {
                return vec![];
            }
            let hit = palette_hits(st).into_iter().nth(i);
            run_palette(st, hit, ctx)
        }
        Action::ToggleHelp => {
            st.help = !st.help;
            st.help_query = LineEdit::default();
            st.help_page = 0;
            vec![]
        }
        Action::SearchOpen => {
            if st.selected.is_none() {
                return toast(st, "No session selected");
            }
            st.mode = Mode::Search;
            st.search = LineEdit::default();
            st.search_matches.clear();
            st.search_hit = 0;
            vec![]
        }
        Action::SearchNext | Action::SearchPrev => {
            if st.search_matches.is_empty() {
                return toast(
                    st,
                    if st.search.is_empty() {
                        "No search yet"
                    } else {
                        "No match to go to"
                    },
                );
            }
            let dir = if matches!(a, Action::SearchNext) {
                1
            } else {
                -1
            };
            st.search_hit = crate::search::step(st.search_hit, st.search_matches.len(), dir);
            st.term_back = crate::search::back_for(st.search_matches[st.search_hit], st.term_rows);
            vec![]
        }
        Action::AttachFiles | Action::AttachClipboard => match st.selected.clone() {
            Some(id) => vec![Cmd::Attach(id, matches!(a, Action::AttachClipboard))],
            None => toast(st, "No session selected"),
        },
        Action::CopyTerm => match st.selected.clone() {
            Some(id) => vec![Cmd::CopyTerm {
                id,
                back: st.term_back,
            }],
            None => toast(st, "No session selected"),
        },
        Action::InspScroll(by) => {
            // Behind the help overlay these keys page the help, nothing else.
            if st.help && matches!(st.mode, Mode::Normal) {
                st.help_page = if by > 0 {
                    st.help_page.saturating_add(1)
                } else {
                    st.help_page.saturating_sub(1)
                };
                return vec![];
            }
            // The shell clamps against the real content (`paging::scroll`) and writes back.
            st.insp_top = (st.insp_top as i64 + i64::from(by)).clamp(0, 100_000) as usize;
            vec![]
        }
        Action::Select(id) if st.jumped && st.advanced_from.as_ref() == Some(&id) => vec![],
        Action::RailStop(stop) => {
            st.rail_stop = Some(stop);
            st.selected = None;
            vec![]
        }
        Action::Select(id) => {
            // A session hidden by the text filter (palette jump) drops the filter.
            if st.board.find(&id).is_none() && st.all.find(&id).is_some() {
                set_query(st, String::new());
            }
            if st.board.find(&id).is_some() {
                select(st, id);
            }
            vec![]
        }
        Action::Cancel if st.drag.is_some() => {
            st.drag = None;
            vec![]
        }
        Action::Cancel => {
            if st.wf_log_open && matches!(st.mode, Mode::Normal) {
                st.wf_log_open = false;
                return vec![];
            }
            // Esc peels one layer: help, then an open prompt, then terminal scrollback,
            // the fleet filter, the marks.
            if st.help && matches!(st.mode, Mode::Normal) && !st.help_query.is_empty() {
                st.help_query = LineEdit::default();
                st.help_page = 0;
                return vec![];
            }
            st.help_page = 0;
            // A list highlight never outlives the list it belonged to.
            st.choice = 0;
            let plain = !st.help && matches!(st.mode, Mode::Normal);
            // D1: a selected answer option is the first layer.
            if (plain || matches!(st.mode, Mode::Inbox)) && st.pick.take().is_some() {
                return vec![];
            }
            if matches!(st.mode, Mode::Search) {
                st.search = LineEdit::default();
                st.search_matches.clear();
                st.search_hit = 0;
            } else if plain && st.term_back == 0 && !st.search.is_empty() {
                st.search = LineEdit::default();
                st.search_matches.clear();
                st.search_hit = 0;
                return vec![];
            }
            if plain && st.term_back > 0 {
                st.term_back = 0;
            } else if !st.help
                && (matches!(st.mode, Mode::Normal | Mode::Filter))
                && !st.query.is_empty()
            {
                set_query(st, String::new());
            } else if plain {
                st.marked.clear();
            }
            st.help = false;
            // A reply being typed leaves to the list it came from; the anu preview goes
            // back to editing the same text.
            st.mode = if let Mode::AnuPreview { text, .. } = &mut st.mode {
                Mode::AnuCompose {
                    buf: LineEdit::with_text(&std::mem::take(text), true),
                }
            } else {
                Mode::Normal
            };
            st.bulk_snooze.clear();
            st.palette.clear();
            st.wizard = None;
            st.input = LineEdit::default();
            vec![]
        }
        Action::Submit => match std::mem::take(&mut st.mode) {
            // A view field commits through `views::reduce`; nothing to do here.
            Mode::ViewEdit => vec![],
            Mode::LineInput { buf, id } => {
                if st.selected.as_ref() != Some(&id) {
                    return toast(st, "Selection changed — line not sent");
                }
                // The same holds as for an answer, checked again at Enter: the line stays.
                if st.jumped || st.term_back > 0 {
                    st.mode = Mode::LineInput { buf, id };
                    return toast(
                        st,
                        if st.jumped {
                            "The selection just changed — check the session, then send"
                        } else {
                            "The terminal is scrolled back — return to live (End) before sending"
                        },
                    );
                }
                // The guard is issued now, for the session on screen.
                match (ctx.guard)(&id) {
                    Some(guard) => vec![Cmd::SendLine {
                        guard,
                        line: buf.text,
                    }],
                    None => {
                        // Nothing was sent: the line stays, to try again or cancel.
                        st.mode = Mode::LineInput { buf, id };
                        toast(st, NOT_LIVE)
                    }
                }
            }
            // Enter keeps the filter and returns to the keys.
            Mode::Filter | Mode::Search => vec![],
            Mode::Narro { buf, id, kind } => {
                let url = buf.as_str().trim().to_string();
                if url.is_empty() {
                    st.mode = Mode::Narro { buf, id, kind };
                    return toast(st, "Type the URL to check (e.g. the session's preview)");
                }
                st.narro_url.insert(id.clone(), url.clone());
                vec![Cmd::Narro { id, kind, url }]
            }
            Mode::Diary { kind, buf, id } => crate::views::diary::submit(st, kind, buf.text, id),
            Mode::GroupName { buf, target } => crate::groups::submit_name(st, buf, target),
            Mode::CloudSend { buf, id } => {
                let message = buf.text.trim().to_string();
                if message.is_empty() {
                    st.mode = Mode::CloudSend { buf, id };
                    return toast(st, "Type the message for the cloud session");
                }
                vec![Cmd::SendCloud { id, message }]
            }
            Mode::MoveTo { ids } => crate::groups::submit_move_to(st, ids),
            Mode::Note { buf, id } => vec![Cmd::Overlay {
                id,
                edit: OverlayEdit::Note(Some(buf.text)),
            }],
            Mode::Confirm(c) => match c.kind {
                // The session's shells stop with it (decision D3).
                ConfirmKind::Archive => {
                    let mut out = crate::shells::close_all(st, [&c.id]);
                    out.push(Cmd::Batch(Batch::Archive(vec![c.id])));
                    out
                }
                ConfirmKind::Terminate => {
                    let mut out = crate::shells::close_all(st, [&c.id]);
                    out.push(Cmd::Terminate(c.id));
                    out
                }
                ConfirmKind::DeleteGroup => crate::groups::confirm_delete(st, &c.id),
                ConfirmKind::Unarchive => vec![Cmd::Batch(Batch::UnarchiveSubtree(c.id))],
                ConfirmKind::ArchiveMany => {
                    st.marked.clear();
                    let mut out = crate::shells::close_all(st, &c.ids);
                    out.push(Cmd::Batch(Batch::Archive(c.ids)));
                    out
                }
                ConfirmKind::Slash(line) => send_slash(st, ctx, &c.id, line),
                ConfirmKind::ApprovePrs(items, skipped) => {
                    // Sent: the marks are done with, whatever the outcome.
                    st.hub.prs.marked.clear();
                    vec![Cmd::ApprovePrs(items, skipped)]
                }
                ConfirmKind::AutoMergePr(t) => vec![Cmd::AutoMergePr(t)],
            },
            Mode::Snooze { buf, id } => {
                // Nothing typed: the highlighted preset. Typed text is never guessed at.
                let presets = crate::duration::SNOOZE_PRESETS;
                let text = if buf.as_str().trim().is_empty() {
                    presets[st.choice.min(presets.len() - 1)].to_string()
                } else {
                    buf.text.clone()
                };
                match crate::duration::parse_duration(&text) {
                    Ok(secs) if !st.bulk_snooze.is_empty() => {
                        vec![Cmd::Batch(Batch::Overlay {
                            ids: std::mem::take(&mut st.bulk_snooze),
                            edit: OverlayEdit::Snooze(Some(secs)),
                        })]
                    }
                    Ok(secs) => vec![Cmd::Overlay {
                        id,
                        edit: OverlayEdit::Snooze(Some(secs)),
                    }],
                    Err(e) => {
                        st.mode = Mode::Snooze { buf, id };
                        toast(st, &e)
                    }
                }
            }
            // Enter in the compose box only asks for the preview; the text stays here
            // until the app answers (`anu_previewed`) or reports why it cannot.
            Mode::AnuCompose { buf } => {
                if buf.as_str().trim().is_empty() {
                    st.mode = Mode::AnuCompose { buf };
                    return toast(st, "Nothing to post — write something first");
                }
                st.mode = Mode::AnuCompose { buf: buf.clone() };
                vec![Cmd::Anu(AnuAct::Preview(buf.text))]
            }
            // The one place a post is emitted: the text and code the preview showed.
            Mode::AnuPreview { text, code, .. } => vec![Cmd::Anu(AnuAct::Post { text, code })],
            Mode::Notices => {
                let hit = st.notices.get(st.choice).map(|n| n.session.clone());
                match hit {
                    Some(id) => reduce_inner(st, Action::Select(id), ctx),
                    None => vec![],
                }
            }
            Mode::Palette => {
                let hit = palette_hits(st).into_iter().nth(st.choice);
                run_palette(st, hit, ctx)
            }
            Mode::Wizard => {
                // Enter on a choice step takes the highlighted match (default: the first).
                // Invalid input is refused in words and stays in the field to be fixed.
                if let Some(msg) = crate::wizard::check_state(st, ctx.cfg).message() {
                    st.mode = Mode::Wizard;
                    st.toast = Some(Toast::warn(msg));
                    return vec![];
                }
                let picks = wizard_matches(st, ctx.cfg);
                let typed = std::mem::take(&mut st.input).text;
                let on_dir = st
                    .wizard
                    .as_ref()
                    .and_then(|r| Some((r, ctx.cfg.wizard.iter().find(|w| w.id == r.id)?)))
                    .is_some_and(|(r, w)| crate::wizard::is_dir_step(w, r.step));
                // On the directory step the typed path is the answer (empty: the default); a
                // row is taken with Right (or a click) and Enter keeps what is in the field.
                let input = match picks.get(st.choice.min(picks.len().saturating_sub(1))) {
                    Some(_) if on_dir => typed,
                    Some(p) => p.clone(),
                    None => typed,
                };
                st.choice = 0;
                let Some(mut run) = st.wizard.take() else {
                    return vec![];
                };
                let Some(w) = ctx.cfg.wizard.iter().find(|w| w.id == run.id) else {
                    return vec![];
                };
                match run.submit(w, ctx.cfg, &input) {
                    Ok(WizardProgress::Next) => {
                        // A note prefilled by a view (PRs: `PR #n: title`) lands in the
                        // task step when it is reached.
                        let task_next = run
                            .current(w, ctx.cfg)
                            .is_some_and(|v| v.prompt == "task" && v.kind != "choice");
                        if task_next && !st.follow_note.is_empty() {
                            st.input = LineEdit::with_text(&st.follow_note, false);
                        }
                        st.wizard = Some(run);
                        st.mode = Mode::Wizard;
                        vec![]
                    }
                    Ok(WizardProgress::Done(r)) => {
                        if let Some(d) = r.dir.as_ref().map(|d| d.display().to_string()) {
                            st.recent_dirs.retain(|x| *x != d);
                            st.recent_dirs.insert(0, d);
                            st.recent_dirs.truncate(crate::wizard::RECENT_SHOWN);
                        }
                        if let Some(repo) = &r.repo {
                            let p = r.profile.clone().unwrap_or_else(|| st.profile.clone());
                            crate::recents::note(&mut st.recent_repos, &p, repo.as_str());
                        }
                        vec![Cmd::Spawn(*r)]
                    }
                    Err(e) => {
                        st.wizard = Some(run);
                        st.mode = Mode::Wizard;
                        st.toast = Some(Toast::warn(e));
                        vec![]
                    }
                }
            }
            Mode::Normal | Mode::Inbox => vec![],
            // Enter belongs to the terminal there: nothing is submitted, focus stays.
            m @ Mode::Terminal { .. } => {
                st.mode = m;
                vec![]
            }
        },
    }
}

const ANU_OFF: &str = "No anu identity for this profile (add one with `neil anu`)";
/// Longest compose text the box takes.
pub(crate) const ANU_MAX_TEXT: usize = 8000;

/// The app's answer to `Cmd::PrTask`: the new-session wizard on `repo` with `text` waiting in
/// its task step (it counts as the task; the user sees and edits it, and picks local or
/// cloud on the wizard's own steps). Refused with a toast when the repository left the config.
pub fn pr_task_ready(st: &mut UiState, cfg: &Config, repo: &str, text: String) {
    let Some(mut run) = crate::next_steps::prefilled_wizard(cfg, repo, None) else {
        st.toast = Some(Toast::warn("This repository is not in the config"));
        return;
    };
    run.profile = Some(st.profile.clone()).filter(|p| !p.is_empty());
    st.wizard = Some(run);
    st.input.clear();
    st.follow_task.clone_from(&text);
    st.follow_note = text;
    st.choice = 0;
    st.mode = Mode::Wizard;
}

/// The app's answer to `AnuAct::Preview(text)`: show the preview, but only while the
/// compose box still holds exactly that text (an edit meanwhile asks again at Enter).
pub fn anu_previewed(st: &mut UiState, text: String, code: String, render: String) {
    // The Stage layout's composer is a dialog (B53).
    if crate::stage::anu::previewed(st, &text, &code, &render) {
        return;
    }
    if matches!(&st.mode, Mode::AnuCompose { buf } if buf.as_str() == text) {
        st.mode = Mode::AnuPreview { text, code, render };
    }
}

/// A session Neil can type into whose agent is Claude: the only place slash commands apply.
fn slash_target(st: &UiState, ctx: &ReduceCtx) -> Option<SessionId> {
    let id = st.selected.clone()?;
    let v = (ctx.view)(&id)?;
    (v.agent == neil_core::local::Agent::Claude && (ctx.guard)(&id).is_some()).then_some(id)
}

const NOT_CLAUDE: &str = "Claude commands need a live Claude session you can type into";

/// "Claude commands": the palette with `/` typed.
fn open_slash_picker(st: &mut UiState, ctx: &ReduceCtx) -> Vec<Cmd> {
    if slash_target(st, ctx).is_none() {
        return toast(st, NOT_CLAUDE);
    }
    let sel = st.selected.as_ref().and_then(|id| (ctx.view)(id));
    st.help = false;
    st.mode = Mode::Palette;
    st.input = LineEdit::with_text("/", false);
    st.choice = 0;
    st.palette = palette::snapshot(st, ctx.cfg, sel.as_ref(), None, ctx.now);
    st.palette_for = st.selected.clone();
    st.search_hits.clear();
    st.search_for.clear();
    vec![]
}

/// A chosen command: ask first when it cannot be undone, open the prompt filled with
/// `/name ` when it takes arguments, else send it.
fn slash_command(st: &mut UiState, ctx: &ReduceCtx, name: &str) -> Vec<Cmd> {
    let Some(id) = slash_target(st, ctx) else {
        return toast(st, NOT_CLAUDE);
    };
    let cmd = if st.slash_for.as_ref() == Some(&id) {
        crate::slash::find(&st.slash, name).cloned()
    } else {
        crate::slash::find(&crate::slash::builtins(), name).cloned()
    };
    let line = format!("/{name}");
    match cmd {
        Some(c) if c.danger.is_some() => {
            st.mode = Mode::Confirm(Confirm {
                kind: ConfirmKind::Slash(line),
                id,
                ids: vec![],
            });
            vec![]
        }
        Some(c) if c.takes_args() => {
            st.mode = Mode::LineInput {
                buf: LineEdit::with_text(&format!("{line} "), false),
                id,
            };
            vec![]
        }
        _ => send_slash(st, ctx, &id, line),
    }
}

/// A line typed after `/` in the palette: dangerous names still ask first.
fn slash_line(st: &mut UiState, ctx: &ReduceCtx, line: String) -> Vec<Cmd> {
    let Some(id) = slash_target(st, ctx) else {
        return toast(st, NOT_CLAUDE);
    };
    let name = line
        .trim_start_matches('/')
        .split_whitespace()
        .next()
        .unwrap_or("");
    if crate::slash::danger_of(name).is_some() {
        st.mode = Mode::Confirm(Confirm {
            kind: ConfirmKind::Slash(line),
            id,
            ids: vec![],
        });
        return vec![];
    }
    send_slash(st, ctx, &id, line)
}

/// The same checks as Enter in the line prompt: selection unchanged, live terminal, guard
/// issued now.
fn send_slash(st: &mut UiState, ctx: &ReduceCtx, id: &SessionId, line: String) -> Vec<Cmd> {
    if st.selected.as_ref() != Some(id) {
        return toast(st, "Selection changed — line not sent");
    }
    if st.jumped {
        return toast(
            st,
            "The selection just changed — check the session, then send",
        );
    }
    if st.term_back > 0 {
        return toast(
            st,
            "The terminal is scrolled back — return to live (End) before sending",
        );
    }
    match (ctx.guard)(id) {
        Some(guard) => vec![Cmd::SendLine { guard, line }],
        None => toast(st, NOT_LIVE),
    }
}

fn palette_hits(st: &UiState) -> Vec<palette::PaletteItem> {
    palette::hits(st)
}

/// Close the palette and run the picked entry like the key it stands for.
fn run_palette(st: &mut UiState, hit: Option<palette::PaletteItem>, ctx: &ReduceCtx) -> Vec<Cmd> {
    st.mode = Mode::Normal;
    st.input = LineEdit::default();
    st.choice = 0;
    st.palette.clear();
    st.search_hits.clear();
    st.search_for.clear();
    let listed_for = st.palette_for.take();
    match hit {
        // A session command was listed for the session selected when the palette opened.
        Some(i)
            if (i.detail == "session"
                || matches!(i.action, Action::Slash(_) | Action::SlashLine(_)))
                && st.selected != listed_for =>
        {
            toast(
                st,
                "The selection changed while the palette was open — nothing was done",
            )
        }
        Some(i) => reduce_from(st, i.action, ctx, true),
        None => toast(st, "No matching command"),
    }
}

fn wizard_matches(st: &UiState, cfg: &Config) -> Vec<String> {
    let Some(run) = st.wizard.as_ref() else {
        return vec![];
    };
    cfg.wizard
        .iter()
        .find(|w| w.id == run.id)
        .map(|w| run.matches(w, cfg, st.input.as_str()))
        .unwrap_or_default()
}

/// Set the fleet filter and re-derive the shown board and selection at once.
pub fn set_query(st: &mut UiState, q: String) {
    st.query = LineEdit::with_text(&q, false);
    refilter(st);
}

/// Re-derive the shown board after the filter text changed.
pub fn refilter(st: &mut UiState) {
    rederive(st);
    // A changed query puts the best hit (the first row) under the selection.
    if !st.query.is_empty()
        && let Some(first) = crate::view::visible_ids(st).into_iter().next()
        && st.selected.as_ref() != Some(&first)
    {
        st.selected = Some(first);
        st.mark_jumped();
    }
}

/// The search index changed under a standing query: re-rank, keep the selection.
pub fn rerank(st: &mut UiState) {
    rederive(st);
}

/// Shown board = all sessions, narrowed by the text filter, in the chosen order.
fn rederive(st: &mut UiState) {
    let mut b = crate::rail_search::filter(&st.all, st.query.as_str(), &st.search_idx);
    if st.stable {
        crate::view::sort_stable(&mut b);
    }
    st.board = b;
    // A filter or order change that moves the selection is an app-driven move: hold answers.
    // (The very first selection of an empty state is `set_board`'s business.)
    let had = st.selected.is_some();
    if crate::view::ensure_selection(st) && had {
        st.mark_jumped();
    }
}

/// Take a freshly built board. Rows that changed place because their light changed are
/// remembered in `moved` so the rail can mark them instead of shuffling silently.
pub fn set_board(st: &mut UiState, all: Board) {
    let before = crate::view::fleet_rows(&st.board, None);
    let was = st.selected.clone();
    // The stored fold of user groups: follow it when it changed (a local unfold by a jump
    // stays until the stored state moves).
    let stored = |b: &Board| -> BTreeSet<String> {
        b.groups
            .iter()
            .filter(|g| g.user.is_some() && g.collapsed)
            .map(|g| g.key.clone())
            .collect()
    };
    let (was_folded, now_folded) = (stored(&st.all), stored(&all));
    for k in was_folded.difference(&now_folded) {
        st.collapsed.remove(k);
    }
    st.collapsed
        .extend(now_folded.difference(&was_folded).cloned());
    st.all = all;
    if !st.since_left_done && !st.rail.is_empty() {
        st.since_left_done = true;
        st.since_left = crate::rail::since_left(&st.rail);
    }
    rederive(st);
    if was.is_some() && st.selected != was {
        st.mark_jumped();
        st.term_back = 0;
        st.fleet_top = None;
        st.insp_top = 0;
    }
    // The inbox is a list of what needs you: when the highlighted session stopped needing
    // you (it was answered), the list moves on to the next one — held like any move the
    // app makes — instead of leaving an answer key over a row that is not waiting.
    if matches!(st.mode, Mode::Inbox)
        && st
            .selected
            .as_ref()
            .is_none_or(|s| !st.board.needs_me.contains(s) && !local_row(st, s))
        && let Some(first) = {
            // The next one in inbox order (longest waiting), after where the highlight was.
            let order = crate::inbox::order(st);
            match was.as_ref() {
                Some(w) => crate::inbox::next_after(&order, w),
                None => order.first().cloned(),
            }
        }
    {
        select(st, first);
        st.mark_jumped();
        st.term_back = 0;
    }
    if st.selected != was {
        on_selection_changed(st);
    }
    // Marks and folds of sessions that left the board go with them.
    let all = &st.all;
    st.marked.retain(|id| all.find(id).is_some());
    st.folded.retain(|id| all.find(id).is_some());
    let after = crate::view::fleet_rows(&st.board, None);
    let moved: Vec<SessionId> = after
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let id = r.id.as_ref()?;
            let j = before.iter().position(|b| b.id.as_ref() == Some(id))?;
            (j != i && before[j].light != r.light).then(|| id.clone())
        })
        .collect();
    if !moved.is_empty() {
        st.moved = moved;
    }
}

/// Text typed while in a text mode (or behind the help overlay): inserted at the caret of the
/// focused field, replacing a selection (`textfield`).
pub fn type_text(st: &mut UiState, text: &str) {
    if matches!(st.mode, Mode::ViewEdit) {
        crate::views::edit_paste(st, text);
        return;
    }
    crate::textfield::type_text(st, text);
}

/// A backspace in the focused text field.
pub fn backspace(st: &mut UiState) {
    if matches!(st.mode, Mode::ViewEdit) {
        let b = crate::keymap::KeyChord::plain("backspace");
        crate::views::edit_key(st, &b, None);
        return;
    }
    crate::textfield::backspace(st);
}

/// `Enter` on a brief without a question (§3.3): the primary of the selected session, through
/// an existing path (a wizard, a confirm, a browser page). Nothing is sent to a session.
fn brief_enter(st: &mut UiState, id: &SessionId, ctx: &ReduceCtx) -> Vec<Cmd> {
    use crate::brief::Primary;
    let p = st
        .brief_primary
        .as_ref()
        .filter(|(s, _)| s == id)
        .map(|(_, p)| p.clone());
    match p {
        Some(Primary::CreatePr { repo, branch }) => {
            match crate::model::CompareLink::new(&repo, &branch) {
                Some(l) => vec![Cmd::OpenCompare(l)],
                None => toast(st, "This branch name cannot be opened on GitHub"),
            }
        }
        Some(Primary::FixCi { repo, number }) => {
            if crate::next_steps::prefilled_wizard(ctx.cfg, &repo, None).is_none() {
                return toast(st, "This repository is not in the config");
            }
            st.toast = Some(Toast::ok("Reading the failing check…"));
            vec![Cmd::PrTask {
                kind: crate::views::prs::TaskKind::FixCi,
                repo,
                number,
            }]
        }
        Some(Primary::Act(a)) => reduce_inner(st, a, ctx),
        None => toast(st, "No pending prompt on this session"),
    }
}
