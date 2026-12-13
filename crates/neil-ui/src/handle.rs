//! The app handle: everything a front end needs from the running app (hooks into the
//! orchestrator, the event bus, the board and the stores). Built by `neil-desktop::wire`;
//! used by the GUI (`gui/`, until cutover) and the TUI (`neil-tui`). Toolkit-free.

use crate::{BrowserLink, SessionDetail, TermSnap, Why};
use neil_board::{Board, BoardFilter, SessionView};
use neil_core::{EventBus, SessionId, config::Config};
use neil_orchestrator::Orchestrator;
use std::sync::Arc;

pub type ViewsFn = dyn Fn() -> Vec<SessionView> + Send + Sync;
pub type BuildFn = dyn Fn(&[SessionView], BoardFilter) -> Board + Send + Sync;
pub type TermFn = dyn Fn(&SessionId, usize) -> Option<TermSnap> + Send + Sync;
pub type NoticesFn = dyn Fn() -> Vec<crate::Notice> + Send + Sync;
pub type ToolsFn = dyn Fn() -> Vec<crate::ToolLine> + Send + Sync;
pub type WorkflowsFn = dyn Fn() -> Vec<String> + Send + Sync;
/// Starts a workflow in the background; `Err` when it cannot start (untrusted, invalid).
pub type RunWorkflowFn = dyn Fn(&str) -> Result<(), String> + Send + Sync;
pub type SchedulesFn = dyn Fn() -> Vec<crate::ScheduleLine> + Send + Sync;
/// Acts on a schedule; `Ok` carries the toast text.
pub type SubsFn = dyn Fn() -> Vec<crate::SubLine> + Send + Sync;
pub type SubPauseFn = dyn Fn(&str, bool) -> Result<String, String> + Send + Sync;
pub type ScheduleFn = dyn Fn(&str, crate::ScheduleOp) -> Result<String, String> + Send + Sync;
pub type WfLogFn = dyn Fn() -> Vec<String> + Send + Sync;
pub type DetailFn = dyn Fn(&SessionId) -> SessionDetail + Send + Sync;
/// The newest events of each of these sessions, oldest first (what [`DetailFn`] returns
/// as `events`), in one read; a session without events is absent.
pub type EventsFn = dyn Fn(&[SessionId]) -> std::collections::HashMap<SessionId, Vec<neil_core::Event>>
    + Send
    + Sync;
pub type WhyFn = dyn Fn(&SessionId) -> Why + Send + Sync;
/// Hand a link to the browser of the named profile (`None`: the active one).
pub type OpenFn = dyn Fn(&BrowserLink, Option<&str>) -> Result<(), String> + Send + Sync;
pub type SwitchProfileFn = dyn Fn(&str) -> Result<(), String> + Send + Sync;
/// Queues a plugin command (plugin, command, selected session); never blocks.
pub type PluginRunFn = dyn Fn(&str, &str, Option<SessionId>) -> Result<(), String> + Send + Sync;

/// Plugin palette commands and how to run them (empty when no plugin is loaded).
#[derive(Clone, Default)]
pub struct PluginHooks {
    pub commands: Vec<crate::PluginCommand>,
    pub run: Option<Arc<PluginRunFn>>,
}

/// The outcome of one act that may hit the network: the line for an ok toast, or the
/// (safe) error text.
pub type ActFuture =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send>>;

pub type AnuListFn = dyn Fn() -> Vec<crate::AnuLine> + Send + Sync;
pub type AnuUseFn = dyn Fn(&str) -> Result<(), String> + Send + Sync;
/// Compose text → (rendered preview, confirm code). Local only: no network.
pub type AnuPreviewFn = dyn Fn(&str) -> Result<(String, String), String> + Send + Sync;
/// (text, code) the user confirmed in the preview → the ok toast line (with the record
/// link) or the error. Runs on `AppHandle::rt`.
pub type AnuPostFn = dyn Fn(String, String) -> ActFuture + Send + Sync;

/// anu.network for the active profile: its identities, switching the active one, the
/// compose preview and the post (only ever with a code a preview showed).
pub struct AnuHandle {
    pub list: Arc<AnuListFn>,
    pub use_identity: Arc<AnuUseFn>,
    pub preview: Arc<AnuPreviewFn>,
    pub post: Arc<AnuPostFn>,
}

