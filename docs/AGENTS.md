# Other coding agents

Neil can run other coding agents next to Claude Code: **Codex CLI**, **Gemini CLI** and
**aider** are built in. You can add your own agent in your config. Each one runs as a
**local** session: its terminal program runs on this machine, in the session's working
folder. There is no cloud mode for these agents.

For opencode, see [OPENCODE.md](OPENCODE.md).

## Start one

1. In the lanes, select a project, press `a`, then `l` ("New local Claude session").
2. Pick the repositories and the working folder.
3. The **Agent** step shows when more than one agent is installed or named in your config.
   It lists Claude Code first, then the others with their marks.
4. Type the prompt and press Enter.

The picker remembers the agent of the project's newest local session and puts it first.
If that agent is not installed now, the profile's `default_agent` comes first.

An agent that is named in your config but not installed shows **not installed**. You cannot
pick it. When you press Enter on it, the flow shows the fix in one line, for example
`codex not found: install it or set bin in [[agent]]`. No dialog opens.

CLI: `neil spawn --local --agent codex --task "…"`.

## Marks and Details

| Agent | Mark | Program | How Neil gives the first prompt |
|---|---|---|---|
| Claude Code | `●` | `claude` | first argument |
| opencode | `◇` | `opencode` | `--prompt "<prompt>"` |
| Codex CLI | `⬢` | `codex` | last argument: `codex "<prompt>"` |
| Gemini CLI | `◈` | `gemini` | `gemini -i "<prompt>"` (stays interactive) |
| aider | `◊` | `aider` | typed into the terminal when aider is ready |
| your own | `◇` | the name | your `prompt` setting |

aider has no flag that sends a first message and then stays open (`--message` exits after
one reply). So Neil pastes the prompt into aider's input and presses Enter.

The Details pane of a session row names the agent and its limits:

- `no prompt detection (may be waiting)`
- `resume: its session, else the latest of its folder` (Codex, Gemini), `resume: the
  latest session of its folder`, or `resume not supported`
- `Tokens 1.5k (in 1.2k, out 300)` for Codex and Gemini, read from the agent's own session
  files (counters only); `Tokens —` for the others, or while no session file is found.

## What works

| Feature | Codex, Gemini, aider, your own |
|---|---|
| Live terminal, typing, stop, resize | works |
| Stalled / resumed (screen does not change) | works |
| "maybe waiting" (quiet screen, cursor shows) | works (low confidence, no notification) |
| Exit and exit code | works |
| Project lanes, nesting under a row, find | works |
| Resume after a failure or a restart of Neil | works when the agent has a resume command |
| Permission prompts as decision cards | **not supported** |
| Token usage | Codex, Gemini: from their session files; aider, your own: **not supported** (`—`) |
| Context usage | **not supported** |
| Registered CLI tools, `permission_mode` | **not applied** (Claude only) |

## Resume

A failed or left-behind session of these agents resumes in its old working folder with the
agent's resume command. No prompt is sent.

| Agent | Resume command | What it picks |
|---|---|---|
| Codex CLI | `codex resume <id>`, else `codex resume --last` | that session; else the newest Codex session of this folder |
| Gemini CLI | `gemini --resume <id>`, else `gemini --resume latest` | that session; else the newest Gemini session of this project |
| aider | `aider --restore-chat-history` | the folder's `.aider.chat.history.md` |
| opencode | none | not resumable |

Neil reads the agent's own session id from its session file (Codex: `$CODEX_HOME/sessions`,
default `~/.codex/sessions`; Gemini: `~/.gemini/tmp/<project>/chats`, or under
`$GEMINI_CLI_HOME`), never from the screen. It looks for the one session file of the
session's folder created after the session started, and stores its id. When two files fit
(two sessions of that agent started in one folder within the same minutes) or none, Neil
stores nothing and the resume falls back to the "latest" command: then, if another session
of the same agent ran in the same folder later, that later session resumes. A Codex
session file that is compressed (`.jsonl.zst`) is not read. aider has no session id: it
restores the folder's chat history.

## Permissions

Neil passes no approval or sandbox flag. The agent's own config decides what it may do
without asking. To pass one, add it to `args`, for example
`args = ["--sandbox", "workspace-write"]` for Codex. Neil never adds a flag that turns off
approvals.

## Config: `[[agent]]`

Put `[[agent]]` entries in **your own** config (`~/.config/neil/neil.toml`). A project's
`neil.toml` or a later config layer cannot change them.

Change a built-in agent (only the keys you set change):

```toml
[[agent]]
name = "codex"
bin = "/opt/homebrew/bin/codex"
args = ["--sandbox", "workspace-write"]
```

Add your own agent:

```toml
[[agent]]
name = "mycoder"            # lower-case letters, digits, - or _
label = "My coder"
bin = "~/bin/mycoder"
args = ["--tui"]
prompt = "flag:--prompt"    # arg | flag:<flag> | type | none
resume = ["--continue"]     # [] = cannot resume
resume_id = ["--session", "{id}"]  # optional: resume one session by its id
usage = "codex"             # optional: the agent writes Codex's session files
```

| Key | Meaning | Default |
|---|---|---|
| `name` | The agent to change, or a new name | required |
| `label` | Name in the picker and Details | built-in label, else `name` |
| `bin` | Program: a path or a name on `PATH` | built-in program, else `name` |
| `args` | Arguments on every start, before the prompt | none |
| `prompt` | `arg` (last argument), `flag:<flag>`, `type` (pasted), `none` | built-in, else `none` |
| `resume` | Arguments of a resume start | built-in, else none |
| `resume_id` | Arguments that resume one known session; `{id}` once is its id. Used when Neil read the id (`usage` `codex` or `gemini`) | built-in (Codex, Gemini), else none |
| `usage` | Where usage and the session id come from: `codex`, `gemini` (that agent's session files) or `none` | built-in (Codex, Gemini), else `none` |

Rules (`neil config check` reports them):

- `claude` cannot be changed here. Use `global.claude_bin` or the profile's `claude_bin`.
- opencode's program is `global.opencode_bin`; `bin` is refused for `opencode`.
- A name is listed once. Arguments must not hold control characters.
- `resume_id` must hold `{id}` exactly once, or be `[]`. `usage` is `codex`, `gemini` or `none`
  (`claude` is Claude Code's own reader).
- A profile's `default_agent` must be a built-in or an `[[agent]]` name.

`neil config explain agent.prompt` shows each key.

## Environment

The same as for opencode: Neil's allowlist of variables, plus the profile's `local_env`.
The profile's `CLAUDE_*` variables are not passed. Neil never reads the agent's tokens or
login files. For Codex and Gemini it reads only the counters, session id, working folder and
model of the agent's session files, never the messages.

## Checked flags

Every flag above was checked against the official docs on 2026-12-12. The list of sources,
and what is still an assumption, is in
[design/tui/13-agents-design.md](design/tui/13-agents-design.md).

## Per-profile `bin`

A profile can run another program for an added agent (a second login, another install):

```toml
[[agent]]
name = "codex"
bin = "/opt/codex"            # every profile, unless it says otherwise

[profiles.work.agent_bin]
codex = "/opt/work/codex"     # profile `work` only
```

The program is the profile's `agent_bin` entry, else the `[[agent]]` `bin`, else the
built-in. The picker's "not installed" note, `neil doctor` (one extra line per profile
override) and the start of a session all use this one rule. Names must be a built-in other
than claude/opencode (they have `claude_bin` / `opencode_bin`) or an `[[agent]]`. Like
`[[agent]]`, it is read from your own config only: a project `neil.toml` cannot change it.
