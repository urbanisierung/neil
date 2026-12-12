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

/// Where a session's token usage comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Usage {
    /// Neil's own Claude Code reader.
    Claude,
    /// No source: Details show `—`.
    None,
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
        // `codex "<prompt>"`; `codex resume --last` = latest session of this folder.
        Agent::Codex => row(
            "Codex CLI",
            "codex",
            PromptAt::Last,
            &["resume", "--last"],
            "⬢",
            "https://github.com/openai/codex",
        ),
        // `gemini -i "<prompt>"` (interactive); `--resume latest` = latest of this project.
        Agent::Gemini => row(
            "Gemini CLI",
            "gemini",
            PromptAt::Flag("-i".into()),
            &["--resume", "latest"],
            "◈",
            "https://github.com/google-gemini/gemini-cli",
        ),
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
        if let Some(u) = e.usage.as_deref()
            && u != "none"
        {
            out.push((
                i,
                "usage",
                format!("usage {u:?}: only \"none\" is supported for added agents"),
            ));
        }
        let bad = |a: &String| a.chars().any(char::is_control);
        if e.args
            .iter()
            .flatten()
            .chain(e.resume.iter().flatten())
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
    fn prompt_forms() {
        for s in ["arg", "flag:-i", "type", "none"] {
            assert_eq!(PromptAt::parse(s).unwrap().as_config(), s);
        }
        assert!(PromptAt::parse("flag:x").is_err());
        assert!(PromptAt::parse("flag:-a b").is_err());
    }
}
