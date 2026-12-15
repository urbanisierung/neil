use crate::lineedit::LineEdit;
use crate::wizard::WizardRun;
use neil_board::{Board, BoardFilter, SessionView};
use neil_core::{Light, RepoSlug, SessionId};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default)]
pub enum Mode {
    #[default]
    Normal,
    /// Typing a line for session `id`. No guard is held while typing: it is issued at
    /// Enter, and only while `id` is still the selected session.
    LineInput {
        buf: LineEdit,
        id: SessionId,
    },
    Wizard,
    /// Terminal focus: every key goes straight to session `id`'s terminal (encoded as an
    /// xterm would) until the leave key (`Action::TermLeave`). Entered only while `id` is
    /// live and selected; a selection change leaves it.
    Terminal {
        id: SessionId,
    },
    /// Typing a fleet filter (`UiState::query`); the board narrows as you type.
    Filter,
    /// Command palette: `UiState::input` is the query, `UiState::choice` the highlighted hit.
    Palette,
    /// Editing the personal note of a session.
    Note {
        buf: LineEdit,
        id: SessionId,
    },
    /// A yes / no question before something that cannot be undone from here.
    Confirm(Confirm),
    /// Typing a message for cloud session `id` (`claude -p "<message>" --cloud <id>`).
    /// Nothing is sent until Enter.
    CloudSend {
        buf: LineEdit,
        id: SessionId,
    },
    /// Typing a snooze duration (`90m`, `2h`, `3d`) for a session.
    Snooze {
        buf: LineEdit,
        id: SessionId,
    },
    /// Typing / confirming the URL of a browser check (Narro) for session `id`. Nothing runs
    /// until Enter; the URL is never picked by Neil.
    Narro {
        buf: LineEdit,
        id: SessionId,
        kind: neil_narro::CheckKind,
    },
    /// Notification trace: what Neil told you and when; `UiState::choice` is the row.
    Notices,
    /// Inbox: what needs you across the fleet, longest waiting first. The highlighted
    /// row is the selected session; only its question is answerable.
    Inbox,
    /// Typing a search over the terminal history (`UiState::search`).
    Search,
    /// Writing a post for anu.network (multi-line; `Shift+Enter` breaks the line). `Enter`
    /// only asks the app for a preview: nothing is posted from here.
    AnuCompose {
        buf: LineEdit,
    },
    /// The app's rendered preview of `text` (redaction notes and confirm `code` included).
    /// Only `Enter` here posts, with exactly this text and code; `Esc` goes back to editing.
    AnuPreview {
        text: String,
        code: String,
        render: String,
    },
    /// A `LineEdit` of the current view is in edit (its list filter, a form field): every
    /// key goes to it (`views::edit_key`) until it commits or cancels.
    ViewEdit,
    /// Typing a topic path or a learning (`DiaryInput`) for session `id` (hub plan 3 §3.6).
    /// Nothing is stored until Enter.
    Diary {
        kind: DiaryInput,
        buf: LineEdit,
        id: Option<SessionId>,
    },
    /// Typing the title of a user group (new, or a rename). Nothing is stored until Enter.
    GroupName {
        buf: LineEdit,
        target: GroupTarget,
    },
    /// "Move to group…": `UiState::choice` picks among `move_dests`; applies to `ids`.
    MoveTo {
        ids: Vec<SessionId>,
    },
}

/// What a [`Mode::GroupName`] prompt names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupTarget {
    /// A new group; these sessions move into it.
    New(Vec<SessionId>),
    Rename(i64),
}

/// Where a drag would drop (the rail's own drag; see `docs/design/sidebar.md` 3.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropTarget {
    /// A group header (by rail key).
    Header(String),
    /// Before this session row.
    Before(SessionId),
}

/// A drag in progress on the rail: armed by `mousedown`, started by moving over a target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drag {
    /// Sessions that move (the marked ones when the pressed row is marked, else the row).
    pub ids: Vec<SessionId>,
    /// Dragging a user group header (its rail key) instead of sessions.
    pub header: Option<String>,
    pub over: Option<DropTarget>,
    pub started: bool,
}

/// What a [`Mode::Diary`] prompt is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiaryInput {
    /// `area / topic`.
    Topic,
    /// One line; `rule: …` / `todo: …` set the kind.
    Learning,
    /// New text of learning `id`.
    EditLearning(i64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfirmKind {
    Archive,
    Terminate,
    /// Archive every marked session that has ended (`Confirm::ids`).
    ArchiveMany,
    /// `a` on an archived session whose children are archived too (`Confirm::ids`): bring
    /// back the whole subtree (`y`) or only this one (`t`).
    Unarchive,
    /// Delete the user group of session `Confirm::id` (its sessions are kept).
    DeleteGroup,
    /// A slash command that cannot be undone: the line is sent on yes (`Confirm::id` is the
    /// session it was chosen for).
    Slash(String),
    /// PRs view: approve these pull requests (`Confirm::id` is unused). Each is pinned to
    /// the head commit the user saw.
    /// PRs to approve, and marked ones that will not be (`repo#n: reason`).
    ApprovePrs(Vec<crate::views::prs::PrTarget>, Vec<String>),
    /// PRs view: enable auto-merge on this pull request of the user's own (`Confirm::id`
    /// is unused).
    AutoMergePr(crate::views::prs::PrTarget),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    pub kind: ConfirmKind,
    pub id: SessionId,
    /// Bulk confirm: every session the answer applies to (empty for a single one).
    pub ids: Vec<SessionId>,
}

/// One notification Neil sent (OS), for the in-app trace. No free text from the
/// terminal: only which session, through which bridge, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub session: SessionId,
    pub at: i64,
    pub bridge: String,
    pub reason: String,
}

/// One anu.network identity of the active profile as the window lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnuLine {
    pub name: String,
    pub handle: Option<String>,
    pub active: bool,
}

/// What the anu compose flow asks the app to do. `Post` is only ever emitted from
/// `Mode::AnuPreview`, carrying the text and confirm code that preview showed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnuAct {
    /// Make the active identity the one posts go out as (local file write).
    Use(String),
    /// Render the preview of this compose text (no network). Answered through
    /// `actions::anu_previewed` (or a toast with the error; the text stays in compose).
    Preview(String),
    /// Post the confirmed text; the outcome comes back as a toast.
    Post { text: String, code: String },
}

/// A pull-request address that may be handed to the system browser. It can only be built
/// from a valid `owner/name` slug and a number, so the URL is always
/// `https://github.com/<owner>/<name>/pull/<n>` — never free text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrLink {
    repo: RepoSlug,
    number: u64,
}

impl PrLink {
    pub fn new(repo: &str, number: u64) -> Option<Self> {
        Some(Self {
            repo: repo.parse().ok()?,
            number: (number > 0).then_some(number)?,
        })
    }
    pub fn url(&self) -> String {
        format!("https://github.com/{}/pull/{}", self.repo, self.number)
    }
    pub fn label(&self) -> String {
        format!("{}#{}", self.repo, self.number)
    }
}

