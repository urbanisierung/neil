use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "neil",
    version,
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
    /// Open the GUI with the inbox up (what needs you, longest waiting first)
    #[cfg(feature = "gui")]
    #[arg(long, global = true)]
    pub inbox: bool,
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
    },
    /// Show why a session is in its current state
    Explain {
        session: String,
        #[arg(long)]
        json: bool,
    },
    /// Open the GUI on a throwaway in-memory sample fleet (no process spawned, nothing written outside a temp dir)
    #[cfg(feature = "gui")]
    Demo,
    /// Write a consistent snapshot of the database (safe while Neil runs)
    Backup {
        /// Output file (default: <backup dir>/neil-<timestamp>.db)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Replace the database with a backup (Neil must not be running)
    Restore { path: PathBuf },
    #[command(subcommand)]
    Config(ConfigCmd),
    #[command(subcommand)]
    Secret(SecretCmd),
    /// Follow Slack threads where Claude is active (see docs/SLACK_THREADS.md)
    #[command(subcommand)]
    Slack(SlackCmd),
    /// Update neil to the latest GitHub release (sha256-verified, atomic replace)
    Update {
        /// Only report whether a newer release exists
        #[arg(long)]
        check: bool,
    },
}

#[derive(Subcommand)]
pub enum ConfigCmd {
    /// Validate config (exit 0 ok / 2 with every error listed)
    Check { path: Option<PathBuf> },
}

#[derive(Subcommand)]
pub enum SecretCmd {
    /// Read one line from stdin into the OS keychain
    Set { name: String },
}

#[derive(Subcommand)]
pub enum SlackCmd {
    /// List followed threads (unread first)
    List {
        #[arg(long)]
        json: bool,
        /// Every profile, not only the active one
        #[arg(long)]
        all: bool,
    },
    /// Follow a thread by its Slack link (`Copy link` on any message in it); uses the
    /// active profile's Slack token
    Follow { link: String },
    /// Post a follow-up into a followed thread (`-` reads the text from stdin)
    Reply {
        id: i64,
        text: String,
        /// @-mention Claude so it picks the thread back up
        #[arg(long)]
        mention: bool,
    },
    /// Open the thread in Slack and mark it read
    Open { id: i64 },
    /// Mark a thread read
    Read { id: i64 },
    /// Stop following a thread (auto-discovery will not bring it back)
    Unfollow { id: i64 },
    /// Poll once now (discover + fetch new replies)
    Poll,
}
