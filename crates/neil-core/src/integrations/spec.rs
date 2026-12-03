//! The static description of every integration (design §2, §7, §9).

use super::Id;
use crate::config::docs;

/// `surface.web.port` when unset (the web surface's own default).
pub const WEB_DEFAULT_PORT: u16 = 7341;

/// How a field takes its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    /// `true` / `false` (also `on` / `off`, `yes` / `no`).
    Bool,
    /// Comma- or newline-separated list.
    List,
    /// A non-negative integer.
    Number,
    /// A TCP port, 1..=65535.
    Port,
    /// A file or folder (absolute or `~/…`).
    Path,
}

/// One value a card asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldSpec {
    /// Short key used by `neil connect <id> --set key=value` and the hub.
    pub key: &'static str,
    /// Dotted `neil.toml` path, when the value lives there. `None`: the integration's own
    /// file (e.g. `anu.toml`).
    pub path: Option<&'static str>,
    pub label: &'static str,
    /// Fallback explanation for keys `config::docs` does not know.
    pub fallback_help: &'static str,
    /// Where to find the value ("Open Claude's profile in Slack, then ⋮ → Copy member ID").
    pub hint: &'static str,
    pub required: bool,
    pub kind: FieldKind,
    /// Fallback default for keys `config::docs` does not know.
    pub fallback_default: &'static str,
}

impl FieldSpec {
    /// The one-line explanation: from `config::docs` for a `neil.toml` key, so the hub, the
    /// terminal and `neil config explain` say the same.
    pub fn help(&self) -> &'static str {
        self.path
            .and_then(docs::get)
            .map_or(self.fallback_help, |d| d.summary)
    }

    /// The default, as text for people (from `config::docs` where it exists).
    pub fn default_text(&self) -> &'static str {
        self.path
            .and_then(docs::get)
            .map_or(self.fallback_default, |d| d.default)
    }
}

/// What shape a secret must have before it is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Slack *user* OAuth token, `xoxp-…`.
    SlackUserToken,
    /// Slack incoming webhook URL.
    SlackWebhook,
    /// Any single-line value without spaces.
    Opaque,
}

impl Shape {
    /// A short hint for people ("starts with xoxp-").
    pub const fn hint(self) -> &'static str {
        match self {
            Shape::SlackUserToken => "starts with xoxp-",
            Shape::SlackWebhook => "https://hooks.slack.com/services/…",
            Shape::Opaque => "one line, no spaces",
        }
    }
}

/// One secret a card asks for. Stored only in the OS keychain (service `neil`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SecretSpec {
    /// Keychain secret name; `<identity>` / `<entry>` is filled in per entry.
    pub name: &'static str,
    pub label: &'static str,
    /// Page where the secret is created (for Slack threads see [`SecretSpec::create_link`]).
    pub create_url: &'static str,
    /// Or a command that prints it (`anu join --github`).
    pub create_command: &'static str,
    /// Scopes, in words.
    pub scopes: &'static [&'static str],
    pub shape: Shape,
}

impl SecretSpec {
    /// The exact page to open: the Slack app manifest link with the scopes prefilled for the
    /// Slack user token, else [`SecretSpec::create_url`].
    pub fn create_link(&self) -> String {
        match self.shape {
            Shape::SlackUserToken => super::slack_manifest_url("Neil"),
            _ => self.create_url.to_string(),
        }
    }
}

/// The static description of one integration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    pub id: Id,
    pub name: &'static str,
    /// One sentence for people (design §9).
    pub purpose: &'static str,
    /// Repository docs page.
    pub docs: &'static str,
    /// What it needs, in words.
    pub needs: &'static str,
    /// `neil.toml` key that `--on` / `--off` toggles (`None`: no switch of its own).
    pub enable_key: Option<&'static str>,
    pub fields: &'static [FieldSpec],
    pub secrets: &'static [SecretSpec],
    /// How to install what is missing (a command or a URL), empty when nothing to install.
    pub install: &'static str,
    /// Neil cannot work without it (`claude`).
    pub required: bool,
}

impl Spec {
    pub fn field(&self, key: &str) -> Option<&'static FieldSpec> {
        self.fields
            .iter()
            .find(|f| f.key == key || f.path == Some(key))
    }
    pub fn required_fields(&self) -> impl Iterator<Item = &'static FieldSpec> {
        self.fields.iter().filter(|f| f.required)
    }
    pub fn optional_fields(&self) -> impl Iterator<Item = &'static FieldSpec> {
        self.fields.iter().filter(|f| !f.required)
    }
}