/// A claude.ai address that may be handed to the system browser. It can only be built by
/// `neil_core::claude_ai` (the one place those URLs are made): the session page
/// `https://claude.ai/code/session_…` of a well-formed id, or the session list
/// `https://claude.ai/code`. Never free text, never another host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaudeLink {
    url: String,
}

impl ClaudeLink {
    /// The page of one cloud session (`None` for anything that is not a valid id).
    pub fn session(cloud_session_id: &str) -> Option<Self> {
        neil_core::claude_ai::session_url(cloud_session_id).map(|url| Self { url })
    }
    /// The page of one cloud routine (`None` for anything that is not a valid trigger id).
    pub fn routine(trigger_id: &str) -> Option<Self> {
        neil_core::claude_ai::routine_url(trigger_id).map(|url| Self { url })
    }
    /// A Claude Code project page you declared (`[[project]] url`): `None` unless it is an
    /// `https://claude.ai/code/…` link ([`neil_core::claude_ai::check_project_url`]).
    pub fn project(url: &str) -> Option<Self> {
        neil_core::claude_ai::project_url(url).map(|url| Self { url })
    }
    /// The session list of whoever is signed in to the browser.
    pub fn home() -> Self {
        Self {
            url: neil_core::claude_ai::home_url(),
        }
    }
    pub fn url(&self) -> String {
        self.url.clone()
    }
    /// A session page (not the list).
    pub fn is_session(&self) -> bool {
        self.url != neil_core::claude_ai::home_url()
    }
}

/// Everything Neil ever hands to the system browser: a GitHub pull request or a claude.ai
/// page, each only from its validating constructor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserLink {
    Pr(PrLink),
    Claude(ClaudeLink),
    Compare(CompareLink),
    /// A claude.ai artifact page (`artifacts::ArtifactLink`, rebuilt from the id).
    Artifact(crate::artifacts::ArtifactLink),
    /// An address from the user's own text (a note's line): `https` only ([`WebLink`]).
    Web(WebLink),
    /// A GitHub issue (`IssueLink`).
    Issue(IssueLink),
    /// A GitHub Actions run page (`/actions/runs/<id>`), built from a slug and a run id.
    Run(RunLink),
    /// A plugin item's page (an external activity row).
    Item(ItemLink),
}

/// An `https://` address from text the user wrote, checked once: a host, no user or password,
/// no space or control character, at most 2048 bytes, nothing that looks like a secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebLink {
    url: String,
}

impl WebLink {
    pub fn new(u: &str) -> Option<Self> {
        Self::is_valid(u).then(|| Self { url: u.to_string() })
    }
    pub fn is_valid(u: &str) -> bool {
        let Some(rest) = u.strip_prefix("https://") else {
            return false;
        };
        let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
        u.len() <= 2048
            && !auth.is_empty()
            && !auth.contains('@')
            && !auth.starts_with(['.', ':'])
            && auth
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'))
            && !u.chars().any(|c| c.is_whitespace() || c.is_control())
            && !neil_core::plan::looks_secret(u)
    }
    pub fn url(&self) -> String {
        self.url.clone()
    }
}

/// An issue address that may be handed to the system browser: built from a valid slug and
/// a positive number only, so the URL is always `https://github.com/<owner>/<name>/issues/<n>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueLink {
    repo: RepoSlug,
    number: u64,
}

impl IssueLink {
    pub fn new(repo: &str, number: u64) -> Option<Self> {
        Some(Self {
            repo: repo.parse().ok()?,
            number: (number > 0).then_some(number)?,
        })
    }
    pub fn url(&self) -> String {
        format!("https://github.com/{}/issues/{}", self.repo, self.number)
    }
}

/// A workflow run page: `https://github.com/<owner>/<name>/actions/runs/<id>`, only from a
/// valid slug and a positive id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunLink {
    repo: RepoSlug,
    run: u64,
}

impl RunLink {
    pub fn new(repo: &str, run: u64) -> Option<Self> {
        Some(Self {
            repo: repo.parse().ok()?,
            run: (run > 0).then_some(run)?,
        })
    }
    pub fn url(&self) -> String {
        format!("https://github.com/{}/actions/runs/{}", self.repo, self.run)
    }
}

/// `https://github.com/<owner>/<name>/actions/runs/<id>` with a valid slug and a positive id.
pub fn is_github_run_url(u: &str) -> bool {
    let Some(rest) = u.strip_prefix("https://github.com/") else {
        return false;
    };
    let p: Vec<&str> = rest.split('/').collect();
    matches!(p.as_slice(), [o, n, "actions", "runs", id]
        if format!("{o}/{n}").parse::<RepoSlug>().is_ok()
            && id.bytes().all(|b| b.is_ascii_digit())
            && id.parse::<u64>().is_ok_and(|n| n > 0))
}

/// The page of a plugin item: `https://` only, no user or password, no whitespace, nothing
/// that looks like a secret, at most 2 KiB. The host was checked against the plugin's
/// manifest when the item was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemLink(String);

impl ItemLink {
    pub fn new(url: &str) -> Option<Self> {
        Self::is_valid(url).then(|| Self(url.to_string()))
    }
    pub fn url(&self) -> String {
        self.0.clone()
    }
    pub fn is_valid(u: &str) -> bool {
        let host = (u.strip_prefix("https://"))
            .and_then(|r| r.split(['/', '?', '#']).next())
            .unwrap_or("");
        !host.is_empty()
            && !host.contains('@')
            && u.len() <= 2048
            && !u.chars().any(|c| c.is_whitespace() || c.is_control())
            && !neil_core::plan::looks_secret(u)
    }
}

/// GitHub's "open a pull request" form for a branch (`/compare/<branch>?expand=1`): the
/// person fills and submits it there; Neil writes nothing. Built from a valid slug and a
/// branch of plain git ref characters only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompareLink {
    repo: RepoSlug,
    branch: String,
}

impl CompareLink {
    pub fn new(repo: &str, branch: &str) -> Option<Self> {
        let ok = !branch.is_empty()
            && branch.len() <= 200
            && !branch.contains("..")
            && !branch.starts_with(['/', '-', '.'])
            && !branch.ends_with(['/', '.'])
            && branch
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'));
        Some(Self {
            repo: repo.parse().ok()?,
            branch: ok.then(|| branch.to_string())?,
        })
    }
    pub fn url(&self) -> String {
        format!(
            "https://github.com/{}/compare/{}?expand=1",
            self.repo, self.branch
        )
    }
}

