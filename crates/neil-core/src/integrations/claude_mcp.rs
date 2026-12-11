//! Slack through Claude: Neil does no Slack sign-in of its own. It only looks for a Slack MCP
//! server / connector that Claude Code already has, so it can say agent sessions can use it.
//!
//! Pure parsers; the app gathers the text (`claude mcp list`, config files) and calls
//! [`detect_slack`]. Nothing here reads a file, runs a program or touches the network.

use serde_json::Value;
use std::path::Path;

/// How Claude reported a server (`claude mcp list`), when it did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum McpHealth {
    /// Only seen in a config file (not checked), or a status Neil does not know.
    #[default]
    Unknown,
    /// `✓ Connected`
    Connected,
    /// `! Needs authentication`
    NeedsAuth,
    /// `✘ Failed to connect`
    Failed,
    /// `⏸ Pending approval` (a project `.mcp.json` server not approved yet)
    Pending,
    /// `⊘ Disabled for this project`
    Disabled,
    /// `✘ Blocked by enterprise managed policy`
    Blocked,
}

/// One MCP server or connector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpServer {
    pub name: String,
    /// URL or command line, as shown.
    pub target: String,
    pub health: McpHealth,
}

impl McpServer {
    /// A Slack server: "slack" in its name, or a Slack host / package in its target.
    pub fn is_slack(&self) -> bool {
        let n = self.name.to_ascii_lowercase();
        let t = self.target.to_ascii_lowercase();
        n.contains("slack")
            || t.contains("slack.com")
            || t.contains("slack-mcp")
            || t.contains("server-slack")
    }
}

/// The Slack server found, and where it was seen.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct SlackVia {
    pub name: String,
    /// `claude mcp list` or a file name.
    pub source: String,
    /// `connected` / `needs_auth` / `failed` / `pending` / `disabled` / `blocked` /
    /// `unknown` (not checked).
    pub health: String,
}

fn health_word(h: McpHealth) -> &'static str {
    match h {
        McpHealth::Unknown => "unknown",
        McpHealth::Connected => "connected",
        McpHealth::NeedsAuth => "needs_auth",
        McpHealth::Failed => "failed",
        McpHealth::Pending => "pending",
        McpHealth::Disabled => "disabled",
        McpHealth::Blocked => "blocked",
    }
}

/// Parse `claude mcp list`: one `name: target - ✓ Connected` line per server. Anything else
/// (the "Checking…" banner, blank lines, errors) is skipped. The name ends at the first `": "`
/// (names such as `plugin:slack:slack` and `claude.ai Slack` have colons or spaces, not `": "`).
pub fn parse_mcp_list(out: &str) -> Vec<McpServer> {
    out.lines()
        .filter_map(|l| {
            let l = l.trim();
            let (name, rest) = l.split_once(": ")?;
            if name.is_empty() || name.contains('\t') || name.len() > 120 {
                return None;
            }
            let (target, status) = match rest.rsplit_once(" - ") {
                Some((t, s)) => (t.trim(), s.to_ascii_lowercase()),
                None => (rest.trim(), String::new()),
            };
            if target.is_empty() {
                return None;
            }
            let health = if status.contains("needs auth") {
                McpHealth::NeedsAuth
            } else if status.contains("blocked") {
                McpHealth::Blocked
            } else if status.contains("pending") {
                McpHealth::Pending
            } else if status.contains("disabled") {
                McpHealth::Disabled
            } else if status.contains("fail") || status.contains("error") {
                McpHealth::Failed
            } else if status.contains("connected") {
                McpHealth::Connected
            } else {
                McpHealth::Unknown
            };
            Some(McpServer {
                name: name.to_string(),
                target: target.to_string(),
                health,
            })
        })
        .collect()
}

fn from_servers(v: Option<&Value>, out: &mut Vec<McpServer>) {
    let Some(o) = v.and_then(Value::as_object) else {
        return;
    };
    for (name, def) in o {
        let s = |k: &str| def.get(k).and_then(Value::as_str).unwrap_or("");
        let mut target = if s("url").is_empty() {
            s("command").to_string()
        } else {
            s("url").to_string()
        };
        if let Some(a) = def.get("args").and_then(Value::as_array) {
            for x in a.iter().filter_map(Value::as_str) {
                target.push(' ');
                target.push_str(x);
            }
        }
        out.push(McpServer {
            name: name.clone(),
            target,
            health: McpHealth::Unknown,
        });
    }
}

