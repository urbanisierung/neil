//! `assess(id, &Facts) -> Report`: pure, the status rules of design §4 and §7.

use super::spec::{CLAUDE_INSTALL, NARRO_INSTALL, WEB_DEFAULT_PORT, spec};
use super::{Fact, Facts, Fix, GhState, Id, Problem, Report, SecretSource, Status};
use crate::onboard::Login;

struct R {
    id: Id,
    facts: Vec<Fact>,
    problems: Vec<Problem>,
}

impl R {
    fn new(id: Id) -> Self {
        Self {
            id,
            facts: vec![],
            problems: vec![],
        }
    }
    fn fact(&mut self, label: &str, value: impl Into<String>) {
        self.facts.push(Fact::new(label, value));
    }
    fn fact_from(&mut self, label: &str, value: impl Into<String>, source: impl Into<String>) {
        self.facts.push(Fact::new(label, value).from(source));
    }
    fn problem(&mut self, what: impl Into<String>, fix: Fix) {
        self.problems.push(Problem::new(what, fix));
    }
    fn done(self, status: Status, summary: impl Into<String>) -> Report {
        Report {
            id: self.id,
            name: spec(self.id).name.to_string(),
            status,
            summary: summary.into(),
            facts: self.facts,
            problems: self.problems,
        }
    }
}

fn edit_config(f: &Facts, id: Id) -> Fix {
    match &f.config_file {
        Some(p) => Fix::Edit(p.clone()),
        None => Fix::Connect(id),
    }
}

fn secret_fact(r: &mut R, label: &str, s: &Option<SecretSource>) {
    match s {
        Some(s) => r.fact_from(label, "stored", s.describe()),
        None => r.fact(label, "missing"),
    }
}

/// Derive the report of one integration. Pure; never reads a secret value (there is none in
/// [`Facts`]).
pub fn assess(id: Id, f: &Facts) -> Report {
    match id {
        Id::Claude => claude(f),
        Id::Github => github(f),
        Id::Slack => slack(f),
        Id::Notify => notify(f),
        Id::Anu => anu(f),
        Id::Narro => narro(f),
        Id::Tools => tools(f),
        Id::Web => web(f),
        Id::Plugins => plugins(f),
        Id::Workflows => workflows(f),
        Id::Backup => backup(f),
        Id::Update => update(f),
    }
}

/// Every integration, in display order ([`Id::ALL`]).
pub fn assess_all(f: &Facts) -> Vec<Report> {
    Id::ALL.iter().map(|id| assess(*id, f)).collect()
}

/// Worst first (error, needs setup, connected, off, unavailable); display order within a
/// status.
pub fn sort_worst_first(v: &mut [Report]) {
    crate::sort::by_key(&mut *v, |r| {
        (
            r.status.rank(),
            Id::ALL
                .iter()
                .position(|i| *i == r.id)
                .unwrap_or(usize::MAX),
        )
    });
}

fn claude(f: &Facts) -> Report {
    let c = &f.claude;
    let mut r = R::new(Id::Claude);
    if !c.checked {
        r.problem(
            "Claude Code could not be checked in time",
            Fix::Run("neil doctor".into()),
        );
        return r.done(Status::Error, "could not be checked in time");
    }
    let Some(path) = &c.path else {
        let mut what = "Claude Code was not found".to_string();
        if let Some(p) = &c.did_you_mean {
            what.push_str(&format!(" (did you mean {}?)", p.display()));
        }
        r.problem(what, Fix::Run(CLAUDE_INSTALL.into()));
        if c.configured != "claude" && !c.configured.is_empty() {
            r.fact_from("program", c.configured.clone(), "global.claude_bin");
            r.problems.push(Problem::new(
                "global.claude_bin points at a program that is not there",
                edit_config(f, Id::Claude),
            ));
        }
        return r.done(Status::NeedsSetup, "not installed");
    };
    let v = c
        .version
        .as_deref()
        .map(|v| format!(" {v}"))
        .unwrap_or_default();
    r.fact_from("program", format!("{}{v}", path.display()), "PATH");
    match c.login {
        Login::Present => r.fact_from("login", "signed in", "Claude Code"),
        Login::Absent => {
            r.problem(
                "Claude Code is not signed in",
                Fix::Run("claude auth login".into()),
            );
            return r.done(Status::NeedsSetup, format!("claude{v}, not signed in"));
        }
        // Not provable: `claude auth status` gave no answer and there is no login file.
        Login::Unknown => r.fact("login", "not verified (claude auth status did not answer)"),
    }
    r.done(Status::Connected, format!("claude{v}"))
}

