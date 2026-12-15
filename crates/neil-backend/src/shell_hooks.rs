//! Manual session shells with command-history hooks (docs/design/session-terminals-eval.md,
//! "How to get command text" / "How to install the hooks"; decisions D1, D4).
//!
//! The hooks report each command line the user runs with OSC 633 marks, ended by BEL:
//!
//! * `ESC ] 633 ; P ; Cwd=<cwd> ; <nonce>` then `ESC ] 633 ; E ; <cmd> ; <nonce>` right
//!   before the command runs;
//! * `ESC ] 633 ; D ; <exit> ; <nonce>` when it finishes (only after an `E`).
//!
//! `<cwd>` and `<cmd>` are escaped: `\` → `\\`, `;` → `\x3b`, every byte below `0x20` and
//! `0x7f` → `\xHH`. The nonce reaches the shell in `NEIL_SHELL_NONCE`; the hook copies it
//! into a shell variable and unsets it, so commands do not inherit it (a same-user program
//! can still read the shell's start environment; docs/SHELLS.md). Mark lines are never
//! traced (`set -x`).
//! A line that starts with a space is not reported, and nothing is when the shell keeps no
//! history (bash `set +o history`, zsh with no history, fish private mode).
//!
//! The hook files live only in `<data_dir>/shell/` (directory 0700, files 0600): no user rc
//! file and no repository file is ever written. bash and zsh start the way a login shell
//! does and then load the hooks; fish loads them with `-C`. Other shells get a plain line
//! and no history.

use crate::CommandLine;
use crate::shell::shell_program;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// A manual shell's command line, and whether it loads the history hooks.
#[derive(Debug, Clone)]
pub struct ManualShell {
    pub line: CommandLine,
    /// The hooks are loaded: the shell reports its commands.
    pub history: bool,
}

/// The command line for a manual shell of `session_id` (`$SHELL` as in
/// [`crate::shell_command`]). With `history` (and a supported shell, a data dir and a
/// nonce), the hook files are (re)written under `<data_dir>/shell/` and the line loads them.
///
/// Environment: the allowlist of `inherited` ([`neil_core::config::process_env`]),
/// `NEIL_SESSION_ID`, the nonce (only with the hooks) and, for zsh, `ZDOTDIR` /
/// `NEIL_USER_ZDOTDIR`. Nothing else: no profile `local_env`, no tool secret (D4).
///
/// Blocking file IO: call it on a blocking thread. An error when a hook file cannot be
/// written or the nonce is not plain ASCII alphanumerics; the caller may fall back to
/// `history = false`.
pub fn manual_shell(
    shell: Option<&str>,
    inherited: impl IntoIterator<Item = (String, String)>,
    data_dir: Option<&Path>,
    session_id: &str,
    nonce: &str,
    history: bool,
) -> io::Result<ManualShell> {
    let inherited: Vec<(String, String)> = inherited.into_iter().collect();
    let (program, plain_args) = shell_program(shell);
    let kind = Kind::of(&program);
    let mut extra = vec![("NEIL_SESSION_ID".to_string(), session_id.to_string())];
    let hooked = match (history, kind, data_dir) {
        (true, Some(kind), Some(dir)) if !nonce.is_empty() => Some((kind, dir)),
        _ => None,
    };
    let Some((kind, data_dir)) = hooked else {
        return Ok(ManualShell {
            line: CommandLine {
                program,
                args: plain_args,
                env: neil_core::config::process_env(inherited, &[], &extra),
            },
            history: false,
        });
    };
    if nonce.len() > 128 || !nonce.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "shell nonce must be ASCII letters and digits",
        ));
    }
    let dir = std::path::absolute(data_dir)?.join("shell");
    let args = match kind {
        Kind::Bash => {
            let init = install_bash(&dir)?;
            vec!["--rcfile".into(), utf8(&init)?, "-i".into()]
        }
        Kind::Zsh => {
            let zdot = install_zsh(&dir)?;
            let user = inherited
                .iter()
                .find(|(k, _)| k == "ZDOTDIR")
                .map(|(_, v)| v.clone())
                .unwrap_or_default();
            extra.push(("ZDOTDIR".into(), utf8(&zdot)?));
            extra.push(("NEIL_USER_ZDOTDIR".into(), user));
            vec!["-l".into()]
        }
        Kind::Fish => {
            let file = install_fish(&dir)?;
            vec![
                "-l".into(),
                "-C".into(),
                format!("source {}", fish_quote(&utf8(&file)?)),
            ]
        }
    };
    extra.push(("NEIL_SHELL_NONCE".into(), nonce.to_string()));
    Ok(ManualShell {
        line: CommandLine {
            program,
            args,
            env: neil_core::config::process_env(inherited, &[], &extra),
        },
        history: true,
    })
}

