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
    /// Where to find the value ("Open the Backups folder").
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
    /// Any single-line value without spaces.
    Opaque,
}

impl Shape {
    /// A short hint for people ("starts with xoxp-").
    pub const fn hint(self) -> &'static str {
        match self {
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
    /// Page where the secret is created.
    pub create_url: &'static str,
    /// Or a command that prints it (`anu join --github`).
    pub create_command: &'static str,
    /// Scopes, in words.
    pub scopes: &'static [&'static str],
    pub shape: Shape,
}

impl SecretSpec {
    /// The exact page to open.
    pub fn create_link(&self) -> String {
        self.create_url.to_string()
    }
}

/// The steps of adding a CLI tool (`neil tools add`, the hub's "Add a tool"): one field per
/// flag, the same keys. Used by `neil connect tools --set key=value`.
static TOOL_ADD_FIELDS: &[FieldSpec] = &[
    own(
        field("name", None, "Name", true, K::Text),
        "1-32 of a-z 0-9 - _ ; also the tool's name for Claude.",
        "none",
        "e.g. gh or kctl",
    ),
    own(
        field("bin", None, "Program", true, K::Text),
        "The program: a name on PATH, or an absolute path. Run without a shell.",
        "none",
        "e.g. gh or /usr/local/bin/kubectl",
    ),
    own(
        field("purpose", None, "Purpose", true, K::Text),
        "When Claude should use it, in one sentence.",
        "none",
        "e.g. GitHub: read pull requests and CI runs",
    ),
    own(
        field("allow", None, "Allowed calls", false, K::List),
        "Argument patterns Claude may use after the program; none means every call is refused.",
        "none",
        "e.g. pr view *, pr list *",
    ),
    own(
        field("deny", None, "Denied calls", false, K::List),
        "Argument patterns that are always refused (they win over allowed ones).",
        "none",
        "e.g. pr view * --web",
    ),
    own(
        field("env", None, "Login variables", false, K::List),
        "Variables the program needs, as NAME=keychain:<entry> or NAME=env:<VAR>; never a value.",
        "none",
        "e.g. GH_TOKEN=keychain:gh-token; store the value afterwards on the Tools card",
    ),
    own(
        field("pass_env", None, "Passed-through variables", false, K::List),
        "Non-secret variables handed on from Neil's environment.",
        "none",
        "e.g. KUBECONFIG",
    ),
    own(
        field("expose", None, "How Claude reaches it", false, K::Text),
        "mcp (enforced, default), bash or both.",
        "mcp",
        "",
    ),
    own(
        field("test", None, "Health check", false, K::Text),
        "Arguments for the health check; `neil tools test` runs them.",
        "--version",
        "e.g. auth status",
    ),
    own(
        field("cwd", None, "Working folder", false, K::Path),
        "Where the program runs.",
        "none",
        "",
    ),
    own(
        field("timeout", None, "Time limit (seconds)", false, K::Number),
        "How long one call may run.",
        "60",
        "",
    ),
    own(
        field("only_profile", None, "Only in profiles", false, K::List),
        "Offer the tool only in these profiles; empty means all.",
        "all",
        "",
    ),
];

/// The fields of adding a CLI tool, the same steps as `neil tools add`.
pub fn tool_add_fields() -> &'static [FieldSpec] {
    TOOL_ADD_FIELDS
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

/// How to install Claude Code: the native installer (the same hint setup and `neil init`
/// give). The npm package is deprecated; `claude doctor` warns about a leftover npm install.
#[cfg(not(windows))]
pub const CLAUDE_INSTALL: &str = "curl -fsSL https://claude.ai/install.sh | bash";
/// How to install Claude Code: the native installer (PowerShell).
#[cfg(windows)]
pub const CLAUDE_INSTALL: &str = "irm https://claude.ai/install.ps1 | iex";
/// The Narro CLI.
pub const NARRO_INSTALL: &str = "npm install -g @getnarro/cli";

static CLAUDE_FIELDS: &[FieldSpec] = &[field(
    "claude_bin",
    Some("global.claude_bin"),
    "Program",
    false,
    K::Path,
)];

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

static SPECS: [Spec; 12] = [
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
        id: Id::Slack,
        name: "Slack",
        purpose: "Slack for agent sessions, through the Slack connector in Claude. Read-only here.",
        docs: "docs/INTEGRATIONS.md",
        needs: "a Slack connector set up in Claude",
        enable_key: None,
        fields: &[],
        secrets: &[],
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
    fn tool_add_fields_mirror_the_cli_flags() {
        let keys: Vec<&str> = tool_add_fields().iter().map(|f| f.key).collect();
        assert_eq!(
            keys,
            [
                "name",
                "bin",
                "purpose",
                "allow",
                "deny",
                "env",
                "pass_env",
                "expose",
                "test",
                "cwd",
                "timeout",
                "only_profile"
            ]
        );
        let req: Vec<&str> = tool_add_fields()
            .iter()
            .filter(|f| f.required)
            .map(|f| f.key)
            .collect();
        assert_eq!(req, ["name", "bin", "purpose"]);
        assert!(tool_add_fields().iter().all(|f| !f.help().is_empty()));
    }

    #[test]
    fn purposes_match_design_copy() {
        assert_eq!(
            spec(Id::Backup).purpose,
            "Regular copies of Neil's database."
        );
    }
}