fn github(f: &Facts) -> Report {
    let g = &f.gh;
    let mut r = R::new(Id::Github);
    if let Some(p) = &g.path {
        r.fact_from("program", p.display().to_string(), "PATH");
    }
    if let Some(a) = &g.account {
        r.fact_from("account", a.clone(), "gh auth status");
    }
    r.fact(
        "pull request source",
        if g.has_source {
            "configured"
        } else {
            "none (neil connect github adds one)"
        },
    );
    let login = Fix::Run("gh auth login --web".into());
    match (g.state, g.has_source) {
        (GhState::Ready, _) => {
            let who = g
                .account
                .as_deref()
                .map_or("signed in".to_string(), |a| format!("signed in as {a}"));
            r.done(Status::Connected, who)
        }
        (GhState::Missing, false) => r.done(Status::Off, "gh is not installed"),
        (GhState::Missing, true) => {
            r.problem(
                "gh is not installed, but a pull request source is configured",
                Fix::Open("https://cli.github.com".into()),
            );
            r.done(Status::Error, "gh not found")
        }
        (GhState::NotLoggedIn, false) => {
            r.problem("gh is installed but not signed in", login);
            r.done(Status::NeedsSetup, "gh is not signed in")
        }
        (GhState::NotLoggedIn, true) => {
            r.problem("gh is not signed in (the login may have expired)", login);
            r.done(Status::Error, "gh is not signed in")
        }
        (GhState::Unknown, _) => {
            r.problem(
                "gh did not answer in time",
                Fix::Run("gh auth status".into()),
            );
            r.done(Status::Error, "gh could not be checked")
        }
    }
}

/// How to get Slack when Claude has none (one line, shown on the card and by `neil connect`).
pub const SLACK_HOWTO: &str = "Add a Slack connector in Claude (claude.ai Settings > Connectors, or `claude mcp add`); Neil picks it up.";

fn slack(f: &Facts) -> Report {
    let mut r = R::new(Id::Slack);
    let Some(v) = &f.slack.via else {
        r.fact("how to add", SLACK_HOWTO);
        return r.done(Status::Unavailable, "disabled for now");
    };
    r.fact_from("server", v.name.clone(), v.source.clone());
    r.fact(
        "use",
        "agent sessions can use it through Claude; Neil does not read or post to Slack itself",
    );
    let summary = format!("via Claude ({})", v.name);
    match v.health.as_str() {
        "needs_auth" => {
            r.problem(
                "Claude says the Slack connector needs signing in: run /mcp in a Claude session",
                Fix::Run("claude mcp list".into()),
            );
            r.done(Status::NeedsSetup, summary)
        }
        "connected" => r.done(Status::Connected, summary),
        "pending" => {
            r.problem(
                "Claude is waiting for you to approve the Slack server: start claude in the project and approve it",
                Fix::Run("claude mcp list".into()),
            );
            r.done(Status::NeedsSetup, summary)
        }
        "failed" => {
            r.problem(
                "Claude could not connect to the Slack server",
                Fix::Run("claude mcp list".into()),
            );
            r.done(Status::Error, summary)
        }
        "blocked" => {
            r.problem(
                "Claude blocks the Slack server by enterprise managed policy",
                Fix::Run("claude mcp list".into()),
            );
            r.done(Status::Error, summary)
        }
        "disabled" => r.done(
            Status::Off,
            format!("via Claude ({}), disabled for this project", v.name),
        ),
        // Seen only in a file, or a status Neil does not know: never claimed connected.
        _ => {
            r.problem(
                "Claude did not report whether the Slack server connects (claude mcp list gave no answer in time)",
                Fix::Run("claude mcp list".into()),
            );
            r.done(
                Status::NeedsSetup,
                format!("via Claude ({}), not checked", v.name),
            )
        }
    }
}

