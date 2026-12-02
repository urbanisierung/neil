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
    /// Install, grant and manage WebAssembly plugins (see docs/PLUGINS.md)
    #[command(subcommand)]
    Plugin(PluginCmd),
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
pub enum PluginCmd {
    /// Install from a directory with plugin.toml + the component (installed disabled)
    Install { path: PathBuf },
    /// List installed plugins, their grants and status
    List {
        #[arg(long)]
        json: bool,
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
