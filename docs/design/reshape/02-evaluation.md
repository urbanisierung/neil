# Reshape, round 2: evaluation

Builds on [01-study.md](01-study.md). Each section ends with one decision. Decisions feed
[03-plan.md](03-plan.md). Scores are 1 (bad) to 5 (good).

## E1. Who renders terminals

Requirements from the owner: fast, no flicker, history kept and shown on reopen, quick prompt paste,
"don't reinvent the wheel".

| Option | Speed, flicker | History after restart | Paste and read from Neil | Cost to build and carry | Binary | Sum |
|---|---|---|---|---|---|---|
| A. Keep own widget (Blitz + `term_paint`) | 1 | 1 | 5 | 1 | 2 | 10 |
| B. Embed a core (libghostty-vt, alacritty_terminal) in own paint | 2 | 1 | 5 | 2 | 2 | 12 |
| B2. Webview + xterm.js | 4 | 1 | 5 | 3 | 4 | 17 |
| C. Launch the user's terminal directly, no multiplexer | 5 | 1 | 1 | 5 | 5 | 17 |
| **D. tmux holds sessions, user's terminal attaches** | 5 | 5 | 4 | 4 | 5 | **23** |
| D2. zellij or wezterm mux instead of tmux | 5 | 3 | 3 | 3 | 5 | 19 |

Reasons:

- A and B leave painting in Neil. Painting is where the cost is (study 2.6). B swaps only the parser.
- B2 is the honest "browser terminal" answer, but it still gives no history and makes Neil own a
  terminal UI.
- C cannot read output or paste: ghostty has no send-text or get-text.
- D gives persistence, scrollback, paste (`load-buffer` + `paste-buffer -p`), read (`capture-pane`) and
  logging (`pipe-pane`) from one widely installed tool. The terminal app only draws.
- D2: zellij resurrection re-runs commands; wezterm persistence ties the owner to one terminal.

What D costs:

- tmux is required for terminal-backed activities (Linux, macOS). Windows has no tmux: see risk R5.
- Opening an activity switches windows. Mitigation: a read-only text preview and a paste box inside
  Neil cover "glance and nudge" without a switch.
- A reboot ends tmux sessions. Mitigation: `pipe-pane` log per activity; on reopen Neil starts a new
  session that first prints the tail of the log; Claude sessions restart with `claude --resume <id>`.
- Session state (needs you, running) no longer comes from PTY bytes. It comes from Claude hooks
  (`Notification`, `Stop`), which Neil already installs, and from `capture-pane` text for opencode.

**Decision E1: option D.** Neil uses a private tmux server (`tmux -L neil`), so the owner's own tmux is
untouched. Terminal app is a setting: Ghostty default, WezTerm, kitty, or a custom command with
`{attach}`. `neil-vt` engines, `term_paint.rs`, `term_html.rs`, `terminal.rs`, `holder.rs` and the
terminal-latency patches in `vendor/` leave the build.

## E2. GUI stack for the remaining UI

After E1 the UI is lists, forms and a palette. About six screens.

| Option | Design quality | Risk of flicker or lag | Accessibility | Carry cost (pins, patches) | Binary | Reuse today | Sum |
|---|---|---|---|---|---|---|---|
| **Blitz, slimmed** | 5 | 3 (unmeasured) | 4 | 2 | 3 | 5 | **22** |
| egui | 3 | 5 | 4 | 5 | 5 | 1 | 23 |
| System webview (wry) | 5 | 4 | 5 | 3 | 5 | 3 | 25 |
| Hand-rolled wgpu | 3 | 5 | 1 | 1 | 5 | 1 | 16 |

The sums are close, so the deciding facts are these:

- The prior verdict for Blitz was about migration cost for 40 views. That argument is gone. A new small
  UI costs about the same in any of the top three.
- The owner's flicker has no measured cause. If it is the terminal widget's empty scene or its present
  mode patch, it disappears with E1. If it is whole-window repaint on hover, it stays, in a milder form.
- A webview scores highest on paper, but it adds WebKitGTK on Linux as a runtime dependency and a
  second process model. That is a big move to make on an unmeasured guess.
- egui is the safest renderer, but "best possible design" for settings and lists is harder without CSS.
- Blitz keeps the theme (`neil.css`), AccessKit, the screenshot test harness and the build as it is.

**Decision E2: keep Blitz for the new UI, with a measured exit.**

1. Phase 0 spike: the new Home screen with 200 rows on the owner's machine with a real GPU. Budgets:
   no visible flicker on pointer move, frame p95 ≤ 8 ms on hover and scroll, input-to-paint p95 ≤ 50 ms.