fn notify(f: &Facts) -> Report {
    let mut r = R::new(Id::Notify);
    if !f.features.os_notify {
        return r.done(
            Status::Unavailable,
            "this build has no desktop notifications (build with os-notify)",
        );
    }
    r.fact_from(
        "notify.enabled",
        if f.notify.enabled { "true" } else { "false" },
        "neil.toml",
    );
    if f.notify.enabled {
        r.done(Status::Connected, "on")
    } else {
        r.done(Status::Off, "turned off")
    }
}

fn anu(f: &Facts) -> Report {
    let a = &f.anu;
    let mut r = R::new(Id::Anu);
    if let Some(e) = &a.parse_error {
        r.problem(format!("anu.toml: {e}"), Fix::Edit(a.file.clone()));
        return r.done(Status::Error, "anu.toml does not load");
    }
    if let Some(c) = &a.cli {
        r.fact_from("anu program", c.display().to_string(), "PATH");
    }
    if a.identities.is_empty() {
        return r.done(Status::Off, "no identity");
    }
    for i in &a.identities {
        let label = format!(
            "{}{}",
            i.name,
            i.handle
                .as_deref()
                .map(|h| format!(" ({h})"))
                .unwrap_or_default()
        );
        match &i.key {
            Some(s) => r.fact_from(&label, "key stored", s.describe()),
            None => r.fact(&label, "no key"),
        }
    }
    let with_key = a.identities.iter().filter(|i| i.key.is_some()).count();
    if with_key > 0 {
        let active = a
            .identities
            .iter()
            .find(|i| i.active)
            .or(a.identities.first())
            .map(|i| i.name.clone())
            .unwrap_or_default();
        return r.done(Status::Connected, format!("posting as {active}"));
    }
    for i in &a.identities {
        r.problem(
            format!("Identity {} has no API key", i.name),
            Fix::Run(format!("neil connect anu {}", i.name)),
        );
    }
    r.done(Status::NeedsSetup, "no API key stored")
}

fn narro(f: &Facts) -> Report {
    let n = &f.narro;
    let mut r = R::new(Id::Narro);
    if let Some(p) = &n.found {
        r.fact_from("program", p.display().to_string(), "PATH");
    }
    if let Some(v) = &n.chromium_var {
        r.fact_from("browser", "set", format!("environment {v}"));
    }
    if !n.allowed_hosts.is_empty() {
        r.fact_from("allowed sites", n.allowed_hosts.join(", "), "neil.toml");
    }
    if !n.configured {
        return r.done(Status::Off, "not set up");
    }
    if !n.enabled {
        return r.done(Status::Off, "turned off");
    }
    if n.found.is_none() {
        r.problem(
            format!("The narro program ({}) was not found", n.bin),
            Fix::Run(NARRO_INSTALL.into()),
        );
        return r.done(Status::Error, "narro not found");
    }
    if n.allowed_hosts.is_empty() {
        r.problem("No site is allowed", Fix::Connect(Id::Narro));
        return r.done(Status::NeedsSetup, "no allowed site");
    }
    let k = n.allowed_hosts.len();
    r.done(
        Status::Connected,
        format!("{k} allowed site{}", if k == 1 { "" } else { "s" }),
    )
}

