//! The capability registry (docs/design/discoverability.md section 1): every thing Neil can
//! do, in one list, with a plain-English line, where its settings live and its current status.
//! Pure: the caller supplies the config, the setup checklist and the counts of things that live
//! in files of their own (workflows, tools, plugins). A status never holds a secret value.

use crate::config::{Config, default_attention, default_states};
use crate::onboard::status::{Checklist, ItemState, Page};
use serde::Serialize;
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Sessions,
    Workflows,
    Rules,
    Sources,
    Notify,
    Integrations,
    Profiles,
    Keyboard,
    Web,
    Cli,
    Data,
}

impl Category {
    pub const ALL: [Category; 11] = [
        Category::Sessions,
        Category::Workflows,
        Category::Rules,
        Category::Sources,
        Category::Notify,
        Category::Integrations,
        Category::Profiles,
        Category::Keyboard,
        Category::Web,
        Category::Cli,
        Category::Data,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Category::Sessions => "Sessions",
            Category::Workflows => "Workflows",
            Category::Rules => "Rules",
            Category::Sources => "Sources",
            Category::Notify => "Notifications",
            Category::Integrations => "Integrations",
            Category::Profiles => "Profiles",
            Category::Keyboard => "Keyboard",
            Category::Web => "Web and remote",
            Category::Cli => "Command line",
            Category::Data => "Data and updates",
        }
    }
}

/// A file a capability's settings or items live in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigFile {
    NeilToml,
    Workflows,
    Tools,
    Plugins,
    Onboarding,
}

impl ConfigFile {
    pub fn label(self) -> &'static str {
        match self {
            ConfigFile::NeilToml => "neil.toml",
            ConfigFile::Workflows => "workflows folder",
            ConfigFile::Tools => "tools.toml",
            ConfigFile::Plugins => "plugins folder",
            ConfigFile::Onboarding => "onboarding.toml",
        }
    }
}

/// The one thing a row offers to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum Act {
    OpenSetup(Page),
    OpenIntegrations,
    /// The in-app guide "Try cloud discovery".
    OpenCloudGuide,
    Create(&'static str),
    EditFile(ConfigFile),
    Docs,
    Palette(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "state", content = "detail")]
pub enum Status {
    /// Set up (or defined) and working.
    Ready,
    /// Built-in behaviour only; nothing of yours defined.
    Default,
    NeedsSetup(String),
    /// Turned off.
    Off,
    /// A needed program or the config itself is missing.
    Unavailable(String),
}

impl Status {
    /// One or two words; never colour alone.
    pub fn word(&self) -> &'static str {
        match self {
            Status::Ready => "ready",
            Status::Default => "built-in",
            Status::NeedsSetup(_) => "needs setup",
            Status::Off => "off",
            Status::Unavailable(_) => "unavailable",
        }
    }
}

/// What the status is judged from. Counts come from the caller (they need the file system).
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    pub cfg: &'a Config,
    pub checklist: Option<&'a Checklist>,
    pub workflows: usize,
    pub tools: usize,
    pub plugins: usize,
}

type Check = fn(&Ctx) -> (Status, Option<String>);

#[derive(Clone, Copy, Serialize)]
pub struct Capability {
    /// Stable: `sessions.local`, `rules.attention`, ...
    pub id: &'static str,
    pub title: &'static str,
    /// At most 90 characters, plain English.
    pub summary: &'static str,
    pub category: Category,
    /// Top-level config keys it owns.
    pub sections: &'static [&'static str],
    pub files: &'static [ConfigFile],
    /// CLI subcommands; a top-level entry covers its children.
    pub commands: &'static [&'static str],
    /// Path from the repository root.
    pub docs: &'static str,
    /// The setup page that configures it, if any.
    pub setup: Option<Page>,
    pub primary: Act,
    #[serde(skip)]
    check: Check,
}

fn ready() -> (Status, Option<String>) {
    (Status::Ready, None)
}

fn plural(n: usize, what: &str) -> String {
    if n == 1 {
        format!("1 {what}")
    } else {
        format!("{n} {what}s")
    }
}

fn count_or_default(n: usize, what: &str) -> (Status, Option<String>) {
    if n == 0 {
        (Status::Default, None)
    } else {
        (Status::Ready, Some(plural(n, what)))
    }
}

