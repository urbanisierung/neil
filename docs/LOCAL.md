# Local sessions: Claude Code on this machine

Neil runs two kinds of sessions side by side in one fleet: **cloud** sessions (the agent
works in a claude.ai cloud environment) and **local** sessions (the agent works in a folder
on this machine and can run the CLIs installed here: `make`, `cargo`, `docker`, `kubectl`, …).

## How sessions were spawned (analysis)

1. Every session, cloud included, is a local `claude` process in a PTY (`neil-backend::PtyHost`, portable-pty; ConPTY on Windows), started by `CloudCliBackend` with `--cloud` and the `remote.defaultEnvironmentId` setting (`--settings`).
2. The orchestrator (`Orchestrator::spawn`) builds one `SpawnSpec` per request: profile login env, allowlisted inherited env, cwd = the profile's first `work_dirs` entry, and the prompt as the first argument of `claude` (`claude "<prompt>" --permission-mode …`; nothing is typed into the terminal, so start-up dialogs cannot eat it). Through a Windows `.cmd` shim the prompt is pasted instead, only after Claude Code enables bracketed paste.
3. The watchdog, guards, answer path, fleet rows and notifications read only the PTY screen, so they never depended on *where* the agent works.
4. There was no path that ran `claude` without `--cloud`: the agent's tools always ran remotely, so local CLIs were unreachable, and the cwd was a fixed profile value, never chosen or checked.
5. Stopping a session dropped the PTY and killed only the leader process; anything it had started could outlive it.

## What changed

* `LocalClaudeBackend` runs `claude` itself (no `--cloud`) in a PTY in the session's
  working directory. `FleetBackend` routes each session to the cloud or the local backend,
  so a mixed fleet shares one watchdog, guard, answer and notification path.
* Each session records `location` (`cloud` | `local`) and, for a local one, its canonical
  `work_dir`. The fleet shows a `local` / `cloud` badge.
* Stopping a session (cloud or local) ends its whole process tree: descendants are listed
  first, then hangup + SIGTERM to the process group and every descendant, SIGKILL after 2 s
  (Windows: `taskkill /T /F`).

## Start a local session

```sh
neil spawn --local --dir ~/src/acme/api --task "run the test suite and fix what fails"
neil spawn --cloud --task "…"   # force cloud when the profile defaults to local
```