const fn field(
    key: &'static str,
    path: Option<&'static str>,
    label: &'static str,
    required: bool,
    kind: FieldKind,
) -> FieldSpec {
    FieldSpec {
        key,
        path,
        label,
        fallback_help: "",
        hint: "",
        required,
        kind,
        fallback_default: "",
    }
}

const fn hinted(mut f: FieldSpec, hint: &'static str) -> FieldSpec {
    f.hint = hint;
    f
}

const fn own(
    mut f: FieldSpec,
    help: &'static str,
    default: &'static str,
    hint: &'static str,
) -> FieldSpec {
    f.fallback_help = help;
    f.fallback_default = default;
    f.hint = hint;
    f
}

use FieldKind as K;

/// `npm install -g @anthropic-ai/claude-code` (the same hint setup and `neil init` give).
pub const CLAUDE_INSTALL: &str = "npm install -g @anthropic-ai/claude-code";
/// The Narro CLI.
pub const NARRO_INSTALL: &str = "npm install -g @getnarro/cli";

static CLAUDE_FIELDS: &[FieldSpec] = &[field(
    "claude_bin",
    Some("global.claude_bin"),
    "Program",
    false,
    K::Path,
)];

static SLACK_THREADS_FIELDS: &[FieldSpec] = &[
    hinted(
        field(
            "claude_user_id",
            Some("bridges.slack_threads.claude_user_id"),
            "Claude's member id",
            true,
            K::Text,
        ),
        "In Slack open Claude's profile, then ⋮ → Copy member ID (starts with U).",
    ),
    hinted(
        field(
            "channels",
            Some("bridges.slack_threads.channels"),
            "Channels",
            true,
            K::List,
        ),
        "In Slack open the channel details; the channel id (C… or G…) is at the bottom.",
    ),
    hinted(
        field(
            "workspace_host",
            Some("bridges.slack_threads.workspace_host"),
            "Workspace address",
            false,
            K::Text,
        ),
        "Filled in from the token after it is stored, e.g. acme.slack.com.",
    ),
    field(
        "credential",
        Some("bridges.slack_threads.credential"),
        "Token location",
        false,
        K::Text,
    ),
    field(
        "poll_secs",
        Some("bridges.slack_threads.poll_secs"),
        "Check every (seconds)",
        false,
        K::Number,
    ),
    field(
        "lookback_hours",
        Some("bridges.slack_threads.lookback_hours"),
        "Look back (hours)",
        false,
        K::Number,
    ),
];

static SLACK_FIELDS: &[FieldSpec] = &[
    field(
        "channel",
        Some("bridges.slack.channel"),
        "Channel",
        true,
        K::Text,
    ),
    field(
        "allowed_user_ids",
        Some("bridges.slack.allowed_user_ids"),
        "Allowed users",
        false,
        K::List,
    ),
];

static NOTIFY_FIELDS: &[FieldSpec] = &[
    field("urgency", Some("notify.urgency"), "Urgency", false, K::Text),
    field("sound", Some("notify.sound"), "Sound", false, K::Bool),
    field(
        "only_when_unfocused",
        Some("notify.only_when_unfocused"),
        "Only when Neil is in the background",
        false,
        K::Bool,
    ),
];

static ANU_FIELDS: &[FieldSpec] = &[
    own(
        field("identity", None, "Identity name", true, K::Text),
        "Your name for this anu identity in Neil: a-z, 0-9 and -.",
        "none",
        "Any short name, e.g. your GitHub login.",
    ),
    own(
        field("handle", None, "Handle", false, K::Text),
        "What the identity is on anu, e.g. example.com or github:you (display only).",
        "none",
        "",
    ),
];

static NARRO_FIELDS: &[FieldSpec] = &[
    hinted(
        field(
            "allowed_hosts",
            Some("integrations.narro.allowed_hosts"),
            "Allowed sites",
            true,
            K::List,
        ),
        "Exact host names or *.suffix; plain http only for localhost.",
    ),
    field(
        "bin",
        Some("integrations.narro.bin"),
        "Program",
        false,
        K::Path,
    ),
    field(
        "viewport",
        Some("integrations.narro.viewport"),
        "Window size",
        false,
        K::Text,
    ),
    field(
        "timeout_secs",
        Some("integrations.narro.timeout_secs"),
        "Time limit (seconds)",
        false,
        K::Number,
    ),
];

