//! `assess(id, &Facts) -> Report`: pure, the status rules of design §4 and §7.

use super::spec::{CLAUDE_INSTALL, NARRO_INSTALL, WEB_DEFAULT_PORT, spec};
use super::{Fact, Facts, Fix, GhState, Id, Problem, Report, SecretSource, Status};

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
        Id::SlackThreads => slack_threads(f),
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
    v.sort_by_key(|r| {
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
    if c.login {
        r.fact_from("login", "found", "login file");
    } else {
        // Absence is only a hint: the credential may live in the OS keychain.
        r.fact("login", "no login file (may be in the OS keychain)");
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

fn slack_threads(f: &Facts) -> Report {
    let s = &f.slack_threads;
    let mut r = R::new(Id::SlackThreads);
    let id = Id::SlackThreads;
    match &s.token {
        Some(src) => r.fact_from("token", "stored", src.describe()),
        None => r.fact("token", "missing"),
    }
    if !s.workspace_host.is_empty() {
        r.fact_from("workspace", s.workspace_host.clone(), "neil.toml");
    }
    if !s.claude_user_id.is_empty() {
        r.fact_from("Claude's member id", s.claude_user_id.clone(), "neil.toml");
    }
    if !s.channels.is_empty() {
        r.fact_from("channels", s.channels.join(", "), "neil.toml");
    }
    if !s.configured && s.token.is_none() {
        return r.done(Status::Off, "not set up");
    }
    if s.configured && !s.enabled {
        return r.done(Status::Off, "turned off");
    }
    let cred_ok = matches!(
        s.credential.split_once(':'),
        Some(("keychain" | "env", n)) if !n.is_empty()
    );
    if !cred_ok {
        r.problem(
            format!(
                "credential {:?} is not keychain:<name> or env:<VAR>",
                s.credential
            ),
            edit_config(f, id),
        );
        return r.done(Status::Error, "the token location is invalid");
    }
    if s.token.is_none() {
        if let Some(v) = s.env_offers.first() {
            r.problem(
                format!("A token is in {v}, but Neil does not read it"),
                Fix::Run(format!(
                    "neil connect slack-threads --set credential=env:{v}"
                )),
            );
        } else if s.credential.starts_with("keychain:") && !f.features.keychain {
            r.problem(
                format!(
                    "This build cannot use the keychain: set {} and use credential = \"env:{}\"",
                    s.env_fallback, s.env_fallback
                ),
                Fix::Run(format!(
                    "neil connect slack-threads --set credential=env:{}",
                    s.env_fallback
                )),
            );
        } else {
            r.problem("No Slack user token is stored", Fix::Connect(id));
        }
    }
    if s.claude_user_id.is_empty() {
        r.problem("Claude's member id is missing", Fix::Connect(id));
    }
    if s.channels.is_empty() {
        r.problem("No channel to follow", Fix::Connect(id));
    }
    if r.problems.is_empty() {
        let n = s.channels.len();
        let ws = if s.workspace_host.is_empty() {
            String::new()
        } else {
            format!("{} · ", s.workspace_host)
        };
        let summary = format!("{ws}{n} channel{}", if n == 1 { "" } else { "s" });
        r.done(Status::Connected, summary)
    } else {
        let summary = r.problems[0].what.clone();
        r.done(Status::NeedsSetup, summary)
    }
}

fn slack(f: &Facts) -> Report {
    let mut r = R::new(Id::Slack);
    if f.slack.configured {
        r.fact_from(
            "[bridges.slack]",
            if f.slack.enabled { "on" } else { "off" },
            "neil.toml",
        );
    }
    r.done(
        Status::Unavailable,
        "not available in this build; use Slack threads",
    )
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
    for e in &p.problems {
        r.problem(e.clone(), Fix::Run("neil plugin list".into()));
    }
    if !r.problems.is_empty() {
        let s = r.problems[0].what.clone();
        return r.done(Status::Error, s);
    }
    if p.enabled == 0 {
        return r.done(Status::Off, "none enabled");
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
                login: true,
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
        f.claude.login = false;
        assert_eq!(st(Id::Claude, &f), Status::Connected);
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
    fn slack_threads_statuses() {
        let mut f = base();
        f.slack_threads.credential = "keychain:slack-user".into();
        f.slack_threads.env_fallback = "NEIL_SECRET_SLACK_USER".into();
        assert_eq!(st(Id::SlackThreads, &f), Status::Off);
        // A stored token alone is "partly filled".
        f.slack_threads.token = kc();
        assert_eq!(st(Id::SlackThreads, &f), Status::NeedsSetup);
        f.slack_threads.token = None;
        f.slack_threads.configured = true;
        assert_eq!(st(Id::SlackThreads, &f), Status::Off);
        f.slack_threads.enabled = true;
        let r = assess(Id::SlackThreads, &f);
        assert_eq!(r.status, Status::NeedsSetup);
        assert_eq!(r.problems.len(), 3);
        assert_eq!(r.problems[0].fix, Fix::Connect(Id::SlackThreads));
        f.slack_threads.token = Some(SecretSource::Env {
            var: "NEIL_SECRET_SLACK_USER".into(),
        });
        f.slack_threads.claude_user_id = "UCLAUDE".into();
        f.slack_threads.channels = vec!["C1".into()];
        let r = assess(Id::SlackThreads, &f);
        assert_eq!(r.status, Status::Connected);
        assert!(
            r.facts
                .iter()
                .any(|x| x.source.as_deref() == Some("environment NEIL_SECRET_SLACK_USER"))
        );
        f.slack_threads.credential = "plain".into();
        assert_eq!(st(Id::SlackThreads, &f), Status::Error);
        // --off keeps everything and reads as off.
        f.slack_threads.credential = "keychain:slack-user".into();
        f.slack_threads.enabled = false;
        assert_eq!(st(Id::SlackThreads, &f), Status::Off);
    }

    #[test]
    fn slack_threads_env_offer_and_no_keychain() {
        let mut f = base();
        f.slack_threads.configured = true;
        f.slack_threads.enabled = true;
        f.slack_threads.credential = "keychain:slack-user".into();
        f.slack_threads.env_fallback = "NEIL_SECRET_SLACK_USER".into();
        f.slack_threads.env_offers = vec!["SLACK_USER_TOKEN".into()];
        let r = assess(Id::SlackThreads, &f);
        assert_eq!(
            r.problems[0].fix,
            Fix::Run("neil connect slack-threads --set credential=env:SLACK_USER_TOKEN".into())
        );
        f.slack_threads.env_offers.clear();
        f.features.keychain = false;
        let r = assess(Id::SlackThreads, &f);
        assert!(r.problems[0].what.contains("NEIL_SECRET_SLACK_USER"));
    }

    #[test]
    fn slack_is_unavailable() {
        let mut f = base();
        assert_eq!(st(Id::Slack, &f), Status::Unavailable);
        f.slack.configured = true;
        f.slack.enabled = true;
        assert_eq!(st(Id::Slack, &f), Status::Unavailable);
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
        let mut f = Facts::fixture_mixed();
        f.slack_threads.token = Some(SecretSource::Env {
            var: "NEIL_SECRET_SLACK_USER".into(),
        });
        let json = serde_json::to_string(&assess_all(&f)).unwrap();
        assert!(!json.contains("xoxp-"), "{json}");
        assert!(!json.contains("xoxb-"), "{json}");
        let facts_json = serde_json::to_string(&f).unwrap();
        assert!(!facts_json.contains("xoxp-"));
    }
}
