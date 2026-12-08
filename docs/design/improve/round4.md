# Improve study — round 4 (attack the big designs)

Reads `round3.md`. Two agents: adversary (Fable) against K1 hooks, K2 PTY
holder, K4 allow rules and startup; live probe of hooks on claude 2.1.339.

## 1. Hook probe (observed, claude 2.1.339, temp cwd, per-process `--settings`)

| Fact | Result |
|---|---|
| `--settings` hooks fire | Yes: SessionStart, UserPromptSubmit, PreToolUse, Stop (in `-p`) |
| Notification | Not fired in `-p`; docs: types `permission_prompt`, `idle_prompt` (~60 s), interactive only → **must be tested in a PTY before build** |
| Overhead of 5 hooks | Below noise (run-to-run ±300 ms on a 1.4 s run) |
| Blocking | Hooks are synchronous by default; `"async": true` exists → use it; then a hook can never block claude |
| Exit codes | 0 = no decision; 2 blocks on UserPromptSubmit / PreToolUse / Stop → helper must always exit 0 |
| Merge | Docs: hook entries merge across settings levels (not verified with user hooks) |
| Policy | `allowManagedHooksOnly` turns ours off; `--bare` skips hooks |
| argv | Inline JSON is world-readable in `ps`; a file path shows only the path |
| stdin | Carries `prompt`, `tool_input`, `last_assistant_message`, `transcript_path` → helper must not read or forward them |

Decision changes vs round 2 D1: settings as a **0600 file in the data dir**
(not inline); hooks declared `async`; subscribe to **Stop, Notification,
UserPromptSubmit** only (no PreToolUse); a Stop hook gives idle in < 1 s
(today 10–15 s) even if Notification proves unusable.

## 2. Attack results

### K1 hooks — keep, wake-only

| Hole | Mitigation |
|---|---|
| Any same-user process forges a datagram | Datagram only triggers `probe_one`; never sets state, never answers. Socket 0600 in the 0700 data dir. Per-session 128-bit nonce in child env, not argv. Rate limit per session |
| Helper sees secret env / stdin | Reads session id + nonce + event name only; no logging |
| Helper slows claude | `async` hook; non-blocking `sendto`; no DB/config open; socket missing → exit 0 |
| User already passes `--settings` as a file | Skip the hook layer; never fail the spawn; never a second flag (`cloud_cli.rs:17`) |
| Hook silence | Never means idle; layers 1 and 3 remain |

Tests: `neil-backend/tests/hook_args.rs` (user hooks kept; file-path settings → no hook, spawn ok; no nonce in argv), `neil-orchestrator/tests/hook_forge.rs` (forged / wrong nonce / flood changes no state), `never_block.rs` + `hook_event_exits_under_20ms_with_no_listener`.

### K2 PTY holder — keep, last, flag off

Holes: breaks the documented "sessions die with the app" model; orphans after uninstall; ring buffer holds unredacted output beyond Neil's life; an input socket is a keystroke-injection path around `Gate`; protocol skew after update; `recover()` ordering.
Minimal safe form: unix only; socket 0600 + `SO_PEERCRED` uid check + nonce; version byte, mismatch → read-only attach and "resume instead"; buffer RAM only ≤ 1 MB; holder exits on child exit, socket path gone, or N hours unattached; input still passes the orchestrator guard; `neil sessions holders --stop`.
If the attach guard cannot be proven by test → **drop to resume-only** (exists today).
Tests: `holder_orphan.rs`, `holder_peer.rs`, `holder_skew.rs`, `resume.rs` (re-attach before marking lost), `never_block.rs` (dead holder socket never stalls the tick).

### K4 suggested allow rules — keep smallest form, late

The only item that widens agent authority. Attack: injected repeated asks train the counter; wildcard normalisation turns one yes into a class.
Minimal safe form: exact match only; counts only asks the **person** answered yes, on ≥ 3 sessions and ≥ 2 days; hard deny-list wins (network, `rm`, `git push`, `gh` writes, interpreters, pipes, `;`, `&&`, `$(`, paths outside the repo); read-only tool classes first; stored in Neil config by canonical repo root; shown at spawn with one-key revoke; local only; never in `.claude/`.
Tests: `neil-core/tests/allow_rules_narrow.rs`, `neil-orchestrator/tests/allow_suggest.rs`.
The suggestion surface is UI → **after Stage**. Engine counting can start earlier but has no user value alone → schedule whole item after Stage.

### Startup — keep

Before first frame, `start_ready` (`main.rs:1184`) awaits in series: `recover()` (full `list_sessions` + per-row writes), `sessions::announce` (second full scan), sources, subscriptions, plugins, workflows, then hub + GUI.
- Move after first frame: announce, update check, sources, subscriptions, plugins, workflow discovery, web serve.
- `recover()` off the frame path but before any spawn: gate spawning on a `recovered` flag; one SQL pass over live statuses instead of all rows.
- Keep before frame: data-dir lock, config validation, PATH re-exec (`local.rs:412`) — cache the login PATH to skip the shell.
- Target: **≤ 500 ms empty, ≤ 650 ms @2000** (today 740 / 1,340). Gate: `perf-probe.sh` budgets lowered to these × 1.5; test `no_spawn_before_recover`.

## 3. Order from the adversary (engine items)

| # | Item | Size | Model | Gate |
|---|---|---|---|---|
| 1 | `blocked_children` fact | S | Haiku | unit tests in `state.rs` |
| 2 | `NoCommentByMe` + `[schedule] host` | S | Sonnet | `write_cas.rs`: duplicate never posted |
| 3 | Limit forecast | M | Sonnet | no start inside a forecast-exhausted window |
| 4 | Startup deferral | M | Fable | ≤ 650 ms @2000; recover-before-spawn |
| 5 | Hooks, wake-only | M | Fable | local detection p95 ≤ 1 s; forge test |
| 6 | Allow rules | M | Fable | zero suggestions from unanswered asks |
| 7 | PTY holder | L | Fable | restart keeps session; zero holders 60 s after child exit |

## 4. Dropped in round 4

| Idea | Reason |
|---|---|
| Inline `--settings` JSON | Visible in `ps` to all users |
| PreToolUse hook | Fires per tool call; no state value beyond Stop/Notification |
| Hook as state source | Forgeable → wake hint only |
| Allow-rule wildcards / command classes | One approval must not become a class |
| Holder ring buffer on disk | Secrets at rest |
| Synchronous hook with 20 ms budget | `async` removes the risk entirely |

## 5. Open for round 5

Draft PLAN.md; check every phase against the S14 file list and the four hard
rules; check phase order for hidden dependencies.