static WEB_FIELDS: &[FieldSpec] = &[field(
    "port",
    Some("surface.web.port"),
    "Port",
    false,
    K::Port,
)];

static BACKUP_FIELDS: &[FieldSpec] = &[
    field("dir", Some("backup.dir"), "Folder", false, K::Path),
    field("keep", Some("backup.keep"), "Copies kept", false, K::Number),
    field(
        "interval_secs",
        Some("backup.interval_secs"),
        "Every (seconds)",
        false,
        K::Number,
    ),
];

static SLACK_USER: &[SecretSpec] = &[SecretSpec {
    name: "slack-user",
    label: "Slack user token",
    create_url: "https://api.slack.com/apps?new_app=1",
    create_command: "",
    scopes: super::SLACK_USER_SCOPES,
    shape: Shape::SlackUserToken,
}];

static SLACK_WEBHOOK: &[SecretSpec] = &[SecretSpec {
    name: "slack-webhook",
    label: "Slack incoming webhook",
    create_url: "https://api.slack.com/messaging/webhooks",
    create_command: "",
    scopes: &[],
    shape: Shape::SlackWebhook,
}];

static ANU_KEY: &[SecretSpec] = &[SecretSpec {
    name: "anu-<identity>",
    label: "anu API key",
    create_url: "https://anu.network",
    create_command: "anu join --github",
    scopes: &[],
    shape: Shape::Opaque,
}];

static TOOL_SECRET: &[SecretSpec] = &[SecretSpec {
    name: "<entry>",
    label: "Tool secret",
    create_url: "",
    create_command: "",
    scopes: &[],
    shape: Shape::Opaque,
}];

static SPECS: [Spec; 13] = [
    Spec {
        id: Id::Claude,
        name: "Claude Code",
        purpose: "The program Neil starts for every session.",
        docs: "docs/INSTALL.md",
        needs: "the claude program and a login",
        enable_key: None,
        fields: CLAUDE_FIELDS,
        secrets: &[],
        install: CLAUDE_INSTALL,
        required: true,
    },
    Spec {
        id: Id::Github,
        name: "GitHub (pull requests)",
        purpose: "Shows CI and review state of a session's pull request.",
        docs: "docs/CONFIG.md",
        needs: "the gh program, signed in",
        enable_key: None,
        fields: &[],
        secrets: &[],
        install: "https://cli.github.com",
        required: false,
    },
    Spec {
        id: Id::SlackThreads,
        name: "Slack threads",
        purpose: "Follow Slack threads where Claude is working, and answer from Neil.",
        docs: "docs/SLACK_THREADS.md",
        needs: "a Slack user token, Claude's member id, channels",
        enable_key: Some("bridges.slack_threads.enabled"),
        fields: SLACK_THREADS_FIELDS,
        secrets: SLACK_USER,
        install: "",
        required: false,
    },
    Spec {
        id: Id::Slack,
        name: "Slack notifications",
        purpose: "Send \"needs you\" notifications to a Slack channel.",
        docs: "docs/NOTIFICATIONS.md",
        needs: "an incoming webhook",
        enable_key: Some("bridges.slack.enabled"),
        fields: SLACK_FIELDS,
        secrets: SLACK_WEBHOOK,
        install: "",
        required: false,
    },
    Spec {
        id: Id::Notify,
        name: "Desktop notifications",
        purpose: "Desktop notifications when a session needs you.",
        docs: "docs/NOTIFICATIONS.md",
        needs: "a build with desktop notifications",
        enable_key: Some("notify.enabled"),
        fields: NOTIFY_FIELDS,
        secrets: &[],
        install: "",
        required: false,
    },
    Spec {
        id: Id::Anu,
        name: "anu.network",
        purpose: "Post signed field notes to anu.network from a session.",
        docs: "docs/ANU.md",
        needs: "an identity and its API key",
        enable_key: None,
        fields: ANU_FIELDS,
        secrets: ANU_KEY,
        install: "",
        required: false,
    },
    Spec {
        id: Id::Narro,
        name: "Browser checks (Narro)",
        purpose: "Let a session check a web page in a real browser.",
        docs: "docs/NARRO.md",
        needs: "the narro program and allowed sites",
        enable_key: Some("integrations.narro.enabled"),
        fields: NARRO_FIELDS,
        secrets: &[],
        install: NARRO_INSTALL,
        required: false,
    },
    Spec {
        id: Id::Tools,
        name: "CLI tools",
        purpose: "Your own command-line tools, offered to sessions with limits.",
        docs: "docs/TOOLS.md",
        needs: "each tool's program and secrets",
        enable_key: None,
        fields: &[],
        secrets: TOOL_SECRET,
        install: "neil tools add",
        required: false,
    },
    Spec {
        id: Id::Web,
        name: "Web page",
        purpose: "A read-only page of your fleet on this computer.",
        docs: "docs/CONFIG.md",
        needs: "a build with the web page",
        enable_key: Some("surface.web.enabled"),
        fields: WEB_FIELDS,
        secrets: &[],
        install: "",
        required: false,
    },
    Spec {
        id: Id::Plugins,
        name: "Plugins",
        purpose: "Sandboxed add-ons that extend Neil.",
        docs: "docs/PLUGINS.md",
        needs: "a build with plugins",
        enable_key: None,
        fields: &[],
        secrets: &[],
        install: "neil plugin install <dir>",
        required: false,
    },
    Spec {
        id: Id::Workflows,
        name: "Workflows and schedules",
        purpose: "Repeatable multi-step jobs, on demand or on a schedule.",
        docs: "docs/WORKFLOWS.md",
        needs: "workflow files",
        enable_key: None,
        fields: &[],
        secrets: TOOL_SECRET,
        install: "",
        required: false,
    },
    Spec {
        id: Id::Backup,
        name: "Backups",
        purpose: "Regular copies of Neil's database.",
        docs: "docs/BACKUP.md",
        needs: "a writable folder",
        enable_key: None,
        fields: BACKUP_FIELDS,
        secrets: &[],
        install: "",
        required: false,
    },
    Spec {
        id: Id::Update,
        name: "Updates",
        purpose: "Check for a new Neil version at start.",
        docs: "docs/INSTALL.md",
        needs: "network",
        enable_key: Some("update.auto"),
        fields: &[],
        secrets: &[],
        install: "",
        required: false,
    },
];