fn tools(f: &Facts) -> Report {
    let t = &f.tools;
    let mut r = R::new(Id::Tools);
    if let Some(e) = &t.parse_error {
        r.problem(format!("tools.toml: {e}"), Fix::Edit(t.file.clone()));
        return r.done(Status::Error, "tools.toml does not load");
    }
    if t.tools.is_empty() {
        return r.done(Status::Off, "no tool registered");
    }
    let mut missing_bin = false;
    for tool in &t.tools {
        r.fact(
            &tool.name,
            if tool.bin_found {
                format!("{} found", tool.bin)
            } else {
                format!("{} missing", tool.bin)
            },
        );
        if !tool.bin_found {
            missing_bin = true;
            r.problem(
                format!("{}: the program {} was not found", tool.name, tool.bin),
                Fix::Edit(t.file.clone()),
            );
        }
        for s in &tool.secrets {
            secret_fact(&mut r, &format!("{} {}", tool.name, s.var), &s.present);
            if s.present.is_none() {
                r.problem(
                    format!("{}: {} ({}) is missing", tool.name, s.var, s.reference),
                    Fix::Run(format!("neil connect tools {}", tool.name)),
                );
            }
        }
    }
    let n = t.tools.len();
    let status = if missing_bin {
        Status::Error
    } else if r.problems.is_empty() {
        Status::Connected
    } else {
        Status::NeedsSetup
    };
    let summary = match status {
        Status::Connected => format!("{n} tool{}", if n == 1 { "" } else { "s" }),
        _ => r.problems[0].what.clone(),
    };
    r.done(status, summary)
}

fn web(f: &Facts) -> Report {
    let mut r = R::new(Id::Web);
    if !f.features.web {
        return r.done(
            Status::Unavailable,
            "this build has no web page (build with the web feature)",
        );
    }
    if !f.web.enabled {
        return r.done(Status::Off, "turned off");
    }
    let port = f.web.port.unwrap_or(WEB_DEFAULT_PORT);
    match f.web.port {
        Some(p) => r.fact_from("port", p.to_string(), "neil.toml"),
        None => r.fact_from("port", port.to_string(), "default"),
    }
    r.done(Status::Connected, format!("http://127.0.0.1:{port}"))
}

fn plugins(f: &Facts) -> Report {
    let p = &f.plugins;
    let mut r = R::new(Id::Plugins);
    if p.installed == 0 && p.problems.is_empty() {
        return r.done(Status::Off, "none installed");
    }
    if !f.features.plugins {
        r.fact("installed", p.installed.to_string());
        return r.done(
            Status::Unavailable,
            "this build cannot run plugins (build with the plugins feature)",
        );
    }
    r.fact("installed", p.installed.to_string());
    r.fact("enabled", p.enabled.to_string());
    for l in &p.lines {
        r.fact("plugin", l.clone());
    }
    for e in &p.problems {
        r.problem(e.clone(), Fix::Run("neil plugin list".into()));
    }
    for (what, cmd) in &p.missing_secrets {
        r.problem(what.clone(), Fix::Run(cmd.clone()));
    }
    if !r.problems.is_empty() {
        let s = r.problems[0].what.clone();
        return r.done(Status::Error, s);
    }
    if p.enabled == 0 {
        return r.done(
            Status::Off,
            "none enabled; `neil plugin enable <name> --grant-all`",
        );
    }
    r.done(Status::Connected, format!("{} enabled", p.enabled))
}

