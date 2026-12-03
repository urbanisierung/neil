//! Plain data the app gathers for [`super::assess`]: detection results, the relevant config
//! values, which secrets exist (never their values) and what is on disk.

use serde::Serialize;
use std::path::PathBuf;

/// Where a secret was found. Presence only: the value is never read into [`Facts`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SecretSource {
    /// OS keychain, service `neil`, this account.
    Keychain { account: String },
    /// An environment variable of Neil's own process.
    Env { var: String },
}

impl SecretSource {
    /// For a fact's source column: `keychain` / `environment NEIL_SECRET_SLACK_USER`.
    pub fn describe(&self) -> String {
        match self {
            SecretSource::Keychain { .. } => "keychain".into(),
            SecretSource::Env { var } => format!("environment {var}"),
        }
    }
}

/// Optional features compiled into this build.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Features {
    pub keychain: bool,
    pub os_notify: bool,
    pub gui: bool,
    pub web: bool,
    pub plugins: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ClaudeFacts {
    /// False when detection did not answer in time.
    pub checked: bool,
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    /// A login file was seen (absence is a hint only: it may be in the OS keychain).
    pub login: bool,
    /// `global.claude_bin` as configured.
    pub configured: String,
    /// Near miss of a configured path.
    pub did_you_mean: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GhState {
    Missing,
    NotLoggedIn,
    Ready,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct GhFacts {
    pub state: GhState,
    pub path: Option<PathBuf>,
    /// The account line of `gh auth status`, when it named one.
    pub account: Option<String>,
    /// A `[[source]] kind = "github_pr"` exists.
    pub has_source: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SlackThreadsFacts {
    /// `[bridges.slack_threads]` exists in the config.
    pub configured: bool,
    pub enabled: bool,
    pub claude_user_id: String,
    pub channels: Vec<String>,
    pub workspace_host: String,
    /// `credential` as configured (`keychain:slack-user` / `env:VAR`).
    pub credential: String,
    /// Where the token the app would use was found.
    pub token: Option<SecretSource>,
    /// Variables that hold something token-like that Neil does not read with the current
    /// `credential` (offered as a source).
    pub env_offers: Vec<String>,
    /// The variable to use when the keychain is not available
    /// (`NEIL_SECRET_SLACK_USER[__<PROFILE>]`).
    pub env_fallback: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SlackFacts {
    pub configured: bool,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct NotifyFacts {
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct AnuIdentityFacts {
    pub name: String,
    pub handle: Option<String>,
    pub active: bool,
    pub key: Option<SecretSource>,
    /// `NEIL_SECRET_ANU_<NAME>[__<PROFILE>]`.
    pub env_var: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct AnuFacts {
    pub file: PathBuf,
    pub parse_error: Option<String>,
    /// Identities of the active profile.
    pub identities: Vec<AnuIdentityFacts>,
    /// anu's own CLI on `PATH`.
    pub cli: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct NarroFacts {
    pub configured: bool,
    pub enabled: bool,
    pub bin: String,
    pub found: Option<PathBuf>,
    pub allowed_hosts: Vec<String>,
    /// `NARRO_CHROMIUM` / `CHROME_PATH` when set (the variable name).
    pub chromium_var: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ToolSecretFacts {
    /// Variable set in the tool's process (`GH_TOKEN`).
    pub var: String,
    /// `keychain:<entry>` / `env:<VAR>`.
    pub reference: String,
    pub present: Option<SecretSource>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ToolFacts {
    pub name: String,
    pub bin: String,
    pub bin_found: bool,
    pub secrets: Vec<ToolSecretFacts>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ToolsFacts {
    pub file: PathBuf,
    pub parse_error: Option<String>,
    /// Tools offered in the active profile.
    pub tools: Vec<ToolFacts>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WebFacts {
    pub enabled: bool,
    pub port: Option<u16>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PluginFacts {
    pub dir: PathBuf,
    pub installed: usize,
    pub enabled: usize,
    /// Why enabled plugins cannot load (tampered component, state file broken, …).
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WorkflowSecret {
    pub name: String,
    pub present: Option<SecretSource>,
    /// `NEIL_SECRET_<NAME>[__<PROFILE>]`.
    pub env_var: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WorkflowFile {
    pub path: PathBuf,
    /// Empty when the file does not parse.
    pub name: String,
    /// Parse or validation errors.
    pub errors: Vec<String>,
    /// A repository file (needs `neil wf trust`).
    pub repo: bool,
    pub trusted: bool,
    pub scheduled: bool,
    pub secrets: Vec<WorkflowSecret>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WorkflowFacts {
    pub dir: PathBuf,
    pub files: Vec<WorkflowFile>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BackupFacts {
    pub dir: PathBuf,
    /// `backup.dir` is set.
    pub dir_configured: bool,
    pub interval_secs: u64,
    pub keep: u32,
    pub exists: bool,
    /// The folder, or the nearest existing parent, can be written.
    pub writable: bool,
    pub newest_age_secs: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct UpdateFacts {
    pub auto: bool,
    pub current: String,
    /// From the daily check's cache, when known.
    pub latest: Option<String>,
}

/// Everything [`super::assess`] looks at. Built by the app (`connect.rs`), or by hand in tests
/// and fixtures.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Facts {
    pub features: Features,
    pub profile: String,
    /// The user config file setup writes (target of `Edit` fixes).
    pub config_file: Option<PathBuf>,
    pub claude: ClaudeFacts,
    pub gh: GhFacts,
    pub slack_threads: SlackThreadsFacts,
    pub slack: SlackFacts,
    pub notify: NotifyFacts,
    pub anu: AnuFacts,
    pub narro: NarroFacts,
    pub tools: ToolsFacts,
    pub web: WebFacts,
    pub plugins: PluginFacts,
    pub workflows: WorkflowFacts,
    pub backup: BackupFacts,
    pub update: UpdateFacts,
}

impl Facts {
    /// Demo and screenshot fixture: covers every status at least once (connected, needs
    /// setup, error, off, unavailable). Writes and reads nothing.
    pub fn fixture_mixed() -> Self {
        let kc = |a: &str| {
            Some(SecretSource::Keychain {
                account: a.to_string(),
            })
        };
        Self {
            features: Features {
                keychain: true,
                os_notify: true,
                gui: true,
                web: true,
                plugins: false,
            },
            profile: "default".into(),
            config_file: Some("~/.config/neil/neil.toml".into()),
            claude: ClaudeFacts {
                checked: true,
                path: Some("/usr/local/bin/claude".into()),
                version: Some("2.4.1".into()),
                login: true,
                configured: "claude".into(),
                did_you_mean: None,
            },
            gh: GhFacts {
                state: GhState::Ready,
                path: Some("/opt/homebrew/bin/gh".into()),
                account: Some("octocat".into()),
                has_source: true,
            },
            slack_threads: SlackThreadsFacts {
                configured: true,
                enabled: true,
                claude_user_id: String::new(),
                channels: vec![],
                workspace_host: String::new(),
                credential: "keychain:slack-user".into(),
                token: None,
                env_offers: vec![],
                env_fallback: "NEIL_SECRET_SLACK_USER".into(),
            },
            slack: SlackFacts::default(),
            notify: NotifyFacts { enabled: true },
            anu: AnuFacts {
                file: "~/.config/neil/anu.toml".into(),
                parse_error: None,
                identities: vec![AnuIdentityFacts {
                    name: "octo".into(),
                    handle: Some("github:octocat".into()),
                    active: true,
                    key: kc("anu-octo"),
                    env_var: "NEIL_SECRET_ANU_OCTO".into(),
                }],
                cli: None,
            },
            narro: NarroFacts {
                configured: true,
                enabled: true,
                bin: "narro".into(),
                found: None,
                allowed_hosts: vec!["localhost".into()],
                chromium_var: None,
            },
            tools: ToolsFacts {
                file: "~/.config/neil/tools.toml".into(),
                parse_error: None,
                tools: vec![ToolFacts {
                    name: "kubectl".into(),
                    bin: "kubectl".into(),
                    bin_found: true,
                    secrets: vec![],
                }],
            },
            web: WebFacts {
                enabled: false,
                port: None,
            },
            plugins: PluginFacts::default(),
            workflows: WorkflowFacts {
                dir: "~/.neil/workflows".into(),
                files: vec![WorkflowFile {
                    path: "~/.neil/workflows/release.toml".into(),
                    name: "release".into(),
                    errors: vec![],
                    repo: false,
                    trusted: true,
                    scheduled: true,
                    secrets: vec![WorkflowSecret {
                        name: "gh-token".into(),
                        present: None,
                        env_var: "NEIL_SECRET_GH_TOKEN".into(),
                    }],
                }],
            },
            backup: BackupFacts {
                dir: "~/.local/share/neil/backups".into(),
                dir_configured: false,
                interval_secs: 86_400,
                keep: 7,
                exists: true,
                writable: true,
                newest_age_secs: Some(3_600),
            },
            update: UpdateFacts {
                auto: true,
                current: "0.2.0".into(),
                latest: None,
            },
        }
    }
}