fn built_in(is_default: bool, n: usize, what: &str) -> (Status, Option<String>) {
    if is_default {
        (Status::Default, None)
    } else {
        (Status::Ready, Some(plural(n, what)))
    }
}

fn changed<T: Serialize>(a: &T, default: &T) -> (Status, Option<String>) {
    let same = serde_json::to_value(a).ok() == serde_json::to_value(default).ok();
    if same {
        (Status::Default, None)
    } else {
        (Status::Ready, Some("customised".into()))
    }
}

fn on_off(on: bool) -> (Status, Option<String>) {
    if on { ready() } else { (Status::Off, None) }
}

fn from_item(s: ItemState, fallback: &Status) -> (Status, Option<String>) {
    match s {
        ItemState::Done => ready(),
        ItemState::Optional | ItemState::Skipped => (fallback.clone(), None),
        ItemState::Missing => (Status::NeedsSetup("not set up yet".into()), None),
        ItemState::Broken => (Status::NeedsSetup("needs a fix".into()), None),
        ItemState::Blocked => (Status::Unavailable("config does not load".into()), None),
    }
}

/// Setup page state when a checklist is known, else `fallback`.
fn setup_page(c: &Ctx, p: Page, fallback: Status) -> (Status, Option<String>) {
    match c.checklist {
        Some(l) => from_item(l.page_state(p), &fallback),
        None => (fallback, None),
    }
}

/// One checklist item by id (`integrations.gh`).
fn item_status(c: &Ctx, id: &str) -> (Status, Option<String>) {
    let Some(i) = c
        .checklist
        .and_then(|l| l.items.iter().find(|i| i.id == id))
    else {
        return (Status::Default, None);
    };
    match i.state {
        ItemState::Missing => (
            Status::Unavailable("not found on this machine".into()),
            None,
        ),
        s => from_item(s, &Status::Default),
    }
}

fn check_opencode(c: &Ctx) -> (Status, Option<String>) {
    use crate::local::Agent;
    let used = c
        .cfg
        .profiles
        .values()
        .any(|p| p.default_agent == Some(Agent::Opencode));
    if used {
        (Status::Ready, Some("default agent of a profile".into()))
    } else {
        (Status::Default, None)
    }
}

fn check_agents(c: &Ctx) -> (Status, Option<String>) {
    use crate::local::Agent;
    let other = |a: Agent| !matches!(a, Agent::Claude | Agent::Opencode);
    if c.cfg
        .profiles
        .values()
        .any(|p| p.default_agent.is_some_and(other))
    {
        (Status::Ready, Some("default agent of a profile".into()))
    } else if !c.cfg.agent.is_empty() {
        (Status::Ready, Some("[[agent]] in your config".into()))
    } else {
        (Status::Default, None)
    }
}

fn check_notify(c: &Ctx) -> (Status, Option<String>) {
    if !c.cfg.notify.enabled {
        return (Status::Off, None);
    }
    setup_page(c, Page::Notify, Status::Default)
}

fn check_narro(c: &Ctx) -> (Status, Option<String>) {
    match &c.cfg.integrations.narro {
        Some(n) if n.enabled => match c.checklist {
            Some(_) => item_status(c, "integrations.narro"),
            None => ready(),
        },
        _ => (Status::Off, None),
    }
}

fn check_backup(c: &Ctx) -> (Status, Option<String>) {
    match &c.cfg.backup {
        Some(b) if b.interval_secs > 0 => (
            Status::Ready,
            Some(format!("every {} s, keeps {}", b.interval_secs, b.keep)),
        ),
        _ => (Status::Off, Some("automatic backups off".into())),
    }
}

/// Status of one capability. Never contains a secret value.
pub fn status(c: &Capability, ctx: &Ctx) -> Status {
    (c.check)(ctx).0
}

/// A short extra, such as "3 sources"; `None` when there is nothing to add.
pub fn note(c: &Capability, ctx: &Ctx) -> Option<String> {
    (c.check)(ctx).1
}