impl BrowserLink {
    pub fn url(&self) -> String {
        match self {
            Self::Pr(l) => l.url(),
            Self::Claude(l) => l.url(),
            Self::Compare(l) => l.url(),
            Self::Artifact(l) => l.url(),
            Self::Web(l) => l.url(),
            Self::Issue(l) => l.url(),
            Self::Run(l) => l.url(),
            Self::Item(l) => l.url(),
        }
    }
    /// The last check before a URL leaves the app: a github pull URL of a valid slug and
    /// number, or a URL `neil_core::claude_ai` accepts. Anything else is refused.
    pub fn checked_url(&self) -> Option<String> {
        let u = self.url();
        let ok = match self {
            Self::Pr(_) => is_github_pull_url(&u),
            Self::Claude(_) => {
                neil_core::claude_ai::is_claude_ai_url(&u)
                    || neil_core::claude_ai::check_project_url(&u).is_ok()
            }
            Self::Compare(l) => CompareLink::new(&l.repo.to_string(), &l.branch).is_some(),
            Self::Artifact(_) => crate::artifacts::ArtifactLink::is_valid(&u),
            Self::Web(_) => WebLink::is_valid(&u),
            Self::Issue(l) => IssueLink::new(&l.repo.to_string(), l.number).is_some(),
            Self::Run(_) => is_github_run_url(&u),
            Self::Item(_) => ItemLink::is_valid(&u),
        };
        ok.then_some(u)
    }
}

/// `https://github.com/<owner>/<name>/pull/<n>` with a valid slug and a positive number.
pub fn is_github_pull_url(u: &str) -> bool {
    let Some(rest) = u.strip_prefix("https://github.com/") else {
        return false;
    };
    let mut parts = rest.split('/');
    match (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) {
        (Some(o), Some(n), Some("pull"), Some(num), None) => {
            format!("{o}/{n}").parse::<RepoSlug>().is_ok()
                && num.bytes().all(|b| b.is_ascii_digit())
                && num.parse::<u64>().is_ok_and(|n| n > 0)
        }
        _ => false,
    }
}

/// One registered CLI tool as the UI lists it (`neil tools`; read-only here).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolLine {
    pub name: String,
    /// Purpose, exposure and pattern counts (`tools::summary` in the app).
    pub detail: String,
}

/// A scheduled workflow as the palette shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScheduleLine {
    pub name: String,
    pub enabled: bool,
    /// Next run, already formatted (`2026-12-03 08:30 Europe/Berlin`), or why there is none.
    pub next: String,
}

/// A `[[subscription]]` as the palette shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubLine {
    pub id: String,
    pub paused: bool,
    /// `github · acme/api · 3 events` (and the last error, if any), already formatted.
    pub detail: String,
}

/// What the palette asks of a schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleOp {
    RunNow,
    Enable,
    Disable,
}

impl UiState {
    /// The selected rail line that is not a session; only while no session is selected
    /// (any code that selects a session ends it).
    pub fn rail_stop_active(&self) -> Option<&crate::rail::Stop> {
        self.rail_stop.as_ref().filter(|_| self.selected.is_none())
    }
}

/// Which sessions the rail lists (round 3 §3.2 rail head; click cycles).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Where {
    #[default]
    All,
    Local,
    Cloud,
}

impl Where {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Local,
            Self::Local => Self::Cloud,
            Self::Cloud => Self::All,
        }
    }

    /// The session is shown under this filter.
    pub fn keeps(self, v: &neil_board::SessionView) -> bool {
        let cloud = v.location == neil_core::Location::Cloud || v.discovered;
        match self {
            Self::All => true,
            Self::Local => !cloud,
            Self::Cloud => cloud,
        }
    }
}

/// The rail head count (round 3 §3.2): "63 · local 9 · cloud 54", the shown part in front.
pub fn where_label(w: Where, counts: (usize, usize)) -> String {
    let (local, cloud) = counts;
    match w {
        Where::All if local == 0 || cloud == 0 => format!("{}", local + cloud),
        Where::All => format!("{} · local {local} · cloud {cloud}", local + cloud),
        Where::Local => format!("local {local} of {}", local + cloud),
        Where::Cloud => format!("cloud {cloud} of {}", local + cloud),
    }
}

