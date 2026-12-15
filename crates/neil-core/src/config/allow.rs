//! Suggested allow rules (improve PLAN 12.1): the smallest form only.
//!
//! * One rule = one exact Bash command in one working directory. No wildcard, no prefix,
//!   no command class: one approval never becomes a class.
//! * Read-only programs only ([`READ_ONLY`]); the hard deny-list ([`DENY`]) wins over it.
//! * Stored in Neil's own config (`[[allow_rules.rule]]`), never in a repository, never in
//!   `~/.claude`. A project `neil.toml` cannot set them; a later config layer can only
//!   remove rules an earlier one set ([`merge`]). Applied only to new local sessions,
//!   through the per-session settings file of the hook layer.
//! * Nothing is applied that the person did not put in their config: Neil only suggests.
use super::schema::{AllowRule, AllowRulesCfg};

/// Programs that are never allowed, whatever else a rule says (network, removal,
/// interpreters, shells, privilege, remote writes). Checked before [`READ_ONLY`].
pub const DENY: &[&str] = &[
    "rm", "rmdir", "mv", "cp", "dd", "chmod", "chown", "ln", "curl", "wget", "ssh", "scp", "rsync",
    "nc", "ncat", "telnet", "ftp", "gh", "sudo", "su", "doas", "sh", "bash", "zsh", "fish", "dash",
    "eval", "exec", "env", "xargs", "python", "python3", "node", "deno", "bun", "perl", "ruby",
    "php", "lua", "npx", "npm", "pnpm", "yarn", "pip", "cargo", "make", "kill",
];

/// Programs a rule may name (all read-only with any argument a rule can carry).
pub const READ_ONLY: &[&str] = &[
    "ls", "pwd", "cat", "head", "tail", "wc", "grep", "rg", "stat", "du", "tree", "diff", "git",
];

/// `git` subcommands a rule may name.
pub const GIT_READ_ONLY: &[&str] = &["status", "diff", "log", "show"];

/// Arguments that make a read-only program write or run something.
const DENY_ARGS: &[&str] = &["--output", "-o", "--pre", "--ext-diff", "--textconv"];

/// Longest command a rule may hold.
pub const MAX_COMMAND: usize = 200;

/// Why a command can never be a rule; `None` = it can. Pure.
pub fn refuse(command: &str) -> Option<&'static str> {
    if command.is_empty() || command.len() > MAX_COMMAND {
        return Some("empty or too long");
    }
    if command.trim() != command || command.contains("  ") {
        return Some("not in canonical form");
    }
    // Printable ASCII without shell syntax: no pipes, lists, substitution, redirection,
    // globs, quoting, escapes, variables or history.
    let ok = |c: char| c.is_ascii_alphanumeric() || " -_./:,=@+".contains(c);
    if !command.chars().all(ok) {
        return Some("shell syntax or a character outside the allowed set");
    }
    let words: Vec<&str> = command.split(' ').collect();
    let prog = words[0];
    if DENY.contains(&prog) {
        return Some("program on the deny-list");
    }
    if !READ_ONLY.contains(&prog) {
        return Some("not a read-only program");
    }
    if prog == "git" && !words.get(1).is_some_and(|s| GIT_READ_ONLY.contains(s)) {
        return Some("not a read-only git subcommand");
    }
    for w in &words[1..] {
        if DENY_ARGS
            .iter()
            .any(|d| *w == *d || w.starts_with(&format!("{d}=")))
        {
            return Some("argument that writes or runs a program");
        }
        // Paths outside the working directory.
        if w.starts_with('/') || w.contains("..") || w.contains("=/") {
            return Some("path outside the working directory");
        }
    }
    None
}

/// Why `r` is not a valid rule; `None` = valid. Pure.
pub fn refuse_rule(r: &AllowRule) -> Option<&'static str> {
    if !std::path::Path::new(&r.cwd).is_absolute() || r.cwd.contains("..") {
        return Some("cwd must be an absolute path");
    }
    refuse(&r.command)
}

/// The claude permission rule of `r` (`Bash(<command>)`, exact match).
pub fn claude_rule(r: &AllowRule) -> String {
    format!("Bash({})", r.command)
}

/// The claude permission rules for a new local session in `cwd`: valid rules of that exact
/// directory only. Pure.
pub fn rules_for(cfg: &AllowRulesCfg, cwd: &str) -> Vec<String> {
    cfg.rule
        .iter()
        .filter(|r| r.cwd == cwd && refuse_rule(r).is_none())
        .map(claude_rule)
        .collect()
}

/// Merge of two config layers: `suggest` turns off in any layer; rules come from the first
/// layer that sets any, and a later layer can only remove some of them (never add).
pub fn merge(base: AllowRulesCfg, over: AllowRulesCfg) -> AllowRulesCfg {
    AllowRulesCfg {
        suggest: base.suggest && over.suggest,
        rule: if base.rule.is_empty() {
            over.rule
        } else if over.rule.is_empty() {
            base.rule
        } else {
            base.rule
                .into_iter()
                .filter(|r| over.rule.contains(r))
                .collect()
        },
    }
}

/// `text` (a user config) with rule `r` added (`[[allow_rules.rule]]`), comments and
/// layout kept. Refused when `r` is not valid. Adding a rule that is there is a no-op. Pure.
pub fn add_rule(text: &str, r: &AllowRule) -> Result<String, String> {
    if let Some(why) = refuse_rule(r) {
        return Err(why.into());
    }
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    let tbl = doc
        .entry("allow_rules")
        .or_insert(toml_edit::table())
        .as_table_mut()
        .ok_or("allow_rules is not a table")?;
    let arr = tbl
        .entry("rule")
        .or_insert(toml_edit::Item::ArrayOfTables(Default::default()))
        .as_array_of_tables_mut()
        .ok_or("allow_rules.rule is not an array of tables")?;
    if !arr.iter().any(|t| same(t, r)) {
        let mut t = toml_edit::Table::new();
        t["cwd"] = toml_edit::value(r.cwd.as_str());
        t["command"] = toml_edit::value(r.command.as_str());
        arr.push(t);
    }
    Ok(doc.to_string())
}

/// `text` without rule `r` (revoke). Removing a rule that is not there is a no-op. Pure.
pub fn remove_rule(text: &str, r: &AllowRule) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    if let Some(arr) = doc
        .get_mut("allow_rules")
        .and_then(|t| t.get_mut("rule"))
        .and_then(|a| a.as_array_of_tables_mut())
    {
        arr.retain(|t| !same(t, r));
    }
    Ok(doc.to_string())
}

fn same(t: &toml_edit::Table, r: &AllowRule) -> bool {
    t.get("cwd").and_then(|v| v.as_str()) == Some(r.cwd.as_str())
        && t.get("command").and_then(|v| v.as_str()) == Some(r.command.as_str())
}

/// Applies [`add_rule`] (`accept = true`) or [`remove_rule`] to the config file at `path`
/// (created when missing; written to a temporary file, then renamed). Blocking file IO:
/// call it on the blocking pool, never on the UI thread.
pub fn edit_file(path: &std::path::Path, r: &AllowRule, accept: bool) -> Result<(), String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let out = if accept {
        add_rule(&text, r)?
    } else {
        remove_rule(&text, r)?
    };
    if out == text {
        return Ok(());
    }
    let tmp = path.with_extension("toml.allow-tmp");
    std::fs::write(&tmp, out).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}