/// Servers named in a Claude JSON file (`.claude.json`, `.mcp.json`, `settings*.json`):
/// top-level `mcpServers`, and `projects.<dir>.mcpServers` of every project `<dir>` inside
/// one of `roots` (where `claude mcp add` keeps a local-scope server), less that project's
/// `disabledMcpServers` / `disabledMcpjsonServers` and the top-level ones. A file that is not
/// JSON, or has no servers, gives none. Never reads an env value or header.
pub fn parse_mcp_json(text: &str, roots: &[&Path]) -> Vec<McpServer> {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return vec![];
    };
    let disabled = |v: &Value| -> Vec<String> {
        ["disabledMcpServers", "disabledMcpjsonServers"]
            .iter()
            .flat_map(|k| v.get(k).and_then(Value::as_array).into_iter().flatten())
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    };
    let mut out = vec![];
    from_servers(v.get("mcpServers"), &mut out);
    if let Some(projects) = v.get("projects").and_then(Value::as_object) {
        for (dir, p) in projects {
            if !roots.iter().any(|r| Path::new(dir).starts_with(r)) {
                continue;
            }
            let mut here = vec![];
            from_servers(p.get("mcpServers"), &mut here);
            let off = disabled(p);
            here.retain(|s| !off.contains(&s.name) && !out.iter().any(|o| o.name == s.name));
            out.extend(here);
        }
    }
    let off = disabled(&v);
    out.retain(|s| !off.contains(&s.name));
    out
}