2. If the spike fails, switch to the system webview. The new UI code is split so this is cheap: a
   toolkit-free view-model crate, and a thin render layer. `proposal.html` is already the reference
   markup and CSS.
3. The decision is re-checked at the end of Phase 2 with the full UI.

The hand-rolled option and the wgpu grid plan from `docs/design/native/03-plan.md` (P2, P3) are closed.

## E3. Domain model

| Option | Fit | Migration risk | Sum |
|---|---|---|---|
| Extend `session_group` to hold other kinds | 2 | 3 | 5 |
| **New `project` and `activity` tables; old tables become sources** | 5 | 4 | **9** |
| Projects in TOML config | 2 | 4 | 6 |

**Decision E3:** new tables, in SQLite, local only.

- `project(id, name, created_at, last_activity_at, archived)`.
- `activity(id, project_id NULL, kind, title, account, repo, branch, ext_ref, state, meta_json,
  created_at, last_activity_at)`. `project_id NULL` means Unsorted.
- `kind`: `cloud`, `local`, `terminal`, `opencode`, `pr`, `slack`, `watcher`.
- `ext_ref` is the stable outside id: cloud session id, Claude session uuid, tmux session name,
  `owner/repo#n`, Slack thread URL.
- `activity_event(activity_id, at, kind, text)` for "last activity" and the notification log.
- Existing tables (`sessions`, `ext_prs`, `subscriptions`) stay as data sources. Old data is not
  migrated into projects and not deleted.
- Auto-link rule: a discovered branch or PR of a cloud session joins that session's project.

## E4. Accounts

**Decision E4:** an **account** is today's profile, renamed in the UI and narrowed to: name, Claude
config dir, optional `gh` config dir. Kept: cleared child environment, per-login polling.

- Add-account flow: name and folder in Settings, then Neil opens a terminal that runs
  `claude auth login` with that `CLAUDE_CONFIG_DIR`. Neil only checks `claude auth status` afterwards.
- Each repository has a default account. Each activity records its account. Home can filter by account.
- No token is read at any step.

## E5. Discovery scope

**Decision E5:** discovery shows only sessions whose repo is in `[[repos]]`. Rows with no repo are
hidden unless started from Neil. This fixes pain (a). New sessions land in **Unsorted** with a
suggested project (same repo, then same branch prefix). Nothing is filed without a click, except the
auto-link rule in E3.

## E6. Cloud sessions: attach becomes send

**Decision E6:** remove live attach from the UI. Add **Send**: a new closed command shape that runs
`claude -p --cloud <id>` with the account's environment and the message on stdin. It returns when the
message is queued. The reply appears on the next poll through the existing transcript read. Also keep:
"Open in browser" and "Continue locally" (teleport, with E7 checkout).

Check in Phase 0: the command works for both of the owner's accounts, and stdin carries the message.

## E7. Checkout on open

Hard rule in tension: "no side effects" on a shared repo.

| Option | Convenience | Safety | Sum |
|---|---|---|---|
| Always `git switch` in the main checkout | 5 | 1 | 6 |
| Always a worktree | 3 | 5 | 8 |
| **Switch when the tree is clean, worktree when dirty** | 5 | 4 | **9** |

**Decision E7:** the third option, as a setting with those three values. Never stash, reset or discard.
`git fetch origin <branch>` first. Worktrees live under Neil's data dir. Runs off the UI thread with a
timeout; failure shows the git message and offers "Open without checkout".

## E8. Watchers

**Decision E8:** a watcher is an activity backed by a subscription. Add kind `command` to
`neil-subscribe`:

- argv (no shell), working dir, interval (minimum 15 s), timeout (default 20 s), cleared environment
  plus allowlist, output redacted and capped at 64 KB.
- Condition: `lines >= n`, `contains`, `regex`, `changed since last run`, `exit code != 0`.
- Notify on the rising edge only, through the existing OS notification path.
- Created, edited, paused and tested from the UI and the CLI. Stored in the database, hot-reloaded.
- A command watcher runs what the owner typed, as the owner. It is never created from repo files or
  from text Neil read. A plan from Claude that contains one shows the full argv before Create.

Slack thread watchers use the existing `claude` connector kind (minimum 300 s), or a command watcher
with a Slack CLI the owner registers (60 s possible). PR watchers use the existing `github` kind.

## E9. AI-first project start

| Option | Safety | Build cost | Power | Sum |
|---|---|---|---|---|
| Start a free Claude session with shell access to `neil` | 2 | 4 | 5 | 11 |
| **Planner returns a typed plan; Neil shows it; Neil executes** | 5 | 3 | 4 | **12** |
| MCP server only | 3 | 3 | 4 | 10 |

**Decision E9:**