#[derive(Debug, Default)]
pub struct UiState {
    /// The one age clock (stage-spec §7.1, I22): unix seconds at 10 s steps, written by the one
    /// app timer only when the step changes; 0 before the first tick. View-models make age
    /// texts from this, never from the wall clock (`stage::age`).
    pub stage_clock: i64,
    /// The queue and Neil's own state of it (stage-spec §3): opened, skipped, put off, the
    /// filters. `stage::queue::refresh` writes the queue on a data change, never per frame.
    pub stage: crate::stage::queue::StageData,
    /// What is on the stage and its input state (stage-spec §2, §10): written only by the
    /// stage reducer (`stage::event`), only on a change.
    pub stage_vm: crate::stage::StageVm,
    /// Rail head filter and the (local, cloud) counts it is computed from (§3.2).
    pub where_filter: Where,
    pub where_counts: (usize, usize),
    /// Unarchived sessions the profile scope hides from every list (the Sessions lens says so).
    pub scope_hidden: usize,
    /// Footer source ages (WP8), from `neil_core::sync_status`, refreshed at 1 Hz.
    pub source_ages: Vec<(String, neil_core::sync_status::Tone)>,
    /// The last good check per source, unix seconds (stage-spec §7.1): the Line makes
    /// `cloud 12s` and the `stale:` chips from it and `stage_clock`. Written with
    /// `source_ages`, only when it changed.
    pub source_as_of: crate::stage::reach::SourceAsOf,
    /// Why the newest cloud read failed, when it did (already redacted by the source): the
    /// words of the watch pane's stale strip (§8.2). `None`: it did not fail.
    pub source_why_cloud: Option<String>,
    /// Round 3 WP10: "since you left", shown once per start above the first selection's
    /// center; `None` once the selection moved (or nothing changed).
    pub since_left: Option<String>,
    /// The first board of this start was read (`since_left` is computed from it once).
    pub since_left_done: bool,
    /// The user acted since the start: the start pick (WP10) no longer moves by itself.
    pub start_settled: bool,
    /// The answer option selected on the QUESTION card and not sent yet (D1). Cleared when
    /// the selection moves, by `Esc`, and when it is sent.
    pub pick: Option<(SessionId, crate::brief::Pick)>,
    /// What `Enter` does on the selected session's brief, set when its detail loads.
    pub brief_primary: Option<(SessionId, crate::brief::Primary)>,
    /// Last URL checked per session (prefills the next browser check; this window only).
    pub narro_url: std::collections::HashMap<SessionId, String>,
    /// Registered CLI tools (palette "Tool: …" entries).
    pub tools: Vec<ToolLine>,
    /// anu.network identities of the active profile (palette "Post to anu" / "anu: use
    /// identity …"; refreshed by the shell like `tools`).
    pub anu: Vec<AnuLine>,
    /// Sessions left by a restart that can be resumed: (id, title) (palette "Resume session: …").
    pub resumable: Vec<(SessionId, String)>,
    /// Profiles whose account cannot attach to an existing cloud session (claude said so).
    pub attach_unavailable: Vec<String>,
    /// The start-up offer to resume was shown once.
    pub resume_offered: bool,
    /// Runnable workflows without required inputs (palette "Run workflow: …").
    pub workflows: Vec<String>,
    /// Scheduled workflows (palette "Schedule: …" entries with the next run).
    pub schedules: Vec<ScheduleLine>,
    /// Subscriptions (palette "Subscription: pause / resume …").
    pub subs: Vec<SubLine>,
    /// Live workflow log (newest last) and whether its overlay is open.
    pub wf_log: Vec<String>,
    pub wf_log_open: bool,
    /// The board as shown (narrowed by `query`).
    pub board: Board,
    /// The board before the text filter; counts in the top bar come from here.
    pub all: Board,
    /// Fleet text filter (title / repo / state), case-insensitive.
    pub query: LineEdit,
    /// Prepared search text per session (built with the board read, off the UI thread).
    pub search_idx: std::sync::Arc<crate::rail_search::Index>,
    /// LLM usage counts per session and hour for the last 24 h, from local transcripts
    /// (not auth tokens; Neil never reads those).
    pub tokens: std::sync::Arc<std::collections::HashMap<SessionId, Vec<(i64, u64)>>>,
    /// Highlighted wizard choice (index into the choices matching the input).
    pub choice: usize,
    pub selected: Option<SessionId>,
    pub filter: BoardFilter,
    pub mode: Mode,
    pub wizard: Option<WizardRun>,
    /// Recent repository picks per profile (`recents.rs`), newest first.
    pub recent_repos: crate::recents::Recents,
    /// Working directories of recent new sessions, newest first (this run only).
    pub recent_dirs: Vec<String>,
    /// Text buffer while `Mode::Wizard`.
    pub input: LineEdit,
    pub toast: Option<Toast>,
    /// The last reply of a cloud session to a message sent from here (`Cmd::SendCloud`).
    pub cloud_reply: Option<(SessionId, String)>,
    /// Keyboard help overlay.
    pub help: bool,
    /// Search text typed into the help overlay, and the page shown (`help.rs`).
    pub help_query: LineEdit,
    pub help_page: usize,
    /// The note a follow-up prefilled into the wizard's task input (`next_steps.rs`): the
    /// untouched note alone is not a task.
    pub follow_note: String,
    /// The prefilled note is itself the task (the cloud guide's test prompt), not a mere
    /// reference to edit.
    pub follow_task: String,
    /// Collapsed fleet groups (by group key).
    pub collapsed: BTreeSet<String>,
    /// Fleet order: by name (rows never move when a light changes) instead of by urgency.
    pub stable: bool,
    /// Sessions whose row just moved because their light changed (marked briefly).
    pub moved: Vec<SessionId>,
    /// What the open palette lists (taken when it opened; see `palette::snapshot`).
    pub palette: Vec<crate::palette::PaletteItem>,
    /// The session that was selected when the palette opened: its "session" commands were
    /// listed for that one and run for no other.
    pub palette_for: Option<SessionId>,
    /// Slash commands found for the session `slash_for` (built-ins first); scanned by the
    /// detail loader on a blocking thread, never by the reducer.
    pub slash: Vec<crate::slash::SlashCmd>,
    pub slash_for: Option<SessionId>,
    /// Search-everything hits (PRs, Feed, Diary…) for the query `search_for`, put here by the
    /// shell when its off-thread search finishes; listed after the commands and sessions.
    pub search_hits: Vec<crate::palette::PaletteItem>,
    pub search_for: String,
    /// The selection was just moved by the app, not by you (the selected session left
    /// the board): answers are held back for a moment so a key cannot land on a session
    /// you were not looking at.
    pub jumped: bool,
    /// Bumped on EVERY app-driven selection move: the shell restarts the full hold
    /// whenever it changes (see [`hold_step`]).
    pub jump_seq: u64,
    /// The session an answer just advanced away from: a click on it during the hold
    /// (the bubbling click of the card's own button) must not pull the selection back.
    pub advanced_from: Option<SessionId>,
    /// Inspector shows the rule trace ("why is it in this state?").
    pub why: bool,
    /// Sessions whose child sessions are folded away in the rail.
    pub folded: BTreeSet<SessionId>,
    /// Sessions marked for a bulk action (`Space`).
    pub marked: BTreeSet<SessionId>,
    /// A rail drag in progress (armed or started).
    pub drag: Option<Drag>,
    /// Sessions that are archived (they sit in the "Archived" drawer of the rail).
    pub archived: BTreeSet<SessionId>,
    /// Rail scrolled by the wheel: index of the first row shown. `None` = the page that
    /// holds the selection. Any selection change returns to `None`.
    pub fleet_top: Option<usize>,
    /// Round-3 rail facts of the last board read ([`crate::rail::facts`]); empty = tree rail.
    pub rail: std::sync::Arc<crate::rail::Facts>,
    /// Time of the last board read (unix s): the rail's ages are computed against it, so
    /// the rail changes at most with a board read (round 3 §5.1).
    pub rail_now: i64,
    /// Selected rail line that is not a session (the center shows its table, WP7).
    pub rail_stop: Option<crate::rail::Stop>,
    /// Groups whose quiet fold `l` opened for this run.
    pub rail_open: BTreeSet<String>,
    /// `[rail]` relevance (ACTIVE section, collapsed groups); `None` = groups open.
    pub relevance: Option<crate::rail::Relevance>,
    /// Groups opened on the relevance rail ([`crate::rail::key_hash`] of the key); kept in
    /// the view preferences across restarts.
    pub rail_kept: BTreeSet<u64>,
    /// How the groups under ACTIVE are split (`rail.group_by`, then the sidebar switch).
    pub group_by: crate::rail::GroupBy,
    /// The user switched it: remembered in the view preferences, wins over the config.
    pub group_by_chosen: bool,
    /// Rail height in logical px (set by the shell; 0 = unknown).
    pub rail_px: f32,
    /// "Seen" times kept in memory (D18); written with the next board sync.
    pub seen_mem: std::collections::BTreeMap<SessionId, i64>,
    /// Seen times not yet written (drained by the board sync).
    pub seen_flush: Vec<(SessionId, i64)>,
    /// Terminal scrolled back by this many lines (0 = live tail).
    pub term_back: usize,
    /// Rows the last snapshot of the terminal in the pane in focus drew (0: none yet); set
    /// by the window, read to place a search match in the view (`search::back_for`).
    pub term_rows: usize,
    /// Light theme instead of dark.
    pub light_theme: bool,
    /// Feedback drafts agents left (`neil feedback draft`), oldest first; they wait in the
    /// needs-me queue until the user opens or discards them.
    pub feedback_drafts: Vec<neil_runner::feedback::AgentDraft>,
    /// Notification trace as listed while it is open (newest first).
    pub notices: Vec<Notice>,
    /// Timestamp of the newest notification the trace has shown (bell badge counts newer).
    pub notices_seen: i64,
    /// The Updates drawer (workflow results and subscription events).
    pub updates: crate::updates::State,
    /// The Artifacts drawer and the loaded artifacts of the active profile.
    pub artifacts: crate::artifacts::State,
    /// Auto-advance: after an answer the selection moves to the next session that needs
    /// you (always on while the inbox is open). The answer hold applies after the move.
    pub advance: bool,
    /// Since when each needs-you session has been waiting (unix secs; fed by the shell).
    pub inbox_waits: std::collections::BTreeMap<SessionId, i64>,
    /// `Shift+Z` with marks: the sessions the typed duration applies to.
    pub bulk_snooze: Vec<SessionId>,
    /// Inspector paged by the wheel / keys: index of the first inspector line shown
    /// (see `paging.rs`). Reset when the selection changes.
    pub insp_top: usize,
    /// Search over the selected session's terminal history (kept after `Enter`).
    pub search: LineEdit,
    /// Logical window width (px at 100 % zoom): wraps the text fields (`textfield::cols`).
    pub win_w: f32,
    /// Logical window height (px at 100 % zoom): the page of a lens (`stage::lens::fit_page`).
    pub win_h: f32,
    /// Matches as `back` offsets, newest first; refreshed by the shell, never by keys.
    pub search_matches: Vec<usize>,
    /// Current match (index into `search_matches`).
    pub search_hit: usize,
    /// The query changed: the shell jumps to the first match once it has them.
    pub search_jump: bool,
    /// Configured profiles in display order (`profiles::tags`; set by the shell once).
    pub profiles: Vec<crate::profiles::ProfileTag>,
    /// The active profile: new sessions run under it (the orchestrator's, mirrored here).
    pub profile: String,
    /// Fleet narrowed to sessions of the active profile.
    pub profile_only: bool,
    /// The Left column and the session list narrowed to one declared Claude Code project
    /// (`[[project]]` name); `None`: all. Set from the palette, not kept across runs.
    pub project_filter: Option<String>,
    /// Running as `--instance NAME`: pinned to one profile, so switching is off.
    pub profile_pinned: bool,
    /// The performance overlay's latest sample (`None` while it is off).
    pub perf: Option<crate::perf::PerfStats>,
    /// Palette commands contributed by enabled plugins granted `palette`.
    pub plugin_commands: Vec<PluginCommand>,
    /// First-run setup as the shell knows it. `None` (the default) leaves the setup palette
    /// group, the top-bar badge and the setup empty states out entirely.
    pub setup: Option<SetupInfo>,
    /// The config failed to load: sessions cannot start (onboarding S06).
    pub safe_mode: Option<SafeMode>,
    /// Desktop notifications are muted until restart (the palette toggle; the runtime flag
    /// is `neil_core::notify_rt::muted`). The stage's Line has a chip for it.
    pub notify_muted: bool,
    /// The integrations hub as the shell knows it. `None` (the default): no hub, no palette
    /// entries, no top-bar pill.
    pub integrations: Option<crate::integrations::HubInfo>,
    /// The "What can I do" overlay while it is open.
    pub capabilities: Option<crate::capabilities::CapUi>,
    /// The "Try cloud discovery" guide (`cloud_guide.rs`).
    pub cloud_guide: Option<crate::cloud_guide::CloudGuide>,
    /// The memory overlay (read-only) while it is open.
    pub memory: Option<crate::views::diary::memory::MemoryUi>,
    /// The "Send feedback to Neil" dialog while it is open.
    pub feedback: Option<crate::feedback::FeedbackUi>,
    /// The "Organize sessions" overlay while it is open (`organize.rs`).
    pub organize: Option<crate::organize::OrganizeUi>,
    /// The "Post to Slack thread" dialog while it is open (`slack_thread.rs`).
    pub slack_thread: Option<crate::slack_thread::SlackThreadUi>,
    /// The charts overlay while it is open.
    pub charts: Option<crate::chart::ChartsUi>,
    /// Session info panel (`Shift+S`) instead of the inspector.
    pub info: bool,
    /// Newest `/context` report read off each session's screen, and when.
    pub ctx_seen: std::collections::HashMap<SessionId, crate::info::SeenContext>,
    /// Files staged for the next message and images found in sessions' output
    /// (`attach.rs`).
    pub attach: crate::attach::Tray,
    /// The view on screen (hub plan 3 §3.1) and the one before it (`` ` `` returns).
    pub view: crate::registry::ViewId,
    pub prev_view: crate::registry::ViewId,
    /// State and data of the views other than Sessions (Sessions is the fields above).
    /// Kept for the life of the process: nothing reloads on a switch.
    pub hub: crate::views::Hub,
    /// Cloud to local hand-off: request card, local terminal tab, result preview.
    pub cloud_loop: crate::view::CloudLoop,
    /// Manual shell tabs of the sessions (`shells.rs`); the PTYs live in the GUI.
    pub shells: crate::shells::Shells,
    // Enterprise tracks (docs/design/enterprise/PLAN.md, Phase 0 seams); filled by B and C.
    /// B1: the local sessions `claude agents --json` lists.
    pub local_agents: Vec<LocalAgent>,
    /// B2: whether the cloud session list can be read.
    pub cloud_list_state: CloudListState,
    /// C1: Neil's link rows, by local session.
    pub links: std::collections::BTreeMap<SessionId, Vec<Link>>,
}