/// The config outcome as the window shows it: the desktop's startup status (`wire::
/// StartupStatus`), kept current by its config watch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConfigStatus {
    /// Safe mode is in effect (spawning and services are off).
    pub safe: bool,
    /// Running on built-in defaults: no config file was found at start.
    pub defaults: bool,
    /// Problems in the file as it is now.
    pub problems: Vec<neil_core::Located>,
    /// The file changed after start (or became valid in safe mode): a restart applies it.
    pub restart_needed: bool,
    /// Safe mode could not use the broken file's `data_dir`.
    pub data_dir_note: Option<String>,
    /// Keys of `./neil.toml` that were ignored (`neil_core::config::ignored_note`).
    pub local_note: Option<String>,
}

pub type StatusFn = dyn Fn() -> ConfigStatus + Send + Sync;
/// Runs detection (`onboard::detect` with the real probe). Slow (up to 1.5 s): the shell
/// only calls it on `rt.spawn_blocking`.
pub type DetectFn = dyn Fn() -> neil_core::onboard::Detected + Send + Sync;
/// `Answers::check` with the real probe (also run off the UI thread).
pub type CheckFieldFn =
    dyn Fn(neil_core::onboard::Field, &str) -> neil_core::onboard::FieldCheck + Send + Sync;
/// Writes this exact text to the setup target (`write::write`: `.bak`, atomic); the undo
/// reverts it.
pub type WriteConfigFn =
    dyn Fn(&str) -> Result<neil_core::onboard::write::Undo, String> + Send + Sync;
/// Opens a file for editing (the OS opener, or a known editor at the line).
pub type OpenFileFn = dyn Fn(&std::path::Path, Option<usize>) -> Result<(), String> + Send + Sync;
/// Loads and validates the config layers again (`neil config check`).
pub type CheckConfigFn = dyn Fn() -> Result<(), Vec<neil_core::Located>> + Send + Sync;
/// Sends one test desktop notification.
pub type TestNotifyFn = dyn Fn() -> Result<(), String> + Send + Sync;
/// Folder completions for what is typed in the folder box (`pick::complete_dir`).
pub type CompleteFn = dyn Fn(&str) -> Vec<String> + Send + Sync;
/// The user's GitHub repositories (`gh repo list`); `None` when `gh` failed.
pub type GhReposFn = dyn Fn() -> Option<Vec<String>> + Send + Sync;
/// Opens the OS folder picker and waits for it: `Ok(None)` when cancelled, `Err` when
/// there is no picker. Only ever called on a blocking thread.
pub type PickFolderFn = dyn Fn() -> Result<Option<std::path::PathBuf>, String> + Send + Sync;
/// The file setup edits, as the user knows it, and its text now (`None`: no file yet).
/// Small and local: only ever read on a blocking thread.
pub type ReadConfigFn = dyn Fn() -> Option<(std::path::PathBuf, String)> + Send + Sync;
/// The local clone of a repository (`pick::find_checkout`), on a blocking thread.
pub type CheckoutFn = dyn Fn(&str) -> Option<std::path::PathBuf> + Send + Sync;
/// Repository search for the new-session picker (`pick::RepoFinder::search`).
pub type FindReposFn = dyn Fn(&str) -> Vec<neil_core::onboard::pick::Found> + Send + Sync;