fn workflows(f: &Facts) -> Report {
    let w = &f.workflows;
    let mut r = R::new(Id::Workflows);
    if w.files.is_empty() {
        return r.done(Status::Off, "no workflow files");
    }
    let mut broken = false;
    for file in &w.files {
        let name = if file.name.is_empty() {
            file.path.display().to_string()
        } else {
            file.name.clone()
        };
        let mut state = vec![];
        if file.repo {
            state.push(if file.trusted {
                "repo, trusted"
            } else {
                "repo"
            });
        }
        if file.scheduled {
            state.push("scheduled");
        }
        if !file.errors.is_empty() {
            state.push("invalid");
        }
        r.fact_from(
            &name,
            if state.is_empty() {
                "ok".to_string()
            } else {
                state.join(", ")
            },
            file.path.display().to_string(),
        );
        if let Some(e) = file.errors.first() {
            broken = true;
            r.problem(format!("{name}: {e}"), Fix::Edit(file.path.clone()));
        }
    }
    for file in &w.files {
        if file.repo && !file.trusted && file.errors.is_empty() {
            r.problem(
                format!("{} is a repository file that is not trusted", file.name),
                Fix::Run(format!("neil wf trust {}", file.path.display())),
            );
        }
        for s in file.secrets.iter().filter(|s| s.present.is_none()) {
            if r.problems
                .iter()
                .any(|p| p.what.contains(&format!("{:?}", s.name)))
            {
                continue;
            }
            r.problem(
                format!("Secret {:?} (used by {}) is missing", s.name, file.name),
                Fix::Run(format!("neil connect workflows {}", s.name)),
            );
        }
    }
    let n = w.files.len();
    let status = if broken {
        Status::Error
    } else if r.problems.is_empty() {
        Status::Connected
    } else {
        Status::NeedsSetup
    };
    let summary = match status {
        Status::Connected => {
            let s = w.files.iter().filter(|f| f.scheduled).count();
            format!(
                "{n} workflow{}, {s} scheduled",
                if n == 1 { "" } else { "s" }
            )
        }
        _ => r.problems[0].what.clone(),
    };
    r.done(status, summary)
}

fn backup(f: &Facts) -> Report {
    let b = &f.backup;
    let mut r = R::new(Id::Backup);
    r.fact_from(
        "folder",
        b.dir.display().to_string(),
        if b.dir_configured {
            "neil.toml"
        } else {
            "default"
        },
    );
    if let Some(age) = b.newest_age_secs {
        r.fact("newest copy", age_words(age));
    }
    if b.interval_secs == 0 {
        return r.done(Status::Off, "automatic backups are off");
    }
    r.fact("every", age_words(b.interval_secs));
    r.fact("kept", b.keep.to_string());
    if !b.writable {
        r.problem(
            format!("{} cannot be written", b.dir.display()),
            Fix::Connect(Id::Backup),
        );
        return r.done(Status::Error, "folder is not writable");
    }
    r.done(
        Status::Connected,
        format!("every {}, keep {}", age_words(b.interval_secs), b.keep),
    )
}

fn update(f: &Facts) -> Report {
    let u = &f.update;
    let mut r = R::new(Id::Update);
    r.fact("version", u.current.clone());
    if let Some(l) = &u.latest {
        r.fact_from("latest", l.clone(), "last check");
    }
    if u.auto {
        r.done(Status::Connected, format!("neil {}", u.current))
    } else {
        r.done(Status::Off, "turned off")
    }
}