/// The Slack server to report. `claude mcp list` wins (it has health and sees connectors
/// that have no file); files are the fallback. Among several, the most usable first
/// (connected, then waiting for a sign-in or approval, unknown, broken, disabled).
pub fn detect_slack(cli: &[McpServer], files: &[(&str, Vec<McpServer>)]) -> Option<SlackVia> {
    let mut hits: Vec<(&McpServer, &str)> = cli
        .iter()
        .filter(|s| s.is_slack())
        .map(|s| (s, "claude mcp list"))
        .collect();
    crate::sort::by_key(&mut *hits, |(s, _)| match s.health {
        McpHealth::Connected => 0,
        McpHealth::NeedsAuth | McpHealth::Pending => 1,
        McpHealth::Unknown => 2,
        McpHealth::Failed | McpHealth::Blocked => 3,
        McpHealth::Disabled => 4,
    });
    if hits.is_empty() {
        hits = files
            .iter()
            .flat_map(|(f, v)| v.iter().filter(|s| s.is_slack()).map(move |s| (s, *f)))
            .collect();
    }
    let (s, src) = hits.into_iter().next()?;
    Some(SlackVia {
        name: s.name.clone(),
        source: src.to_string(),
        health: health_word(s.health).to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "Checking MCP server health...\n\n\
        github: https://api.githubcopilot.com/mcp/ (HTTP) - ✓ Connected\n\
        claude.ai Slack: https://mcp.slack.com/mcp - ✓ Connected\n\
        plugin:linear:linear: npx -y @linear/mcp - ✗ Failed to connect\n";

    #[test]
    fn parses_list_names_and_health() {
        let v = parse_mcp_list(LIST);
        assert_eq!(v.len(), 3);
        assert_eq!(v[1].name, "claude.ai Slack");
        assert_eq!(v[1].health, McpHealth::Connected);
        assert_eq!(v[2].name, "plugin:linear:linear");
        assert_eq!(v[2].health, McpHealth::Failed);
        assert_eq!(v[0].target, "https://api.githubcopilot.com/mcp/ (HTTP)");
    }

    #[test]
    fn list_tolerates_noise() {
        assert!(parse_mcp_list("").is_empty());
        assert!(parse_mcp_list("No MCP servers configured. Use `claude mcp add`").is_empty());
        let v = parse_mcp_list("slack: npx -y @x/slack-mcp - ! Needs authentication\n");
        assert_eq!(v[0].health, McpHealth::NeedsAuth);
    }

    /// Every status line `claude mcp list` prints (2.1.x).
    #[test]
    fn parses_every_real_status() {
        let v = parse_mcp_list(
            "Checking MCP server health…\n\n\
             a: npx a - ✓ Connected\n\
             b: https://b.example/mcp (HTTP) - ! Needs authentication\n\
             c: npx c - ✘ Failed to connect\n\
             d: npx d - ⏸ Pending approval\n\
             e: npx e - ⊘ Disabled for this project\n\
             f: https://f.example/mcp (HTTP) - ✘ Blocked by enterprise managed policy\n\
             g: npx g - ? something new\n",
        );
        let h: Vec<_> = v.iter().map(|s| (s.name.as_str(), s.health)).collect();
        assert_eq!(
            h,
            [
                ("a", McpHealth::Connected),
                ("b", McpHealth::NeedsAuth),
                ("c", McpHealth::Failed),
                ("d", McpHealth::Pending),
                ("e", McpHealth::Disabled),
                ("f", McpHealth::Blocked),
                ("g", McpHealth::Unknown),
            ]
        );
        let words: Vec<_> = v
            .iter()
            .map(|s| {
                detect_slack(
                    &[McpServer {
                        name: "slack".into(),
                        ..s.clone()
                    }],
                    &[],
                )
                .unwrap()
                .health
            })
            .collect();
        assert_eq!(
            words,
            [
                "connected",
                "needs_auth",
                "failed",
                "pending",
                "disabled",
                "blocked",
                "unknown"
            ]
        );
    }

    #[test]
    fn detects_in_list_connected_first() {
        let cli = parse_mcp_list(
            "slack-old: npx slack-mcp - ✗ Failed to connect\nslack: https://mcp.slack.com/mcp - ✓ Connected\n",
        );
        let v = detect_slack(&cli, &[]).unwrap();
        assert_eq!((v.name.as_str(), v.health.as_str()), ("slack", "connected"));
        assert_eq!(v.source, "claude mcp list");
        assert!(detect_slack(&parse_mcp_list("github: https://x - ✓ Connected\n"), &[]).is_none());
    }

    #[test]
    fn parses_json_files() {
        let j = r#"{"mcpServers":{"slack":{"type":"http","url":"https://mcp.slack.com/mcp","headers":{"Authorization":"Bearer SECRET"}},
            "other":{"command":"npx","args":["-y","@x/y"]}},
            "projects":{"/w":{"mcpServers":{"team":{"command":"npx","args":["slack-mcp-server"]}}},"/z":{"mcpServers":{"zz":{"command":"x"}}}}}"#;
        let v = parse_mcp_json(j, &[Path::new("/w")]);
        let mut names: Vec<_> = v.iter().map(|s| s.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["other", "slack", "team"]);
        assert!(v.iter().all(|s| !s.target.contains("SECRET")));
        let f = detect_slack(&[], &[("~/.claude.json", v)]).unwrap();
        assert_eq!(f.source, "~/.claude.json");
        assert!(parse_mcp_json("not json", &[Path::new("/w")]).is_empty());
        assert!(parse_mcp_json("{}", &[Path::new("/w")]).is_empty());
        let off = r#"{"mcpServers":{"slack":{"url":"https://mcp.slack.com/mcp"}},"disabledMcpServers":["slack"]}"#;
        assert!(parse_mcp_json(off, &[Path::new("/")]).is_empty());
    }

    /// `claude mcp add` (local scope) keeps a server under `projects["<abs dir>"]`, next to
    /// that project's `disabledMcpServers`: every project inside the profile's work folders
    /// counts, not only Neil's own working directory.
    #[test]
    fn local_scope_servers_of_every_project_in_the_work_folders() {
        let j = r#"{"projects":{
            "/h/src/api":{"mcpServers":{"slack":{"url":"https://mcp.slack.com/mcp"}}},
            "/h/src/web":{"mcpServers":{"slack-web":{"command":"npx","args":["slack-mcp-server"]},
                                         "gh":{"command":"gh-mcp"}},
                          "disabledMcpServers":["slack-web"]},
            "/h/srcx":{"mcpServers":{"slack-x":{"url":"https://mcp.slack.com/mcp"}}},
            "/other":{"mcpServers":{"slack-other":{"url":"https://mcp.slack.com/mcp"}}}}}"#;
        let v = parse_mcp_json(j, &[Path::new("/h/src"), Path::new("/w")]);
        let mut names: Vec<_> = v.iter().map(|s| s.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["gh", "slack"]);
        assert!(parse_mcp_json(j, &[]).is_empty());
    }
}
