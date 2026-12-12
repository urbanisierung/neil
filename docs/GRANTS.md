# Session grants

A **grant** lets Claude Code skip one kind of permission prompt, in one local session, for
a limited time. It is not an allow rule: it never enters a config file and ends with the
session.

Use it when a session asks the same MCP question again and again, for example "post to
channel C123 in thread 1712.42", and you want to say yes to that exact thing for the next
hour, but not to other channels or other tools.

## Make a grant

1. A local claude session waits on a prompt for an MCP tool (`mcp__<server>__<tool>`).
2. Select it in the Activities lane (or keep it in Details) and press `G`.
3. The dialog shows the tool and each scalar argument of the waiting call. Arguments whose
   name looks like an identifier (ends in `id`, `channel`, `thread`, `ts`, `repo`,
   `number`) are pinned already. `Space` pins or unpins the selected one. Long text and
   values that look like a secret cannot be pinned.
4. `←/→` on **Duration** picks 15 min, 1 h (default), 4 h or "until the session ends"
   (still capped). `←/→` on **Use limit** picks no limit, 1, 5 or 20 uses.
5. Read the sentence ("Allow slack · post_message with channel C123, in this session, for
   1 h") and press `Ctrl+S`.

Neil makes the grant and answers the waiting prompt "Yes" once. It never picks "Yes, and
don't ask again". When the screen does not clearly show that tool's prompt, Neil leaves
the prompt for you and says so.

## What matches

A later call matches when **all** of these are true:

- it comes from the same Neil session (the session's own hook nonce);
- the tool name is exactly the granted one (no wildcard exists);
- every pinned argument is present with exactly the same value and JSON type;
- the grant has not expired, was not revoked, and its use limit is not reached.

Arguments you did not pin can be anything (for example the message text). Everything else
gets Claude Code's normal prompt.

## See and revoke

- A session row with a live grant shows `⚿`.
- Details lists each grant in words with the time left and the number of uses.
- `G` on the session lists its grants; select one and press `d` to revoke it at once (no
  confirm: revoking only narrows).
- Ctrl+K **grants: revoke all** revokes every grant.
- The Allow lens has a **Session grants** section with every live grant.
- Each use records a `grant.used` event (tool, pinned values, counts; never the other
  arguments). Also recorded: `grant.created`, `grant.revoked`, `grant.expired` (with the
  reason: expired, use limit, session ended, restart).

## Limits

| Limit | Value |
|---|---|
| Tools | MCP tools only (`mcp__<server>__<tool>`). Bash and file tools have allow rules and Claude Code's own modes. |
| Pinned arguments | At least 1, at most 16; strings up to 200 characters, numbers, booleans. |
| Life | Default 60 min; hard cap 8 h. `grants.max_minutes` can only lower it, also for grants already made. |
| Per session | At most 16 live grants. |
| Where | Local claude sessions in the terminal UI. The web and remote surfaces can never create one (`Verb::Grant` is local-only). |
| Not covered | Cloud sessions (answer on claude.ai), opencode sessions (no hook layer), tools that always ask. `G` says why. |

A grant ends when its session ends or is archived. Neil keeps live grants in its database
so they stay visible and revocable. A session kept across a restart of Neil loses its hook
nonce, so its grants could never match again: on start Neil deletes them and records
`grant.expired` with the reason `restart`.

## Config

```toml
[grants]
enabled = true      # false: no new grant, and live ones stop matching
max_minutes = 480   # only lowers the 8 h cap
```

## How it works

Neil already starts a local claude with a per-session settings file (0600, in Neil's 0700
data folder, removed at session end; never under `~/.claude`, the repository or the
worktree). That file gets two synchronous hooks for MCP tools (matcher `mcp__.*`), both
running `neil hook-grant`:

| Hook | What `neil hook-grant` does |
|---|---|
| `PreToolUse` | Asks Neil if a live grant matches this call. Prints `{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"allow"}}` only on a match. |
| `PermissionRequest` | Tells Neil which call waits on a prompt (for the dialog). Never prints anything. |

The helper reads the hook JSON on stdin, sends one line to Neil's grant socket
(`<data dir>/hooks/grant.sock`, 0600) with the session id and nonce from its environment,
and waits at most 300 ms in all. Neil down, no socket, a wrong nonce, a slow or odd
reply: it prints nothing and exits 0, so Claude Code shows its normal prompt. It never
prints a deny and never changes the tool input.

Why `PreToolUse` carries the allow, verified with claude 2.1.345 (`claude -p`, an MCP
server, hooks in a `--settings` file):

| Case | `PermissionRequest` allow | `PreToolUse` allow |
|---|---|---|
| Hook in a `--settings` file runs for an MCP prompt | yes | yes |
| No rule: the call runs without a prompt | yes | yes |
| User `deny` rule | denied (hook not run) | denied (hook not run) |
| User `ask` rule | **allowed** (the hook overrides the ask) | prompt shown (the ask wins) |

So the allow is a `PreToolUse` decision: the user's and the organisation's `deny` and
`ask` rules always win. A `PreToolUse` allow can also cover a call that would not have
prompted; that changes nothing for that call but counts a use.

The nonce authenticates the **session**, not the hook: claude's tool processes inherit
the same environment, so a process of the session could report a different "waiting call".
That is why a grant is only made when the session's screen shows, as the pending prompt,
that tool's MCP prompt (its `(MCP)` title starts with the server name, option 2 names the
server, option 1 is exactly "Yes") with each pinned value on its own `name: value` row of
the prompt block, not just anywhere in the transcript. Otherwise Neil makes no grant and
leaves the prompt to you. The grant socket serves at most 32 connections at once, each
bounded by 300 ms; a flood only makes prompts appear (fail closed).

Matching runs in memory on the orchestrator, off the UI thread. Stored per grant: tool
name, pinned pointers and values, times and counts. Pinned values pass the redactor; a
value it flags cannot be pinned. Unpinned arguments are never stored or logged, and the
waiting call is held in memory only with its pinnable values.
