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
- `resume: the latest session of its folder`, or `resume not supported`
- `Tokens —`: Neil has no token source for these agents.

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
| Context usage, token usage | **not supported** (`—`) |
| Registered CLI tools, `permission_mode` | **not applied** (Claude only) |

## Resume

A failed or left-behind session of these agents resumes in its old working folder with the
agent's resume command. No prompt is sent.

| Agent | Resume command | What it picks |
|---|---|---|
| Codex CLI | `codex resume --last` | the newest Codex session of this folder |
| Gemini CLI | `gemini --resume latest` | the newest Gemini session of this project |
| aider | `aider --restore-chat-history` | the folder's `.aider.chat.history.md` |
| opencode | none | not resumable |

Neil does not know the agent's own session id. If another session of the same agent ran in
the same folder later, that later session resumes.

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
```

| Key | Meaning | Default |
|---|---|---|
| `name` | The agent to change, or a new name | required |
| `label` | Name in the picker and Details | built-in label, else `name` |
| `bin` | Program: a path or a name on `PATH` | built-in program, else `name` |
| `args` | Arguments on every start, before the prompt | none |
| `prompt` | `arg` (last argument), `flag:<flag>`, `type` (pasted), `none` | built-in, else `none` |
| `resume` | Arguments of a resume start | built-in, else none |
| `usage` | Token source; only `none` | `none` |

Rules (`neil config check` reports them):

- `claude` cannot be changed here. Use `global.claude_bin` or the profile's `claude_bin`.
- opencode's program is `global.opencode_bin`; `bin` is refused for `opencode`.
- A name is listed once. Arguments must not hold control characters.
- A profile's `default_agent` must be a built-in or an `[[agent]]` name.

`neil config explain agent.prompt` shows each key.

## Environment

The same as for opencode: Neil's allowlist of variables, plus the profile's `local_env`.
The profile's `CLAUDE_*` variables are not passed. Neil never reads the agent's tokens or
login files.

## Checked flags

Every flag above was checked against the official docs on 2026-12-12. The list of sources,
and what is still an assumption, is in
[design/tui/13-agents-design.md](design/tui/13-agents-design.md).
