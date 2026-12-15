use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "neil",
    version = concat!(env!("CARGO_PKG_VERSION"), " (", env!("NEIL_BUILD_ID"), ")"),
    about = "Mission control for Claude Code cloud sessions"
)]
pub struct Cli {
    /// Config file (highest-priority layer)
    #[arg(long, global = true)]
    pub config: Option<PathBuf>,
    /// Profile (Claude login) for new sessions; overrides NEIL_PROFILE and
    /// global.default_profile
    #[arg(long, global = true)]
    pub profile: Option<String>,
    /// Run as a named instance (env NEIL_INSTANCE): own data dir, lock, database, log and web
    /// port under `<data_dir>/instances/NAME`, pinned to one profile (`--profile`, else the
    /// profile called NAME). Instances with different names run side by side.
    #[arg(long, global = true, value_name = "NAME")]
    pub instance: Option<String>,
    /// No effect: `neil` always stays attached to this terminal (kept for scripts).
    #[arg(long, short = 'f', hide = true)]
    pub foreground: bool,
    /// Run every service without a UI, also in a terminal (Ctrl-C stops).
    #[arg(long)]
    pub headless: bool,
    #[command(subcommand)]
    pub cmd: Option<Cmd>,
}

#[derive(Subcommand)]
pub enum Cmd {
    /// Spawn a session and host it until it exits
    Spawn {
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        task: String,
        #[arg(long)]
        env: Option<String>,
        #[arg(long)]
        parent: Option<String>,
        #[arg(long)]
        title: Option<String>,
        /// Run `claude` locally on this machine (it can run local CLIs) instead of `--cloud`
        #[arg(long, conflicts_with = "cloud")]
        local: bool,
        /// Run in the cloud even if the profile defaults to local
        #[arg(long)]
        cloud: bool,
        /// Working directory, cloud or local (inside the profile's work_dirs). Default: the --repo checkout
        #[arg(long)]
        dir: Option<std::path::PathBuf>,
        /// Coding agent: `claude` or `opencode` (local only). Default: the profile's default_agent
        #[arg(long)]
        agent: Option<neil_core::Agent>,
        /// Where it runs: `auto` (by the repository's config), `local`, `cloud` or `url` (a pre-filled claude.ai link)
        #[arg(long, value_parser = ["auto", "local", "cloud", "url"], conflicts_with_all = ["local", "cloud"])]
        route: Option<String>,
        /// Print the pre-filled claude.ai link and start nothing
        #[arg(long)]
        print_url: bool,
        /// Send a `needs_secrets` repository to the cloud anyway (asks to confirm)
        #[arg(long)]
        allow_secrets_cloud: bool,
        /// File the new session into this project (id)
        #[arg(long, value_name = "ID")]
        project: Option<i64>,
        /// Leave the request for the running Neil (it starts the session) and return at once;
        /// with --local, --project and --dir (docs/LOCAL.md)
        #[arg(long, requires_all = ["local", "project", "dir"])]
        detach: bool,
        /// With --detach: print the result as JSON
        #[arg(long, requires = "detach")]
        json: bool,
    },
    /// Show why a session is in its current state
    Explain {
        session: String,
        #[arg(long)]
        json: bool,
    },
    /// Open the UI on a throwaway in-memory sample fleet (no process spawned, nothing written outside a temp dir)
    #[cfg(feature = "app-handle")]
    Demo,
    /// Show a session, pull request or view in the running Neil window: a `neil://` link, a
    /// GitHub pull request URL or a session id. Navigation only; nothing is started or changed.
    /// When Neil is not running, in a terminal it starts the terminal UI here and shows the
    /// link; otherwise the link waits for it and the exit code is 1
    Open {
        link: String,
        /// Never start Neil: leave the link for a running one (exit 1 when none is)
        #[arg(long)]
        no_start: bool,
        /// Print the result as JSON (`{"delivered":…,"running":…}`)
        #[arg(long)]
        json: bool,
    },
    /// Write a consistent snapshot of the database (safe while Neil runs)
    Backup {
        /// Output file (default: <backup dir>/neil-<timestamp>.db)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Move the data dir (and with --with-config the user config file) aside as `.bak-<UTC time>`
    /// for a fresh first run. Nothing is deleted; Neil must not be running
    Reset {
        /// Do not ask
        #[arg(long)]
        yes: bool,
        /// Also move the user config file (never --config or system layers)
        #[arg(long)]
        with_config: bool,
    },
    /// Replace the database with a backup (Neil must not be running)
    Restore { path: PathBuf },
    #[command(subcommand)]
    Config(ConfigCmd),
    #[command(subcommand)]
    Notify(NotifyCmd),
    #[command(subcommand)]
    Secret(SecretCmd),
    /// Install, grant and manage WebAssembly plugins (see docs/PLUGINS.md)
    #[command(subcommand)]
    Plugin(PluginCmd),
    /// The Neil instances running on this machine: profile, schedules they lead, sessions
    /// open (docs/PROFILES.md); read only
    Instances {
        #[arg(long)]
        json: bool,
    },
    /// What needs you: open rows, review loops by state, new mentions, failed sessions; read only
    Digest {
        /// Look back this far for mentions and failures (`45m`, `24h`, `3d`)
        #[arg(long, default_value = "24h")]
        since: String,
    },
    /// Workflows: defined, repeatable tasks (docs/WORKFLOWS.md)
    #[command(subcommand, name = "wf", alias = "workflow")]
    Wf(WfCmd),
    /// Registered CLI tools Claude sessions may use (gh, kubectl, scripts…)
    Tools(ToolsArgs),
    /// anu.network: identities, posting (preview + confirm) and the MCP server (docs/ANU.md)
    Anu(AnuArgs),
    /// Detect your setup and write a minimal config (interactive, or --yes)
    Init(crate::init::InitArgs),
    /// Integrations: status table, guided setup, live tests (docs/design/integrations-onboarding.md)
    Connect(ConnectArgs),
    /// Sessions a restart of Neil left behind: list them, resume one (claude --resume)
    #[command(subcommand)]
    Sessions(SessionsCmd),
    /// Subscriptions: GitHub repositories and Claude connectors Neil watches (docs/SUBSCRIPTIONS.md)
    #[command(subcommand)]
    Sub(SubCmd),
    /// Projects and their activities (sessions, terminals, PRs, threads, watchers); local only
    #[command(subcommand)]
    Project(ProjectCmd),
    /// Claude accounts (profiles): list, sign-in status (`claude auth status`), repository default
    Accounts(AccountsArgs),
    /// Saved prompts (`<config folder>/prompts/*.md`): list, print for pasting (never sent)
    #[command(subcommand)]
    Prompts(PromptsCmd),
    /// Plan work from a prompt: claude proposes a checklist (no tools, cost cap), you confirm,
    /// then Neil creates the project, activities and sessions. Nothing runs before you confirm
    Plan {
        /// What you want done
        prompt: Vec<String>,
        /// Print the plan as JSON and run nothing
        #[arg(long)]
        json: bool,
        /// Run the plan without asking
        #[arg(long, short = 'y', conflicts_with = "json")]
        yes: bool,
        /// Most USD the planning call may cost
        #[arg(long, default_value_t = neil_core::plan::DEFAULT_BUDGET_USD)]
        budget: f64,
    },
    /// Token usage and a labelled USD estimate per day, session, model, repo or profile (docs/LEDGER.md)
    Ledger(LedgerArgs),
    /// Plan limits: 5-hour, 7-day or spend, with the reset time; forecasts are estimates (docs/LEDGER.md)
    Usage {
        /// Machine-readable output
        #[arg(long)]
        json: bool,
    },
    /// Check Claude, git, gh, the data folder and the config; every failure has a fix line
    Doctor {
        #[arg(long, global = true)]
        json: bool,
        #[command(subcommand)]
        what: Option<DoctorCmd>,
    },
    /// Everything Neil can do, with the status of each here (docs/CAPABILITIES.md)
    Capabilities {
        #[arg(long)]
        json: bool,
    },
    #[cfg(feature = "app-handle")]
    /// Name a session with a cheap model (docs/ORGANIZE.md); a manual name is never replaced
    Name {
        session: String,
        /// Show the gate answer and the prompt; run nothing
        #[arg(long)]
        dry_run: bool,
    },
    #[cfg(feature = "app-handle")]
    /// Suggest session groups (docs/ORGANIZE.md); groups change only with --apply
    Organize {
        /// Print the free suggestions and what the model would be sent; run and write nothing
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        /// Print JSON
        #[arg(long)]
        json: bool,
        /// Accept every suggestion shown
        #[arg(long)]
        apply: bool,
    },
    #[cfg(feature = "app-handle")]
    /// Give a session a manual name (always wins over an AI name)
    Rename { session: String, title: String },
    /// Send feedback to the Neil project: opens a prefilled GitHub issue to review and submit (docs/FEEDBACK.md)
    #[command(args_conflicts_with_subcommands = true)]
    Feedback {
        #[command(subcommand)]
        sub: Option<FeedbackCmd>,
        /// bug, feature or idea (default: bug)
        kind: Option<String>,
        /// Issue title (asked for when missing)
        #[arg(long)]
        title: Option<String>,
        /// Issue text (asked for when missing; stdin when piped)
        #[arg(long)]
        text: Option<String>,
        /// Leave out the environment facts (Neil version, OS, claude version)
        #[arg(long)]
        no_env: bool,
        /// Print the link instead of opening the browser
        #[arg(long)]
        print: bool,
    },
    /// Update neil to the latest GitHub release (sha256-verified, atomic replace)
    Update {
        /// Only report whether a newer release exists
        #[arg(long)]
        check: bool,
    },
    /// The magic command palette plugin (see docs/MAGIC.md)
    #[command(hide = true)]
    Palette {
        #[command(subcommand)]
        cmd: crate::palette::PaletteCmd,
    },
}

/// `neil doctor <what>`.
#[derive(Subcommand)]
pub enum DoctorCmd {
    /// Live, read-only check of how Neil follows cloud sessions: gh login, token scopes, SSO,
    /// the event feed, refs ETag, trailers, adoption, status refs (docs/CLOUD_FOLLOW.md)
    Cloud {
        /// Also probe this repository (`owner/name`); repeatable
        #[arg(long = "repo", value_name = "OWNER/NAME")]
        repos: Vec<String>,
        /// Name every session id (default: one summary line per repository). `--json` always does
        #[arg(long)]
        verbose: bool,
    },
}

/// `neil connect [<name> [entry]] [flags]`. Exit: 0 connected or done, 1 test failed,
/// 2 bad input or invalid config, 3 needs setup and not interactive.
#[derive(Args)]
pub struct ConnectArgs {
    /// Integration id or alias (gh, notifications, browser, schedules, …); none: the table
    pub name: Option<String>,
    /// One entry: a tool (tools), an identity (anu) or a secret name (workflows)
    pub entry: Option<String>,
    /// Run the live test only (exit 0 ok, 1 failed)
    #[arg(long, conflicts_with_all = ["on", "off", "forget", "set", "token_stdin"])]
    pub test: bool,
    /// Turn on (keeps settings)
    #[arg(long, conflicts_with_all = ["off", "forget"])]
    pub on: bool,
    /// Turn off (keeps settings and the stored secret)
    #[arg(long, conflicts_with = "forget")]
    pub off: bool,
    /// Delete the stored secret from the keychain
    #[arg(long)]
    pub forget: bool,
    /// key=value (repeatable); scripted, no prompts
    #[arg(long = "set", value_name = "KEY=VALUE")]
    pub set: Vec<String>,
    /// Read the secret (token, API key) as one line from stdin; scripted, no prompts
    #[arg(long)]
    pub token_stdin: bool,
    /// Accept defaults without asking (turns the integration on)
    #[arg(long)]
    pub yes: bool,
    /// Reports (or the test result) as JSON
    #[arg(long)]
    pub json: bool,
}

#[derive(Subcommand)]
pub enum ProjectCmd {
    /// Every project, in tree order (parents before their sub-projects)
    List {
        #[arg(long)]
        json: bool,
    },
    /// A new project; prints its id
    New {
        name: String,
        /// Create it as a sub-project of this project (id)
        #[arg(long, value_name = "ID")]
        parent: Option<i64>,
        /// Repository it covers (`owner/name` or `owner/*`); repeatable
        #[arg(long)]
        repo: Vec<String>,
        /// Default account (profile) of its activities
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
    /// A project's activities (by name or id)
    Show {
        project: String,
        #[arg(long)]
        json: bool,
    },
    Rename {
        project: String,
        name: String,
    },
    /// Replace the repositories a project covers
    Repos {
        project: String,
        repo: Vec<String>,
    },
    /// Default account of a project (none: clear)
    Account {
        project: String,
        account: Option<String>,
    },
    /// Archive a project (--undo restores it)
    Archive {
        project: String,
        #[arg(long)]
        undo: bool,
    },
    /// Delete a project; its activities go back to Unsorted
    Rm {
        project: String,
    },
    /// Move a project (with its sub-projects) under PARENT_ID, or to the top level
    Move {
        id: i64,
        parent_id: Option<i64>,
    },
    /// Folders a local session of a project may start in, best first
    Dirs {
        id: i64,
        #[arg(long)]
        json: bool,
    },
    /// Activities in no project yet, each with a suggested project
    Unsorted {
        #[arg(long)]
        json: bool,
    },
    /// File an activity (id or kind:key) into a project; no project = Unsorted
    File {
        activity: String,
        project: Option<String>,
    },
    /// Derive activities from stored sessions, terminals, PRs, threads and watched PRs
    Refresh,
    /// The account an activity runs under (none: its default)
    SetAccount {
        activity: String,
        account: Option<String>,
    },
}

#[derive(Args)]
pub struct AccountsArgs {
    /// Ask each account's claude whether it is signed in (`claude auth status`)
    #[arg(long)]
    pub status: bool,
    /// Print (or with --set, set) the default account of this repository (`owner/name`)
    #[arg(long)]
    pub repo: Option<String>,
    /// With --repo: the account new activities on it use (`-` clears)
    #[arg(long, requires = "repo")]
    pub set: Option<String>,
}

#[derive(Subcommand)]
pub enum PromptsCmd {
    List,
    /// Print a prompt with its variables filled (`--var name=value`), without a final newline
    Show {
        name: String,
        #[arg(long)]
        var: Vec<String>,
    },
    /// The folder prompts are read from
    Path,
}

#[derive(Subcommand)]
pub enum SessionsCmd {
    /// Sessions left from an earlier run, resumable or not (with the reason)
    List {
        #[arg(long)]
        json: bool,
        /// Also the sessions the config hides (profile `cloud_scope` / `repos`)
        #[arg(long)]
        all: bool,
    },
    /// Resume one (or --all, or pick interactively) with `claude --resume`; hosts it until it
    /// ends. A leftover claude process is never stopped by Neil.
    Resume {
        id: Option<String>,
        #[arg(long, conflicts_with = "id")]
        all: bool,
    },
    /// Sessions kept running while Neil is closed (`global.keep_sessions`): list them;
    /// --stop ends every one of them (the agent process too) and leaves none
    Holders {
        #[arg(long)]
        stop: bool,
        #[arg(long, conflicts_with = "stop")]
        json: bool,
    },
    /// Cloud sessions' live status (optional `status_ref` layer): print the bash script for a
    /// claude.ai environment's setup script (user-level hook, nothing committed anywhere)
    CloudHook {
        #[arg(long, required = true)]
        setup_script: bool,
    },
}

#[derive(Subcommand)]
pub enum ConfigCmd {
    /// Validate config (exit 0 ok / 2 with every error listed). PATH: that file alone
    Check {
        path: Option<PathBuf>,
        /// Dry run: check a candidate file in place of your user config (other layers
        /// still apply), or a workflow file; nothing is written
        #[arg(long, conflicts_with = "path")]
        file: Option<PathBuf>,
        /// Machine-readable report: {ok, kind, files, errors: [{file, line, col, path,
        /// message, hint}], warnings}
        #[arg(long)]
        json: bool,
    },
    /// What a setting does: docs, default, current value and layer, type, allowed values
    /// and an example (`source.kind`, `subscription`, `workflow.step`; no key: all)
    Explain { key: Option<String> },
    /// The config layer paths, marking which exist and where `neil init` writes
    Path,
    /// Every setting with its default and tier (`md`, `json`), or the full JSON Schema
    /// (draft 2020-12) of the config and workflow files (`json-schema`, docs/neil.schema.json)
    Schema {
        #[arg(long, default_value = "md", value_parser = ["md", "json", "json-schema"])]
        format: String,
    },
    /// A ready prompt asking Claude to edit your config (optionally for one capability)
    Prompt {
        /// Capability id (see `neil capabilities`)
        #[arg(long)]
        item: Option<String>,
        /// File to edit (default: your user config)
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Start a local Claude session in your config dir with the config guide loaded, so you
    /// can say what to change ("only include acme/api in the work profile"). The session
    /// runs under the active profile (`--profile`) and its permission mode; open it in Neil
    Agent {
        /// Claude model for this one session (overrides `config_agent.model`, default
        /// `haiku`); other sessions are unchanged. Ignored by opencode
        #[arg(long)]
        model: Option<String>,
        /// What to change; without it the agent asks
        request: Vec<String>,
    },
    /// Set one key in your user config (`global.max_concurrent_sessions 6`); prints the diff
    Set {
        /// Dotted key path
        key: String,
        /// A TOML value (`6`, `true`, `["a"]`), else taken as text
        #[arg(allow_hyphen_values = true)]
        value: String,
    },
    /// Remove one key from your user config
    Unset { key: String },
    /// Add an entry to environments, repos, subscription or profiles
    Add {
        section: String,
        /// The new entry's id (repos: its owner/name)
        #[arg(long)]
        id: Option<String>,
        /// Fields as key=value
        fields: Vec<String>,
    },
    /// Remove an entry; refused while other keys use it unless --reassign-to names another
    Rm {
        section: String,
        id: String,
        #[arg(long)]
        reassign_to: Option<String>,
    },
    /// Rename an entry and every key that refers to it
    Rename {
        section: String,
        old: String,
        new: String,
    },
}

#[derive(Subcommand)]
pub enum WfCmd {
    /// Every workflow neil can load (your own workflows dirs; repository files are not loaded)
    List {
        #[arg(long)]
        json: bool,
    },
    /// Parsed definition and validation errors (exit 2 when invalid)
    Show { name: String },
    /// Run a workflow now, streaming its log
    Run {
        name: String,
        /// name=value (repeatable)
        #[arg(long = "input", short = 'i')]
        input: Vec<String>,
        /// Validate and print what each step would do; execute nothing
        #[arg(long)]
        dry_run: bool,
        /// Confirm the workflow's `gh` approve steps for this one run (they never run
        /// without it, and never from a schedule or an event)
        #[arg(long)]
        confirm_approve: bool,
    },
    /// Recent runs, newest first
    History {
        name: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Log of one run
    Log {
        run: String,
        /// Keep printing until the run ends
        #[arg(long, short = 'f')]
        follow: bool,
    },
    /// Removed: repository workflows are no longer loaded (exits non-zero)
    Trust { path: PathBuf },
    /// Remove a trust pin
    Untrust { path: PathBuf },
    /// Fire schedules and event triggers until Ctrl-C
    Serve,
    /// Schedules (`[schedule]` in a workflow file): list, toggle, upcoming runs
    #[command(subcommand)]
    Schedule(WfScheduleCmd),
}

#[derive(Subcommand)]
pub enum WfScheduleCmd {
    /// Every scheduled workflow: on/off, next run, profile, policies
    Ls {
        #[arg(long)]
        json: bool,
    },
    /// Turn a schedule on (overrides `enabled` in the file)
    Enable { name: String },
    /// Turn a schedule off (overrides `enabled` in the file)
    Disable { name: String },
    /// Forget the on/off override; follow `enabled` in the file again
    Reset { name: String },
    /// The next runs of one workflow
    Next {
        name: String,
        #[arg(long, short = 'n', default_value_t = 5)]
        count: usize,
    },
}

#[derive(Subcommand)]
pub enum SecretCmd {
    /// Read one line from stdin into the OS keychain
    Set { name: String },
}

#[derive(Subcommand)]
pub enum NotifyCmd {
    /// Show a test notification (ignores focus, quiet hours and dedupe; uses your sound and urgency settings)
    Test {
        /// One of: question_waiting session_done session_failed ci_failed review_comment workflow_done subscription budget_warn limit_warn limit_hit limit_reset review_loop mention reminder digest
        kind: Option<String>,
    },
}

#[derive(Args)]
pub struct ToolsArgs {
    /// Registry file (default: $NEIL_TOOLS_FILE or <config dir>/neil/tools.toml)
    #[arg(long, global = true)]
    pub file: Option<PathBuf>,
    #[command(subcommand)]
    pub cmd: ToolsCmd,
}

#[derive(Subcommand)]
pub enum ToolsCmd {
    /// Register (or replace) a tool
    Add(Box<AddTool>),
    /// List registered tools
    List {
        #[arg(long)]
        json: bool,
    },
    /// Health check: run each tool's test argv (default --version) with its auth
    Test { name: Option<String> },
    /// Unregister a tool
    Remove { name: String },
    /// Show the Claude config a new session of the active profile gets (no secret values)
    Preview,
    /// Serve the tools over MCP on stdio (started by Claude, not by hand)
    #[command(hide = true)]
    Mcp,
}

#[derive(Args)]
pub struct AddTool {
    /// Tool name: 1-32 of a-z 0-9 - _ (also the MCP tool name)
    pub name: String,
    /// Program on PATH or absolute path
    #[arg(long)]
    pub bin: String,
    /// When Claude should use it
    #[arg(long)]
    pub purpose: String,
    /// Allowed argv pattern, e.g. "pr view *" (repeatable; none = every call refused)
    #[arg(long)]
    pub allow: Vec<String>,
    /// Denied argv pattern (repeatable; deny wins)
    #[arg(long)]
    pub deny: Vec<String>,
    /// Auth var: NAME=keychain:<entry> or NAME=env:<VAR> (repeatable; never a literal)
    #[arg(long)]
    pub env: Vec<String>,
    /// Non-secret variable passed through from Neil's env (repeatable)
    #[arg(long)]
    pub pass_env: Vec<String>,
    /// How Claude reaches it: mcp (enforced, default) | bash | both
    #[arg(long, default_value = "mcp")]
    pub expose: String,
    #[arg(long)]
    pub cwd: Option<String>,
    #[arg(long, default_value_t = 60)]
    pub timeout: u64,
    /// Health-check arguments (default "--version"), e.g. "auth status"
    #[arg(long)]
    pub test: Option<String>,
    /// Offer only in this profile (repeatable; none = all profiles)
    #[arg(long = "only-profile")]
    pub only_profile: Vec<String>,
}

#[derive(Args)]
pub struct AnuArgs {
    /// Registry file (default: $NEIL_ANU_FILE or <config dir>/neil/anu.toml)
    #[arg(long, global = true)]
    pub file: Option<PathBuf>,
    #[command(subcommand)]
    pub cmd: AnuCmd,
}

#[derive(Subcommand)]
pub enum AnuCmd {
    /// anu identities of the active profile (key in the OS keychain only)
    #[command(subcommand, name = "id")]
    Id(AnuIdCmd),
    /// Show the active identity, the profile's anu settings and (with a key) GET /v1/me
    Status,
    /// Change a profile setting: mcp on|off, mcp-write on|off, topics a,b,
    /// auto-post-add <workflow>, auto-post-rm <workflow>
    Set { key: String, value: String },
    /// Compose a post: shows a redacted preview and saves a draft. Nothing is posted until
    /// `neil anu post --confirm <code>`.
    Post(Box<AnuPost>),
    /// Saved drafts (`rm <code>` deletes one)
    Drafts {
        #[arg(long)]
        rm: Option<String>,
    },
    /// Serve anu's MCP tools on stdio (started by Claude, not by hand)
    #[command(hide = true)]
    Mcp {
        #[arg(long)]
        identity: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum AnuIdCmd {
    /// Add an identity; reads its API key (from `anu join`) as one line from stdin
    Add {
        name: String,
        /// What it is on anu: example.com or github:you (display only)
        #[arg(long)]
        handle: Option<String>,
        /// Do not check the key with GET /v1/me
        #[arg(long)]
        no_verify: bool,
        /// Register without storing a key (the key then comes from
        /// NEIL_SECRET_ANU_<NAME>[__<PROFILE>]; the MCP server runs read-only/anonymous)
        #[arg(long)]
        no_key: bool,
    },
    /// List identities of the active profile
    #[command(alias = "list")]
    Ls {
        #[arg(long)]
        json: bool,
    },
    /// Remove an identity and its keychain entry
    #[command(alias = "remove")]
    Rm { name: String },
    /// Make an identity the active one for posts and new sessions
    Use { name: String },
}

#[derive(Args)]
pub struct AnuPost {
    /// Text: first line = headline, the rest = summary. `-` or nothing reads stdin.
    pub text: Option<String>,
    /// release incident postmortem benchmark tutorial rfc other hiring seeking_role beta
    #[arg(long, default_value = "other")]
    pub kind: String,
    #[arg(long)]
    pub url: Option<String>,
    /// Topic (repeatable; default: default_topics of the profile)
    #[arg(long)]
    pub topic: Vec<String>,
    /// Product id, e.g. github:owner/repo, crate:name (repeatable)
    #[arg(long)]
    pub product: Vec<String>,
    /// Payload field KEY=VALUE, e.g. version=1.2.0 (repeatable; lists comma-separated)
    #[arg(long)]
    pub field: Vec<String>,
    /// Identity (default: the active one)
    #[arg(long)]
    pub identity: Option<String>,
    /// Post the draft with this confirm code (shown by the preview)
    #[arg(long, conflicts_with_all = ["text", "auto"])]
    pub confirm: Option<String>,
    /// Post without the confirm step; only for a workflow listed in auto_post_workflows
    #[arg(long, requires = "workflow")]
    pub auto: bool,
    /// The workflow posting (with --auto)
    #[arg(long)]
    pub workflow: Option<String>,
}

#[derive(Subcommand)]
pub enum PluginCmd {
    /// Install from a directory with plugin.toml + the component: shows the sha256 and what it asks for, asks once, then grants, enables and compiles
    Install {
        path: PathBuf,
        /// Grant everything it asks for without asking (needed when stdin is not a terminal)
        #[arg(long, short = 'y')]
        yes: bool,
    },
    /// List installed plugins, their grants and status
    List {
        #[arg(long)]
        json: bool,
    },
    /// Show one plugin: what it asks for, what is granted, hosts, secrets (set or not), poll, events
    Show {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Store or remove a plugin's keychain secret (the value is read from stdin or a no-echo prompt)
    Secret {
        #[command(subcommand)]
        cmd: PluginSecretCmd,
    },
    /// Grant capabilities and enable (the grant is bound to the component's sha256)
    Enable {
        name: String,
        /// Capabilities to grant, comma-separated (a subset of what the plugin asks for)
        #[arg(long, value_delimiter = ',', conflicts_with = "grant_all")]
        grant: Vec<String>,
        /// Grant every capability the plugin's manifest asks for
        #[arg(long)]
        grant_all: bool,
    },
    /// Stop loading a plugin (grants are kept)
    Disable { name: String },
    /// Delete a plugin and its grants
    Remove { name: String },
}

#[derive(Subcommand)]
pub enum PluginSecretCmd {
    /// Store the secret in the OS keychain (never in a file, never printed)
    Set { plugin: String, secret: String },
    /// Remove it from the keychain
    Forget { plugin: String, secret: String },
}

#[derive(clap::Args)]
pub struct LedgerArgs {
    /// The period to show: the current day, week (Monday first), month, or everything
    #[arg(long, value_parser = ["day", "week", "month", "all"], default_value = "week")]
    pub period: String,
    /// What to group by
    #[arg(long, value_parser = ["day", "model", "session", "repo", "profile"], default_value = "day")]
    pub by: String,
    /// Machine-readable output (tokens, the estimate and reported cost kept apart)
    #[arg(long)]
    pub json: bool,
}

#[derive(Subcommand)]
pub enum SubCmd {
    /// List subscriptions: on / paused / disabled, last error, events so far
    Ls {
        #[arg(long)]
        json: bool,
    },
    /// Pause one (kept across restarts; the cursor is kept)
    Pause { id: String },
    /// Resume a paused one
    Resume { id: String },
    /// Poll one now and print what is new (recorded like a normal tick)
    Check { id: String },
}

#[derive(Subcommand)]
pub enum FeedbackCmd {
    /// For agents: leave a feedback draft in the user's needs-me queue (never opens a browser,
    /// never submits). The user reviews, edits and opens the issue. 5 per day.
    Draft {
        /// bug, feature or improvement
        #[arg(long)]
        kind: String,
        /// The draft: first line is the title. `-` reads stdin.
        #[arg(long)]
        text: String,
        /// Who writes it, shown in the queue (default: agent)
        #[arg(long)]
        agent: Option<String>,
    },
}

/// `neil hook-event <event>`: what the hooks of a session's `claude` run (improve PLAN 3.1).
/// `Some` when this process is that helper; `main` returns it before anything else runs
/// (no login-shell PATH import, no tracing, no config, no runtime).
///
/// Reads `NEIL_SESSION_ID`, `NEIL_HOOK_NONCE`, `NEIL_HOOK_SOCK` and the event name, nothing
/// else: never stdin (the hook payload holds the prompt and tool input). Sends at most one
/// datagram without blocking; a missing listener, a full queue or a bad value is ignored.
/// Prints nothing and always exits 0 (a non-zero hook can block claude's turn).
pub fn hook_event() -> Option<std::process::ExitCode> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next()?;
    // `neil pty-holder`: the process that keeps one session across a restart of Neil
    // (improve PLAN 10.1, `global.keep_sessions`). Started by Neil only: the session comes
    // on stdin, nothing on the command line. Same rule as the hook helper: nothing else of
    // Neil runs in it.
    #[cfg(unix)]
    if first == neil_backend::holder::HOLDER_ARG {
        let code = neil_backend::holder::run_holder();
        return Some(std::process::ExitCode::from(code as u8));
    }
    if first == "hook-grant" {
        return Some(hook_grant(args.next().is_none()));
    }
    if first != "hook-event" {
        return None;
    }
    #[cfg(unix)]
    {
        let var = |k: &str| std::env::var(k).ok();
        let event = args.next().and_then(|e| e.into_string().ok());
        if let (Some(ev), None, Some(id), Some(nonce), Some(sock)) = (
            event,
            args.next(),
            var("NEIL_SESSION_ID"),
            var("NEIL_HOOK_NONCE"),
            std::env::var_os("NEIL_HOOK_SOCK"),
        ) && let Some(msg) = neil_orchestrator::hooks::datagram(&id, &nonce, &ev)
            && let Ok(s) = std::os::unix::net::UnixDatagram::unbound()
            && s.set_nonblocking(true).is_ok()
        {
            let _ = s.send_to(&msg, sock);
        }
    }
    Some(std::process::ExitCode::SUCCESS)
}

/// `neil hook-grant`: the session-grant hook of a session's `claude` (`docs/GRANTS.md`),
/// for `PreToolUse` and `PermissionRequest` of MCP tools. Same rules as `hook-event`: nothing
/// else of Neil runs in it. Reads the hook JSON on stdin and `NEIL_SESSION_ID`,
/// `NEIL_HOOK_NONCE`, `NEIL_HOOK_SOCK` (the grant socket sits next to it), asks Neil once
/// within 300 ms, and prints the `PreToolUse` allow only when Neil says a live grant
/// matches. Neil down, no socket, a wrong nonce, a slow or odd reply, extra arguments: it
/// prints nothing. It never prints a deny and never changes the tool input. Always exits 0.
fn hook_grant(no_extra_args: bool) -> std::process::ExitCode {
    #[cfg(unix)]
    {
        let var = |k: &str| std::env::var(k).ok();
        if no_extra_args
            && let (Some(id), Some(nonce), Some(sock)) = (
                var("NEIL_SESSION_ID"),
                var("NEIL_HOOK_NONCE"),
                std::env::var_os("NEIL_HOOK_SOCK"),
            )
        {
            let sock =
                std::path::Path::new(&sock).with_file_name(neil_orchestrator::grants::SOCK_NAME);
            let mut stdin = std::io::stdin().lock();
            if let Some(out) =
                neil_orchestrator::grants::hook_client(&id, &nonce, &sock, &mut stdin)
            {
                use std::io::Write;
                let mut o = std::io::stdout().lock();
                let _ = writeln!(o, "{out}");
                let _ = o.flush();
            }
        }
    }
    #[cfg(not(unix))]
    let _ = no_extra_args;
    std::process::ExitCode::SUCCESS
}