/// The description of `id`.
pub fn spec(id: Id) -> &'static Spec {
    SPECS
        .iter()
        .find(|s| s.id == id)
        .expect("every Id has a Spec")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_id_has_one_spec_in_order() {
        for (s, id) in SPECS.iter().zip(Id::ALL) {
            assert_eq!(s.id, id);
            assert_eq!(spec(id).id, id);
            assert!(!s.name.is_empty() && s.purpose.ends_with('.'), "{id}");
        }
    }

    #[test]
    fn config_fields_are_documented_and_help_agrees() {
        for id in Id::ALL {
            for f in spec(id).fields {
                match f.path {
                    Some(p) => {
                        let d = docs::get(p).unwrap_or_else(|| panic!("{p} not in config::docs"));
                        assert_eq!(f.help(), d.summary);
                        assert_eq!(f.default_text(), d.default);
                    }
                    None => assert!(!f.help().is_empty(), "{id}.{}", f.key),
                }
            }
            if let Some(k) = spec(id).enable_key {
                assert!(docs::get(k).is_some(), "{k}");
            }
        }
    }

    #[test]
    fn purposes_match_design_copy() {
        assert_eq!(
            spec(Id::SlackThreads).purpose,
            "Follow Slack threads where Claude is working, and answer from Neil."
        );
        assert_eq!(
            spec(Id::Backup).purpose,
            "Regular copies of Neil's database."
        );
    }

    #[test]
    fn field_lookup_by_key_or_path() {
        let s = spec(Id::SlackThreads);
        assert_eq!(s.field("channels").unwrap().key, "channels");
        assert_eq!(
            s.field("bridges.slack_threads.claude_user_id").unwrap().key,
            "claude_user_id"
        );
        assert!(s.field("token").is_none());
        assert_eq!(s.required_fields().count(), 2);
    }

    #[test]
    fn slack_secret_links_to_manifest() {
        let l = spec(Id::SlackThreads).secrets[0].create_link();
        assert!(l.starts_with("https://api.slack.com/apps?new_app=1&manifest_json="));
    }
}