1. `neil plan "<prompt>" --json` runs `claude -p` with no tools and a JSON schema. Input: the prompt,
   the list of accounts, repos and saved prompts (names only). Output: steps of a closed set:
   `create_project`, `start_cloud`, `start_local`, `open_terminal`, `start_opencode`, `add_pr`,
   `follow_slack`, `add_watcher`.
2. The UI shows the plan as a checklist. Nothing runs before **Create**.
3. Neil executes the ticked steps with the same code paths as the manual buttons.
4. Later: `neil mcp` exposes the same step set to running sessions, each call confirmed in the UI.

The planner sees no file contents and no secrets. A bad plan can only propose steps the owner can read.

## E10. Prompts

**Decision E10:** saved prompts are text files in `~/.config/neil/prompts/`. Each can attach
automatically to new Claude sessions, new terminals, or nothing. Variables: `{project}`,
`{activities}`, `{repo}`, `{branch}`. Delivery: first argv for a new Claude session; bracketed paste
through tmux for a running one. A paste never sends Enter unless the owner pressed Send.

## E11. Settings

**Decision E11:** the settings screen is generated from the config schema. Each schema key maps to one
control type (toggle, select, number, text, list, key capture). A test fails when a key has no control.
Mouse and keyboard both work. Changes save on edit with undo; no draft mode. Search across all keys.
Read-only state appears only when a stronger config layer sets the value, and says which file.

## E12. What leaves the product

| Leaves | Why | Size effect [E] |
|---|---|---|
| In-app terminal (`neil-vt` engines, paint, holder) | E1 | −1 to −2 MB |
| `neil-plugin` (wasmtime) | Not in the target. Watchers cover polling. | largest single cut |
| `neil-workflow`, `neil-rules` (CEL) | Watchers and fixed attention rules replace them | −1 MB or more |
| `neil-anu`, `neil-narro` | Off-topic | small |
| Ledger, Diary, Feed, Board, Stage, lenses, queue, charts | Replaced by Home | −3 to −5 MB of views |
| Web surface (`web.rs`, axum) | Not needed; returns only if E2 falls back to a webview | small |

Removal is by cargo feature first, so it can be reverted. Deletion follows after the owner signs off
Phase 2. Expected binary: well under the gate. The plan proposes lowering the gate after Phase 2; it
never raises it.

## E13. Shortcuts

**Decision E13:** nine bindings, all rebindable: palette, new project, new terminal, new local session,
open, send, paste prompt, settings, back. Arrow keys move. Everything else is a palette entry or a
visible button. No modes, no chords.

## E14. Pain points mapped to decisions

| Pain | Fixed by |
|---|---|
| a. All repos listed | E5 |
| b. Settings not editable | E11 |
| c. No checkout | E7 |
| d. Cloud attach | E6 |
| e. GitHub 404 | Changes view removed. PR activity links out. Repo and branch are checked with one `gh api` call when the PR is linked, with the branch URL-escaped. |
| f. "Cloud only" menu | One Add menu with all seven kinds |
| g. No plain terminal | E1: terminal is an activity kind |
| h. Local Claude errors | New single start path through tmux; Phase 0 reproduces the error first |
| i. Dead hover | Rule: no hover style without an action. Checked by a test over the view tree. |

## E15. Risks

| # | Risk | Likelihood | Effect | Answer |
|---|---|---|---|---|
| R1 | Blitz still flickers or lags without the terminal | medium | Phase 2 slips | Phase 0 spike on real hardware; webview fallback kept cheap |
| R2 | `claude -p --cloud` or the stream-json list channel changes | medium | Send or discovery breaks | Version probe in doctor; `gh` discovery fallback already exists |
| R3 | Slack at 60 s needs a token Neil must not hold | high | Slower Slack checks (300 s) | Owner-registered Slack CLI as a command watcher; say so in the UI |
| R4 | Window switching to the terminal feels worse than embedded | medium | Owner rejects E1 | Preview plus paste box; fast focus (≤ 300 ms); revisit B2 inside a webview if rejected |
| R5 | No tmux on Windows | certain | No terminal-backed activities on Windows | Other kinds still work; state it; WSL later |
| R6 | Auto-checkout touches a shared working tree | low | Lost work is impossible, surprise is not | Clean-tree-only switch, worktree otherwise, setting to force worktrees |
| R7 | Command watchers run arbitrary commands | by design | Misuse through planner output | Owner-typed or owner-confirmed argv only, no shell, timeout, redaction |
| R8 | Large deletion upsets other contributors' branches | medium | Merge pain | Feature-flag first, delete in one announced commit |
| R9 | Session state from hooks is less complete than from PTY bytes | medium | "Needs you" late for opencode | `capture-pane` text probe as fallback |
