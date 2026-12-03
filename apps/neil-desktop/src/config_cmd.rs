//! `neil config set|unset|add|rm|rename`: edits of your user config file through the
//! checked writer (`neil_core::onboard::write::write_user`). Each one validates the result,
//! prints the change as a diff and writes only the user file (docs/CONFIG.md).
use crate::cli::ConfigCmd;
use neil_core::config::{Config, ValidateCtx, user_config_path, validate};
use neil_core::onboard::write::{Edits, Op, Section, WriteError, content_hash, write_user};
use std::process::ExitCode;

fn check(c: &Config) -> Result<(), Vec<neil_core::ConfigError>> {
    validate(
        c,
        &ValidateCtx {
            ceiling: &crate::wire::GUARD_CEILING,
            compile_expr: &neil_rules::compile_check,
        },
    )
}

/// A command-line value: TOML when it parses as one (`20`, `true`, `["a"]`, `"x"`), else
/// the text itself.
fn value(s: &str) -> toml::Value {
    toml::from_str::<toml::Table>(&format!("v = {s}"))
        .ok()
        .and_then(|mut t| t.remove("v"))
        .unwrap_or_else(|| toml::Value::String(s.to_string()))
}

fn section(s: &str) -> Result<Section, String> {
    Section::parse(s).ok_or_else(|| {
        format!(
            "unknown section {s:?} (one of {})",
            Section::ALL.map(Section::key).join(", ")
        )
    })
}

fn fields(kv: &[String]) -> Result<Vec<(String, toml::Value)>, String> {
    kv.iter()
        .map(|a| {
            a.split_once('=')
                .filter(|(k, _)| !k.trim().is_empty())
                .map(|(k, v)| (k.trim().to_string(), value(v)))
                .ok_or_else(|| format!("{a:?}: expected key=value"))
        })
        .collect()
}

/// Lines that differ, as `-old` / `+new` between the unchanged head and tail.
fn diff(old: &str, new: &str) -> String {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let mut out = String::new();
    for l in &a[head..a.len() - tail] {
        out.push_str(&format!("-{l}\n"));
    }
    for l in &b[head..b.len() - tail] {
        out.push_str(&format!("+{l}\n"));
    }
    out
}

fn edits(cmd: ConfigCmd) -> Result<Edits, String> {
    let mut e = Edits::default();
    match cmd {
        ConfigCmd::Set { key, value: v } => e.sets.push((key, value(&v))),
        ConfigCmd::Unset { key } => e.remove.push(key),
        ConfigCmd::Add {
            section: s,
            id,
            fields: kv,
        } => {
            let sec = section(&s)?;
            let mut f = fields(&kv)?;
            let id_key = sec.id_key();
            // `--id` or the section's own id field (`slug = …` for repos)
            let from_fields = id_key.and_then(|k| {
                let i = f.iter().position(|(n, _)| n == k)?;
                Some(f.remove(i).1)
            });
            let id = match (id, from_fields) {
                (Some(i), _) => i,
                (None, Some(toml::Value::String(i))) => i,
                _ => return Err(format!("{}: name the new entry with --id", sec.key())),
            };
            e.ops.push(Op::Add {
                section: sec,
                id,
                fields: f,
            });
        }
        ConfigCmd::Rm {
            section: s,
            id,
            reassign_to,
        } => e.ops.push(Op::Remove {
            section: section(&s)?,
            id,
            reassign_to,
        }),
        ConfigCmd::Rename {
            section: s,
            old,
            new,
        } => e.ops.push(Op::Rename {
            section: section(&s)?,
            from: old,
            to: new,
        }),
        _ => return Err("not an edit command".into()),
    }
    Ok(e)
}

/// Run one edit command. Exit 0 written, 1 refused (nothing written).
pub fn run(cmd: ConfigCmd) -> ExitCode {
    let env = |k: &str| std::env::var_os(k);
    let fail = |m: &dyn std::fmt::Display| {
        eprintln!("neil config: {m}");
        ExitCode::from(1)
    };
    let e = match edits(cmd) {
        Ok(e) => e,
        Err(m) => return fail(&m),
    };
    let Some(path) = user_config_path(&env) else {
        return fail(&"no user config path (HOME is not set)");
    };
    let old = match std::fs::read(&path) {
        Ok(b) => Some(b),
        Err(x) if x.kind() == std::io::ErrorKind::NotFound => None,
        Err(x) => return fail(&x),
    };
    let base = content_hash(old.as_deref());
    match write_user(&env, &e, &base, &check) {
        Ok(_undo) => {
            let new = std::fs::read_to_string(&path).unwrap_or_default();
            let old = old.map(|b| String::from_utf8_lossy(&b).into_owned());
            println!("{}", path.display());
            print!("{}", diff(old.as_deref().unwrap_or(""), &new));
            ExitCode::SUCCESS
        }
        Err(WriteError::Invalid(es)) => {
            es.iter().for_each(|x| eprintln!("{x}"));
            fail(&"the result is not a valid config; nothing written")
        }
        Err(x) => fail(&x),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_toml_or_text() {
        assert_eq!(value("20"), toml::Value::Integer(20));
        assert_eq!(value("true"), toml::Value::Boolean(true));
        assert_eq!(value("staging"), toml::Value::String("staging".into()));
        assert_eq!(value("\"a b\""), toml::Value::String("a b".into()));
        assert!(value("[\"a\"]").is_array());
    }

    #[test]
    fn diff_shows_only_changed_lines() {
        assert_eq!(diff("a\nb\nc\n", "a\nx\nc\n"), "-b\n+x\n");
        assert_eq!(diff("", "a\n"), "+a\n");
    }
}
