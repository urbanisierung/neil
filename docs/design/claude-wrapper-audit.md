# Audit: Neil's wrapper around the `claude` CLI

Date: 2026-12-03. Checked against the real `claude` 2.1.335 (`--help` of every subcommand,
strings in the binary, real TUI screens captured in a PTY, `claude auth status`,
`claude mcp list`, `claude mcp add`). `opencode` was not installed, so its paths were read
only. macOS behaviour was derived from code and docs, not run.

Status words: **fixed** (commit), **not fixed** (why), **decision** (needs the owner),
**unverified** (no proof against a real run).

## 1. Spawn, environment, lookup

| # | Issue | Evidence | Status |
|---|---|---|---|
| 1.1 | Cloud environment choice ignored. Neil set `CLAUDE_CODE_REMOTE_ENVIRONMENT_ID`. | The string is not in the binary. The binary reads the setting `remote.defaultEnvironmentId`; `--environment` takes only `ccpool_…` and cannot be combined with `--cloud`. | fixed `4b4e080` (merged into the single `--settings` JSON; a `--settings` file path is refused instead of passing two flags) |
| 1.2 | Setup detected the cloud environment from the same variable. | Never set by claude. | fixed `de0dae1` |
| 1.3 | Setup says "Claude found", sessions say "not found". | Detection searched fallback folders; spawn used only Neil's `PATH`. | fixed `8996b95` (one shared folder list: `~/.local/bin`, `~/.claude/local`, Homebrew, volta, bun, npm-global, nvm newest first) |
| 1.4 | App started from Finder/Dock has `PATH=/usr/bin:/bin:/usr/sbin:/sbin`: no claude, node, gh, git. | Code: no login-shell import anywhere. | fixed `abb7f8c` (reads `$SHELL -ilc` once, 3 s limit, re-executes itself with the merged PATH; only when stdin is no terminal and PATH is minimal). Unverified on a real Mac. |
| 1.5 | `claude_bin = "~/…"` passed doctor, failed at spawn. | Doctor expanded `~`, spawn did not. | fixed `8996b95` |
| 1.6 | PTY child had no UTF-8 locale when Neil had none. | Finder launch has no `LANG`. | fixed `51cc39d` (TERM/COLORTERM come from the spawn session's `3ccbab1`) |
| 1.7 | API key, Bedrock/Vertex, `CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_BASE_URL` cannot reach a session; `SSH_AUTH_SOCK` is dropped for local sessions. | `profile.rs` scrubs every `ANTHROPIC_*`/`CLAUDE_*` and refuses them in `local_env`. | decision: the scrub is a documented security rule. Options: a per-profile allowlist for these names, or values from the secret store. |
| 1.8 | Install hint was `npm install -g @anthropic-ai/claude-code`. | Real `claude doctor` warns about a leftover npm install. | fixed `ed7a838` (native installer) |

## 2. First-run and blocking screens

| # | Issue | Evidence | Status |
|---|---|---|---|
| 2.1 | Theme picker, trust-folder dialog, "Press Enter to continue", login were not recognised; the session sat until the stall timer. | Captured screens `theme`, `trust`, `after_theme`; probe returned nothing. | fixed `ef43e08` (probe), wiring: see section 9 |
| 2.2 | Enter on the trust dialog picks its default "No, exit": claude exits 1. | Reproduced with the real CLI. | Prompt is no longer typed (spawn session, `3ccbab1`). The dialog is now surfaced as needing the user (2.1). |
| 2.3 | Cloud-only dialog "Let cloud sessions use this machine's MCP servers?" and the bypass-permissions consent dialog. | Strings in the binary; not captured. | unverified, not handled specifically. They are numbered or Enter dialogs, so the generic probes may catch them. |
| 2.4 | Terminal queries got no reply. | Captures: at startup claude sends `OSC 11;?`, XTVERSION, kitty `ESC[?u`, `ESC[?2026$p`, `ESC[16t`, `ESC[?1016$p`, each group closed by DA1. | fixed `7fe475e` (replies from the PTY reader with its own cursor; kitty and pixel-size queries stay unanswered on purpose, DA1 closes them) |

## 3. State detection from the screen

| # | Issue | Evidence | Status |
|---|---|---|---|
| 3.1 | Real permission dialogs missed whenever an option label wraps (always at 120 columns for Write prompts). | Real dialogs have no box; Ink breaks labels itself. Captures at 100 and 120 columns gave no decision, 200 columns worked. | fixed `163ffc2` |
| 3.2 | AskUserQuestion menus never detected. | Description rows and a rule inside the option list. | fixed `163ffc2`, test `8389d39` |
| 3.3 | Test fixtures were hand-made with old wording, so the suite passed while real use failed. | Compared with captures. | fixed: real 2.1.335 captures are fixtures now (`crates/neil-vt/tests/screens/real-2.1.335/`) |
| 3.4 | No "turn finished" signal: an interactive claude never exits, so a finished session stayed "working" for 15 min, then "stalled". | Real footer shows `esc to interrupt` only while working; `✻ … for …` line when done. | fixed `ef43e08` (probe), wiring: section 9 |
| 3.5 | Context %: `N% until auto-compact` (the default indicator) not matched; first match on screen won, so model prose could win. | Templates in the binary. | fixed `88a7df4`. `auto-compact next` is read as 100 % used: a guess. |
| 3.6 | `/context` parser dropped `(<0.1%)` rows and the model name. | Real `/context` capture. | fixed `bd4d82c` |
| 3.7 | Claude draws in the alternate screen: Neil has no scrollback, search finds only the visible screen. | `ESC[?1049h` in every capture. | not fixed. Needs the transcript (`~/.claude/projects/<proj>/<uuid>.jsonl`) with `--session-id <uuid>`; a feature, see 6.2. |

## 4. Session ids and claude.ai links

| # | Issue | Evidence | Status |
|---|---|---|---|
| 4.1 | A URL wrapped at the right margin gave a truncated id, stored forever (first wins). | `screen_text` joins rows with newlines; ids of 8+ characters were accepted. | fixed `e24e342`, `185604f` |
| 4.2 | Local sessions took any claude.ai session URL the agent printed as their own link. | Harvest ran for every claude session. | fixed `e24e342` (cloud only) |
| 4.3 | Real ids may contain `-`/`_` and start with `cse_`. | Regexes in the binary. | fixed `048c6b2` |
| 4.4 | What `claude --cloud` prints on a successful create was not captured. | Real capture (logged in): `Created cloud session: <title>` / `View: https://claude.ai/code/session_…?from=cli&m=0` / `Resume with: claude --teleport session_…`, then exit 0. | fixed: exit 0 after create is state `in_cloud`, not done; fixture test with that output |
| 4.5 | A cloud session gave no progress, result or PR back. | Create does not stay attached; `--cloud <id>` attach is account-gated ("not enabled for your account"); no CLI status/transcript command. | fixed: result via GitHub search for the session id (`gh_pr_search`, state `cloud_pr`, notifies); Teleport; Attach hidden per profile once refused, never retried. See `docs/CLOUD_FOLLOW.md`. Unverified: GitHub search matching the id in the PR body link. |

## 5. Exit, stop, restart

| # | Issue | Evidence | Status |
|---|---|---|---|
| 5.1 | A session the user stopped showed "done". | claude exits 0 on hangup; exit 0 was checked before "terminating". | fixed `c4311fd` |
| 5.2 | Failure reason lost (only `{"code":1}`). | Real errors are on screen. | fixed by the spawn session (`3ccbab1`) |
| 5.3 | One blocked PTY write froze every session. | Blocking write under the shared map lock. | fixed `c360fc6` (writer thread per session, 4 MB queue) |
| 5.4 | After a Neil restart every session is "lost"; leftover processes keep running. | `recover()` clears the pid. | fixed `cf5c909`..`1be81a4`: leftover sessions are never killed; `recover()` marks each `resumable` or `not_resumable` with a reason and keeps the record. Process start time is read from `/proc` (Linux only). |
| 5.5 | No resume or re-attach. | CLI offers `--session-id`, `--resume`, `--cloud <id>`; Neil uses none. | fixed `df9f75d`..`1be81a4`: local claude sessions start with `--session-id`; resume offered by a start-up toast, a palette entry and `neil sessions list|resume`. Unverified against a real claude: repeated `--resume` of the same id. |

## 6. Login, profile, MCP detection

| # | Issue | Evidence | Status |
|---|---|---|---|
| 6.1 | Login check looked for `.credentials.json`, which macOS never has (Keychain). | Docs; real `claude auth status` prints JSON and exits 0/1. | fixed `bd77a74` |
| 6.2 | Every check used the global binary and Neil's own `CLAUDE_CONFIG_DIR`, not the active profile's. | Real CLI keeps login and MCP servers per config dir. | fixed `b0a76e7`. `neil doctor`/`init` take the profile from `NEIL_PROFILE` or `default_profile` only. |
| 6.3 | `claude mcp list` 4 s limit; unknown health shown as Connected. | Real run with one hung server took 30 s. `Pending approval`, `Disabled`, `Blocked` lines were not parsed. | fixed `8652405` (35 s off the UI thread; unknown is "not checked") |
| 6.4 | Servers added with `claude mcp add` (local scope) never seen. | Real CLI stores them under `projects["<dir>"]`. | fixed `13782fe` |
| 6.5 | Probe limits 500 ms / 1.5 s too short for `gh auth status`. | Network call. | fixed `58f28f3` (3 s / 6 s) |

## 7. PR tracking, `gh`, notifications

| # | Issue | Evidence | Status |
|---|---|---|---|
| 7.1 | PR tracking never started: nothing registered a PR. | `upsert_pr` had no real caller; `find_pr` only in tests. | fixed `230f65d` (PR links in session events; branch of a local checkout), screen links: section 9 |
| 7.2 | `gh` ran without keyring, XDG and proxy variables. | Allowlist was `PATH`, `HOME`, `GH_*`. | fixed `7a63ba8`. `GITHUB_TOKEN` stays dropped: `docs/SECURITY.md` says so. decision. |
| 7.3 | `pr.poll_failed` every minute per PR; one hung `gh` stalled all. | Code. | fixed `230f65d` |
| 7.4 | A failed toast still used up dedupe/rate budget; click-waiter threads grew without bound; no fallback without D-Bus. | Code. | fixed `a31501b`, `a43e835` |
| 7.5 | No states and no notifications at all unless the user wrote `[[state]]`/`[[attention]]` rules; setup writes none. | `Config::default()` and the setup writer. | fixed `4422b5e` (built-in defaults, used only when none are configured) |

## 8. Checked, no fault found

* `--permission-mode default` is accepted (not in the help's list, verified).
* `--cloud` followed by `--settings` parses.
* Process-tree stop with `ps -A -o pid= -o ppid=` plus group kill works on Linux and macOS.
* Probes use null stdin, kill and reap on timeout; killing `mcp list` leaves no orphan.
* Setup, integrations and web run probes off the UI thread.
* `gh` argv shapes.

## 9. Wiring of the screen signals, GUI state, workflows

| # | Issue | Evidence | Status |
|---|---|---|---|
| 9.1 | GUI kept a failed cloud session as "pending". | The status was Failed and the GUI did refresh; the state rules had no rule for `session.failed`, and an error exit became grey "done". | fixed `0f7083d` (red `failed` state, keyed on `session.status == "failed"` so a user stop is never "failed") |
| 9.2 | Blocking screens and finished turns never reached the state rules. | Section 2.1, 3.4. | fixed `0ea39da`: `vt.blocked {kind, summary}`, `vt.blocked_cleared`, `vt.working`, `vt.idle {turn_done}`. A blocked or idle session is never reported as stalled. |
| 9.3 | PR links a cloud session prints were never recorded. | Section 7.1. | fixed `09ccf12` (`session.pr_url`, wrap-safe, once per link) |
| 9.4 | Workflow `claude` step never completed: it waited for the process to exit, which an interactive claude never does, so every step ran into the 30 min limit. | `kinds.rs` polled for "ended". | fixed `2e97d72` (the step succeeds on a finished turn and stops its session; a pending prompt or blocked screen is not completion) |
| 9.5 | On step timeout or cancel the session keeps running. | `docs/WORKFLOWS.md` documents this. | fixed `b8e55e4`: a step `timeout` terminates the step's session, then fails the step. Cancel and `max_runtime` keep the documented behaviour. |
| 9.6 | Exit reason sometimes empty. | `tick()` read the screen before it saw the exit (failed 1 run in 3). | fixed `8868e05` |

## 10. Open decisions

1. Let sessions inherit API-key / Bedrock / Vertex / base-URL variables and `SSH_AUTH_SOCK` (1.7).
2. Pass `GITHUB_TOKEN` to `gh` (7.2). `docs/SECURITY.md` line 32 still says "PATH, HOME, GH_* only"; the list is now longer.
3. ~~Stop leftover processes after a restart; resume~~ decided: never kill, offer resume (5.4, 5.5). Still open: process start time on macOS/Windows.
4. ~~Stop a workflow step's session on timeout~~ decided and done (9.5).
5. ~~Built-in defaults~~ decided: OS notifications only for `needs_me` and `failed` (`09df9d1`). Unknown `notify` channels are a warning, not an error (`d7fee77`). Compact moved to `Ctrl+Shift+M` (`add7950`).
6. A separate "not checked" status for integrations instead of "needs setup" (6.3).

## 11. Unverified

* Everything macOS: Finder PATH import, Keychain login through `claude auth status`, PTY buffer size.
* A real cloud create or attach (needs a login): what `--cloud` prints, the id format on screen, the MCP consent dialog, whether create stays attached, re-attach to a finished session, `--teleport` dialogs in Neil's PTY (`docs/CLOUD_FOLLOW.md`).
* The login screen patterns (`select login method`, `paste code here`): no capture.
* `auto-compact next` read as 100 % used.
* opencode: not installed here; its paths were read only.

## 12. How the screens were captured

The real CLI ran in tmux and in a Python PTY with an empty `HOME`. This container's network
proxy answered model requests without a login, so about five one-line prompts were sent to
reach real permission, Write and AskUserQuestion dialogs. No login was made and no cloud
session was created. Captures: `crates/neil-vt/tests/screens/real-2.1.335/`.
