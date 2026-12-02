//! Per-session Claude Code configuration, generated in memory and passed as argv
//! (`--settings <json>`, `--mcp-config <json>`, `--append-system-prompt <text>`):
//! nothing is written to disk and nothing here contains a secret value.
use crate::registry::{EnvRef, Registry, ToolDef};
use serde_json::{Value, json};

/// MCP server name as Claude sees it (tools appear as `mcp__neil-tools__<name>`).
pub const SERVER: &str = "neil-tools";

pub fn mcp_tool_id(name: &str) -> String {
    format!("mcp__{SERVER}__{name}")
}

/// How Claude starts neil's MCP server (`<neil> tools mcp --file … [--profile …]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpLaunch {
    pub command: String,
    pub args: Vec<String>,
}

impl McpLaunch {
    pub fn new(neil_exe: &str, tools_file: &str, profile: Option<&str>) -> Self {
        let mut args = vec![
            "tools".to_string(),
            "mcp".into(),
            "--file".into(),
            tools_file.into(),
        ];
        if let Some(p) = profile {
            args.extend(["--profile".into(), p.into()]);
        }
        Self {
            command: neil_exe.into(),
            args,
        }
    }
}

fn bin_names(t: &ToolDef) -> Vec<String> {
    let mut v = vec![t.bin.clone()];
    if let Some(b) = std::path::Path::new(&t.bin)
        .file_name()
        .and_then(|s| s.to_str())
        && b != t.bin
    {
        v.push(b.to_string());
    }
    v
}

/// Bash rules for allow patterns: an exact rule for a pattern without wildcards, a
/// prefix rule for `<literals> **`. Any other pattern (a `*` anywhere, including a
/// trailing `*`, which admits no flags) is skipped: as a prefix rule it would allow
/// more than the pattern does (MCP still enforces it).
fn bash_allow(t: &ToolDef) -> Vec<String> {
    let mut out = vec![];
    for p in t.allow_patterns() {
        let pre = p.literal_prefix();
        let full = pre.len() == p.tokens().len();
        let open_only = p.open_any() && pre.len() + 1 == p.tokens().len();
        let cmd = std::iter::once(t.bin.as_str())
            .chain(pre.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ");
        if full {
            out.push(format!("Bash({cmd})"));
        } else if open_only {
            out.push(format!("Bash({cmd}:*)"));
        }
    }
    out
}

/// Bash rules for deny patterns: always the (wider) prefix form of the leading literal
/// words — wider deny is safe. A deny pattern that starts with a flag therefore blocks
/// all Bash use of the tool (Claude's rules cannot match a flag anywhere in argv).
fn bash_deny(t: &ToolDef) -> Vec<String> {
    t.deny_patterns()
        .iter()
        .flat_map(|p| {
            bin_names(t).into_iter().map(move |b| {
                let cmd = std::iter::once(b.as_str())
                    .chain(p.positional_prefix().iter().map(String::as_str))
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("Bash({cmd}:*)")
            })
        })
        .collect()
}

/// `--settings` JSON: permission allow/deny lists for the session's tools.
pub fn settings(tools: &[&ToolDef]) -> Value {
    let (mut allow, mut deny) = (vec![], vec![]);
    for t in tools {
        if t.expose.mcp() {
            allow.push(mcp_tool_id(&t.name));
        }
        if t.expose.bash() {
            allow.extend(bash_allow(t));
            deny.extend(bash_deny(t));
        } else {
            // MCP only: the enforced wrapper is the one way in.
            for b in bin_names(t) {
                deny.push(format!("Bash({b}:*)"));
                deny.push(format!("Bash({b})"));
            }
        }
    }
    json!({ "permissions": { "allow": allow, "deny": deny } })
}

/// `--mcp-config` JSON, or `None` when no tool is exposed over MCP.
pub fn mcp_config(tools: &[&ToolDef], launch: &McpLaunch) -> Option<Value> {
    tools.iter().any(|t| t.expose.mcp()).then(|| {
        json!({ "mcpServers": { SERVER: {
            "type": "stdio", "command": launch.command, "args": launch.args
        }}})
    })
}

fn patterns(v: &[String]) -> String {
    v.iter()
        .map(|p| format!("`{p}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// System-prompt note (CLAUDE.md-style) listing tools, purposes and limits.
pub fn prompt_note(tools: &[&ToolDef]) -> String {
    let mut s = String::from(
        "## CLI tools registered in neil\nUse these for the purposes given. Calls outside the allowed patterns are refused.\n",
    );
    for t in tools {
        let how = match (t.expose.mcp(), t.expose.bash()) {
            (true, true) => format!(
                "MCP tool `{}` (preferred) or Bash `{} …`",
                mcp_tool_id(&t.name),
                t.bin
            ),
            (true, false) => format!(
                "MCP tool `{}` only (pass argv as `args`; not via Bash)",
                mcp_tool_id(&t.name)
            ),
            _ => format!("Bash `{} …`", t.bin),
        };
        s.push_str(&format!(
            "\n- **{}** — {}\n  - use: {how}\n",
            t.name, t.purpose
        ));
        if !t.allow.is_empty() {
            s.push_str(&format!("  - allowed: {}\n", patterns(&t.allow)));
        }
        if !t.deny.is_empty() {
            s.push_str(&format!("  - denied: {}\n", patterns(&t.deny)));
        }
    }
    s
}

/// Everything a session needs: extra `claude` argv, plus the auth refs of Bash-exposed
/// tools (to be resolved into the Claude process env at spawn, never to disk).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionTooling {
    pub args: Vec<String>,
    pub bash_env: Vec<(String, EnvRef)>,
}

pub fn session_tooling(
    reg: &Registry,
    profile: Option<&str>,
    launch: &McpLaunch,
) -> SessionTooling {
    let tools: Vec<&ToolDef> = reg
        .for_profile(profile)
        .into_iter()
        .filter(|t| t.validate().is_ok())
        .collect();
    if tools.is_empty() {
        return SessionTooling::default();
    }
    let mut args = vec!["--settings".to_string(), settings(&tools).to_string()];
    if let Some(m) = mcp_config(&tools, launch) {
        args.extend(["--mcp-config".into(), m.to_string()]);
    }
    args.extend(["--append-system-prompt".into(), prompt_note(&tools)]);
    let mut bash_env: Vec<(String, EnvRef)> = vec![];
    for t in tools.iter().filter(|t| t.expose.bash()) {
        for (k, r) in t.env_for(profile) {
            bash_env.retain(|(n, _)| n != &k);
            bash_env.push((k, r));
        }
    }
    SessionTooling { args, bash_env }
}