In the app: the new-session dialog (`Ctrl+K`) has a **Where** field (`local` / `cloud`, the
profile's default first) and, for local sessions, an optional **Directory** field: recent
folders when empty, a folder browser as you type a path (`→` opens the highlighted folder).
Empty means the repository's checkout. The palette's **Spawn local session** asks for the
directory too.

Workflows: a `claude` step takes `where` and, for local, `dir` — both literal (templating
is refused, so a trust review sees exactly where the agent runs):

```toml
[[step]]
id = "fix"
kind = "claude"
where = "local"          # or "cloud"; absent = the profile's default_location
dir = "~/src/acme/api"   # only with where = "local"; absent = first work_dirs entry
prompt = "Run make test and fix failures"
```

## Queue a local session (`--detach`)

```sh
neil spawn --local --detach --project 3 --dir ~/src/acme/api --task "fix the tests" [--json]
```

Used by the magic palette plugin (docs/MAGIC.md). It checks that the project exists, that the
directory passes the `work_dirs` rule and that the task is not empty. Then it writes a request
and returns at once; it builds no wire and starts no `claude`. With `--json`:
`{"queued":true,"running":true,"instance":"main","request":"<id>"}`. `running` is whether the
data-dir lock is held; `instance` is `main` or the instance name. Exit 0 even when nothing runs
(the request waits 5 minutes); exit 1 when a check fails.

The request is `<data dir>/spawn-requests/<ts>-<pid>-<n>.json`: mode 0600, written to a temp
file and renamed, at most 64 KiB:
`{"v":1,"project":3,"dir":"/abs","task":"...","profile":null,"created":1765800000}`.

The running instance (terminal UI or `--headless`) reads its own inbox every second, oldest
first, and deletes each file as it reads it. It drops a request that is older than 5 minutes,
not mode 0600, owned by another uid than the inbox folder, not a regular file, bad JSON or
version, or has an empty task. At most 16 per pass. For the rest it checks the directory against
`work_dirs` again (the rule of `neil spawn`), starts a local session and files it into the
project. A refusal is logged and shown as a desktop notification. Neil never reads another
instance's data dir. The trust is that of running `neil spawn` yourself: whoever can write 0600
files in your data dir can already do that.

## Configure (per profile)

```toml
[profiles.work]
claude_config_dir = "~/.claude-work"   # the login local sessions use, as for cloud
work_dirs = ["~/src/acme"]             # local sessions may only run inside these
default_location = "cloud"            # or "local"
permission_mode = "default"           # default | acceptEdits | plan | bypassPermissions
local_env = ["GOPATH", "AWS_PROFILE"]  # extra variables local sessions may inherit
claude_bin = "/opt/claude/bin/claude"  # optional; else global.claude_bin looked up on PATH
```

* **Working directory.** `--dir` (absolute or `~/…`) is canonicalized (every symlink
  resolved) and must be an existing directory inside one of the profile's `work_dirs`
  (your home when none is set). `..` out of a root or a symlink that points outside is
  refused before anything starts. Without `--dir`, the first `work_dirs` entry is used.
* **Login.** A local session uses the profile's `claude_config_dir` / `home`, exactly like a
  cloud session. Log in once per profile: `CLAUDE_CONFIG_DIR=~/.claude-work claude`.
* **Environment.** Same allowlist as cloud sessions (`PATH`, `HOME`, locale, proxy, …), plus
  only the names in `local_env`. Login-bearing and reserved names (`HOME`, `NEIL_*`,
  `CLAUDE_*`, `ANTHROPIC_*`) cannot be granted. Secrets for registered CLI tools still come
  only from `tools.toml` (`env:` / `keychain:` refs, see TOOLS.md) and go to the child only.
* **Finding `claude`.** A bare name is looked up on `PATH` (absolute entries only; `PATHEXT`
  on Windows, where npm's `claude.cmd` shim is run through `cmd.exe /c`), then in the same
  install folders setup searches (`~/.local/bin`, `~/.claude/local`, `/opt/homebrew/bin`,
  `/usr/local/bin`, `~/.volta/bin`, `~/.bun/bin`, `~/.npm-global/bin`,
  `~/.nvm/versions/node/*/bin`). `~/` in `claude_bin` is your home. A missing binary fails
  the spawn with a message naming `claude_bin`.
* **`PATH` of an app started from Finder or the Dock.** Such an app gets only
  `/usr/bin:/bin:/usr/sbin:/sbin`. When Neil starts without a terminal and `PATH` holds only
  those folders (or is unset), it asks your login shell for its `PATH` (`$SHELL -ilc`, 3 s
  at most), puts those entries first and restarts itself once with the result, so sessions
  find `node`, `gh`, `git` and `opencode` as your terminal does. Unix only. The answer is
  kept in `~/.cache/neil/login-path-<key>` (the `PATH` value only, mode 0600; the key is
  the shell and the size and time of its start-up files), so the next start runs no shell.
  A changed start-up file or an unusable cache file runs the shell again; a start from the
  cache also asks the shell once in the background and stores the answer for the next start.

## Permission mode and its risk

Neil **never** passes `--dangerously-skip-permissions` (or
`--allow-dangerously-skip-permissions`); a tool or plugin argv that tries is refused. The
profile's `permission_mode` is passed as `--permission-mode <mode>`:

| Mode | What runs without asking | Use it for |
|---|---|---|
| `plan` | nothing (read-only planning) | exploring unknown code |
| `default` | nothing; edits and commands ask | the default |
| `acceptEdits` | file edits in the working directory; commands still ask | trusted repos |
| `bypassPermissions` | **everything**, any command, on this machine | throwaway VMs / containers only |

A local session acts with *your* user account: it can read your files, use your SSH agent if
granted, and reach your network. Prompts surface in Neil like any other (red light,
notification) and are answered through the same guarded path. A prompt-injected task (a PR
body, an issue) in `bypassPermissions` can run arbitrary commands without a prompt — that
is why the mode must be set explicitly, and a later config layer (a repo's `.neil.toml`)
can only make it stricter, never looser; `default_location` and the identity fields are
fixed by the layer that introduces the profile, and `local_env` only narrows.

## Hooks and the version probe

Neil reads a session's state off its screen. Two guards cover a claude whose screen Neil
does not know (Unix; `crates/neil-orchestrator/src/hooks.rs`):

- **Hooks as wake hints.** A local `claude` started by the app gets
  `--settings <data_dir>/hooks/<session id>.json` (0600, deleted when the session ends)
  with three `async` hooks: Stop, Notification (`permission_prompt`) and UserPromptSubmit.
  Each runs `neil hook-event <event>`: one datagram to `<data_dir>/hooks/sock` (0600), no
  stdin read, always exit 0. Nothing is written to `~/.claude` or the working directory.
  Your own inline `--settings` JSON (tool argv) is merged in, your hooks first; if yours is
  a file, Neil adds no hooks and the session starts as before. A datagram only asks for
  one read of that session's screen (it carries a per-session nonce; at most two reads a
  second). It never sets a state and never answers a prompt. One exception by design: a
  `permission` hint with no readable prompt for 2 s puts the session in `unknown_screen`
  (red, notifies like `needs_me`): open its terminal. The nonce is in the session's
  environment, so the agent itself could fake that hint; it cannot do more with it.
  Managed policy `allowManagedHooksOnly` and `--bare` turn the hooks off; screen reading
  works without them.
- **Version probe.** `claude --version` is read once per program file (path and
  modification time). A version that is not in `crates/neil-vt/tests/screens/TESTED_VERSIONS`
  is recorded on the session as `detect.untested_version`, and `neil doctor` shows it in
  its `detection` line together with the last 7 days of `detect.health` reports.

## Platforms

Linux and macOS use a Unix PTY; Windows uses ConPTY through portable-pty. Process-tree cleanup
uses `ps` + signals on Unix and `taskkill /T /F` on Windows. Tested here on Linux with a fake
`claude` script (`crates/neil-backend/tests/local_claude.rs`); macOS and Windows are built
by CI but the local backend has not been exercised against a real `claude` there.

## Continue in the cloud

`H` on a local session row checks, read-only, that the repository may go to the cloud, the
tree is clean and the branch is pushed and not behind, then starts a cloud session with a
brief you can edit. Neil never pushes: the fix asks the session to. See
[CLOUD_FOLLOW.md](CLOUD_FOLLOW.md#handoff-both-ways-h).

## After a restart

By default a local session's process ends with Neil. Local Claude Code sessions run with `--session-id <neil id>` so they can be resumed (`neil sessions resume`, or the palette) after Neil restarted; see [UX.md](UX.md#sessions-left-after-a-restart). Nothing is configured for this.

## Keep sessions across a restart

Off by default. With `keep_sessions = true` under `[global]` (user config only, macOS and Linux) a local session's process does **not** end with Neil:

- Each new local session runs under a small holder process (`neil pty-holder`). The holder owns the terminal and the agent. It is not a child of Neil's terminal session, so closing, restarting, updating or a crash of Neil does not end the agent.
- At the next start Neil attaches again before it marks anything as lost. The session keeps its turn and a pending question. No `--resume` is needed.
- While Neil is closed nobody answers the agent's questions and nothing is notified. The agent keeps working and spending.
- `neil sessions holders` lists the kept sessions. `neil sessions holders --stop` ends every one of them, agent included, and leaves none. Do this before you uninstall Neil.

A holder ends, and stops its agent's whole process tree, when:

| Event | Result |
|---|---|
| The agent exits | Holder exits at once; exit code reported if Neil is attached |
| Stop in Neil, or `holders --stop` | Agent's process tree stopped (SIGTERM, SIGKILL after 2 s) |
| Its socket is gone (data folder deleted) | Same, within 2 s |
| No Neil attached for 12 hours | Same |

Limits:

- The last 1 MB of output is kept in the holder's memory for the next attach. Nothing is written to disk. Older output of the time Neil was closed is gone.
- A holder started by another Neil version is not attached to. Neil shows the session as left behind: stop it with `neil sessions holders --stop`, then resume it.
- Sessions started while the setting was off are not kept. Cloud sessions do not need it (they run at Anthropic and are followed again).
- A logout that kills all of the user's processes (systemd `KillUserProcesses=yes`) ends holders too. Resume works as before.
- Windows: the setting is ignored.

Files: `<data_dir>/holders/<session id>.sock` (0600) and `.key` (0600) in a 0700 folder; both are removed when the holder ends. Security notes: [SECURITY.md](SECURITY.md#threat-notes). Design and tests: [design/improve/holder-threat-check.md](design/improve/holder-threat-check.md).

## Suggested allow rules

When you answer **yes** to the same Bash permission ask of a local claude session in at least 3 sessions on at least 2 days, Neil can suggest it as an allow rule. Nothing is applied until you accept it; accepting writes it to your own config:

```toml
[[allow_rules.rule]]
cwd = "/home/demo/app"     # the session's working directory, exactly
command = "git status"     # the exact command; no wildcard, no shell syntax
```

- Exact match only (`Bash(git status)`); one approval never becomes a class of commands.
- Read-only programs only (`ls`, `cat`, `head`, `tail`, `wc`, `grep`, `rg`, `stat`, `du`, `tree`, `diff`, `git status|diff|log|show`). A deny-list wins over everything (network, `rm`, `git push`, `gh`, interpreters, shells, pipes, `;`, `&&`, `$(`, redirection, paths outside the folder).
- A project `./neil.toml` cannot set rules; a later config layer can only remove them.
- Rules go to **new local** sessions in that exact folder only, through the per-session settings file in Neil's data dir (`permissions.allow`). Nothing is written to the repository or to `~/.claude`; a resumed session gets none.
- Only asks you answered yes in Neil count (option 1 `Yes`, or Enter on it). The count reads the event log, so it covers what `[retention]` keeps.
- `[allow_rules] suggest = false` turns suggestions off. Revoke a rule by removing it.