/// B1: one row of `claude agents --json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalAgent {
    pub session_id: Option<SessionId>,
    pub title: String,
    pub kind: String,
    pub status: String,
    /// The working directory (`cwd`); the row names its last part.
    pub cwd: String,
    /// The last line of its transcript (bounded tail read off-thread); may be empty.
    pub last: String,
}

/// B2: the state of the cloud session list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CloudListState {
    Ok,
    /// The organization refused it; `as_of` is the unix time of the last good poll.
    Refused {
        reason: String,
        as_of: i64,
    },
    /// This claude version cannot list cloud sessions.
    Unsupported,
    #[default]
    Unknown,
}

/// C1: a row of Neil's links table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Link {
    pub other_id: String,
    /// teleport, from_pr or manual.
    pub kind: String,
    pub created_at: i64,
    /// This session is the one the link made (it was started from `other_id`): its child.
    pub child: bool,
}

/// A palette command a plugin contributed (from its manifest; listing it never calls
/// into the plugin).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginCommand {
    pub plugin: String,
    pub command: String,
    pub title: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    /// Confirmation of something that happened.
    Ok,
    /// Nothing happened, by design (not live, no prompt, ...).
    Warn,
    /// A command was refused or failed.
    Error,
}

/// Transient feedback line. Auto-dismisses; errors stay longest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub kind: ToastKind,
    pub text: String,
    pub ttl_ms: u32,
    /// Sessions an archive just moved to the drawer: the undo key restores exactly these,
    /// while this toast is alive. Empty = no undo offered.
    pub undo: Vec<SessionId>,
}

impl Toast {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            kind: ToastKind::Ok,
            text: text.into(),
            ttl_ms: 2500,
            undo: vec![],
        }
    }
    pub fn warn(text: impl Into<String>) -> Self {
        Self {
            kind: ToastKind::Warn,
            text: text.into(),
            ttl_ms: 4000,
            undo: vec![],
        }
    }
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            kind: ToastKind::Error,
            text: text.into(),
            ttl_ms: 8000,
            undo: vec![],
        }
    }
    pub fn class(&self) -> &'static str {
        match self.kind {
            ToastKind::Ok => "ok",
            ToastKind::Warn => "warn",
            ToastKind::Error => "error",
        }
    }
}