/// First-run setup (onboarding S01–S06). `None` on `AppHandle` leaves setup out entirely
/// (no badge, no palette group, no plan).
pub struct SetupHooks {
    /// The current config status (a cheap read of the watch; polled at 1 Hz).
    pub status: Arc<StatusFn>,
    pub detect: Arc<DetectFn>,
    pub check: Arc<CheckFieldFn>,
    /// The same validator the app's startup uses (guard ceiling, rule compiler).
    pub validator: crate::setup::Validator,
    /// The file setup writes (`None`: no place for it, e.g. `HOME` is not set).
    pub target: Option<std::path::PathBuf>,
    pub write_config: Arc<WriteConfigFn>,
    pub open_file: Arc<OpenFileFn>,
    pub check_config: Arc<CheckConfigFn>,
    pub test_notify: Arc<TestNotifyFn>,
    /// Where `onboarding.toml` lives (the data dir). `None`: progress is not saved.
    pub state_dir: Option<std::path::PathBuf>,
    /// `NEIL_NO_SETUP=1`: the plan never opens by itself and there is no badge.
    pub no_setup: bool,
    /// Label and path shown by "Settings: show config and log paths" (config file, log).
    pub paths: Vec<(String, String)>,
    pub complete: Arc<CompleteFn>,
    pub gh_repos: Arc<GhReposFn>,
    pub pick_folder: Arc<PickFolderFn>,
    /// The file setup's status reads (the user's file; in safe mode the broken one).
    pub read_config: Arc<ReadConfigFn>,
    /// Checks the folders the config names (the real machine, or a fixture).
    pub probe: Arc<dyn neil_core::onboard::Probe>,
    /// `~/` in configured paths.
    pub home: Option<std::path::PathBuf>,
    pub find_checkout: Arc<CheckoutFn>,
}

pub type HubReportsFn = dyn Fn() -> Vec<neil_core::integrations::Report> + Send + Sync;
/// Current values and secrets of one card.
pub type HubCardFn =
    dyn Fn(neil_core::integrations::Id) -> crate::integrations::CardData + Send + Sync;
/// `(id, entry)`: the live test.
pub type HubTestFn = dyn Fn(neil_core::integrations::Id, Option<String>) -> neil_core::integrations::TestOutcome
    + Send
    + Sync;
/// What was done, or why not (never a secret value).
pub type HubRes = Result<String, String>;
/// `(id, [(key, value)])`, keys as for `neil connect --set`.
pub type HubSaveFn =
    dyn Fn(neil_core::integrations::Id, Vec<(String, String)>) -> HubRes + Send + Sync;
/// `(id, secret name, value)`: stored in the OS keychain only.
pub type HubSetSecretFn =
    dyn Fn(neil_core::integrations::Id, String, zeroize::Zeroizing<String>) -> HubRes + Send + Sync;
pub type HubForgetFn = dyn Fn(neil_core::integrations::Id, Option<String>) -> HubRes + Send + Sync;
pub type HubSetEnabledFn = dyn Fn(neil_core::integrations::Id, bool) -> HubRes + Send + Sync;
/// Opens a web page (an integration's token page or install page) in the browser.
pub type OpenUrlFn = dyn Fn(&str) -> Result<(), String> + Send + Sync;

/// The integrations hub (docs/design/integrations-onboarding.md §5). Every hook blocks: the
/// shell only calls them on `rt.spawn_blocking`. `None` on `AppHandle` leaves the hub out
/// (no key, no palette entries, no pill).
pub struct IntegrationsHooks {
    pub reports: Arc<HubReportsFn>,
    pub card: Arc<HubCardFn>,
    pub test: Arc<HubTestFn>,
    pub save: Arc<HubSaveFn>,
    pub set_secret: Arc<HubSetSecretFn>,
    pub forget_secret: Arc<HubForgetFn>,
    pub set_enabled: Arc<HubSetEnabledFn>,
    pub open_url: Arc<OpenUrlFn>,
    pub open_file: Arc<OpenFileFn>,
    /// `NEIL_NO_SETUP=1`: no top-bar pill (the hub and its palette entries stay).
    pub hidden: bool,
    /// Open the hub when the window starts: `Some(None)` the list, `Some(Some(id))` a card
    /// (the demo's `NEIL_DEMO_INTEGRATIONS=<id>`).
    pub start: Option<Option<neil_core::integrations::Id>>,
}

/// Result of one guide check (never a secret: the shell reduces what it reads).
pub type GuideRes = Result<String, String>;

