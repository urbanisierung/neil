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

It is read-only: nothing can be set, stored or switched for Slack in Neil. Sign in to the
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

## Removed

`neil slack`, the Slack threads list, the Slack user token (`slack-user`), the Slack
notification bridge and the `[bridges.slack]` / `[bridges.slack_threads]` settings are gone.
An old `neil.toml` that still has those sections loads; they are ignored. A `slack-user` secret stored earlier stays in the keychain, unused; delete
it with your keychain tool.
