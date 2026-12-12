# Session shells and command history

Open plain shells beside a session's agent terminal. Neil keeps a list of the commands you
typed there, per session, so you can see later what was done by hand.

This is a "lite" terminal: a VT grid (`neil-vt`) painted as cells in a pane of Neil's own
terminal UI. It does not replace tmux, iTerm or WezTerm. There are no splits and no reattach.

## Use

| Key | Action |
|---|---|
| `Alt+T` | Open a new shell for the selected session (4 per session, 16 in all). |
| `Alt+1` | Show the agent's terminal. |
| `Alt+2` … `Alt+5` | Show shell 1 … 4. |
| `Alt+X` | Close the selected shell. |
| `Alt+H` | Show the command history of the session. |
| `t` | View the selected shell; `Alt+Enter` types into it (`Ctrl+g` `Esc` leaves). |

All keys can be changed with `[[bind]]` (`shell_new`, `shell_close`, `shell_history`,
`shell_tab:N`). In terminal focus every key goes to the shell, so leave it first
(`Ctrl+g` `Esc`), then use the keys above. The menu also has "New shell for this
session" and "Shell command history".

The shell is your `$SHELL` (bash, zsh, fish and other known shells; `cmd.exe` on Windows).
It starts in the session's folder: for a local session its work folder, for a cloud session
the hand-off folder. A cloud session's "run this locally" terminal is one of these shells.

Shells stay open when the agent ends. They stop when you close them, terminate or archive
the session, or quit Neil. After a restart, the history is still there; the shells are not.

A service is not a shell. A service (activity kind `service`, `a d`) runs from its argv with no shell. It gets the same scrubbed environment as a shell, but it has no history and is not tied to a session. See [SERVICES.md](SERVICES.md).

## Environment

A shell gets only Neil's environment allowlist (`PATH`, `HOME`, locale, proxy settings and
similar) plus `NEIL_SESSION_ID`. It does not get the profile's `local_env` or any tool
secret.

## History

What is stored, per command: the command line, the folder, the exit code, the start time
and the duration. The output is never stored.

- On by default for bash, zsh and fish. A red dot on a tab means "commands are recorded".
- Off for all shells: `[shell] history = false`.
- Pause one shell: "pause recording" in the History tab.
- Skip one command: start the line with a space.
- Commands typed into a password prompt (`sudo`, `ssh`) are never seen: they do not go
  through the shell's command hook.

In the History tab: copy a command, re-run it (it is pasted into the last shell, not
started: you press Enter), delete one row, clear the session, or export to `.md` / `.sh`
(you pick the file; Neil suggests your home folder, never a repository). The terminal
search box (`Ctrl+F`) filters the list.

Limits: 2000 commands per session, 50 000 in all; the oldest go first. Backups and restore
include the history (it is in the database).

### Secrets

Every command line goes through Neil's redactor before it is stored: known secret values,
token patterns, secret-named assignments (`export GITHUB_TOKEN=…`, `set -x API_KEY …`),
`Authorization:` headers, `--token/--password/--secret/--api-key` values and
`user:pass@` in URLs. Masked rows show a "masked" tag.

Residual risk: a secret shorter than 8 characters, or one in a form Neil does not know, can
still be stored. Delete the row, or start such commands with a space.

The history is in the local database only (0600). It is never shown on the web surface and
never put into an agent prompt.

## How the history works

Neil writes small hook scripts to `<data_dir>/shell/` (folder 0700, files 0600). It never
edits `~/.bashrc`, `~/.zshrc`, your fish config or any file in a repository.

- bash: `bash --rcfile <data>/shell/bash-init -i`. The file loads `/etc/profile` and your
  login file (`~/.bash_profile`, `~/.bash_login` or `~/.profile`) first, then the hooks.
- zsh: `ZDOTDIR=<data>/shell/zsh`. Each file there loads your own file of the same name
  first (from your `ZDOTDIR` or home). `/etc/zprofile` runs as in a normal login.
- fish: `fish -l -C 'source <data>/shell/neil.fish'`.
- Other shells: no history; the shell works as before.

The hooks send the command line, folder and exit code as terminal escape sequences
(`OSC 633`). Each shell has a random nonce; Neil drops records without it, so a program
that prints fake sequences (`cat evil.txt`) cannot add rows. bash and zsh remove the nonce
from the shell's variables before your files run. fish removes it after your config, so a
program your fish config starts gets it. The nonce stops output that is only printed; it
does not stop a program you run: such a program can read it from the shell's start
environment (`/proc/<pid>/environ` on Linux) and add fake rows. A fake row is never run:
re-run only pastes it. `set -x` (bash, zsh) does not print the nonce. A replayed recording
of the terminal (`script`, `cat` of a log) in the same shell adds its rows again.

Lines kept out of your shell history are kept out of Neil's too: a leading space, bash
`HISTCONTROL`/`HISTIGNORE`, zsh `HISTORY_IGNORE`, fish `fish_should_add_to_history`. zsh
`zshaddhistory` hooks are not consulted (Neil cannot run them a second time safely). A
command started or finished while recording is paused is not stored.

Re-run pastes only while the shell is at its prompt (bracketed paste on). Inside another
program Neil shows a message instead, because each pasted line would run there.

Stored command lines and folders are cut at 4 KiB; a mark longer than 8 KiB is dropped.
Redaction masks known token forms, `NAME=value` and `--flag value` with a secret-like
name, `user:pass` in URLs and `-u`, auth and cookie headers, and `-p` of login commands.
It cannot see secrets in a heredoc body, piped on stdin, or as a plain positional
argument; start such a line with a space or pause recording.

Known limits: with bash `HISTCONTROL=ignoredups`, a repeated command is recorded once. If
a tool replaces `PROMPT_COMMAND` completely, bash stops recording (the shell still works).
zsh and fish hooks are not yet tested on macOS.

## Cost

An idle shell costs no CPU and no wakeups (4 threads that block). Probe: 16 idle bash
shells with hooks, 10 s: 0.00 % CPU and 0.5 wakeups/s, the same as with no shells
(`cargo test -p neil-backend --test idle_shells_probe -- --ignored --nocapture`). A
command is written to the database on a background thread when it ends; if the database
is busy, the row is dropped (counted), never queued in front of the terminal.