/// The "Try cloud discovery" guide's side of the app (`crate::cloud_guide`). Every hook
/// blocks; the shell only calls them on `rt.spawn_blocking`. The `gh` ones go through the
/// existing read-only runner; the writes go through the checked config writer.
pub struct CloudGuideHooks {
    /// Raw `gh api -i user` (the reducer keeps the login and the scope flags only).
    pub gh_user: Arc<dyn Fn() -> GuideRes + Send + Sync>,
    /// Body of `users/<login>/events?per_page=100`.
    pub gh_events: Arc<dyn Fn(&str) -> GuideRes + Send + Sync>,
    /// Body of `repos/<repo>/git/matching-refs/heads/claude/`.
    pub gh_refs: Arc<dyn Fn(&str) -> GuideRes + Send + Sync>,
    pub config: Arc<dyn Fn() -> Result<crate::cloud_guide::ConfigFacts, String> + Send + Sync>,
    /// The live cloud check (`neil doctor cloud`): the one source of the guide's pass/fail.
    pub doctor: Arc<dyn Fn() -> Result<Vec<crate::cloud_guide::DoctorLine>, String> + Send + Sync>,
    /// Append the `cloud_discovery` source to the user config (validated, `.bak`).
    pub add_source: Arc<dyn Fn() -> GuideRes + Send + Sync>,
    pub set_status_ref: Arc<dyn Fn(bool) -> GuideRes + Send + Sync>,
    /// Put the file back as it was before the last guide write.
    pub undo: Arc<dyn Fn() -> GuideRes + Send + Sync>,
    /// The demo opens the guide on this fixture at start.
    pub start: Option<crate::cloud_guide::DemoKind>,
}

/// The list the window shows: the rows and an optional note, or why there are none.
pub type OrganizeList = Result<(Vec<crate::organize::OrgItem>, Option<String>), String>;

/// The "Organize sessions" overlay's side of the app (`crate::organize`). Every hook blocks;
/// the window calls them on `rt.spawn_blocking`.
pub struct OrganizeHooks {
    /// The suggestions now; `true` also asks the model (when `organize.suggest` is on).
    pub list: Arc<dyn Fn(bool) -> OrganizeList + Send + Sync>,
    /// Accept one suggestion (`Some(id)`) or all (`None`); `Ok` is a toast line.
    pub apply: Arc<dyn Fn(Option<String>) -> Result<String, String> + Send + Sync>,
    /// Never show this suggestion again.
    pub dismiss: Arc<dyn Fn(String) -> Result<String, String> + Send + Sync>,
}

/// How a Slack post ended (`crate::slack_thread`).
pub type SlackResult = crate::slack_thread::SlackOutcome;

/// The "Post to Slack thread" dialog's side of the app. Both hooks block; the window calls
/// them on `rt.spawn_blocking`. Posting goes through Claude's Slack connector.
pub struct SlackHooks {
    /// Post the root and then its first thread reply: `(channel, root, thread)`.
    pub post: Arc<dyn Fn(String, String, String) -> SlackResult + Send + Sync>,
    /// Post only the thread reply under an existing root: `(channel, root ts, thread)`.
    pub retry: Arc<dyn Fn(String, String, String) -> SlackResult + Send + Sync>,
}

/// Environment facts for the feedback dialog (`claude --version` runs here). Blocking.
pub type FeedbackEnvFn = dyn Fn() -> neil_runner::feedback::EnvFacts + Send + Sync;

/// "Send feedback to Neil": the facts that may go into the issue and the browser opener.
/// `None` on `AppHandle` leaves the dialog out.
pub struct FeedbackHooks {
    pub env: Arc<FeedbackEnvFn>,
    pub open: Arc<OpenUrlFn>,
    /// Draft title and details from a kind and a note with the cheap model (blocking; counts
    /// against the shared daily cap; the plain template when there is no claude or no run
    /// left). The facts are the environment the dialog holds, or `None` when it is left out.
    pub draft: Arc<FeedbackDraftFn>,
    /// The drafts agents left, oldest first (blocking read).
    pub drafts: Arc<dyn Fn() -> Vec<neil_runner::feedback::AgentDraft> + Send + Sync>,
    /// Forget one agent draft by id (blocking write).
    pub remove: Arc<dyn Fn(&str) + Send + Sync>,
}

/// What the AI drafting hook answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedbackDrafted {
    pub title: String,
    pub body: String,
    /// One line for the dialog: "Drafted by AI ..." or why the template was used.
    pub note: String,
}