/// Raw per-session data for the center pane and inspector (read-only DB / orchestrator reads).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionDetail {
    /// This process hosts the session's terminal (answers and lines are possible).
    pub live: bool,
    /// Oldest first.
    pub events: Vec<neil_core::Event>,
    pub prs: Vec<PrInfo>,
    pub now: i64,
    /// Why the session is in its state (rule engine explanation, newest transition last).
    pub why: Why,
    /// Configured environment the session was started in (`None`: not recorded).
    pub environment: Option<String>,
    /// This session's tokens per hour over the last 24 h: `(hour start, tokens)`, oldest
    /// first, hours without use left out. Cache reads are not counted.
    pub usage: Vec<(i64, u64)>,
}

/// The rule engine's explanation of a session, as plain data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Why {
    /// `(from, to, rule, expr)` for every state change.
    pub trace: Vec<(String, String, String, String)>,
    /// `(rule, expr, outcome)` evaluated for the last event.
    pub considered: Vec<(String, String, Result<bool, String>)>,
    pub queues: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrInfo {
    pub repo: String,
    pub number: u64,
    pub stage: String,
    pub light: Light,
    pub problems: Vec<String>,
    pub updated_at: i64,
    /// From the last PR snapshot; `None` = not known.
    pub checks: Option<String>,
    pub approved: Option<bool>,
    pub review_requested: Option<bool>,
    pub auto_merge: Option<bool>,
    pub mergeable: Option<String>,
    pub draft: Option<bool>,
    /// From the last PR snapshot (older snapshots lack them: `None`).
    pub title: Option<String>,
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
    pub head_ref: Option<String>,
    pub checks_failing: Option<u32>,
    /// (name, bucket) per CI check from the last snapshot.
    pub check_runs: Vec<(String, String)>,
}

impl Default for PrInfo {
    fn default() -> Self {
        Self {
            repo: String::new(),
            number: 0,
            stage: String::new(),
            light: Light::Unknown,
            problems: vec![],
            updated_at: 0,
            checks: None,
            approved: None,
            review_requested: None,
            auto_merge: None,
            mergeable: None,
            draft: None,
            title: None,
            additions: None,
            deletions: None,
            head_ref: None,
            checks_failing: None,
            check_runs: vec![],
        }
    }
}

/// Terminal snapshot: styled HTML for the pane, plain text for prompt extraction.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TermSnap {
    /// Styled HTML (`neil_vt::html`); empty when [`Self::grid`] is given.
    pub html: String,
    /// The cells of the view, for the terminal surface (painted, no DOM per cell).
    pub grid: Option<std::sync::Arc<neil_vt::grid::Grid>>,
    /// Always the live screen (bottom), also while `html` shows scrollback.
    pub text: String,
    /// Lines the view is scrolled back, and how far it can go.
    pub back: usize,
    pub max_back: usize,
}

impl TermSnap {
    /// Rows the view draws (pinned to the pane's bottom).
    pub fn rows(&self) -> usize {
        match &self.grid {
            Some(g) => g.rows.len(),
            None => crate::search::rows_of(&self.html),
        }
    }
}

/// The snapshot to paint: only one taken for the session that is selected now. For a tick
/// after a selection change the last snapshot still belongs to the previous session — its
/// terminal and its prompt must not show (or be answerable) under the new one.
pub fn snap_for<'a>(
    snap: Option<&'a (SessionId, TermSnap)>,
    selected: Option<&SessionId>,
) -> Option<&'a TermSnap> {
    snap.filter(|(id, _)| Some(id) == selected).map(|(_, t)| t)
}

/// Length of one shell tick for the timers, from the time that really passed: at least the
/// nominal tick, at most 250 ms — a slow tick counts as slow, but the 0.8 s hold still
/// spans several ticks, so a frame is painted before answers are released.
pub fn tick_dt(elapsed_ms: u128) -> u32 {
    elapsed_ms.clamp(40, 250) as u32
}

/// Whether two board reads show the same sessions: field by field. It compared two
/// `Debug` strings of the whole fleet (megabytes at 2000 sessions) on every board read.
pub fn same_views(a: &[SessionView], b: &[SessionView]) -> bool {
    a == b
}

/// Whether two board reads differ only in session ages that still read the same
/// ([`fmt_age`]: "<1m", "7m", "3h", "2d"). Ages grow every second, so without this every
/// 1 Hz board read was a change and repainted the window although nothing shown moved.
/// The caller still stores the new read (silently), so exact ages are never stale.
pub fn same_shown_views(a: &[SessionView], b: &[SessionView]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x == y || same_but_age(x, y))
}

fn same_but_age(x: &SessionView, y: &SessionView) -> bool {
    // Exhaustive on purpose: a new field fails to compile here until it is compared.
    let SessionView {
        facts:
            neil_rules::SessionFacts {
                id,
                repo,
                status,
                state,
                light,
                age_secs,
                unread,
                context,
                blocked_children,
            },
        parent,
        title,
        overlay,
        prs,
        archived,
        attention,
        profile,
        cloud_session_id,
        location,
        work_dir,
        checkout,
        clone_plan,
        agent,
        discovered,
        branch,
        subagents,
        status_child,
        last_change,
        last_seen,
    } = x;
    let f = &y.facts;
    age_shown(*age_secs) == age_shown(f.age_secs)
        && *id == f.id
        && *repo == f.repo
        && *status == f.status
        && *state == f.state
        && *light == f.light
        && *unread == f.unread
        && *context == f.context
        && *blocked_children == f.blocked_children
        && *parent == y.parent
        && *title == y.title
        && *overlay == y.overlay
        && *prs == y.prs
        && *archived == y.archived
        && *attention == y.attention
        && *profile == y.profile
        && *cloud_session_id == y.cloud_session_id
        && *location == y.location
        && *work_dir == y.work_dir
        && *checkout == y.checkout
        && *clone_plan == y.clone_plan
        && *agent == y.agent
        && *discovered == y.discovered
        && *branch == y.branch
        && *subagents == y.subagents
        && *status_child == y.status_child
        && *last_change == y.last_change
        && *last_seen == y.last_seen
}

/// Seconds until [`fmt_age`] of an age `secs` old prints something else.
pub fn age_flip_in(secs: u64) -> u64 {
    match secs {
        0..60 => 60 - secs,
        60..3600 => 60 - secs % 60,
        3600..86400 => 3600 - secs % 3600,
        _ => 86400 - secs % 86400,
    }
}

/// The bucket [`fmt_age`] shows for an age (equal buckets print the same text).
pub fn age_shown(secs: u64) -> (u8, u64) {
    match secs {
        0..60 => (0, 0),
        60..3600 => (1, secs / 60),
        3600..86400 => (2, secs / 3600),
        _ => (3, secs / 86400),
    }
}

/// The notice when the config (or `NEIL_LAYOUT`) asks for the classic layout, which is gone
/// (PLAN 17.3): the window opens Stage and says so once.
pub const CLASSIC_GONE: &str =
    "The classic layout is gone: Neil opens Stage. Remove `layout = \"classic\"` from [global].";

/// Whether the config or `NEIL_LAYOUT` asks for the classic layout. The key is a no-op now
/// (Stage is the only layout); this only decides the one notice at start.
pub fn classic_asked(cfg: &neil_core::config::Config) -> bool {
    classic_in(
        cfg.global.layout,
        std::env::var("NEIL_LAYOUT").ok().as_deref(),
    )
}

