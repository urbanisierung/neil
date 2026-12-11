//! Setup status (docs/design/setup-status.md): one checklist for the GUI, `neil init` and
//! `neil doctor`. Pure: everything it looks at comes in through [`Inputs`]; the file system is
//! only read through [`Probe`].

use super::{
    detect::{Availability, Claude, Detected, Gh, Login},
    probe::Probe,
    state::{State, StepState},
    write::{Edits, has_key, key_path_at},
};
use crate::config::{
    Config, docs::Step, expand_home, load_str, profile::NOTIFY_BRIDGES, profile_names,
};
use crate::error::{ConfigError, Located};
use crate::integrations::CLAUDE_INSTALL;
use crate::local::{Agent, Location};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// A setup page, in the order setup shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    Config,
    Profiles,
    Agents,
    WorkDirs,
    Repos,
    Integrations,
    Notify,
    Keys,
    Review,
}

impl Page {
    pub const ALL: [Page; 9] = [
        Page::Config,
        Page::Profiles,
        Page::Agents,
        Page::WorkDirs,
        Page::Repos,
        Page::Integrations,
        Page::Notify,
        Page::Keys,
        Page::Review,
    ];

    /// Stable name, used in `onboarding.toml`.
    pub fn name(self) -> &'static str {
        match self {
            Page::Config => "config",
            Page::Profiles => "profiles",
            Page::Agents => "agents",
            Page::WorkDirs => "workdirs",
            Page::Repos => "repos",
            Page::Integrations => "integrations",
            Page::Notify => "notify",
            Page::Keys => "keys",
            Page::Review => "review",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    Local,
    Opencode,
    Repos,
    Github,
    Narro,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Need {
    /// Without it no session starts (or the config is unusable).
    Required,
    /// Needed by a feature the config uses.
    Feature(Feature),
    Optional,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    Done,
    Missing,
    Broken,
    /// Not set up, and that is fine.
    Optional,
    Skipped,
    /// Cannot be judged while the config does not parse.
    Blocked,
}

impl ItemState {
    fn rank(self) -> u8 {
        match self {
            ItemState::Done => 0,
            ItemState::Optional => 1,
            ItemState::Skipped => 2,
            ItemState::Blocked => 3,
            ItemState::Missing => 4,
            ItemState::Broken => 5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum Fix {
    /// A config change; apply with `write::render_repair` (or `render`).
    Edit { label: String, edits: Edits },
    /// A shell command the user runs.
    Command(String),
    /// The setup page that asks for it.
    Page(Page),
    /// The integrations hub.
    Hub,
    /// Only a hand edit can fix it.
    OpenFile {
        path: Option<PathBuf>,
        line: Option<usize>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Item {
    /// Stable: `config.file`, `config.parse`, `config.<n>`, `agent.claude`, ...
    pub id: String,
    pub page: Page,
    pub need: Need,
    pub state: ItemState,
    pub title: String,
    pub detail: String,
    pub fix: Option<Fix>,
}

pub struct Inputs<'a> {
    /// The user's config file and its text (repairs edit it).
    pub file: Option<(&'a Path, &'a str)>,
    /// Every load and validation problem.
    pub problems: &'a [Located],
    /// The parsed config, even when validation failed; `None` only when it does not parse.
    pub cfg: Option<&'a Config>,
    pub det: &'a Detected,
    pub state: &'a State,
    /// Key bindings that override a default chord, one line each.
    pub key_conflicts: &'a [String],
    pub probe: &'a dyn Probe,
    /// Expands `~/` in configured paths.
    pub home: Option<&'a Path>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Checklist {
    /// Ordered by page, then need.
    pub items: Vec<Item>,
}

impl Checklist {
    /// A required item is missing or anything is broken: setup opens by itself.
    pub fn needs_attention(&self) -> bool {
        self.items.iter().any(|i| {
            i.state == ItemState::Broken
                || (i.need == Need::Required && i.state == ItemState::Missing)
        })
    }

    /// The worst state of the page's items (`Done` for a page without items).
    pub fn page_state(&self, p: Page) -> ItemState {
        self.items
            .iter()
            .filter(|i| i.page == p)
            .map(|i| i.state)
            .max_by_key(|s| s.rank())
            .unwrap_or(ItemState::Done)
    }

    /// The first page with something missing or broken.
    pub fn first_open(&self) -> Option<Page> {
        Page::ALL
            .into_iter()
            .find(|p| matches!(self.page_state(*p), ItemState::Missing | ItemState::Broken))
    }

    /// The first page with a broken item or a missing required one: where an automatic
    /// opening lands.
    pub fn first_attention(&self) -> Option<Page> {
        Page::ALL.into_iter().find(|p| {
            self.items.iter().any(|i| {
                i.page == *p
                    && (i.state == ItemState::Broken
                        || (i.need == Need::Required && i.state == ItemState::Missing))
            })
        })
    }

    /// Required and feature items still missing or broken ("Setup incomplete" badge).
    pub fn incomplete(&self) -> usize {
        self.items
            .iter()
            .filter(|i| {
                i.need != Need::Optional
                    && matches!(i.state, ItemState::Missing | ItemState::Broken)
            })
            .count()
    }
}

/// Load one config text for [`Inputs`]: the config (unless it does not parse) and every
/// problem, located in `path`.
pub fn load(
    path: &Path,
    text: &str,
    validate: &dyn Fn(&Config) -> Result<(), Vec<ConfigError>>,
) -> (Option<Config>, Vec<Located>) {
    let at = |err: ConfigError| {
        let (line, col) = match &err {
            ConfigError::Parse { line, col, .. } => (Some(*line), Some(*col)),
            _ => (None, None),
        };
        Located {
            file: Some(path.to_path_buf()),
            line,
            col,
            err,
        }
    };
    match load_str(text) {
        Err(e) => (None, vec![at(e)]),
        Ok(cfg) => {
            let es = validate(&cfg).err().unwrap_or_default();
            (Some(cfg), es.into_iter().map(at).collect())
        }
    }
}

fn item(id: impl Into<String>, page: Page, need: Need, title: &str) -> Item {
    Item {
        id: id.into(),
        page,
        need,
        state: ItemState::Done,
        title: title.into(),
        detail: String::new(),
        fix: None,
    }
}

impl Item {
    fn set(mut self, state: ItemState, detail: impl Into<String>, fix: Option<Fix>) -> Self {
        self.state = state;
        self.detail = detail.into();
        self.fix = fix;
        self
    }
}

fn edit(label: String, sets: Vec<(String, toml::Value)>, remove: Vec<String>) -> Fix {
    Fix::Edit {
        label,
        edits: Edits {
            sets,
            remove,
            ..Edits::default()
        },
    }
}

fn strs(v: &[String]) -> toml::Value {
    toml::Value::Array(v.iter().map(|s| toml::Value::String(s.clone())).collect())
}

/// `~/…` when under home, so the file stays portable.
fn tilde(p: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| p.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => p.display().to_string(),
    }
}

/// Every profile, the implicit `default` one included.
fn profiles(cfg: &Config) -> Vec<(String, crate::config::Profile)> {
    profile_names(cfg)
        .into_iter()
        .filter_map(|n| {
            let p = crate::config::profile(cfg, &n)?.into_owned();
            Some((n, p))
        })
        .collect()
}

/// Evaluate every item. Never fails.
pub fn evaluate(i: &Inputs) -> Checklist {
    let mut v = config_items(i);
    v.extend(agent_items(i));
    for (id, page, need, title, check) in CFG_ITEMS {
        let base = item(*id, *page, *need, title);
        v.push(match i.cfg {
            Some(cfg) => check(i, cfg, base),
            None => base.set(
                ItemState::Blocked,
                "the config file must be fixed first",
                Some(Fix::Page(Page::Config)),
            ),
        });
    }
    v.push(gh(i));
    let keys = item("keys.conflicts", Page::Keys, Need::Optional, "Key bindings");
    v.push(if i.key_conflicts.is_empty() {
        keys.set(ItemState::Done, "no conflicts", None)
    } else {
        keys.set(
            ItemState::Missing,
            i.key_conflicts.join("\n"),
            Some(Fix::Page(Page::Keys)),
        )
    });
    for it in &mut v {
        if it.need != Need::Required
            && matches!(it.state, ItemState::Missing | ItemState::Optional)
            && skipped(i.state, it)
        {
            it.state = ItemState::Skipped;
        }
    }
    let rank = |n: Need| match n {
        Need::Required => 0,
        Need::Feature(_) => 1,
        Need::Optional => 2,
    };
    crate::sort::by_key(&mut *v, |it| (it.page, rank(it.need)));
    Checklist { items: v }
}

/// The page was skipped, or the onboarding step that covers the item.
fn skipped(st: &State, it: &Item) -> bool {
    let step = match it.id.split('.').next() {
        Some("profiles") => Some(Step::Profile),
        Some("workdirs") => Some(Step::Location),
        Some("repos") => Some(Step::Repos),
        Some("notify") => Some(Step::Notify),
        _ => match it.id.as_str() {
            "integrations.gh" => Some(Step::Gh),
            "integrations.narro" => Some(Step::Narro),
            _ => None,
        },
    };
    st.page_skipped(it.page) || step.is_some_and(|s| st.step(s) == StepState::Skipped)
}

fn config_items(i: &Inputs) -> Vec<Item> {
    if i.problems.is_empty() {
        let detail = match i.file {
            Some((p, _)) => format!("{} is valid", p.display()),
            None => "no config file: built-in defaults in effect".into(),
        };
        let mut v = vec![
            item("config.file", Page::Config, Need::Required, "Config file").set(
                ItemState::Done,
                detail,
                None,
            ),
        ];
        // Non-fatal: the config loads and the entries are ignored.
        let w = i.cfg.map(crate::config::warnings).unwrap_or_default();
        if !w.is_empty() {
            v.push(
                item(
                    "config.warnings",
                    Page::Config,
                    Need::Optional,
                    "Config warnings",
                )
                .set(
                    ItemState::Optional,
                    w.join("\n"),
                    Some(Fix::Page(Page::Config)),
                ),
            );
        }
        return v;
    }
    let mut parse_seen = false;
    i.problems
        .iter()
        .enumerate()
        .map(|(n, p)| {
            let id = if matches!(p.err, ConfigError::Parse { .. }) && !parse_seen {
                parse_seen = true;
                "config.parse".to_string()
            } else {
                format!("config.{n}")
            };
            item(id, Page::Config, Need::Required, "Config problem").set(
                ItemState::Broken,
                p.to_string(),
                Some(repair(i, p)),
            )
        })
        .collect()
}

/// The known repair for a problem, else where to edit by hand.
fn repair(i: &Inputs, p: &Located) -> Fix {
    let path = p
        .file
        .clone()
        .or_else(|| i.file.map(|(f, _)| f.to_path_buf()));
    let open = Fix::OpenFile { path, line: p.line };
    // Edits only apply to the file we were given.
    let Some((_, text)) = i
        .file
        .filter(|(f, _)| p.file.as_deref().is_none_or(|pf| pf == *f))
    else {
        return open;
    };
    let remove = |k: String| edit(format!("Remove {k}"), vec![], vec![k]);
    match &p.err {
        ConfigError::Parse { line, col, msg } if msg.starts_with("unknown field") => {
            key_path_at(text, *line, *col).map_or(open, remove)
        }
        ConfigError::Invalid { path, msg } if msg.contains("secrets must never") => {
            if has_key(text, path) {
                remove(path.clone())
            } else {
                open
            }
        }
        ConfigError::Invalid { path, .. } if path == "global.default_profile" => {
            Fix::Page(Page::Profiles)
        }
        ConfigError::Invalid { path, msg } if msg.starts_with("unknown bridge") => {
            let kept = path
                .strip_prefix("profiles.")
                .and_then(|r| r.strip_suffix(".notify"))
                .and_then(|name| i.cfg?.profiles.get(name)?.notify.clone())
                .map(|v| {
                    v.into_iter()
                        .filter(|b| NOTIFY_BRIDGES.contains(&b.as_str()))
                        .collect::<Vec<_>>()
                });
            match kept {
                Some(k) => edit(
                    format!("Keep only {} in {path}", NOTIFY_BRIDGES.join(", ")),
                    vec![(path.clone(), strs(&k))],
                    vec![],
                ),
                None => open,
            }
        }
        ConfigError::Invalid { path, .. } if path.ends_with(".default_agent") => {
            Fix::Page(Page::Profiles)
        }
        _ => open,
    }
}

fn agent_items(i: &Inputs) -> Vec<Item> {
    let claude = item("agent.claude", Page::Agents, Need::Required, "Claude Code");
    let install = Some(Fix::Command(CLAUDE_INSTALL.into()));
    let claude = match &i.det.claude {
        Claude::Found { path, version, .. } => claude.set(
            ItemState::Done,
            match version {
                Some(v) => format!("{} ({v})", path.display()),
                None => path.display().to_string(),
            },
            None,
        ),
        Claude::Missing { did_you_mean, .. } => {
            let mut d = "Claude Code was not found".to_string();
            if let Some(p) = did_you_mean {
                d.push_str(&format!(" (did you mean {}?)", p.display()));
            }
            claude.set(ItemState::Missing, d, install)
        }
        Claude::Unknown => claude.set(
            ItemState::Missing,
            "Claude Code could not be checked in time",
            install,
        ),
    };
    let login = item("agent.login", Page::Agents, Need::Required, "Claude login");
    let login = match i.det.login {
        Login::Present => login.set(ItemState::Done, "a Claude login was found", None),
        Login::Absent => login.set(
            ItemState::Missing,
            "Claude Code is not signed in",
            Some(Fix::Command("claude auth login".into())),
        ),
        // Not provable: the login may live in the OS keychain. Advisory, never blocking.
        Login::Unknown => login.set(
            ItemState::Optional,
            "not verified (it may be in your keychain); sign in once if a session fails",
            Some(Fix::Command("claude".into())),
        ),
    };
    let git = item("agent.git", Page::Agents, Need::Optional, "git");
    let git = match &i.det.git {
        Some(p) => git.set(ItemState::Done, p.display().to_string(), None),
        None => git.set(
            ItemState::Optional,
            "git not found; repository detection is off",
            None,
        ),
    };
    vec![claude, login, git]
}

fn gh(i: &Inputs) -> Item {
    let used = i
        .cfg
        .is_some_and(|c| c.source.iter().any(|s| s.kind == "github_pr"));
    let it = item(
        "integrations.gh",
        Page::Integrations,
        Need::Feature(Feature::Github),
        "GitHub CLI",
    );
    let open = if used {
        ItemState::Missing
    } else {
        ItemState::Optional
    };
    match i.det.gh {
        Gh::Ready => it.set(ItemState::Done, "gh is signed in", None),
        Gh::NotLoggedIn => it.set(
            open,
            "gh is installed but not signed in",
            Some(Fix::Command("gh auth login".into())),
        ),
        Gh::Missing => it.set(
            open,
            "gh not found; pull request status is off",
            Some(Fix::Page(Page::Integrations)),
        ),
        Gh::Unknown => it.set(ItemState::Optional, "gh could not be checked in time", None),
    }
}

type Check = fn(&Inputs, &Config, Item) -> Item;

/// Items that need the parsed config; `Blocked` without it.
const CFG_ITEMS: &[(&str, Page, Need, &str, Check)] = &[
    (
        "profiles.default",
        Page::Profiles,
        Need::Optional,
        "Default profile",
        default_profile,
    ),
    (
        "profiles.location",
        Page::Profiles,
        Need::Optional,
        "Where sessions run",
        location,
    ),
    (
        "agent.opencode",
        Page::Agents,
        Need::Feature(Feature::Opencode),
        "opencode",
        opencode,
    ),
    (
        "workdirs.set",
        Page::WorkDirs,
        Need::Feature(Feature::Local),
        "Work folders",
        workdirs_set,
    ),
    (
        "workdirs.exist",
        Page::WorkDirs,
        Need::Feature(Feature::Local),
        "Work folders exist",
        workdirs_exist,
    ),
    (
        "repos.any",
        Page::Repos,
        Need::Optional,
        "Repositories",
        repos_any,
    ),
    (
        "repos.path",
        Page::Repos,
        Need::Feature(Feature::Repos),
        "Local checkouts",
        repos_path,
    ),
    (
        "integrations.narro",
        Page::Integrations,
        Need::Feature(Feature::Narro),
        "Narro",
        narro,
    ),
    (
        "notify.os",
        Page::Notify,
        Need::Optional,
        "Desktop notifications",
        notify,
    ),
];

fn default_profile(_: &Inputs, cfg: &Config, it: Item) -> Item {
    let dp = cfg.global.default_profile.as_str();
    match cfg.profiles.len() {
        0 => it.set(ItemState::Done, "the built-in profile", None),
        1 => it.set(ItemState::Done, "one profile", None),
        _ => {
            if cfg.profiles.contains_key(dp) {
                it.set(ItemState::Done, dp.to_string(), None)
            } else {
                // Not required: the first by name is used, with a warning (hub-plan-3 D3).
                let first = cfg.profiles.keys().next().cloned().unwrap_or_default();
                it.set(
                    ItemState::Missing,
                    format!("several profiles, none is the default: using {first:?}"),
                    Some(Fix::Page(Page::Profiles)),
                )
            }
        }
    }
}

fn location(_: &Inputs, cfg: &Config, it: Item) -> Item {
    let ps = profiles(cfg);
    let bad: Vec<&String> = ps
        .iter()
        .filter(|(_, p)| {
            !p.default_agent().supports_cloud() && p.default_location() == Location::Cloud
        })
        .map(|(n, _)| n)
        .collect();
    if bad.is_empty() {
        let d = ps
            .iter()
            .map(|(n, p)| format!("{n}: {}", p.default_location().as_str()))
            .collect::<Vec<_>>()
            .join(", ");
        return it.set(ItemState::Done, d, None);
    }
    let names = bad
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    it.set(
        ItemState::Broken,
        format!("{names}: opencode runs local sessions only"),
        Some(edit(
            format!("Run {names} sessions locally"),
            bad.iter()
                .map(|n| {
                    (
                        format!("profiles.{n}.default_location"),
                        toml::Value::String(Location::Local.as_str().into()),
                    )
                })
                .collect(),
            vec![],
        )),
    )
}

fn opencode(i: &Inputs, cfg: &Config, it: Item) -> Item {
    let used = profiles(cfg)
        .iter()
        .any(|(_, p)| p.default_agent() == Agent::Opencode);
    match &i.det.opencode {
        Some(p) => it.set(ItemState::Done, p.display().to_string(), None),
        None if used => it.set(
            ItemState::Missing,
            "opencode not found; opencode sessions are off",
            Some(Fix::Page(Page::Agents)),
        ),
        None => it.set(ItemState::Optional, "not used", None),
    }
}

fn locals(cfg: &Config) -> Vec<(String, crate::config::Profile)> {
    profiles(cfg)
        .into_iter()
        .filter(|(_, p)| p.default_location() == Location::Local)
        .collect()
}

fn workdirs_set(i: &Inputs, cfg: &Config, it: Item) -> Item {
    let missing: Vec<String> = locals(cfg)
        .into_iter()
        .filter(|(_, p)| p.work_dirs.is_empty())
        .map(|(n, _)| n)
        .collect();
    if missing.is_empty() {
        let set: Vec<String> = profiles(cfg)
            .into_iter()
            .flat_map(|(_, p)| p.work_dirs)
            .collect();
        return if set.is_empty() {
            it.set(
                ItemState::Optional,
                "no local sessions",
                Some(Fix::Page(Page::WorkDirs)),
            )
        } else {
            it.set(ItemState::Done, set.join(", "), None)
        };
    }
    let names = missing.join(", ");
    // Local sessions cannot start without a folder: setup opens by itself.
    let mut it = it;
    it.need = Need::Required;
    let fix = match i.det.work_dirs.first() {
        Some(d) => {
            let d = tilde(&d.path, i.home);
            edit(
                format!("Use {d}"),
                missing
                    .iter()
                    .map(|n| {
                        (
                            format!("profiles.{n}.work_dirs"),
                            strs(std::slice::from_ref(&d)),
                        )
                    })
                    .collect(),
                vec![],
            )
        }
        None => Fix::Page(Page::WorkDirs),
    };
    it.set(
        ItemState::Missing,
        format!("{names}: local sessions need a work folder"),
        Some(fix),
    )
}

fn exists(i: &Inputs, p: &str) -> bool {
    i.probe.is_dir(&expand_home(p, i.home))
}

fn workdirs_exist(i: &Inputs, cfg: &Config, it: Item) -> Item {
    let ps = profiles(cfg);
    if ps.iter().all(|(_, p)| p.work_dirs.is_empty()) {
        return it.set(ItemState::Optional, "no folders listed", None);
    }
    let mut gone = Vec::new();
    let mut sets = Vec::new();
    for (n, p) in &ps {
        let (ok, bad): (Vec<String>, Vec<String>) =
            p.work_dirs.iter().cloned().partition(|d| exists(i, d));
        if !bad.is_empty() {
            gone.extend(bad.iter().map(|d| format!("{n}: {d} does not exist")));
            sets.push((format!("profiles.{n}.work_dirs"), strs(&ok)));
        }
    }
    if gone.is_empty() {
        return it.set(ItemState::Done, "every folder exists", None);
    }
    it.set(
        ItemState::Broken,
        gone.join("\n"),
        Some(edit("Remove the missing folders".into(), sets, vec![])),
    )
}

fn repos_any(_: &Inputs, cfg: &Config, it: Item) -> Item {
    match cfg.repos.len() {
        0 => it.set(
            ItemState::Optional,
            "no repositories configured",
            Some(Fix::Page(Page::Repos)),
        ),
        n => it.set(ItemState::Done, format!("{n} configured"), None),
    }
}

fn repos_path(i: &Inputs, cfg: &Config, it: Item) -> Item {
    if cfg.repos.is_empty() {
        return it.set(ItemState::Optional, "no repositories configured", None);
    }
    let found = |slug: &str| {
        i.det
            .local_repos
            .iter()
            .find(|l| l.slug.as_str() == slug)
            .map(|l| tilde(&l.path, i.home))
    };
    let set = |ix: usize, p: String| (format!("repos[{ix}].path"), toml::Value::String(p));
    let mut broken = Vec::new();
    let mut fixes = Vec::new();
    for (ix, r) in cfg.repos.iter().enumerate() {
        if let Some(p) = &r.path
            && !exists(i, p)
        {
            broken.push(format!("{}: {p} does not exist", r.slug.as_str()));
            fixes.extend(
                found(r.slug.as_str())
                    .filter(|f| f != p)
                    .map(|f| set(ix, f)),
            );
        }
    }
    if !broken.is_empty() {
        let fix = if fixes.len() == broken.len() {
            edit("Use the checkouts found".into(), fixes, vec![])
        } else {
            Fix::Page(Page::Repos)
        };
        return it.set(ItemState::Broken, broken.join("\n"), Some(fix));
    }
    let missing: Vec<(String, (String, toml::Value))> = if locals(cfg).is_empty() {
        vec![]
    } else {
        cfg.repos
            .iter()
            .enumerate()
            .filter(|(_, r)| r.path.is_none())
            .filter_map(|(ix, r)| {
                let f = found(r.slug.as_str())?;
                Some((format!("{}: found at {f}", r.slug.as_str()), set(ix, f)))
            })
            .collect()
    };
    if missing.is_empty() {
        return it.set(ItemState::Done, "every local checkout is known", None);
    }
    let (lines, sets): (Vec<_>, Vec<_>) = missing.into_iter().unzip();
    it.set(
        ItemState::Missing,
        lines.join("\n"),
        Some(edit("Use the checkouts found".into(), sets, vec![])),
    )
}

fn narro(i: &Inputs, cfg: &Config, it: Item) -> Item {
    let Some(n) = cfg.integrations.narro.as_ref().filter(|n| n.enabled) else {
        return it.set(ItemState::Optional, "off", Some(Fix::Hub));
    };
    let found = if n.bin.contains('/') {
        i.probe.is_file(&expand_home(&n.bin, i.home))
    } else {
        (n.bin == "narro" && i.det.narro.is_some()) || i.probe.which(&n.bin).is_some()
    };
    if found {
        it.set(ItemState::Done, "on", None)
    } else {
        it.set(
            ItemState::Broken,
            format!("narro is on but {} was not found", n.bin),
            Some(Fix::Hub),
        )
    }
}

fn notify(i: &Inputs, cfg: &Config, it: Item) -> Item {
    if !cfg.notify.enabled {
        return it.set(ItemState::Done, "off", None);
    }
    match i.det.notify {
        Availability::Available => it.set(ItemState::Done, "Desktop notifications available", None),
        Availability::Unavailable => it.set(
            ItemState::Optional,
            "Desktop notifications not compiled into this build",
            None,
        ),
        Availability::Unknown => it.set(ItemState::Optional, "not checked", None),
    }
}