/// A fresh per-terminal nonce: 32 hex digits from the OS random source. Empty if that
/// source fails ([`manual_shell`] then starts the shell without history).
pub fn new_nonce() -> String {
    let mut b = [0u8; 16];
    match getrandom::fill(&mut b) {
        Ok(()) => b.iter().map(|x| format!("{x:02x}")).collect(),
        Err(e) => {
            tracing::warn!("no OS random source for the shell nonce: {e}");
            String::new()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Bash,
    Zsh,
    Fish,
}

impl Kind {
    fn of(program: &str) -> Option<Self> {
        match Path::new(program).file_name()?.to_str()? {
            "bash" => Some(Self::Bash),
            "zsh" => Some(Self::Zsh),
            "fish" => Some(Self::Fish),
            _ => None,
        }
    }
}

fn utf8(p: &Path) -> io::Result<String> {
    p.to_str().map(str::to_string).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "data directory is not valid UTF-8",
        )
    })
}

/// A fish single-quoted string.
fn fish_quote(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

pub(crate) const BASH_INIT: &str = r#"# Neil session terminal: login-shell start, then command-history hooks.
# Generated by Neil; rewritten on every start. Edit your own ~/.bash_profile instead.
__neil_nonce=${NEIL_SHELL_NONCE-}
unset NEIL_SHELL_NONCE
# The same files as `bash -l`.
if [ -r /etc/profile ]; then . /etc/profile; fi
if [ -r "$HOME/.bash_profile" ]; then . "$HOME/.bash_profile"
elif [ -r "$HOME/.bash_login" ]; then . "$HOME/.bash_login"
elif [ -r "$HOME/.profile" ]; then . "$HOME/.profile"
fi
if [[ -n $__neil_nonce && -z ${__neil_loaded-} ]]; then
__neil_loaded=1
# No user alias may change the functions below while they are defined.
__neil_ea=0
shopt -q expand_aliases && __neil_ea=1
shopt -u expand_aliases
__neil_re='^[[:space:]]*[0-9]+[* ] (.*)$'
# Escapes $1 into __neil_r: \ -> \\, ; -> \x3b, control bytes -> \xHH.
__neil_esc() {
  local s=$1 bs='\' semi=';' h c
  s=${s//"$bs"/"$bs$bs"}
  s=${s//"$semi"/"${bs}x3b"}
  if [[ $s == *[[:cntrl:]]* ]]; then
    for h in 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f 10 11 12 13 14 15 16 17 18 19 1a 1b 1c 1d 1e 1f 7f; do
      builtin printf -v c "\\x$h"
      s=${s//"$c"/"${bs}x$h"}
    done
  fi
  __neil_r=$s
}
# First in PROMPT_COMMAND: reports the exit of the command the hooks saw start.
__neil_precmd() {
  local ret=$?
  __neil_armed=
  if [[ -n ${__neil_ran-} ]]; then
    __neil_ran=
    { builtin printf '\033]633;D;%s;%s\007' "$ret" "$__neil_nonce"; } 2>/dev/null
  fi
  if [[ -z ${__neil_seen+x} ]]; then
    __neil_seen=$(HISTTIMEFORMAT= builtin history 1 2>/dev/null)
  fi
  return $ret
}
# Last in PROMPT_COMMAND: the next DEBUG trap is a command the user typed.
__neil_arm() {
  local ret=$?
  __neil_armed=1
  return $ret
}
# DEBUG trap: once per typed line, from the history entry bash just added. A line bash did
# not add (leading space with ignorespace, history off, an ignored duplicate, an empty
# Enter) leaves `history 1` as it was: nothing is sent.
__neil_debug() {
  [[ -n ${__neil_armed-} ]] || return 0
  [[ $BASH_COMMAND == __neil_precmd* ]] && return 0
  [[ -o history ]] || return 0
  local line cwd
  line=$(HISTTIMEFORMAT= builtin history 1 2>/dev/null)
  [[ $line == "${__neil_seen-}" ]] && return 0
  __neil_seen=$line
  __neil_armed=
  [[ $line =~ $__neil_re ]] || return 0
  line=${BASH_REMATCH[1]}
  [[ -z $line || $line == [[:space:]]* ]] && return 0
  __neil_esc "$PWD"
  cwd=$__neil_r
  __neil_esc "$line"
  # In braces with stderr closed: `set -x` would print the nonce.
  { builtin printf '\033]633;P;Cwd=%s;%s\007\033]633;E;%s;%s\007' "$cwd" "$__neil_nonce" "$__neil_r" "$__neil_nonce"; } 2>/dev/null
  __neil_ran=1
  return 0
}
__neil_status() { return "$1"; }
__neil_install() {
  local p
  p=$(builtin trap -p DEBUG)
  if [[ -n $p ]]; then
    # `trap -- '<code>' DEBUG`: keep the user's trap, run it after ours with $? intact.
    eval "set -- $p"
    builtin trap -- "__neil_s=\$?; __neil_debug; __neil_status \"\$__neil_s\""$'\n'"$3" DEBUG
  else
    builtin trap -- '__neil_debug' DEBUG
  fi
  if [[ $(declare -p PROMPT_COMMAND 2>/dev/null) == "declare -a"* ]]; then
    PROMPT_COMMAND[0]="__neil_precmd"$'\n'"${PROMPT_COMMAND[0]-}"
    PROMPT_COMMAND+=(__neil_arm)
  else
    PROMPT_COMMAND="__neil_precmd"$'\n'"${PROMPT_COMMAND-}"$'\n'"__neil_arm"
  fi
}
__neil_install 2>/dev/null
[[ $__neil_ea == 1 ]] && shopt -s expand_aliases
fi
"#;

/// `.zshenv`: copies the nonce, then sources the user's `.zshenv` with the user's
/// `ZDOTDIR`; zsh then reads the next file from Neil's directory again.
pub(crate) const ZSHENV: &str = r#"# Neil session terminal (zsh). Generated by Neil; edit your own files instead.
__neil_nonce=${NEIL_SHELL_NONCE-}
__neil_zdotdir=$ZDOTDIR
__neil_user_zdotdir=${NEIL_USER_ZDOTDIR-}
unset NEIL_SHELL_NONCE NEIL_USER_ZDOTDIR
__neil_source() {
  if [[ -n $__neil_user_zdotdir ]]; then ZDOTDIR=$__neil_user_zdotdir; else unset ZDOTDIR; fi
  if [[ -r ${ZDOTDIR:-$HOME}/$1 ]]; then builtin source "${ZDOTDIR:-$HOME}/$1"; fi
  __neil_user_zdotdir=${ZDOTDIR-}
  ZDOTDIR=$__neil_zdotdir
}
__neil_source .zshenv
"#;

pub(crate) const ZPROFILE: &str = r#"# Neil session terminal (zsh). Generated by Neil; edit your own files instead.
__neil_source .zprofile
"#;

pub(crate) const ZSHRC: &str = r#"# Neil session terminal (zsh). Generated by Neil; edit your own files instead.
__neil_source .zshrc
# A global zshrc may put the history in ${ZDOTDIR:-$HOME} while ZDOTDIR is Neil's.
if [[ ${HISTFILE-} == $__neil_zdotdir/* ]]; then
  HISTFILE=${__neil_user_zdotdir:-$HOME}/${HISTFILE:t}
fi
if [[ -n $__neil_nonce && -z ${__neil_loaded-} ]]; then
  __neil_loaded=1
  __neil_esc() {
    emulate -L zsh
    setopt noxtrace
    local s=$1 bs='\' h c
    s=${s//$bs/$bs$bs}
    s=${s//;/${bs}x3b}
    if [[ $s == *[[:cntrl:]]* ]]; then
      for h in 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f 10 11 12 13 14 15 16 17 18 19 1a 1b 1c 1d 1e 1f 7f; do
        builtin printf -v c "\\x$h"
        s=${s//$c/${bs}x$h}
      done
    fi
    REPLY=$s
  }
  # $1 is the line as typed, empty when zsh keeps no history.
  __neil_preexec() {
    # `emulate` keeps xtrace on, and a trace would print the nonce.
    emulate -L zsh
    setopt noxtrace
    [[ -n $1 && $1 != [[:space:]]* ]] || return 0
    # Lines the user keeps out of the history file stay out of Neil's too.
    [[ -n ${HISTORY_IGNORE-} && $1 == ${~HISTORY_IGNORE} ]] && return 0
    local cwd REPLY
    __neil_esc "$PWD"; cwd=$REPLY
    __neil_esc "$1"
    builtin printf '\033]633;P;Cwd=%s;%s\007\033]633;E;%s;%s\007' "$cwd" "$__neil_nonce" "$REPLY" "$__neil_nonce"
    __neil_ran=1
  }
  __neil_precmd() {
    local ret=$?
    setopt localoptions noxtrace
    if [[ -n ${__neil_ran-} ]]; then
      __neil_ran=
      builtin printf '\033]633;D;%s;%s\007' "$ret" "$__neil_nonce"
    fi
    return $ret
  }
  preexec_functions=(${preexec_functions[@]} __neil_preexec)
  precmd_functions=(__neil_precmd ${precmd_functions[@]})
fi
"#;

/// `.zlogin`: the last file of a login shell; leaves the user's `ZDOTDIR` in place.
pub(crate) const ZLOGIN: &str = r#"# Neil session terminal (zsh). Generated by Neil; edit your own files instead.
__neil_source .zlogin
if [[ -n $__neil_user_zdotdir ]]; then ZDOTDIR=$__neil_user_zdotdir; else unset ZDOTDIR; fi
unfunction __neil_source 2>/dev/null
"#;

/// fish: sourced with `-C` after the user's config.
pub(crate) fn fish_script() -> String {
    let mut ctl = String::new();
    for b in (0x01u8..0x20).chain([0x7f]) {
        ctl.push_str(&format!(
            "        set s (string replace -a -- \\x{b:02x} '\\\\x{b:02x}' \"$s\" | string collect)\n"
        ));
    }
    format!(
        r#"# Neil session terminal (fish). Generated by Neil; edit your own config instead.
if set -q NEIL_SHELL_NONCE; and not set -q __neil_loaded
    set -g __neil_nonce $NEIL_SHELL_NONCE
    set -e NEIL_SHELL_NONCE
    set -g __neil_loaded 1
    function __neil_esc
        set -l s (string replace -a -- '\\' '\\\\' "$argv[1]" | string collect)
        set s (string replace -a -- ';' '\\x3b' "$s" | string collect)
        if string match -qr '[\x01-\x1f\x7f]' -- "$s"
{ctl}        end
        printf '%s' "$s"
    end
    function __neil_preexec --on-event fish_preexec
        set -q fish_private_mode; and return
        if set -q fish_history; and test -z "$fish_history"
            return
        end
        set -l line (string collect -- $argv)
        if test -z "$line"; or string match -q -- ' *' $line
            return
        end
        # The user's own filter for lines kept out of the history.
        if functions -q fish_should_add_to_history; and not fish_should_add_to_history $line
            return
        end
        set -l cwd (__neil_esc $PWD)
        set -l cmd (__neil_esc $line)
        printf '\033]633;P;Cwd=%s;%s\007\033]633;E;%s;%s\007' $cwd $__neil_nonce $cmd $__neil_nonce
        set -g __neil_ran 1
    end
    function __neil_postexec --on-event fish_postexec
        set -l st $status
        if set -q __neil_ran
            set -e __neil_ran
            printf '\033]633;D;%s;%s\007' $st $__neil_nonce
        end
    end
end
"#
    )
}

fn install_bash(dir: &Path) -> io::Result<PathBuf> {
    ensure_dir(dir)?;
    let p = dir.join("bash-init");
    write_if_changed(&p, BASH_INIT)?;
    Ok(p)
}

fn install_zsh(dir: &Path) -> io::Result<PathBuf> {
    ensure_dir(dir)?;
    let z = dir.join("zsh");
    ensure_dir(&z)?;
    for (name, body) in [
        (".zshenv", ZSHENV),
        (".zprofile", ZPROFILE),
        (".zshrc", ZSHRC),
        (".zlogin", ZLOGIN),
    ] {
        write_if_changed(&z.join(name), body)?;
    }
    Ok(z)
}

fn install_fish(dir: &Path) -> io::Result<PathBuf> {
    ensure_dir(dir)?;
    let p = dir.join("neil.fish");
    write_if_changed(&p, &fish_script())?;
    Ok(p)
}

/// Creates `dir` (0700; its parent too if missing). A `dir` that is a symlink or not a
/// directory is refused: the files must stay inside the data dir.
fn ensure_dir(dir: &Path) -> io::Result<()> {
    if let Some(parent) = dir.parent()
        && !parent.exists()
    {
        dir_builder(true).create(parent)?;
    }
    match dir_builder(false).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let m = std::fs::symlink_metadata(dir)?;
    if !m.file_type().is_dir() {
        return Err(io::Error::other(format!(
            "{} is not a directory",
            dir.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if m.permissions().mode() & 0o777 != 0o700 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

fn dir_builder(recursive: bool) -> std::fs::DirBuilder {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(recursive);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b
}

/// Writes `body` to `path` (0600) through a unique temp file and a rename, so a shell
/// started by another Neil instance never reads half a file. Left alone when it already
/// holds `body`.
fn write_if_changed(path: &Path, body: &str) -> io::Result<()> {
    if let Ok(m) = std::fs::symlink_metadata(path)
        && m.file_type().is_file()
        && std::fs::read(path).is_ok_and(|old| old == body.as_bytes())
    {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if m.permissions().mode() & 0o777 != 0o600 {
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
            }
        }
        return Ok(());
    }
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("hook");
    let tmp = path.with_file_name(format!(
        ".{name}.{}.{}.{}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed),
        new_nonce().get(..8).unwrap_or("0")
    ));
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let r = (|| {
        let mut f = o.open(&tmp)?;
        f.write_all(body.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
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
            ("ZDOTDIR".into(), "/home/u/.config/zsh".into()),
        ]
    }

    fn val<'a>(c: &'a CommandLine, k: &str) -> Option<&'a str> {
        c.env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }

    const NONCE: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn nonce_is_32_hex_and_fresh() {
        let a = new_nonce();
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(a, new_nonce());
    }

    #[cfg(unix)]
    #[test]
    fn bash_line_and_env() {
        let d = tempfile::tempdir().unwrap();
        let m = manual_shell(Some("/bin/bash"), env(), Some(d.path()), "s-1", NONCE, true).unwrap();
        assert!(m.history);
        let init = d.path().join("shell/bash-init");
        assert_eq!(m.line.program, "/bin/bash");
        assert_eq!(
            m.line.args,
            ["--rcfile", init.to_str().unwrap(), "-i"].map(String::from)
        );
        assert_eq!(val(&m.line, "NEIL_SESSION_ID"), Some("s-1"));
        assert_eq!(val(&m.line, "NEIL_SHELL_NONCE"), Some(NONCE));
        assert_eq!(val(&m.line, "PATH"), Some("/usr/bin"));
        assert_eq!(val(&m.line, "ZDOTDIR"), None);
        assert!(!format!("{m:?}").contains("SECRET"));
        assert_eq!(std::fs::read_to_string(init).unwrap(), BASH_INIT);
    }

    #[cfg(unix)]
    #[test]
    fn zsh_and_fish_lines() {
        let d = tempfile::tempdir().unwrap();
        let z = manual_shell(
            Some("/usr/bin/zsh"),
            env(),
            Some(d.path()),
            "s",
            NONCE,
            true,
        )
        .unwrap();
        assert!(z.history);
        assert_eq!(z.line.args, ["-l"]);
        let zdot = d.path().join("shell/zsh");
        assert_eq!(val(&z.line, "ZDOTDIR"), zdot.to_str());
        assert_eq!(
            val(&z.line, "NEIL_USER_ZDOTDIR"),
            Some("/home/u/.config/zsh")
        );
        assert!(!format!("{z:?}").contains("SECRET"));
        for f in [".zshenv", ".zprofile", ".zshrc", ".zlogin"] {
            assert!(zdot.join(f).is_file(), "{f}");
        }
        let no_user = manual_shell(
            Some("/usr/bin/zsh"),
            vec![("HOME".into(), "/h".into())],
            Some(d.path()),
            "s",
            NONCE,
            true,
        )
        .unwrap();
        assert_eq!(val(&no_user.line, "NEIL_USER_ZDOTDIR"), Some(""));

        let f = manual_shell(
            Some("/usr/bin/fish"),
            env(),
            Some(d.path()),
            "s",
            NONCE,
            true,
        )
        .unwrap();
        assert!(f.history);
        let script = d.path().join("shell/neil.fish");
        assert_eq!(
            f.line.args,
            [
                "-l".to_string(),
                "-C".into(),
                format!("source '{}'", script.display())
            ]
        );
        assert_eq!(val(&f.line, "ZDOTDIR"), None);
        assert!(script.is_file());
        assert_eq!(fish_quote(r"/a b/it's\x"), r"'/a b/it\'s\\x'");
    }

    #[cfg(unix)]
    #[test]
    fn no_history_lines() {
        let d = tempfile::tempdir().unwrap();
        for sh in [
            Some("/bin/sh"),
            Some("/bin/dash"),
            Some("/bin/ksh"),
            Some("/bin/tcsh"),
            Some("/usr/bin/nu"),
            Some("/tmp/evil"),
            None,
        ] {
            let m = manual_shell(sh, env(), Some(d.path()), "s", NONCE, true).unwrap();
            assert!(!m.history, "{sh:?}");
            assert_eq!(m.line.program, crate::shell_command(sh, env()).program);
            assert_eq!(m.line.args, crate::shell_command(sh, env()).args);
            assert_eq!(val(&m.line, "NEIL_SHELL_NONCE"), None);
            assert_eq!(val(&m.line, "NEIL_SESSION_ID"), Some("s"));
        }
        // Opted out, no data dir or no nonce: plain login shell, no nonce.
        for (dir, nonce, on) in [
            (Some(d.path()), NONCE, false),
            (None, NONCE, true),
            (Some(d.path()), "", true),
        ] {
            let m = manual_shell(Some("/bin/bash"), env(), dir, "s", nonce, on).unwrap();
            assert!(!m.history);
            assert_eq!(m.line.args, ["-l"]);
            assert_eq!(val(&m.line, "NEIL_SHELL_NONCE"), None);
        }
        assert!(std::fs::read_dir(d.path()).unwrap().next().is_none());
        assert!(manual_shell(Some("/bin/bash"), env(), Some(d.path()), "s", "a;b", true).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn files_are_private_and_only_in_the_data_dir() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        for sh in ["/bin/bash", "/bin/zsh", "/usr/bin/fish"] {
            manual_shell(Some(sh), env(), Some(&data), "s", NONCE, true).unwrap();
        }
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let mut files = vec![];
        let mut stack = vec![d.path().to_path_buf()];
        while let Some(p) = stack.pop() {
            for e in std::fs::read_dir(&p).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    if p.starts_with(data.join("shell")) {
                        assert_eq!(mode(&p), 0o700, "{}", p.display());
                    }
                    stack.push(p);
                } else {
                    files.push(p);
                }
            }
        }
        files.sort();
        let rel: Vec<String> = files
            .iter()
            .map(|p| p.strip_prefix(&data).unwrap().display().to_string())
            .collect();
        assert_eq!(
            rel,
            [
                "shell/bash-init",
                "shell/neil.fish",
                "shell/zsh/.zlogin",
                "shell/zsh/.zprofile",
                "shell/zsh/.zshenv",
                "shell/zsh/.zshrc",
            ]
        );
        for f in &files {
            assert_eq!(mode(f), 0o600, "{}", f.display());
        }

        // Same content: not rewritten (the inode stays). Other content: replaced, still 0600.
        use std::os::unix::fs::MetadataExt;
        let init = data.join("shell/bash-init");
        let ino = std::fs::metadata(&init).unwrap().ino();
        manual_shell(Some("/bin/bash"), env(), Some(&data), "s", NONCE, true).unwrap();
        assert_eq!(std::fs::metadata(&init).unwrap().ino(), ino);
        std::fs::write(&init, "old").unwrap();
        std::fs::set_permissions(&init, std::fs::Permissions::from_mode(0o644)).unwrap();
        manual_shell(Some("/bin/bash"), env(), Some(&data), "s", NONCE, true).unwrap();
        assert_eq!(std::fs::read_to_string(&init).unwrap(), BASH_INIT);
        assert_eq!(mode(&init), 0o600);

        // A `shell` symlink pointing elsewhere is refused.
        let other = d.path().join("other");
        std::fs::create_dir(&other).unwrap();
        let data2 = d.path().join("data2");
        std::fs::create_dir(&data2).unwrap();
        std::os::unix::fs::symlink(&other, data2.join("shell")).unwrap();
        assert!(manual_shell(Some("/bin/bash"), env(), Some(&data2), "s", NONCE, true).is_err());
        assert!(std::fs::read_dir(&other).unwrap().next().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn concurrent_installs_agree() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().to_path_buf();
        let hs: Vec<_> = (0..8)
            .map(|_| {
                let p = p.clone();
                std::thread::spawn(move || {
                    manual_shell(Some("/bin/zsh"), env(), Some(&p), "s", NONCE, true).unwrap()
                })
            })
            .collect();
        for h in hs {
            assert!(h.join().unwrap().history);
        }
        let names: Vec<_> = std::fs::read_dir(p.join("shell/zsh"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names.len(), 4, "{names:?}");
    }

    /// Syntax check of the generated files with the real shells, where installed.
    #[cfg(unix)]
    #[test]
    fn scripts_parse() {
        let d = tempfile::tempdir().unwrap();
        let have = |b: &str| {
            std::process::Command::new(b)
                .arg("--version")
                .output()
                .is_ok()
        };
        let check = |b: &str, f: &Path| {
            let o = std::process::Command::new(b)
                .arg("-n")
                .arg(f)
                .output()
                .unwrap();
            assert!(o.status.success(), "{b} -n {}: {o:?}", f.display());
        };
        for (sh, files) in [
            ("bash", vec!["shell/bash-init"]),
            (
                "zsh",
                vec![
                    "shell/zsh/.zshenv",
                    "shell/zsh/.zprofile",
                    "shell/zsh/.zshrc",
                    "shell/zsh/.zlogin",
                ],
            ),
            ("fish", vec!["shell/neil.fish"]),
        ] {
            if !have(sh) {
                eprintln!("{sh} not installed: syntax check skipped");
                continue;
            }
            manual_shell(
                Some(&format!("/bin/{sh}")),
                env(),
                Some(d.path()),
                "s",
                NONCE,
                true,
            )
            .unwrap();
            for f in files {
                check(sh, &d.path().join(f));
            }
        }
    }
}