/// [`classic_asked`] without the environment: `NEIL_LAYOUT` wins when it names a layout.
pub fn classic_in(cfg: neil_core::config::UiLayout, env: Option<&str>) -> bool {
    match env.map(str::trim) {
        Some(e) if e.eq_ignore_ascii_case("classic") => true,
        Some(e) if e.eq_ignore_ascii_case("stage") => false,
        _ => cfg == neil_core::config::UiLayout::Classic,
    }
}

pub struct Layout;
/// The rail width of the last [`crate::view::fit`] (one window per process): row title
/// fitting reads it without the window width in reach.
static RAIL_PX: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(Layout::LEFT_PX);
impl Layout {
    /// Rail and inspector between 1100 and 1599 px (round 3 §3.1).
    pub const LEFT_PX: u32 = 300;
    pub const RIGHT_PX: u32 = 280;
    /// From 1600 px.
    pub const WIDE_LEFT_PX: u32 = 360;
    pub const WIDE_RIGHT_PX: u32 = 340;
    /// Under 1100 px (no inspector; the context line replaces it).
    pub const NARROW_LEFT_PX: u32 = 260;

    /// The rail width now (see `RAIL_PX`).
    pub fn rail() -> u32 {
        RAIL_PX.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn set_rail(px: u32) {
        RAIL_PX.store(px, std::sync::atomic::Ordering::Relaxed);
    }
    /// Default logical window size.
    pub const WINDOW: (u32, u32) = (1400, 900);
    /// Below this width the inspector is hidden (see `neil.css` media queries).
    pub const HIDE_RIGHT_BELOW_PX: u32 = 1100;
    /// Below this width only the fleet rail and terminal stack remain.
    pub const NARROW_BELOW_PX: u32 = 760;
    /// From this width the wide class applies (round 3 §3.1): rail 360, inspector 340,
    /// brief lists side by side.
    pub const WIDE_FROM_PX: u32 = 1600;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderBar {
    pub title: String,
    pub light: Light,
    pub state: String,
    pub repo: Option<String>,
    pub context: Option<neil_rules::ContextUsage>,
    pub age: String,
    pub status: String,
    pub needs_me: bool,
}

impl UiState {
    /// The app (not the user) moved the selection: hold answers for a fresh 0.8 s.
    pub fn mark_jumped(&mut self) {
        self.jumped = true;
        self.jump_seq = self.jump_seq.wrapping_add(1);
    }
}

/// How long answers are held after an app-driven selection move.
pub const HOLD_MS: u32 = 800;

/// One shell tick (`dt_ms` long) of the answer hold. `seen` is the last `jump_seq` the
/// hold was started for, `left` the time remaining. A new `jump_seq` restarts the full
/// hold. Returns true when the hold is over and `jumped` may be cleared.
pub fn hold_step(jumped: bool, seq: u64, seen: &mut u64, left: &mut u32, dt_ms: u32) -> bool {
    if !jumped {
        *left = 0;
        *seen = seq;
        return false;
    }
    if seq != *seen || *left == 0 {
        *seen = seq;
        *left = HOLD_MS;
        return false;
    }
    *left = left.saturating_sub(dt_ms);
    *left == 0
}

/// Coarse age: "<1m", then minutes, hours, days. No seconds anywhere, so nothing on
/// screen changes every second and no 1 Hz repaint is needed (perf-2026-12 open item 1).
pub fn fmt_age(secs: u64) -> String {
    match secs {
        0..60 => "<1m".into(),
        60..3600 => format!("{}m", secs / 60),
        3600..86400 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86400),
    }
}

pub fn header(s: &SessionView) -> HeaderBar {
    HeaderBar {
        title: s.title.clone(),
        light: s.facts.light,
        state: s.facts.state.clone(),
        repo: s.facts.repo.clone(),
        context: s.facts.context,
        age: fmt_age(s.facts.age_secs),
        status: crate::view::cloud_live(s).map_or_else(|| s.facts.status.clone(), str::to_string),
        needs_me: s.facts.state == "needs_me",
    }
}

// ---- onboarding: setup badge and safe mode ----

/// What the shell tells the UI about first-run setup. Pure data: the UI never reads the
/// environment, so `NEIL_NO_SETUP` arrives as `hidden`.
#[derive(Clone, Debug, Default)]
pub struct SetupInfo {
    pub state: neil_core::onboard::State,
    pub detected: neil_core::onboard::Detected,
    /// The badge and rail checklist were dismissed.
    pub dismissed: bool,
    /// `NEIL_NO_SETUP` is set: no badge (kiosks and tests). The palette entries stay.
    pub hidden: bool,
    /// The setup status of the config as it is now (`None` until first evaluated).
    pub checklist: Option<neil_core::onboard::Checklist>,
}

impl SetupInfo {
    /// Required and feature items still missing or broken.
    pub fn left(&self) -> usize {
        self.checklist
            .as_ref()
            .map_or(0, neil_core::onboard::Checklist::incomplete)
    }

