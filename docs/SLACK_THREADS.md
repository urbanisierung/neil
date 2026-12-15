# Slack (via Claude)

Neil has no Slack sign-in, token, webhook or thread follower of its own for now. Slack is
used through the Slack connector (an MCP server) that **Claude Code** already has. Agent
sessions that Neil starts can use it like any other Claude tool.

Neil only looks, and says what it found:

| Where | Shows |
|---|---|
| Integrations hub, row "Slack" | `via Claude (<server name>)`, or `disabled for now` |
| `neil connect slack` | the same, what was found and where, exit 0 (3 if Claude says it needs signing in, 1 if the server fails) |
| `neil doctor` | one line: `slack: via Claude (<server name>)` or `disabled for now` |

Neil stores no Slack setting, token or webhook; nothing can be set or switched for Slack in Neil. Sign in to the
connector, or change it, in Claude.

## How Neil finds it

1. `claude mcp list` (4 second limit; skipped when `claude` is missing or fails). It names
   each server and says whether it is connected or needs signing in. Claude itself checks
   the servers' health when it runs; Neil makes no request of its own.
2. If that gave no Slack server: Claude's files, read only. `~/.claude.json` (and the same
   file in `CLAUDE_CONFIG_DIR`), `settings.json` in the Claude config folder, and in the
   current folder `.mcp.json`, `.claude/settings.json` and `.claude/settings.local.json`.

A server counts as Slack when "slack" is in its name or its address or package is Slack's.
Only names and addresses are read, never a header or an environment value.

## Add Slack

In Claude: add a Slack connector (claude.ai Settings, Connectors) or run
`claude mcp add` for a Slack MCP server. Then open the hub and press `r`.

## Post to a Slack thread (for Claude in Slack)

Palette: **Post to Slack thread**. One dialog, three fields:

| Field | Use |
|---|---|
| Channel | an id (`C0123ABCD`) or a name (`#team-dev`) |
| Root message | short, ≤1000 characters: the summary or the mention, e.g. `@Claude look at PR 12` |
| Thread reply | the details, ≤8000 characters, posted at once as the first reply in the root's thread |

It starts from the selected session (root `@Claude <title>`, thread: title and PR numbers; never a
local path). `Tab` moves, `Enter` on the thread field posts (`Shift+Enter` is a new line),
`Esc` cancels.

- **Core API** (`neil-bridge`): `post_root_with_thread(poster, redactor, ThreadPost) -> Posted
  { channel, ts }` (the root's), `retry_thread(poster, redactor, &Posted, text)`. `SlackPoster` is
  the trait; `MockSlack` records calls and can script failures; `ClaudeSlack` is the real one.
- **No token in Neil.** `ClaudeSlack` runs the user's own `claude -p` (cwd: Neil's data folder,
  `--tools ""`, `--setting-sources user`, `dontAsk`) with exactly one tool allowed:
  `mcp__<server>__slack_send_message`. The text goes into the prompt as a JSON string (data, not
  instructions). One run posts both: the prompt asks for two calls of that
  tool, root first, then the reply with the root's `ts`, and for one JSON answer with a result
  per message. The retry (`r`) is a separate one-call run. Neil finds the server name the same
  way the hub does. Posting costs one small model run (`haiku`, ≤ 0.10 USD cap).
- **Checks before anything leaves:** channel shape, non-empty, no control characters (newline and
  tab allowed), length limits, then the redactor. Invalid input sends nothing.
- **Partial failure.** Root failed (Claude said so): nothing is in Slack, the form keeps your
  text. The run itself failed or answered unreadably (timeout, bad output): the root may
  already be posted, and the error says to check the channel before retrying. Anything unclear
  counts as failure, never as success. Root posted
  but the reply failed: the dialog says so with the channel and ts, and `r` posts the reply
  only (never a second root). If the retry fails too, `r` is offered again.
- The UI call runs off the UI thread; the window stays responsive while Claude works.

## Removed

`neil slack`, the Slack threads list, the Slack user token (`slack-user`), the Slack
notification bridge and the `[bridges.slack]` / `[bridges.slack_threads]` settings are gone.
An old `neil.toml` that still has those sections loads; they are ignored. A `slack-user` secret stored earlier stays in the keychain, unused; delete
it with your keychain tool.