pub type FeedbackDraftFn = dyn Fn(
        neil_runner::feedback::Kind,
        String,
        Option<neil_runner::feedback::EnvFacts>,
    ) -> FeedbackDrafted
    + Send
    + Sync;

/// Demo only: adjusts the stage's own maps once, with the first board read that has
/// sessions, and the time of that moment (unix s). Real starts pass `None`.
pub type StageSeedFn = dyn Fn(&mut crate::stage::queue::StageData, i64) + Send + Sync;

/// Everything the GUI needs; built by `neil-desktop::wire`.
pub struct AppHandle {
    pub cfg: Arc<Config>,
    pub orch: Arc<Orchestrator>,
    pub bus: EventBus,
    pub rt: tokio::runtime::Handle,
    /// Session views for the current filter (DB read).
    pub views: Arc<ViewsFn>,
    /// How many unarchived sessions the profile scope (`cloud_scope`/`repos`) hides from
    /// `views`; read with them on the board thread.
    pub scope_hidden: Arc<dyn Fn() -> usize + Send + Sync>,
    pub build: Arc<BuildFn>,
    /// Terminal snapshot for a session, scrolled back by this many lines (`None` = no
    /// frame to show).
    pub term: Arc<TermFn>,
    /// Notifications sent so far, newest first (read-only).
    pub notices: Arc<NoticesFn>,
    /// Registered CLI tools (read-only; listed in the palette).
    pub tools: Arc<ToolsFn>,
    /// Runnable workflows for the palette, the run hook and the live log (read-only).
    pub workflows: Arc<WorkflowsFn>,
    pub run_workflow: Arc<RunWorkflowFn>,
    /// Scheduled workflows with their next run, and the run-now / toggle hook.
    pub schedules: Arc<SchedulesFn>,
    pub schedule: Arc<ScheduleFn>,
    /// Subscriptions for the palette, and the pause / resume hook.
    pub subs: Arc<SubsFn>,
    pub sub_pause: Arc<SubPauseFn>,
    pub wf_log: Arc<WfLogFn>,
    /// Live flag, event log and PR trackers of one session (read-only).
    pub detail: Arc<DetailFn>,
    /// Only the event log part of [`Self::detail`], batched: the board read needs it for
    /// every waiting session on each read, without PRs, rules, token hours or the session
    /// row, in one query (improve 11.3), not one per session.
    pub events: Arc<EventsFn>,
    /// Rule trace of one session (read-only; only asked for while the trace is shown).
    pub why: Arc<WhyFn>,
    /// Opens a pull request or a claude.ai page in the system browser (validated links only).
    pub open: Arc<OpenFn>,
    /// Switches the profile new sessions run under (`Orchestrator::set_active_profile`;
    /// in memory, running sessions keep theirs).
    pub switch_profile: Arc<SwitchProfileFn>,
    /// anu.network posting (`None` = off: no palette entries).
    pub anu: Option<AnuHandle>,
    /// Where the view preferences live (`prefs.rs`): the configured data dir, or the
    /// demo's throwaway dir. `None` = nothing is loaded or saved.
    pub prefs_dir: Option<std::path::PathBuf>,
    /// The demo's first state of the stage (`None` in a real start): a hand-off that is
    /// recorded as long ago, so a shot can show an item that came back after 10 min.
    pub stage_seed: Option<Arc<StageSeedFn>>,
    /// Repository search of the new-session picker (`None`: configured ones only).
    pub find_repos: Option<Arc<FindReposFn>>,
    /// Commands contributed by enabled plugins.
    pub plugins: PluginHooks,
    /// First-run setup, safe mode and the config status (`None`: off).
    pub setup: Option<SetupHooks>,
    /// The integrations hub (`None`: off).
    pub integrations: Option<IntegrationsHooks>,
    /// "Send feedback to Neil" (`None`: off).
    pub feedback: Option<FeedbackHooks>,
    /// The "Try cloud discovery" guide (`None`: the entry says it is not available).
    pub cloud_guide: Option<CloudGuideHooks>,
    /// "Organize sessions" (`None`: the entry says it is not available).
    pub organize: Option<OrganizeHooks>,
    /// "Post to Slack thread" (`None`: the entry says it is not available).
    pub slack: Option<SlackHooks>,
    /// The hub views' loaders (Settings, Ledger, Diary, Feed, PRs…). The window keeps its own
    /// copy in `gui::set_hub`; the terminal UI reads it here (`None`: the views are empty).
    pub hub: Option<Arc<HubHooks>>,
}