    /// The top-bar badge: while something is incomplete, not dismissed, not hidden.
    pub fn badge(&self) -> Option<String> {
        let n = self.left();
        (!self.hidden && !self.dismissed && n > 0).then(|| format!("Setup incomplete · {n}"))
    }
}

/// One change that fixes one problem, certain enough to offer (never guessed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixEdit {
    /// Rename the key at `line` (1-based) from `from` to `to`.
    RenameKey {
        line: usize,
        from: String,
        to: String,
    },
    /// Set `path` (`global.default_environment`, `repos[acme/api].environment`) to `value`.
    SetValue { path: String, value: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickFix {
    pub file: Option<std::path::PathBuf>,
    /// One line for the confirm question: `rename max_sessions to max_concurrent_sessions`.
    pub summary: String,
    pub edit: FixEdit,
}

fn quote(v: &str) -> String {
    format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
}

fn is_header(l: &str) -> bool {
    l.trim_start().starts_with('[')
}

fn key_of(l: &str) -> Option<&str> {
    let t = l.trim_start();
    if t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    t.split_once('=').map(|(k, _)| k.trim())
}

/// Replace (or add) `key = value` inside the table whose lines are `lines[from..to]`.
fn put_key(lines: &mut Vec<String>, from: usize, to: usize, key: &str, value: &str) {
    let new = format!("{key} = {}\n", quote(value));
    match (from..to).find(|i| key_of(&lines[*i]) == Some(key)) {
        Some(i) => lines[i] = new,
        None => lines.insert(from, new),
    }
}

impl QuickFix {
    /// The changed file text, from the file as it is now. Plain line edits that keep every
    /// comment and the order (the same promise `write::render` makes); the file does not
    /// have to be valid, which is why this does not go through the validating writer.
    ///
    /// # Errors
    /// The file no longer looks the way the problem was found.
    pub fn render(&self, existing: &str) -> Result<String, String> {
        let mut lines: Vec<String> = existing.split_inclusive('\n').map(String::from).collect();
        match &self.edit {
            FixEdit::RenameKey { line, from, to } => {
                let l = lines
                    .get_mut(line.wrapping_sub(1))
                    .ok_or_else(|| format!("the file has no line {line} any more"))?;
                let indent = l.len() - l.trim_start().len();
                let after = l[indent..]
                    .strip_prefix(from.as_str())
                    .filter(|a| a.starts_with(|c: char| c == '=' || c == '.' || c.is_whitespace()))
                    .ok_or_else(|| format!("line {line} no longer has the key `{from}`"))?
                    .to_string();
                *l = format!("{}{to}{after}", &l[..indent]);
            }
            FixEdit::SetValue { path, value } => set_value(&mut lines, path, value)?,
        }
        Ok(lines.concat())
    }
}

fn set_value(lines: &mut Vec<String>, path: &str, value: &str) -> Result<(), String> {
    // `repos[acme/api].environment`: the `[[repos]]` block whose slug it is.
    if let Some((arr, rest)) = path.split_once('[') {
        let (id, key) = rest
            .split_once("].")
            .ok_or_else(|| format!("cannot edit {path}"))?;
        let header = format!("[[{arr}]]");
        let mut i = 0;
        while i < lines.len() {
            if lines[i].trim() != header {
                i += 1;
                continue;
            }
            let end = (i + 1..lines.len())
                .find(|j| is_header(&lines[*j]))
                .unwrap_or(lines.len());
            let mine = (i + 1..end).any(|j| {
                key_of(&lines[j]) == Some("slug")
                    && lines[j]
                        .split_once('=')
                        .is_some_and(|(_, v)| v.trim().trim_matches(['"', '\'']) == id)
            });
            if mine {
                put_key(lines, i + 1, end, key, value);
                return Ok(());
            }
            i = end;
        }
        return Err(format!("{header} for {id} not found"));
    }
    let (table, key) = path
        .rsplit_once('.')
        .ok_or_else(|| format!("cannot edit {path}"))?;
    let header = format!("[{table}]");
    match lines.iter().position(|l| l.trim() == header) {
        Some(i) => {
            let end = (i + 1..lines.len())
                .find(|j| is_header(&lines[*j]))
                .unwrap_or(lines.len());
            put_key(lines, i + 1, end, key, value);
        }
        None => {
            if lines.last().is_some_and(|l| !l.ends_with('\n')) {
                lines.push("\n".into());
            }
            lines.push(format!("\n{header}\n{key} = {}\n", quote(value)));
        }
    }
    Ok(())
}

/// The config did not load. Sessions cannot start; everything else keeps working.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SafeMode {
    /// Every problem found, in load order.
    pub problems: Vec<neil_core::Located>,
    /// Names that exist, for dangling-reference fixes (a fix is offered only with exactly one).
    pub environments: Vec<String>,
    pub profiles: Vec<String>,
    /// A `.bak` of the file exists (`b` restores it).
    pub has_backup: bool,
    /// Row (0-based) whose fix is waiting for a confirm.
    pub pending: Option<usize>,
}

impl SafeMode {
    pub fn new(problems: Vec<neil_core::Located>) -> Self {
        Self {
            problems,
            ..Self::default()
        }
    }

    /// The fix for one problem, only when it is certain.
    pub fn fix_for(&self, p: &neil_core::Located) -> Option<QuickFix> {
        use neil_core::ConfigError as E;
        let one = |names: &[String]| (names.len() == 1).then(|| names[0].clone());
        match &p.err {
            E::Parse { line, msg, .. } => {
                let from = msg.strip_prefix("unknown field `")?.split('`').next()?;
                let to = msg.split_once("(did you mean ")?.1.strip_suffix("?)")?;
                (!to.is_empty() && !to.contains(' ')).then(|| QuickFix {
                    file: p.file.clone(),
                    summary: format!("rename {from} to {to}"),
                    edit: FixEdit::RenameKey {
                        line: p.line.unwrap_or(*line),
                        from: from.into(),
                        to: to.into(),
                    },
                })
            }
            E::Invalid { path, msg } => {
                let value = if msg.starts_with("unknown environment")
                    && (path.ends_with(".environment") || path.ends_with("default_environment"))
                {
                    one(&self.environments)?
                } else if msg.starts_with("unknown profile") && path == "global.default_profile" {
                    one(&self.profiles)?
                } else {
                    return None;
                };
                Some(QuickFix {
                    file: p.file.clone(),
                    summary: format!("set {path} to {value}"),
                    edit: FixEdit::SetValue {
                        path: path.clone(),
                        value,
                    },
                })
            }
            _ => None,
        }
    }

    /// The fix of row `n` (1-based, as the number key names it).
    pub fn fix_at(&self, n: usize) -> Option<QuickFix> {
        self.problems
            .get(n.checked_sub(1)?)
            .and_then(|p| self.fix_for(p))
    }

    /// `1`..`9`: ask about row `n`'s fix. False when that row has no fix.
    pub fn pick(&mut self, n: usize) -> bool {
        let ok = self.fix_at(n).is_some();
        self.pending = ok.then(|| n - 1);
        ok
    }

    pub fn pending_fix(&self) -> Option<QuickFix> {
        self.fix_at(self.pending? + 1)
    }

    /// The first problem, as one line for a toast.
    pub fn first_line(&self) -> String {
        self.problems
            .first()
            .map_or_else(|| "the config did not load".into(), ToString::to_string)
    }
}

#[cfg(test)]
mod web_link_tests {
    use super::WebLink;

    #[test]
    fn only_plain_https_with_a_host() {
        for ok in [
            "https://acme.example/w?a=1#x",
            "https://localhost:8080/p",
            "https://[::1]/",
        ] {
            assert!(WebLink::new(ok).is_some(), "{ok}");
        }
        for bad in [
            "http://acme.example",
            "javascript:alert(1)",
            "https://",
            "https:///x",
            "https://u:p@acme.example/",
            "https://acme.example/a b",
            "https://acme.example/\u{7}",
            "https://ac me.example",
            "file:///etc/passwd",
            "https://.example",
        ] {
            assert!(WebLink::new(bad).is_none(), "{bad}");
        }
        assert!(WebLink::new(&format!("https://a.example/{}", "x".repeat(2100))).is_none());
    }
}

#[cfg(test)]
mod run_link_tests {
    use super::*;

    #[test]
    fn a_run_link_is_a_github_actions_url_and_nothing_else() {
        let l = RunLink::new("acme/widgets", 42).unwrap();
        assert_eq!(l.url(), "https://github.com/acme/widgets/actions/runs/42");
        assert!(BrowserLink::Run(l).checked_url().is_some());
        assert!(RunLink::new("acme/widgets", 0).is_none());
        assert!(RunLink::new("not a slug", 1).is_none());
        for bad in [
            "https://evil.example/acme/widgets/actions/runs/1",
            "https://github.com/acme/widgets/actions/runs/",
            "https://github.com/acme/widgets/actions/runs/1/x",
            "https://github.com/acme/widgets/pull/1",
        ] {
            assert!(!is_github_run_url(bad), "{bad}");
        }
    }
}
