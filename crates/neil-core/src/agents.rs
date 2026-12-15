//! The agent table: how Neil starts, resumes and watches each coding agent. Built-in rows
//! plus the user config's `[[agent]]` overrides and additions. See docs/AGENTS.md and
//! docs/design/tui/13-agents-design.md (which flags are verified).
use crate::config::Config;
use crate::config::schema::AgentEntry;
use crate::local::{Agent, AgentName};

/// Where an agent takes its first prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptAt {
    /// The first argument, before `args` (`claude "<prompt>" …`).
    First,
    /// The last argument (`codex … "<prompt>"`).
    Last,
    /// After a flag (`gemini -i "<prompt>"`).
    Flag(String),
    /// Typed (pasted) into the terminal once the program is ready, then Enter.
    Type,
    /// The prompt is not passed; the person types it.
    None,
}

impl PromptAt {
    /// Parse the config form: `arg`, `flag:<flag>`, `type`, `none`.
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "arg" => Ok(Self::Last),
            "type" => Ok(Self::Type),
            "none" => Ok(Self::None),
            o => match o.strip_prefix("flag:") {
                Some(f) if f.starts_with('-') && !f.contains(char::is_whitespace) => {
                    Ok(Self::Flag(f.to_string()))
                }
                _ => Err(format!(
                    "prompt {o:?} must be \"arg\", \"flag:<flag>\", \"type\" or \"none\""
                )),
            },
        }
    }
    /// The config form.
    pub fn as_config(&self) -> String {
        match self {
            Self::First | Self::Last => "arg".into(),
            Self::Flag(f) => format!("flag:{f}"),
            Self::Type => "type".into(),
            Self::None => "none".into(),
        }
    }
}

/// Where a session's token usage (and the agent's own session id) comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Usage {
    /// Neil's own Claude Code reader.
    Claude,
    /// Codex CLI rollout files (`neil_core::ledger::agents::codex`).
    Codex,
    /// Gemini CLI session files (`neil_core::ledger::agents::gemini`).
    Gemini,
    /// No source: Details show `—`.
    None,
}

impl Usage {
    /// Parse the config form of an `[[agent]]` entry: `none`, `codex` or `gemini`. (`claude`
    /// is Claude Code's own reader and cannot be given to a table agent.)
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "none" => Ok(Self::None),
            "codex" => Ok(Self::Codex),
            "gemini" => Ok(Self::Gemini),
            o => Err(format!(
                "usage {o:?} must be \"codex\", \"gemini\" or \"none\""
            )),
        }
    }
    /// The config form.
    pub fn as_config(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Gemini => "gemini",
            Self::None => "none",
        }
    }
    /// Whether a reader of session files exists (usage numbers and the session id).
    pub fn reads_files(self) -> bool {
        matches!(self, Self::Codex | Self::Gemini)
    }
}

/// How Neil tells the agent's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Idle {
    /// Prompts and context read off the screen (Claude Code only).
    Screen,
    /// "Maybe waiting" after a quiet screen with the cursor showing.
    Soft,
}

/// One row of the agent table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentSpec {
    pub agent: Agent,
    pub label: String,
    /// Program: a path, or a name on `PATH`.
    pub bin: String,
    /// Arguments on every start, before the prompt.
    pub args: Vec<String>,
    pub prompt: PromptAt,
    /// Arguments of a resume start; empty = cannot resume.
    pub resume: Vec<String>,
    /// Arguments of a resume start of one known session; `{id}` (once) is the agent's own
    /// session id. Used instead of `resume` when Neil learned the id (F3). Empty = none.
    pub resume_id: Vec<String>,
    pub usage: Usage,
    pub idle: Idle,
    /// Row glyph.
    pub mark: &'static str,
    /// Where to get it (the missing-program hint).
    pub install: &'static str,
}

impl AgentSpec {
    pub fn can_resume(&self) -> bool {
        !self.resume.is_empty()
    }
    /// Whether a resume start exists given the stored agent session id (`None`: none stored).
    pub fn can_resume_with(&self, id: Option<&str>) -> bool {
        self.can_resume() || (!self.resume_id.is_empty() && id.is_some_and(valid_id))
    }
    /// The resume arguments: `resume_id` with the id when one is stored and safe, else
    /// `resume` (the agent's own "latest of this folder").
    pub fn resume_argv(&self, id: Option<&str>) -> Vec<String> {
        match id.filter(|i| !self.resume_id.is_empty() && valid_id(i)) {
            Some(i) => self.resume_id.iter().map(|a| a.replace(ID, i)).collect(),
            None => self.resume.clone(),
        }
    }
}