/// Loads one view's data (`hub::<view>::load` in the app). Called on a blocking thread.
pub type HubLoadFn =
    dyn Fn(crate::registry::ViewId) -> Option<crate::views::ViewData> + Send + Sync;
/// Remembers the view on screen (`ui_kv` `ui.last_view`). Called on a blocking thread.
pub type SaveViewFn = dyn Fn(crate::registry::ViewId) + Send + Sync;
/// Stores one small view setting in `ui_kv` (`Cmd::HubKv`). Called on a blocking thread.
pub type SetKvFn = dyn Fn(&str, &str) + Send + Sync;
/// Stores one diary write (`Cmd::Diary`): the app redacts and saves it and answers with a
/// toast text. Called on a blocking thread.
pub type DiaryFn = dyn Fn(crate::views::diary::DiaryCmd) -> Result<String, String> + Send + Sync;

/// (kind, repository, PR number) → the task text of a session for that PR, or the reason
/// there is none (a toast line).
pub type PrTaskFn = dyn Fn(crate::views::prs::TaskKind, String, u64) -> ActFuture + Send + Sync;

/// (repository, PR number) → what the stage's pull-request pane shows of it (stage-spec
/// §6.3), or the short reason it could not be read (§17 row 17). Read-only `gh`; runs on
/// `AppHandle::rt`, never on the UI thread.
pub type PrDetailFn = dyn Fn(String, u64) -> PrDetailFuture + Send + Sync;
/// See [`PrDetailFn`].
pub type PrDetailFuture = std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<neil_core::pr_detail::PrDetail, String>> + Send>,
>;

/// A confirmed PRs-view write (approve, auto-merge) → one toast line (ok, or the reasons).
pub type PrWriteFn = dyn Fn(crate::views::prs::PrWrite) -> ActFuture + Send + Sync;

/// The app's side of the hub views (plan 3 D16): loaders, the "data of view X changed"
/// channel its background tasks publish on, and the remembered view.
pub struct HubHooks {
    pub load: Arc<HubLoadFn>,
    pub changed: tokio::sync::broadcast::Sender<crate::registry::ViewId>,
    /// `ui.last_view` as stored at start.
    pub last_view: Option<String>,
    pub save_view: Arc<SaveViewFn>,
    pub set_kv: Arc<SetKvFn>,
    pub diary: Arc<DiaryFn>,
    /// Reads GitHub (read-only) for a PR action and answers with the task text, or why
    /// there is none. Runs on `AppHandle::rt`; never blocks the UI.
    pub pr_task: Arc<PrTaskFn>,
    /// Approve / enable auto-merge after the user's confirm. Runs on `AppHandle::rt`.
    pub pr_write: Arc<PrWriteFn>,
    /// Reads one pull request for the stage's pull-request pane (description, files with
    /// their diff, checks, discussion, commits). Read-only; runs on `AppHandle::rt`. `None`:
    /// the pane says it could not read it.
    pub pr_detail: Option<Arc<PrDetailFn>>,
    /// The local request of a waiting cloud session (`profile`, claude.ai id, state key):
    /// one transcript read per state, cached by the app. Blocking: called off the UI thread.
    pub local_request: Option<Arc<LocalRequestFn>>,
    /// Search everything for the palette (PRs, Feed, Diary…): blocking, called off the UI
    /// thread with the query and a "stale, stop early" flag. `None`: sessions and commands only.
    pub search: Option<Arc<SearchFn>>,
    /// Writes one audit event (`local_request.*`). Blocking: called off the UI thread.
    pub record: Option<Arc<RecordFn>>,
    /// Commits and files of a briefed session (round 3 WP6). Blocking and read-only: called
    /// off the UI thread at most once per selection rest. `None`: the lists stay empty.
    pub detail: Option<Arc<ListsFn>>,
    /// The artifacts of a profile and the last scan time (`hub/artifacts.rs`). Blocking:
    /// called off the UI thread. `None`: the drawer stays empty.
    pub artifacts: Option<Arc<ArtifactsFn>>,
    /// The shell command history (`shells::ShellDb`). Blocking: called off the UI thread.
    /// `None`: no history (no database).
    pub shell_history: Option<Arc<ShellHistoryFn>>,
    /// `Cmd::CloudCheck` (stage-spec §11, I20): asks the cloud source's own task for one
    /// check now. It never blocks and reads nothing; the stage reducer limits how often.
    /// `None`: no cloud source runs.
    pub cloud_check: Option<Arc<CloudCheckFn>>,
    /// The Workflows lens (stage-spec §9.5): the workflows with their schedules, runs,
    /// steps and output (`hub/workflows.rs`). Blocking and read-only: called off the UI
    /// thread when the lens opens and on `r`. `None`: the lens says there are none.
    pub workflows: Option<Arc<WorkflowsLensFn>>,
    /// Snooze and remind-at of the queue items that are activity rows (`row_overlay`,
    /// docs/research/round-3-plan.md §2.6). Blocking: called off the UI thread only.
    /// `None`: the stage keeps its own item snooze only.
    pub rows: Option<RowHooks>,
    /// The review queue lens (docs/REVIEW_LOOP.md): its loader and the loop's ports. Every
    /// call blocks: the lens runs them on jobs. `None`: the lens says it is not available.
    pub review_loop: Option<crate::review_queue::LoopHooks>,
}

