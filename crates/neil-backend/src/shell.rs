//! Command lines for the local side of the cloud hand-off (docs/design/roadmap-next.md 4.2):
//! the user's own shell (step 4, the terminal a person types into) and `claude remote-control`
//! (step 6, route R1, decision D3). Pure: the PTY host runs them.
//!
//! Neil puts no token in either environment: only the allowlist of its own environment and the
//! profile's variables pass ([`neil_core::config::process_env`]). The CLI uses its own login.

use crate::CommandLine;
use std::path::Path;

/// The shell for the local terminal: `$SHELL` when it is an absolute path to a known shell,
/// else `/bin/sh` (`cmd.exe` on Windows). Started as a login shell where the shell knows `-l`.
pub fn shell_command(
    shell: Option<&str>,
    inherited: impl IntoIterator<Item = (String, String)>,
) -> CommandLine {
    let (program, args) = shell_program(shell);
    CommandLine {
        program,
        args,
        env: neil_core::config::process_env(inherited, &[], &[]),
    }
}

/// The PTY command for [`shell_command`]'s line: only its environment (nothing inherited
/// beyond it), started in `cwd`.
/// `argv` as a command (no shell) with `env` added to this process's environment.
pub fn argv_builder(
    argv: &[String],
    env: &[(String, String)],
) -> Option<portable_pty::CommandBuilder> {
    let (prog, args) = argv.split_first()?;
    let mut cmd = portable_pty::CommandBuilder::new(prog);
    cmd.args(args);
    for (k, v) in env {
        cmd.env(k, v);
    }
    Some(cmd)
}

pub fn shell_builder(cl: &CommandLine, cwd: &Path) -> portable_pty::CommandBuilder {
    let mut cmd = portable_pty::CommandBuilder::new(&cl.program);
    cmd.args(&cl.args);
    cmd.env_clear();
    for (k, v) in &cl.env {
        cmd.env(k, v);
    }
    cmd.cwd(cwd);
    cmd
}

const SHELLS: &[&str] = &[
    "sh", "bash", "zsh", "fish", "dash", "ksh", "mksh", "tcsh", "nu",
];

pub(crate) fn shell_program(shell: Option<&str>) -> (String, Vec<String>) {
    if cfg!(windows) {
        return ("cmd.exe".into(), vec![]);
    }
    let ok = shell.filter(|s| {
        let p = Path::new(s);
        p.is_absolute()
            && !s.contains("..")
            && p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| SHELLS.contains(&n))
    });
    match ok {
        Some(s) => {
            let name = Path::new(s).file_name().and_then(|n| n.to_str());
            // `nu` and `tcsh` take `-l` differently: start them plain
            let args = if matches!(name, Some("nu" | "tcsh")) {
                vec![]
            } else {
                vec!["-l".into()]
            };
            (s.to_string(), args)
        }
        None => ("/bin/sh".into(), vec!["-l".into()]),
    }
}

/// Name shown for a folder Neil serves: `neil-` and the first 12 safe characters of the cloud
/// session id after its `session_` prefix.
pub fn remote_control_name(cloud_session_id: &str) -> String {
    let tail = cloud_session_id
        .strip_prefix("session_")
        .unwrap_or(cloud_session_id);
    let short: String = tail
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(12)
        .collect();
    format!("neil-{short}")
}

/// `claude remote-control --name <name>`: serves the current directory (the checkout, set by the
/// caller after `SafeDir` / `local_roots` checks) to the user's cloud sessions. No permission
/// mode is passed: the CLI asks, and Neil shows each prompt in its decision card.
pub fn remote_control_command(
    program: &str,
    profile_env: &[(String, String)],
    cloud_session_id: &str,
    inherited: impl IntoIterator<Item = (String, String)>,
) -> CommandLine {
    CommandLine {
        program: program.to_string(),
        args: vec![
            "remote-control".into(),
            "--name".into(),
            remote_control_name(cloud_session_id),
        ],
        env: neil_core::config::process_env(inherited, profile_env, &[]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Vec<(String, String)> {
        vec![
            ("PATH".into(), "/usr/bin".into()),
            ("HOME".into(), "/home/u".into()),
            ("ANTHROPIC_API_KEY".into(), "SECRET".into()),
            ("CLAUDE_CODE_OAUTH_TOKEN".into(), "SECRET".into()),
            ("GH_TOKEN".into(), "SECRET".into()),
        ]
    }

    #[cfg(unix)]
    #[test]
    fn shell_is_checked() {
        assert_eq!(
            shell_program(Some("/usr/bin/zsh")),
            ("/usr/bin/zsh".into(), vec!["-l".into()])
        );
        for bad in [
            None,
            Some("zsh"),
            Some("/tmp/evil"),
            Some("/usr/bin/../../tmp/zsh"),
            Some("/usr/bin/python3"),
        ] {
            assert_eq!(shell_program(bad).0, "/bin/sh", "{bad:?}");
        }
        let c = shell_command(Some("/bin/bash"), env());
        assert!(!format!("{c:?}").contains("SECRET"));
        assert!(c.env.iter().any(|(k, _)| k == "PATH"));
    }

    #[test]
    fn remote_control_line() {
        let c = remote_control_command(
            "/opt/claude",
            &[("CLAUDE_CONFIG_DIR".into(), "/p/work".into())],
            "session_01AbC-dEf/ghi..JKLmnoPQR",
            env(),
        );
        assert_eq!(c.args, ["remote-control", "--name", "neil-01AbCdEfghiJ"]);
        assert!(!format!("{c:?}").contains("SECRET"));
        assert!(
            c.env
                .contains(&("CLAUDE_CONFIG_DIR".into(), "/p/work".into()))
        );
        assert!(!c.args.iter().any(|a| a.contains("permission")));
    }
}