/// Markdown table for `docs/CAPABILITIES.md`.
pub fn markdown_table() -> String {
    let mut s = String::from(
        "| Capability | What it does | Config keys | Commands | Docs |\n|---|---|---|---|---|\n",
    );
    let list = |v: &[&str], tick: bool| -> String {
        if v.is_empty() {
            "-".into()
        } else if tick {
            v.iter()
                .map(|x| format!("`{x}`"))
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            v.join(", ")
        }
    };
    for c in ALL {
        let name = c.docs.rsplit('/').next().unwrap_or(c.docs);
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | [{name}]({}) |",
            c.title,
            c.summary,
            list(c.sections, true),
            list(c.commands, true),
            c.docs.strip_prefix("docs/").unwrap_or(c.docs),
        );
    }
    s
}

/// The prompt that asks Claude to edit Neil's configuration (design: discoverability section 2).
/// Pure. `schema_md` and `current` must already be filtered to the item and free of secret
/// values; the caller passes the result through the process-wide redactor.
pub fn claude_prompt(
    item: Option<&Capability>,
    target: &std::path::Path,
    layer_label: &str,
    schema_md: &str,
    current: &str,
) -> String {
    let mut p = format!(
        "You are editing Neil's configuration. Target file: {} ({layer_label}).\n",
        target.display()
    );
    if let Some(c) = item {
        let _ = writeln!(p, "Goal: {} \u{2014} {}", c.title, c.summary);
    }
    let dir = target.parent().unwrap_or(target);
    let _ = writeln!(
        p,
        "Rules: edit only {} (and files under {}/workflows for workflows); keep comments; never write tokens/passwords/API keys (use `neil secret set`); after editing run `neil config check {}` and fix every error. Exact types, allowed values and examples: `neil config explain <key>` (e.g. `subscription.kind`, `workflow.step`); a workflow file: `neil config check --file <file> --json`; full JSON Schema: `neil config schema --format json-schema`.",
        target.display(),
        dir.display(),
        target.display()
    );
    let _ = writeln!(p, "Schema:\n{}", schema_md.trim_end());
    let _ = writeln!(
        p,
        "Current effective values and their origin:\n{}",
        current.trim_end()
    );
    p
}

/// The capability with this id.
pub fn find(id: &str) -> Option<&'static Capability> {
    ALL.iter().find(|c| c.id == id)
}

