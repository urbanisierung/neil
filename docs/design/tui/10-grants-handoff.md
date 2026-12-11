# 10 Handoff: lane `tui8-grants` (session grants, E9)

Branch `stage/tui8-grants` from `stage/tui8-eval` (b1fff00). User doc: [`docs/GRANTS.md`](../../GRANTS.md).

## Step 1: verified facts (claude 2.1.345, 2026-12-11)

Test rig: `claude -p` and an interactive `claude` in tmux, a stdio MCP server with one tool
(`mcp__demo__post {channel, text}`), hooks in a `--settings` file, `--permission-mode default`.

| [I] in round 2 | Result |
|---|---|
| A `PermissionRequest` hook in a `--settings` file runs for an MCP tool prompt and its `allow` is honoured | **True.** stdin holds `hook_event_name`, `tool_name`, `tool_input`, `session_id`, `permission_mode`, `mcp_server`. |
| A user `deny` rule still wins | **True** for both forms: the hook is not even run. |
| A user `ask` rule still wins | **False for `PermissionRequest`**: its allow overrides the ask (the call ran). **True for `PreToolUse`**: after a `PreToolUse` allow the ask rule still prompts (docs: "deny and ask rules are still evaluated regardless of what the hook returns"). |
| Interactive MCP prompt | `<server> — <Title> (MCP)`, arguments as `name: "value"`, menu `1. Yes` / `2. Yes, and don't ask again for …` / `3. No`, footer `tab to amend · ctrl+x r to report unwanted prompt · esc to cancel` (already a known anchor footer). |

Decision: **`PreToolUse` carries the allow** (matcher `mcp__.*`), so user and organisation
`deny`/`ask` rules always win. `PermissionRequest` (matcher `mcp__.*`) only reports the
waiting call for the dialog and never prints. Cost: a `PreToolUse` allow can also cover a
call that would not have prompted (no change for that call, one use counted); each MCP call
runs the helper once (sub-millisecond answer while Neil is up).

## What shipped

- Engine `neil-orchestrator::grants`: `Spec::build` (exact tool, 1..16 pins, scalar values
  up to 200 bytes, redactor check, duration capped by `cap_minutes`, use limit), exact
  matching on JSON pointers (same type and value), in-memory list, pending call per session
  (pinnable values only), events `grant.created|used|revoked|expired` (no unpinned value),
  expiry tick (5 s), end with the session, restart load.
- Grant socket `<data>/hooks/grant.sock` (stream, 0600, in the 0700 hooks dir; the datagram
  socket stays one-way). One line request, `allow\n` / `no\n` reply, 300 ms budget per
  connection. Nonce compared in constant time; session must be a live claude session of
  this run.
- `neil hook-grant` (`apps/neil-desktop/src/cli.rs`): no runtime, no config, reads stdin
  (64 KiB cap) and the three env vars, prints only the `PreToolUse` allow, always exits 0.
- Two hook entries in `claude_hooks.rs` (synchronous, `timeout: 2` as claude's backstop).
- Storage: migration `0031_session_grant.sql` (+ down), `neil-storage::grants`.
- Gate: `Verb::Grant`, local-only like `send_cloud`.
- Config: `grants.enabled` (default true), `grants.max_minutes` (default/cap 480).
- TUI: `G` dialog (no text field: pins with `Space`, duration and use limit with `←/→`,
  `Ctrl+S` creates and answers "Yes" once), `d` revokes in the dialog's grant list, row
  glyph `⚿` (Warning role), Details lines, Allow lens section, Ctrl+K
  "grants: revoke all". Cloud and opencode sessions say why not.
- Docs: `GRANTS.md`, `SECURITY.md` row, `CAPABILITIES.md` / `CONFIG.md` (generated),
  schema, CHANGELOG line.

## Deviations and cuts

- `d` revokes inside the `G` dialog's list, not as a Details-lane key: Details keys and a
  local session's terminal pane stay unchanged. Details shows the grants as text and names
  `G`.
- Status chip `⚿ n`: not added. `views/status.rs` and the chip row are `tui8-look`'s; the
  row glyph and `grants::GLYPH` are here. Wire the chip when both lanes are merged.
- First-use toast: not added; `grant.used` carries `"first": true` on the first use so the
  toast layer can pick it up.
- Restart: a session kept across a restart has no hook nonce in the new run, so its grants
  can never match; they are deleted on load and reported (`grant.expired`, reason
  `restart`) instead of being shown as live.
- Settings lens: one section row (`grants.`) in `views/lens/settings.rs`; the guard test
  needs a section for every schema key.
- `typing.rs`: no rows; the dialog takes no text (duration and use limit are choices).

## Shared touch points used

`lanes/mod.rs` (one `G` arm, `Msg::Grants`, `State.grants`, modal routing, Ctrl+K id, one
`grants::want` call in `want_refs`), `lanes/view.rs` (`mark_rows`, `details`, overlay,
footer/active checks), `home/store.rs` (4 default methods), `home_store.rs` (impl),
`lens/allow.rs` (section + refresh on open), `lens/settings.rs` (one row), `neil-ui`
`keys.rs` (`G` hint, `GRANTS` table, `GRANTS_REVOKE_ALL`), `menu.rs` (one id),
`orchestrator.rs` (field, `pub(crate)` on `Live.agent`/`vt`/`allow`/`recovered`, one call
at session end, one loop in `run`), `hooks.rs` (`grant_sock`), migration-count literals in
`neil-storage` tests (30 → 31; another lane adding 0031 must renumber).

## Tests

`neil-orchestrator/tests/grants.rs` (fake hook client against a running orchestrator:
match, one value differs, other type, missing, other tool, `PermissionRequest` never
answered, other session, wrong nonce, revoke, expiry, use limit, Web/Remote refused, no
pin, unseen value, wildcard, over cap, token-shaped value, config cap and off, session end,
no unpinned value in rows or events, nothing in the worktree, helper silent on no socket,
silent listener, late reply, odd replies), unit tests in `grants.rs`,
`neil-board/tests/gate.rs::grant_is_local_only`, `neil-backend/tests/hook_args.rs`,
`neil-storage` unit + up/down test, `neil-tui/tests/lanes_grants.rs` (snapshots
`lanes_grants/` at 80x24, 120x40, 200x60).

## Second review (opus, independent)

No high-severity finding. Fixed: (1) "Yes once" and creation read only the prompt block
(`grants::prompt_shows`: one `(MCP)` title starting with the server, option 2 naming the
server, each top-level pin its own `name: value` row), and the check now runs **before** a
grant is made, so a stale pending call (a Bash prompt under an old MCP line) makes no grant
and types nothing; (2) the nonce authenticates the session, not the hook (tool processes
inherit it), so a spoofed "waiting call" is refused by the same screen check (documented);
(3) the grant socket serves each connection on its own task (at most 32), the client's
`connect` runs on a thread under the 300 ms budget; (4) stored rows are checked again
(`max_uses` must convert, `created_ms <= now`, span within the configured cap); (5) a
lowered `grants.max_minutes` also shortens live grants; (6) with grants off the waiting
call is not kept; (7) pointers walk objects only. Not changed: (8) the socket file is
replaced on start; the data dir is already locked to one Neil.
Limit kept: two tools of one server with the same title and the same pinned values cannot
be told apart on screen; the pending tool name must still equal the grant's.

## Kit gaps

None new.