/// A write of `row_overlay` on the row of a queue item. Keyed and idempotent: the same op
/// leaves the same row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowOp {
    /// Hidden until this time (unix s); `None` takes the snooze off.
    Snooze(Option<i64>),
    /// A reminder at this time with a note; `None` takes it off.
    Remind(Option<i64>, String),
}

/// See [`RowHooks::set`]: `Ok(false)` when the item is no activity row.
pub type RowSetFn =
    dyn Fn(&crate::stage::queue::ItemKey, &RowOp) -> Result<bool, String> + Send + Sync;
/// See [`RowHooks::snoozed`].
pub type RowsSnoozedFn = dyn Fn(i64) -> Vec<crate::stage::queue::ItemKey> + Send + Sync;

/// See [`HubHooks::rows`].
#[derive(Clone)]
pub struct RowHooks {
    /// Maps the item to its activity and writes `op` there. Blocking.
    pub set: Arc<RowSetFn>,
    /// The items whose row is snoozed at `now` (ids lower case). Blocking.
    pub snoozed: Arc<RowsSnoozedFn>,
}

/// See [`HubHooks::workflows`].
pub type WorkflowsLensFn = dyn Fn() -> crate::views::workflows::Data + Send + Sync;

/// See [`HubHooks::cloud_check`].
pub type CloudCheckFn = dyn Fn() + Send + Sync;

/// See [`HubHooks::shell_history`]: the rows of a `List`, else none.
pub type ShellHistoryFn =
    dyn Fn(crate::shells::ShellDb) -> Result<Vec<crate::shells::HistoryRow>, String> + Send + Sync;

/// See [`HubHooks::artifacts`].
pub type ArtifactsFn = dyn Fn(&str) -> crate::artifacts::Loaded + Send + Sync;

/// See [`HubHooks::detail`]: the target and the ETag of the cached reply.
pub type ListsFn =
    dyn Fn(&crate::brief::DetailTarget, Option<&str>) -> neil_core::detail::Outcome + Send + Sync;

/// See [`HubHooks::search`].
pub type SearchFn =
    dyn Fn(&str, &dyn Fn() -> bool) -> Vec<crate::palette::PaletteItem> + Send + Sync;

/// See [`HubHooks::record`].
pub type RecordFn = dyn Fn(neil_core::NewEvent) + Send + Sync;

/// See [`HubHooks::local_request`].
pub type LocalRequestFn = dyn Fn(&str, &str, Option<i64>) -> Option<neil_orchestrator::handoff::LocalRequest>
    + Send
    + Sync;