/// Where a `resume_id` template puts the session id.
pub const ID: &str = "{id}";

/// Whether an agent session id may go on a command line (see
/// [`crate::ledger::agents::safe_id`]).
pub fn valid_id(s: &str) -> bool {
    crate::ledger::agents::safe_id(s)
}

fn v(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

/// The built-in row of `a` (`None` for a config-only agent). Flags: see the design note §3.
pub fn builtin(a: Agent) -> Option<AgentSpec> {
    let row = |label: &str, bin: &str, prompt, resume: &[&str], mark, install| AgentSpec {
        agent: a,
        label: label.into(),
        bin: bin.into(),
        args: vec![],
        prompt,
        resume: v(resume),
        resume_id: vec![],
        usage: Usage::None,
        idle: Idle::Soft,
        mark,
        install,
    };
    Some(match a {
        Agent::Claude => AgentSpec {
            usage: Usage::Claude,
            idle: Idle::Screen,
            ..row(
                "Claude Code",
                "claude",
                PromptAt::First,
                &["--resume"],
                "●",
                "https://claude.com/claude-code",
            )
        },
        Agent::Opencode => row(
            "opencode",
            "opencode",
            PromptAt::Flag("--prompt".into()),
            &[],
            "◇",
            "https://opencode.ai",
        ),
        // `codex "<prompt>"`; `codex resume --last` = latest session of this folder,
        // `codex resume <id>` = that session (id read from its rollout file).
        Agent::Codex => AgentSpec {
            usage: Usage::Codex,
            resume_id: v(&["resume", ID]),
            ..row(
                "Codex CLI",
                "codex",
                PromptAt::Last,
                &["resume", "--last"],
                "⬢",
                "https://github.com/openai/codex",
            )
        },
        // `gemini -i "<prompt>"` (interactive); `--resume latest` = latest of this project,
        // `--resume <sessionId>` = that session.
        Agent::Gemini => AgentSpec {
            usage: Usage::Gemini,
            resume_id: v(&["--resume", ID]),
            ..row(
                "Gemini CLI",
                "gemini",
                PromptAt::Flag("-i".into()),
                &["--resume", "latest"],
                "◈",
                "https://github.com/google-gemini/gemini-cli",
            )
        },
        // aider has no "first message, stay interactive" flag: the prompt is typed.
        Agent::Aider => row(
            "aider",
            "aider",
            PromptAt::Type,
            &["--restore-chat-history"],
            "◊",
            "https://aider.chat",
        ),
        Agent::Custom(_) => return None,
    })
}

fn apply(mut s: AgentSpec, e: &AgentEntry) -> AgentSpec {
    if let Some(l) = &e.label {
        s.label = l.clone();
    }
    if let Some(b) = &e.bin {
        s.bin = b.clone();
    }
    if let Some(a) = &e.args {
        s.args = a.clone();
    }
    if let Some(p) = e.prompt.as_deref().and_then(|p| PromptAt::parse(p).ok()) {
        s.prompt = p;
    }
    if let Some(r) = &e.resume {
        s.resume = r.clone();
    }
    if let Some(r) = &e.resume_id {
        s.resume_id = r.clone();
    }
    if let Some(u) = e.usage.as_deref().and_then(|u| Usage::parse(u).ok()) {
        s.usage = u;
    }
    s
}

/// The row of `a` in `cfg`: the built-in with the config's overrides, or the config's own
/// agent. `None`: not defined. Claude Code is never overridden here (its program is
/// `claude_bin`; see [`crate::config::profile::Profile::agent_bin`]).
pub fn spec(cfg: &Config, a: Agent) -> Option<AgentSpec> {
    let entry = cfg.agent.iter().rev().find(|e| e.name == a.as_str());
    match (builtin(a), entry) {
        (Some(b), _) if a == Agent::Claude => Some(b),
        (Some(b), Some(e)) => Some(apply(b, e)),
        (Some(b), None) => Some(b),
        (None, Some(e)) => Some(apply(
            AgentSpec {
                agent: a,
                label: e.name.clone(),
                bin: e.name.clone(),
                args: vec![],
                prompt: PromptAt::None,
                resume: vec![],
                resume_id: vec![],
                usage: Usage::None,
                idle: Idle::Soft,
                mark: "◇",
                install: "",
            },
            e,
        )),
        (None, None) => None,
    }
}

/// The program of table agent `a` (not claude): the config's `bin`, else the built-in
/// name, else the agent's own name.
pub fn bin(cfg: &Config, a: Agent) -> &str {
    if let Some(b) = (cfg.agent.iter().rev())
        .find(|e| e.name == a.as_str() && a != Agent::Opencode)
        .and_then(|e| e.bin.as_deref())
    {
        return b;
    }
    match a {
        Agent::Claude => &cfg.global.claude_bin,
        Agent::Opencode => &cfg.global.opencode_bin,
        Agent::Codex => "codex",
        Agent::Gemini => "gemini",
        Agent::Aider => "aider",
        Agent::Custom(n) => n.as_str(),
    }
}

/// Every agent `cfg` knows: the built-ins in order, then the config's new ones.
pub fn all(cfg: &Config) -> Vec<Agent> {
    let mut v: Vec<Agent> = Agent::ALL.to_vec();
    for e in &cfg.agent {
        if let Ok(a) = e.name.parse::<Agent>()
            && !v.contains(&a)
        {
            v.push(a);
        }
    }
    v
}

/// Problems in `[[agent]]` (validation): `(index, field, message)`.
pub fn problems(cfg: &Config) -> Vec<(usize, &'static str, String)> {
    let mut out = vec![];
    for (i, e) in cfg.agent.iter().enumerate() {
        if !AgentName::valid(&e.name) {
            out.push((
                i,
                "name",
                format!(
                    "{:?} must be lower-case letters, digits, '-' or '_' (a letter first, at most 24)",
                    e.name
                ),
            ));
            continue;
        }
        if e.name == "claude" {
            out.push((
                i,
                "name",
                "claude is set with global.claude_bin and the profile's claude_bin".into(),
            ));
        }
        if e.name == "opencode" && e.bin.is_some() {
            out.push((
                i,
                "bin",
                "opencode's program is global.opencode_bin (or the profile's opencode_bin)".into(),
            ));
        }
        if e.bin.as_deref().is_some_and(|b| b.trim().is_empty()) {
            out.push((i, "bin", "must not be empty".into()));
        }
        if let Some(Err(m)) = e.prompt.as_deref().map(PromptAt::parse) {
            out.push((i, "prompt", m));
        }
        if let Some(Err(m)) = e.usage.as_deref().map(Usage::parse) {
            out.push((i, "usage", m));
        }
        if let Some(r) = &e.resume_id
            && !r.is_empty()
            && r.iter().map(|a| a.matches(ID).count()).sum::<usize>() != 1
        {
            out.push((
                i,
                "resume_id",
                format!("must hold {ID} exactly once (the agent's session id) or be []"),
            ));
        }
        let bad = |a: &String| a.chars().any(char::is_control);
        if e.args
            .iter()
            .flatten()
            .chain(e.resume.iter().flatten())
            .chain(e.resume_id.iter().flatten())
            .any(bad)
        {
            out.push((
                i,
                "args",
                "arguments must not hold control characters".into(),
            ));
        }
        if (cfg.agent[..i].iter()).any(|o| o.name == e.name) {
            out.push((i, "name", format!("{} is listed twice", e.name)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_have_rows_and_unique_marks() {
        let rows: Vec<_> = Agent::ALL.iter().map(|a| builtin(*a).unwrap()).collect();
        for (i, r) in rows.iter().enumerate() {
            assert!(rows[..i].iter().all(|o| o.mark != r.mark), "{:?}", r.agent);
        }
        assert!(!builtin(Agent::Opencode).unwrap().can_resume());
        assert!(builtin(Agent::Codex).unwrap().can_resume());
    }

    #[test]
    fn config_overrides_and_adds() {
        let c = Config {
            agent: vec![
                AgentEntry {
                    name: "codex".into(),
                    bin: Some("/opt/codex".into()),
                    ..Default::default()
                },
                AgentEntry {
                    name: "goose".into(),
                    prompt: Some("flag:--text".into()),
                    ..Default::default()
                },
                AgentEntry {
                    name: "claude".into(),
                    bin: Some("/x".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let x = spec(&c, Agent::Codex).unwrap();
        assert_eq!(x.bin, "/opt/codex");
        assert_eq!(x.resume, v(&["resume", "--last"]));
        let g: Agent = "goose".parse().unwrap();
        assert_eq!(spec(&c, g).unwrap().prompt, PromptAt::Flag("--text".into()));
        assert_eq!(spec(&c, Agent::Claude).unwrap().bin, "claude");
        assert!(all(&c).contains(&g));
        assert_eq!(problems(&c).len(), 1);
    }

    #[test]
    fn resume_argv_takes_the_id_or_falls_back() {
        let c = spec(&Config::default(), Agent::Codex).unwrap();
        let id = "0195cda5-433d-7f9a-9d7b-a9f15b60c2e2";
        assert_eq!(c.resume_argv(Some(id)), v(&["resume", id]));
        assert_eq!(c.resume_argv(None), v(&["resume", "--last"]));
        assert_eq!(c.resume_argv(Some("")), v(&["resume", "--last"]));
        assert_eq!(c.resume_argv(Some("--yolo")), v(&["resume", "--last"]));
        assert_eq!(c.resume_argv(Some("a b")), v(&["resume", "--last"]));
        let g = spec(&Config::default(), Agent::Gemini).unwrap();
        assert_eq!(g.resume_argv(Some("abc-1")), v(&["--resume", "abc-1"]));
        assert_eq!(g.resume_argv(None), v(&["--resume", "latest"]));
        // no id template (aider, opencode): always the plain resume
        let a = spec(&Config::default(), Agent::Aider).unwrap();
        assert_eq!(a.resume_argv(Some("abc")), v(&["--restore-chat-history"]));
        assert!(!a.can_resume_with(Some("abc")) || a.can_resume());
        assert!(
            !spec(&Config::default(), Agent::Opencode)
                .unwrap()
                .can_resume_with(Some("x"))
        );
        assert_eq!((c.usage, g.usage), (Usage::Codex, Usage::Gemini));
    }

    #[test]
    fn id_template_and_usage_config() {
        let mk = |e: AgentEntry| Config {
            agent: vec![e],
            ..Default::default()
        };
        let ok = mk(AgentEntry {
            name: "goose".into(),
            resume: Some(vec!["--continue".into()]),
            resume_id: Some(vec!["--session=".to_string() + ID]),
            usage: Some("codex".into()),
            ..Default::default()
        });
        assert!(problems(&ok).is_empty());
        let s = spec(&ok, "goose".parse().unwrap()).unwrap();
        assert_eq!(s.resume_argv(Some("s1")), v(&["--session=s1"]));
        assert_eq!(s.usage, Usage::Codex);
        for bad in [vec!["--session".to_string()], vec![ID.into(), ID.into()]] {
            let c = mk(AgentEntry {
                name: "goose".into(),
                resume_id: Some(bad),
                ..Default::default()
            });
            assert_eq!(problems(&c)[0].1, "resume_id");
        }
        let c = mk(AgentEntry {
            name: "goose".into(),
            usage: Some("claude".into()),
            ..Default::default()
        });
        assert_eq!(problems(&c)[0].1, "usage");
        // an override of a built-in's id template or usage
        let c = mk(AgentEntry {
            name: "codex".into(),
            resume_id: Some(vec![]),
            usage: Some("none".into()),
            ..Default::default()
        });
        let s = spec(&c, Agent::Codex).unwrap();
        assert_eq!(
            (s.usage, s.resume_argv(Some("x"))),
            (Usage::None, v(&["resume", "--last"]))
        );
    }

    #[test]
    fn prompt_forms() {
        for s in ["arg", "flag:-i", "type", "none"] {
            assert_eq!(PromptAt::parse(s).unwrap().as_config(), s);
        }
        assert!(PromptAt::parse("flag:x").is_err());
        assert!(PromptAt::parse("flag:-a b").is_err());
    }
}