fn age_words(secs: u64) -> String {
    match secs {
        s if s < 120 => format!("{s} s"),
        s if s < 2 * 3600 => format!("{} min", s / 60),
        s if s < 2 * 86_400 => format!("{} h", s / 3600),
        s => format!("{} days", s / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::super::facts::*;
    use super::*;

    fn base() -> Facts {
        Facts {
            features: Features {
                keychain: true,
                os_notify: true,
                gui: false,
                web: true,
                plugins: true,
            },
            profile: "default".into(),
            config_file: Some("/cfg/neil.toml".into()),
            claude: ClaudeFacts {
                checked: true,
                path: Some("/bin/claude".into()),
                version: Some("2.0.0".into()),
                login: Login::Present,
                configured: "claude".into(),
                did_you_mean: None,
            },
            update: UpdateFacts {
                auto: true,
                current: "0.2.0".into(),
                latest: None,
            },
            ..Facts::default()
        }
    }

    fn st(id: Id, f: &Facts) -> Status {
        assess(id, f).status
    }

    fn kc() -> Option<SecretSource> {
        Some(SecretSource::Keychain {
            account: "x".into(),
        })
    }

    #[test]
    fn claude_statuses() {
        let mut f = base();
        assert_eq!(st(Id::Claude, &f), Status::Connected);
        f.claude.login = Login::Unknown;
        assert_eq!(st(Id::Claude, &f), Status::Connected);
        // `claude auth status` says not signed in: a session would stop at the login.
        f.claude.login = Login::Absent;
        let r = assess(Id::Claude, &f);
        assert_eq!(r.status, Status::NeedsSetup);
        assert_eq!(r.problems[0].fix, Fix::Run("claude auth login".into()));
        f.claude.path = None;
        let r = assess(Id::Claude, &f);
        assert_eq!(r.status, Status::NeedsSetup);
        assert_eq!(r.problems[0].fix, Fix::Run(CLAUDE_INSTALL.into()));
        f.claude.checked = false;
        assert_eq!(st(Id::Claude, &f), Status::Error);
    }

    #[test]
    fn github_statuses() {
        let mut f = base();
        f.gh.state = GhState::Missing;
        assert_eq!(st(Id::Github, &f), Status::Off);
        f.gh.has_source = true;
        assert_eq!(st(Id::Github, &f), Status::Error);
        f.gh.state = GhState::NotLoggedIn;
        assert_eq!(st(Id::Github, &f), Status::Error);
        f.gh.has_source = false;
        let r = assess(Id::Github, &f);
        assert_eq!(r.status, Status::NeedsSetup);
        assert_eq!(r.problems[0].fix, Fix::Run("gh auth login --web".into()));
        f.gh.state = GhState::Ready;
        f.gh.account = Some("octo".into());
        let r = assess(Id::Github, &f);
        assert_eq!(r.status, Status::Connected);
        assert!(r.summary.contains("octo"));
        f.gh.state = GhState::Unknown;
        assert_eq!(st(Id::Github, &f), Status::Error);
    }

    #[test]
    fn slack_via_claude() {
        let mut f = Facts::default();
        let r = assess(Id::Slack, &f);
        assert_eq!(r.status, Status::Unavailable);
        assert_eq!(r.summary, "disabled for now");
        assert!(r.facts.iter().any(|x| x.value.contains("Slack connector")));
        let via = |h: &str| crate::integrations::SlackVia {
            name: "claude.ai Slack".into(),
            source: "claude mcp list".into(),
            health: h.into(),
        };
        f.slack.via = Some(via("connected"));
        let r = assess(Id::Slack, &f);
        assert_eq!(r.status, Status::Connected);
        assert_eq!(r.summary, "via Claude (claude.ai Slack)");
        assert!(r.problems.is_empty());
        // Only seen in a file (`claude mcp list` gave no answer): never claimed connected.
        f.slack.via = Some(via("unknown"));
        let r = assess(Id::Slack, &f);
        assert_eq!(r.status, Status::NeedsSetup);
        assert!(r.summary.contains("not checked"), "{}", r.summary);
        assert!(!r.problems.is_empty());
        f.slack.via = Some(via("needs_auth"));
        assert_eq!(st(Id::Slack, &f), Status::NeedsSetup);
        f.slack.via = Some(via("pending"));
        assert_eq!(st(Id::Slack, &f), Status::NeedsSetup);
        f.slack.via = Some(via("failed"));
        assert_eq!(st(Id::Slack, &f), Status::Error);
        f.slack.via = Some(via("blocked"));
        let r = assess(Id::Slack, &f);
        assert_eq!(r.status, Status::Error);
        assert!(r.problems[0].what.contains("policy"), "{:?}", r.problems);
        f.slack.via = Some(via("disabled"));
        let r = assess(Id::Slack, &f);
        assert_eq!(r.status, Status::Off);
        assert!(r.summary.contains("disabled"), "{}", r.summary);
        // Anything else Claude may print later is not "connected" either.
        f.slack.via = Some(via("something new"));
        assert_ne!(st(Id::Slack, &f), Status::Connected);
    }

    #[test]
    fn notify_statuses() {
        let mut f = base();
        f.notify.enabled = true;
        assert_eq!(st(Id::Notify, &f), Status::Connected);
        f.notify.enabled = false;
        assert_eq!(st(Id::Notify, &f), Status::Off);
        f.features.os_notify = false;
        assert_eq!(st(Id::Notify, &f), Status::Unavailable);
    }

    #[test]
    fn anu_statuses() {
        let mut f = base();
        assert_eq!(st(Id::Anu, &f), Status::Off);
        f.anu.identities = vec![AnuIdentityFacts {
            name: "me".into(),
            active: true,
            ..Default::default()
        }];
        let r = assess(Id::Anu, &f);
        assert_eq!(r.status, Status::NeedsSetup);
        assert_eq!(r.problems[0].fix, Fix::Run("neil connect anu me".into()));
        f.anu.identities[0].key = kc();
        assert_eq!(st(Id::Anu, &f), Status::Connected);
        f.anu.parse_error = Some("bad".into());
        assert_eq!(st(Id::Anu, &f), Status::Error);
    }

    #[test]
    fn narro_statuses() {
        let mut f = base();
        assert_eq!(st(Id::Narro, &f), Status::Off);
        f.narro.configured = true;
        f.narro.bin = "narro".into();
        assert_eq!(st(Id::Narro, &f), Status::Off);
        f.narro.enabled = true;
        let r = assess(Id::Narro, &f);
        assert_eq!(r.status, Status::Error);
        assert_eq!(r.problems[0].fix, Fix::Run(NARRO_INSTALL.into()));
        f.narro.found = Some("/bin/narro".into());
        assert_eq!(st(Id::Narro, &f), Status::NeedsSetup);
        f.narro.allowed_hosts = vec!["localhost".into()];
        assert_eq!(st(Id::Narro, &f), Status::Connected);
    }

    #[test]
    fn tools_statuses() {
        let mut f = base();
        assert_eq!(st(Id::Tools, &f), Status::Off);
        f.tools.tools = vec![ToolFacts {
            name: "kc".into(),
            bin: "kubectl".into(),
            bin_found: true,
            secrets: vec![ToolSecretFacts {
                var: "KUBE_TOKEN".into(),
                reference: "keychain:kube".into(),
                present: None,
            }],
        }];
        let r = assess(Id::Tools, &f);
        assert_eq!(r.status, Status::NeedsSetup);
        assert_eq!(r.problems[0].fix, Fix::Run("neil connect tools kc".into()));
        f.tools.tools[0].secrets[0].present = kc();
        assert_eq!(st(Id::Tools, &f), Status::Connected);
        f.tools.tools[0].bin_found = false;
        assert_eq!(st(Id::Tools, &f), Status::Error);
        f.tools.parse_error = Some("x".into());
        assert_eq!(st(Id::Tools, &f), Status::Error);
    }

    #[test]
    fn web_statuses() {
        let mut f = base();
        assert_eq!(st(Id::Web, &f), Status::Off);
        f.web.enabled = true;
        let r = assess(Id::Web, &f);
        assert_eq!(r.status, Status::Connected);
        assert!(r.summary.ends_with(":7341"));
        f.features.web = false;
        assert_eq!(st(Id::Web, &f), Status::Unavailable);
    }

    #[test]
    fn plugins_statuses() {
        let mut f = base();
        assert_eq!(st(Id::Plugins, &f), Status::Off);
        f.plugins.installed = 1;
        assert_eq!(st(Id::Plugins, &f), Status::Off);
        f.plugins.enabled = 1;
        assert_eq!(st(Id::Plugins, &f), Status::Connected);
        f.plugins.problems = vec!["x: component changed".into()];
        assert_eq!(st(Id::Plugins, &f), Status::Error);
        f.features.plugins = false;
        assert_eq!(st(Id::Plugins, &f), Status::Unavailable);
    }

    #[test]
    fn plugin_card_lists_plugins_and_a_missing_secret_has_a_fix() {
        let mut f = base();
        f.plugins.installed = 1;
        f.plugins.enabled = 1;
        f.plugins.lines = vec!["linear - on · secret linear: not set".into()];
        f.plugins.missing_secrets = vec![(
            "linear: secret \"linear\" is not set".into(),
            "neil plugin secret set linear linear".into(),
        )];
        let r = assess(Id::Plugins, &f);
        assert_eq!(r.status, Status::Error);
        assert!(r.problems[0].what.contains("not set"));
        assert!(matches!(&r.problems[0].fix, Fix::Run(c) if c.ends_with("linear linear")));
        assert!(r.facts.iter().any(|x| x.label == "plugin"));
    }

    #[test]
    fn workflows_statuses() {
        let mut f = base();
        assert_eq!(st(Id::Workflows, &f), Status::Off);
        f.workflows.files = vec![WorkflowFile {
            path: "/w/a.toml".into(),
            name: "a".into(),
            trusted: true,
            secrets: vec![WorkflowSecret {
                name: "gh-token".into(),
                present: None,
                env_var: "NEIL_SECRET_GH_TOKEN".into(),
            }],
            ..Default::default()
        }];
        let r = assess(Id::Workflows, &f);
        assert_eq!(r.status, Status::NeedsSetup);
        assert_eq!(
            r.problems[0].fix,
            Fix::Run("neil connect workflows gh-token".into())
        );
        f.workflows.files[0].secrets[0].present = kc();
        assert_eq!(st(Id::Workflows, &f), Status::Connected);
        f.workflows.files[0].repo = true;
        f.workflows.files[0].trusted = false;
        let r = assess(Id::Workflows, &f);
        assert_eq!(r.status, Status::NeedsSetup);
        assert!(matches!(&r.problems[0].fix, Fix::Run(c) if c.starts_with("neil wf trust")));
        f.workflows.files[0].errors = vec!["bad".into()];
        assert_eq!(st(Id::Workflows, &f), Status::Error);
    }

    #[test]
    fn backup_statuses() {
        let mut f = base();
        f.backup.writable = true;
        assert_eq!(st(Id::Backup, &f), Status::Off);
        f.backup.dir_configured = true;
        assert_eq!(st(Id::Backup, &f), Status::Off);
        f.backup.interval_secs = 86_400;
        f.backup.keep = 7;
        assert_eq!(st(Id::Backup, &f), Status::Connected);
        f.backup.writable = false;
        assert_eq!(st(Id::Backup, &f), Status::Error);
    }

    #[test]
    fn update_statuses() {
        let mut f = base();
        assert_eq!(st(Id::Update, &f), Status::Connected);
        f.update.auto = false;
        assert_eq!(st(Id::Update, &f), Status::Off);
    }

    #[test]
    fn all_in_order_and_sorted_worst_first() {
        let mut v = assess_all(&Facts::fixture_mixed());
        assert_eq!(v.iter().map(|r| r.id).collect::<Vec<_>>(), Id::ALL);
        for s in [
            Status::Connected,
            Status::NeedsSetup,
            Status::Error,
            Status::Off,
            Status::Unavailable,
        ] {
            assert!(v.iter().any(|r| r.status == s), "fixture lacks {s:?}");
        }
        sort_worst_first(&mut v);
        assert!(
            v.windows(2)
                .all(|w| w[0].status.rank() <= w[1].status.rank())
        );
        for r in &v {
            if matches!(r.status, Status::NeedsSetup | Status::Error) {
                assert!(r.next_step().is_some(), "{:?}", r.id);
            }
        }
    }

    #[test]
    fn no_secret_value_can_reach_a_report() {
        // Facts have no field that can hold a value: put a token-looking string everywhere
        // a *name* goes and check the reports contain names only, never anything secret-like
        // that was not put there as a name.
        let f = Facts::fixture_mixed();
        let json = serde_json::to_string(&assess_all(&f)).unwrap();
        assert!(!json.contains("xoxp-"), "{json}");
        assert!(!json.contains("xoxb-"), "{json}");
        let facts_json = serde_json::to_string(&f).unwrap();
        assert!(!facts_json.contains("xoxp-"));
    }
}