pub static ALL: &[Capability] = &[
    Capability {
        id: "sessions.cloud",
        title: "Cloud sessions",
        summary: "Run Claude Code in Anthropic's cloud on your repos and watch every session.",
        category: Category::Sessions,
        sections: &[],
        files: &[ConfigFile::NeilToml],
        commands: &["spawn", "explain", "project", "plan", "prompts"],
        docs: "docs/CONFIG.md",
        setup: Some(Page::Config),
        primary: Act::OpenSetup(Page::Config),
        check: |c| setup_page(c, Page::Config, Status::Default),
    },
    Capability {
        id: "sessions.cloud_discovery",
        title: "Cloud discovery",
        summary: "Find cloud sessions you started on the phone or the web. Try it step by step.",
        category: Category::Sessions,
        sections: &["source"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CLOUD_FOLLOW.md",
        setup: None,
        primary: Act::OpenCloudGuide,
        check: |c| {
            if c.cfg.source.iter().any(|s| s.kind == "cloud_discovery") {
                (Status::Ready, None)
            } else {
                (Status::Default, Some("not enabled".into()))
            }
        },
    },
    Capability {
        id: "sessions.local",
        title: "Local sessions",
        summary: "Run Claude on this machine, in folders you allow, so it can use your local tools.",
        category: Category::Sessions,
        sections: &["allow_rules"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/LOCAL.md",
        setup: Some(Page::WorkDirs),
        primary: Act::OpenSetup(Page::WorkDirs),
        check: |c| setup_page(c, Page::WorkDirs, Status::Default),
    },
    Capability {
        id: "sessions.opencode",
        title: "opencode sessions",
        summary: "Use opencode instead of Claude for local sessions, per profile or per session.",
        category: Category::Sessions,
        sections: &[],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/OPENCODE.md",
        setup: Some(Page::Agents),
        primary: Act::OpenSetup(Page::Agents),
        check: check_opencode,
    },
    Capability {
        id: "sessions.agents",
        title: "Other coding agents",
        summary: "Run Codex CLI, Gemini CLI, aider or your own agent as local sessions.",
        category: Category::Sessions,
        sections: &["agent"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/AGENTS.md",
        setup: None,
        primary: Act::Docs,
        check: check_agents,
    },
    Capability {
        id: "sessions.resume",
        title: "Resume after a restart",
        summary: "Pick up sessions a restart of Neil left behind with claude --resume.",
        category: Category::Sessions,
        sections: &[],
        files: &[],
        commands: &["sessions"],
        docs: "docs/LOCAL.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "sessions.attachments",
        title: "Attachments and images",
        summary: "Drop, paste or pick files for a local session; images in its output show as previews.",
        category: Category::Sessions,
        sections: &[],
        files: &[],
        commands: &[],
        docs: "docs/ATTACHMENTS.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "sessions.rail",
        title: "Session rail relevance",
        summary: "Shows sessions that need you, run, or changed lately on top; the rest in collapsed groups.",
        category: Category::Sessions,
        sections: &["rail"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| {
            if c.cfg.rail.relevance {
                (Status::Default, None)
            } else {
                (Status::Off, None)
            }
        },
    },
    Capability {
        id: "sessions.remind",
        title: "Reminders and daily digest",
        summary: "Snooze or remind a row, hold alerts in focus mode, print what needs you with neil digest.",
        category: Category::Sessions,
        sections: &["focus"],
        files: &[ConfigFile::NeilToml],
        commands: &["digest"],
        docs: "docs/NOTIFICATIONS.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |_| (Status::Default, None),
    },
    Capability {
        id: "sessions.grants",
        title: "Session grants",
        summary: "Let one MCP tool with pinned arguments run without a prompt, in one session, for a while.",
        category: Category::Sessions,
        sections: &["grants"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/GRANTS.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| {
            if c.cfg.grants.enabled {
                (Status::Default, None)
            } else {
                (Status::Off, None)
            }
        },
    },
    Capability {
        id: "sessions.review",
        title: "Review changes",
        summary: "Read what a local session changed, file by file, and send it notes as one prompt (R).",
        category: Category::Sessions,
        sections: &[],
        files: &[],
        commands: &[],
        docs: "docs/REVIEW.md",
        setup: None,
        primary: Act::Docs,
        check: |_| (Status::Default, None),
    },
    Capability {
        id: "sessions.handoff",
        title: "Handoff",
        summary: "Continue a local session in the cloud, or a cloud session here: read-only checks, one key.",
        category: Category::Sessions,
        sections: &[],
        files: &[],
        commands: &[],
        docs: "docs/CLOUD_FOLLOW.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "sessions.watches",
        title: "Quick commands and watches",
        summary: "! starts a saved command; kubectl, docker and your own patterns become row state.",
        category: Category::Sessions,
        sections: &["command"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/WATCHES.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "sessions.claude_projects",
        title: "Claude Code projects",
        summary: "Link a claude.ai/code project; group its sessions; paste a session link to file one.",
        category: Category::Sessions,
        sections: &["project"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/PROJECTS.md",
        setup: None,
        primary: Act::Docs,
        check: |c| {
            if c.cfg.project.is_empty() {
                (Status::Default, Some("no project declared".into()))
            } else {
                ready()
            }
        },
    },
    Capability {
        id: "sessions.services",
        title: "Services",
        summary: "a d runs a dev server, a watcher or a test run from the lanes; it stops with Neil.",
        category: Category::Sessions,
        sections: &[],
        files: &[],
        commands: &[],
        docs: "docs/SERVICES.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "sessions.wizard",
        title: "New-session wizard",
        summary: "The questions Neil asks when you start a new session; add or reorder your own.",
        category: Category::Sessions,
        sections: &["wizard"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| count_or_default(c.cfg.wizard.len(), "wizard"),
    },
    Capability {
        id: "environments",
        title: "Cloud environments",
        summary: "Name your Claude cloud environments and give each a starting prompt.",
        category: Category::Sessions,
        sections: &["environments"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| count_or_default(c.cfg.environments.len(), "environment"),
    },
    Capability {
        id: "repos",
        title: "Repositories",
        summary: "Tell Neil which repos you work on, their environment and per-repo prompt.",
        category: Category::Sessions,
        sections: &["repos"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: Some(Page::Repos),
        primary: Act::OpenSetup(Page::Repos),
        check: |c| {
            setup_page(
                c,
                Page::Repos,
                count_or_default(c.cfg.repos.len(), "repo").0,
            )
        },
    },
    Capability {
        id: "prompts",
        title: "Prompts",
        summary: "The standing instructions added to every new session, in layers you control.",
        category: Category::Sessions,
        sections: &["prompts"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| changed(&c.cfg.prompts, &Config::default().prompts),
    },
    Capability {
        id: "workflows",
        title: "Workflows",
        summary: "Repeatable tasks written as small files: steps, inputs, and your approval where needed.",
        category: Category::Workflows,
        sections: &[],
        files: &[ConfigFile::Workflows],
        commands: &["wf"],
        docs: "docs/WORKFLOWS.md",
        setup: None,
        primary: Act::Create("workflow"),
        check: |c| count_or_default(c.workflows, "workflow"),
    },
    Capability {
        id: "workflows.schedules",
        title: "Schedules and triggers",
        summary: "Run a workflow on a timetable or when an event happens, while Neil is open.",
        category: Category::Workflows,
        sections: &[],
        files: &[ConfigFile::Workflows],
        commands: &[],
        docs: "docs/WORKFLOWS.md",
        setup: None,
        primary: Act::Docs,
        check: |c| {
            if c.workflows == 0 {
                (Status::Default, None)
            } else {
                ready()
            }
        },
    },
    Capability {
        id: "rules.state",
        title: "Session states",
        summary: "Rules that decide what state a session is in and its traffic light.",
        category: Category::Rules,
        sections: &["state"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| {
            built_in(
                c.cfg.state.is_empty() || c.cfg.state == default_states(),
                c.cfg.state.len(),
                "state rule",
            )
        },
    },
    Capability {
        id: "rules.flow",
        title: "Pull request flow",
        summary: "Stages a pull request moves through, and when it enters each.",
        category: Category::Rules,
        sections: &["flow"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| built_in(c.cfg.flow.is_empty(), c.cfg.flow.len(), "flow"),
    },
    Capability {
        id: "rules.attention",
        title: "Attention rules",
        summary: "Rules that say what needs you now and how urgent it is.",
        category: Category::Rules,
        sections: &["attention"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| {
            built_in(
                c.cfg.attention.is_empty() || c.cfg.attention == default_attention(),
                c.cfg.attention.len(),
                "attention rule",
            )
        },
    },
    Capability {
        id: "rules.queue",
        title: "Queues",
        summary: "Named lists of work, such as a review queue, built from your own conditions.",
        category: Category::Rules,
        sections: &["queue"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| built_in(c.cfg.queue.is_empty(), c.cfg.queue.len(), "queue"),
    },
    Capability {
        id: "rules.group",
        title: "Groups",
        summary: "Group sessions on the board by a field you choose.",
        category: Category::Rules,
        sections: &["group"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| built_in(c.cfg.group.is_empty(), c.cfg.group.len(), "group"),
    },
    Capability {
        id: "rules.light",
        title: "Traffic-light order",
        summary: "Which light colour outranks another when a session matches several rules.",
        category: Category::Rules,
        sections: &["light"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| changed(&c.cfg.light, &Config::default().light),
    },
    Capability {
        id: "rules.overlay",
        title: "Repo overlays",
        summary: "Which settings a repository's own neil.toml may change (it can only narrow).",
        category: Category::Rules,
        sections: &["overlay"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/SECURITY.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| changed(&c.cfg.overlay, &Config::default().overlay),
    },
    Capability {
        id: "rules.thresholds",
        title: "Thresholds",
        summary: "Timings and limits: watchdog, context warning, polling speed.",
        category: Category::Rules,
        sections: &["thresholds", "ui", "retention"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| changed(&c.cfg.thresholds, &Config::default().thresholds),
    },
    Capability {
        id: "writes",
        title: "Checked writes",
        summary: "Name a write Neil may do, the shape it must have, and the check that proves it.",
        category: Category::Rules,
        sections: &["write"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| count_or_default(c.cfg.write.len(), "write"),
    },
    Capability {
        id: "sources",
        title: "Sources",
        summary: "Where Neil looks for work, such as your open pull requests, and how often.",
        category: Category::Sources,
        sections: &["source"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| count_or_default(c.cfg.source.len(), "source"),
    },
    Capability {
        id: "sources.subscriptions",
        title: "Subscriptions",
        summary: "Watch GitHub repositories or a Claude connector such as Slack and react to what is new.",
        category: Category::Sources,
        sections: &["subscription"],
        files: &[ConfigFile::NeilToml],
        commands: &["sub"],
        docs: "docs/SUBSCRIPTIONS.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| count_or_default(c.cfg.subscription.len(), "subscription"),
    },
    Capability {
        id: "notifications",
        title: "Notifications",
        summary: "Desktop alerts when a session asks something, finishes or fails, with quiet hours.",
        category: Category::Notify,
        sections: &["notify"],
        files: &[ConfigFile::NeilToml],
        commands: &["notify"],
        docs: "docs/NOTIFICATIONS.md",
        setup: Some(Page::Notify),
        primary: Act::OpenSetup(Page::Notify),
        check: check_notify,
    },
    Capability {
        id: "integrations.hub",
        title: "Integrations hub",
        summary: "One place to see, set up and test everything Neil talks to.",
        category: Category::Integrations,
        sections: &[],
        files: &[ConfigFile::NeilToml],
        commands: &["connect"],
        docs: "docs/INTEGRATIONS.md",
        setup: Some(Page::Integrations),
        primary: Act::OpenIntegrations,
        check: |c| setup_page(c, Page::Integrations, Status::Default),
    },
    Capability {
        id: "integrations.gh",
        title: "GitHub (gh)",
        summary: "Show pull request status and review comments using your gh login.",
        category: Category::Integrations,
        sections: &[],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/INTEGRATIONS.md",
        setup: Some(Page::Integrations),
        primary: Act::OpenIntegrations,
        check: |c| item_status(c, "integrations.gh"),
    },
    Capability {
        id: "integrations.narro",
        title: "Narro browser checks",
        summary: "Let Claude check a web page in a real browser, only on hosts you allow.",
        category: Category::Integrations,
        sections: &["integrations"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/NARRO.md",
        setup: Some(Page::Integrations),
        primary: Act::OpenIntegrations,
        check: check_narro,
    },
    Capability {
        id: "integrations.slack",
        title: "Slack",
        summary: "Slack via Claude's connector: Neil shows its state and posts a root with a thread reply.",
        category: Category::Integrations,
        sections: &[],
        files: &[],
        commands: &[],
        docs: "docs/SLACK_THREADS.md",
        setup: None,
        primary: Act::Docs,
        check: |_| (Status::Default, Some("via Claude connector".into())),
    },
    Capability {
        id: "integrations.anu",
        title: "anu.network",
        summary: "Read signals from anu and post with a preview first; keys stay in the keychain.",
        category: Category::Integrations,
        sections: &[],
        files: &[],
        commands: &["anu"],
        docs: "docs/ANU.md",
        setup: None,
        primary: Act::Docs,
        check: |_| (Status::Default, Some("opt in per profile".into())),
    },
    Capability {
        id: "bridges.legacy",
        title: "Old bridges",
        summary: "The old [bridges] section is accepted and ignored so older files still load.",
        category: Category::Integrations,
        sections: &["bridges"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/SLACK_THREADS.md",
        setup: None,
        primary: Act::Docs,
        check: |_| (Status::Off, Some("ignored".into())),
    },
    Capability {
        id: "tools",
        title: "CLI tools",
        summary: "Register command-line tools Claude may use, with allowed arguments and no loose secrets.",
        category: Category::Integrations,
        sections: &[],
        files: &[ConfigFile::Tools],
        commands: &["tools"],
        docs: "docs/TOOLS.md",
        setup: None,
        primary: Act::Create("tool"),
        check: |c| count_or_default(c.tools, "tool"),
    },
    Capability {
        id: "plugins",
        title: "Plugins",
        summary: "Add sandboxed WebAssembly plugins that extend Neil, each with only the access you grant.",
        category: Category::Integrations,
        sections: &[],
        files: &[ConfigFile::Plugins],
        commands: &["plugin"],
        docs: "docs/PLUGINS.md",
        setup: None,
        primary: Act::Docs,
        check: |c| count_or_default(c.plugins, "plugin"),
    },
    Capability {
        id: "plugins.items",
        title: "Plugin items as activities",
        summary: "a e adds a ticket or incident a plugin lists; its state shows on the row.",
        category: Category::Integrations,
        sections: &[],
        files: &[],
        commands: &[],
        docs: "docs/PLUGINS.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "profiles",
        title: "Profiles",
        summary: "Keep several Claude logins apart, each with its own folders, tools and settings.",
        category: Category::Profiles,
        sections: &["profiles", "open"],
        files: &[ConfigFile::NeilToml],
        commands: &["accounts"],
        docs: "docs/PROFILES.md",
        setup: Some(Page::Profiles),
        primary: Act::OpenSetup(Page::Profiles),
        check: |c| count_or_default(c.cfg.profiles.len(), "profile"),
    },
    Capability {
        id: "profiles.instances",
        title: "Instances that know each other",
        summary: "Instances share one registry: one runs the schedules, others show what is open where.",
        category: Category::Profiles,
        sections: &[],
        files: &[],
        commands: &["instances"],
        docs: "docs/PROFILES.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "keyboard",
        title: "Key bindings",
        summary: "Change the keys for any action.",
        category: Category::Keyboard,
        sections: &["bind", "keys"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/UX.md",
        setup: Some(Page::Keys),
        primary: Act::OpenSetup(Page::Keys),
        check: |c| count_or_default(c.cfg.bind.len(), "binding"),
    },
    Capability {
        id: "lanes.find",
        title: "Find across projects",
        summary: "/ in the lanes finds any project, activity, branch or PR; g goes to what needs you.",
        category: Category::Keyboard,
        sections: &[],
        files: &[],
        commands: &[],
        docs: "docs/FIND.md",
        setup: None,
        primary: Act::Palette("lanes: find across projects"),
        check: |_| ready(),
    },
    Capability {
        id: "lanes.notes",
        title: "Notes in the lanes",
        summary: "a n writes a note; a click or Space ticks a box. Optional markdown sync folder.",
        category: Category::Keyboard,
        sections: &["notes"],
        files: &[],
        commands: &[],
        docs: "docs/LANES.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "lanes.issues",
        title: "Issues in the lanes",
        summary: "a i adds a GitHub issue to a project; s starts a session from it after you edit the brief.",
        category: Category::Keyboard,
        sections: &[],
        files: &[],
        commands: &[],
        docs: "docs/LANES.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "lanes.runs",
        title: "Workflow runs in the lanes",
        summary: "a r in the lanes follows the latest run of a workflow on a branch, read-only.",
        category: Category::Keyboard,
        sections: &[],
        files: &[],
        commands: &[],
        docs: "docs/RUNS.md",
        setup: None,
        primary: Act::Palette("lanes: add activity"),
        check: |_| ready(),
    },
    Capability {
        id: "surface.web",
        title: "Web surface",
        summary: "A small page on your machine that shows chosen fields of your sessions.",
        category: Category::Web,
        sections: &["surface", "web"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| on_off(c.cfg.surface.web.enabled),
    },
    Capability {
        id: "surface.remote",
        title: "Remote surface",
        summary: "Let your phone or another machine see and answer sessions, with only the verbs you list.",
        category: Category::Web,
        sections: &[],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/SECURITY.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| on_off(c.cfg.surface.remote.enabled),
    },
    Capability {
        id: "cli.config",
        title: "Config commands",
        summary: "Check, explain and edit settings: set, add, rename or remove entries with a diff.",
        category: Category::Cli,
        sections: &[],
        files: &[ConfigFile::NeilToml],
        commands: &["config"],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "cli.setup",
        title: "Setup and doctor",
        summary: "Write a first config, and check Claude, git, gh, folders and config with a fix for each.",
        category: Category::Cli,
        sections: &[],
        files: &[ConfigFile::NeilToml],
        commands: &["init", "doctor", "reset"],
        docs: "docs/ONBOARDING.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "cli.secret",
        title: "Secrets",
        summary: "Store a token in the OS keychain from stdin; Neil never shows it back.",
        category: Category::Cli,
        sections: &[],
        files: &[],
        commands: &["secret"],
        docs: "docs/SECURITY.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "cli.demo",
        title: "Demo",
        summary: "Try the app on a sample fleet; nothing real starts and nothing is written.",
        category: Category::Cli,
        sections: &[],
        files: &[],
        commands: &["demo"],
        docs: "docs/INSTALL.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "cli.feedback",
        title: "Send feedback",
        summary: "Report a bug or an idea: a prefilled GitHub issue you review; nothing is sent by Neil.",
        category: Category::Cli,
        sections: &[],
        files: &[],
        commands: &["feedback"],
        docs: "docs/FEEDBACK.md",
        setup: None,
        primary: Act::Palette("Send feedback to Neil"),
        check: |_| ready(),
    },
    Capability {
        id: "cli.capabilities",
        title: "What can I do",
        summary: "This list: every capability, its status and where its settings live.",
        category: Category::Cli,
        sections: &[],
        files: &[],
        commands: &["capabilities"],
        docs: "docs/CAPABILITIES.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "deeplinks",
        title: "Deep links",
        summary: "Open a session, pull request or view from a link, in the right instance.",
        category: Category::Cli,
        sections: &[],
        files: &[],
        commands: &["open"],
        docs: "docs/DEEPLINKS.md",
        setup: None,
        primary: Act::Docs,
        check: |_| ready(),
    },
    Capability {
        id: "backup",
        title: "Backup and restore",
        summary: "Save the session database safely, by hand or on a timer, and restore it.",
        category: Category::Data,
        sections: &["backup"],
        files: &[ConfigFile::NeilToml],
        commands: &["backup", "restore"],
        docs: "docs/BACKUP.md",
        setup: None,
        primary: Act::Docs,
        check: check_backup,
    },
    Capability {
        id: "update",
        title: "Updates",
        summary: "Check GitHub for a newer Neil at startup and replace it after checking its hash.",
        category: Category::Data,
        sections: &["update"],
        files: &[ConfigFile::NeilToml],
        commands: &["update"],
        docs: "docs/INSTALL.md",
        setup: None,
        primary: Act::Docs,
        check: |c| {
            if c.cfg.update.auto {
                (Status::Default, None)
            } else {
                (Status::Off, None)
            }
        },
    },
    Capability {
        id: "data.ledger",
        title: "Ledger",
        summary: "Tokens and an estimated cost per session and day, with an optional daily warning.",
        category: Category::Data,
        sections: &["ledger"],
        files: &[ConfigFile::NeilToml],
        commands: &["ledger", "usage"],
        docs: "docs/LEDGER.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| changed(&c.cfg.ledger, &Config::default().ledger),
    },
    Capability {
        id: "data.limits",
        title: "Plan limits",
        summary: "A usage strip and card in the lanes, and an optional queue hold on the limit forecast.",
        category: Category::Data,
        sections: &["limits"],
        files: &[ConfigFile::NeilToml],
        commands: &["usage"],
        docs: "docs/LEDGER.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| changed(&c.cfg.limits, &Config::default().limits),
    },
    Capability {
        id: "data.diary",
        title: "Diary",
        summary: "Optional short summaries of finished sessions, per profile, with a spending cap.",
        category: Category::Data,
        sections: &["diary"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| {
            if c.cfg.profiles.values().any(|p| p.summarise == Some(true)) {
                (Status::Ready, None)
            } else {
                (Status::Off, None)
            }
        },
    },
    Capability {
        id: "data.organize",
        title: "Session names and groups",
        summary: "Optional AI names and group suggestions for sessions. Nothing is grouped without you.",
        category: Category::Data,
        sections: &["organize"],
        files: &[ConfigFile::NeilToml],
        commands: &["name", "rename", "organize"],
        docs: "docs/ORGANIZE.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| {
            if c.cfg.organize.naming || c.cfg.organize.suggest {
                (Status::Ready, None)
            } else {
                (Status::Off, None)
            }
        },
    },
    Capability {
        id: "data.shell",
        title: "Shell history",
        summary: "Records commands typed in a session's shell terminals (redacted, kept locally).",
        category: Category::Data,
        sections: &["shell"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/SHELLS.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| {
            if c.cfg.shell.history {
                (Status::Ready, None)
            } else {
                (Status::Off, None)
            }
        },
    },
    Capability {
        id: "data.global",
        title: "Global settings",
        summary: "Where Neil keeps its data, how many sessions run at once, and which programs it calls.",
        category: Category::Data,
        sections: &["global", "config_agent", "review_loop", "mentions"],
        files: &[ConfigFile::NeilToml],
        commands: &[],
        docs: "docs/CONFIG.md",
        setup: None,
        primary: Act::EditFile(ConfigFile::NeilToml),
        check: |c| changed(&c.cfg.global, &Config::default().global),
    },
];
