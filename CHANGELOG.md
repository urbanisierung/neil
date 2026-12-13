# Changelog

All notable changes to this project are documented here.

## [Unreleased]

- Mention inbox (docs/design/tui/18-mention-handoff.md, off by default: `[mentions] enabled`, `user_id`, `handle`): one `claude -p` search run per poll for all channels by your Slack user id; Neil checks the text locally for `<@id>` or your handle, so a result without it shows as `unverified` and never notifies. Slack threads are one `@` row each (`o` link, `d` done, `b` snooze, `s` session with editable brief, `r` reply typed by you). Duplicates by `(channel, ts)` are one row; disabled means zero runs; a daily run cap applies. Leader instance only.

- Terminal UI: cascivo-tui 0.5.0. The merged-PR purple uses the kit's per-palette 256-colour index (`with_custom_at_for`). The kit's footer and text fields were re-checked: `Ctrl+U/K`, selection and word wrap now exist there, but Neil's loop does not forward paste, mouse or the hardware cursor to a kit field, and the footer would lose one cell next to the usage strip, so Neil keeps its own. No visible change. Details: docs/design/tui/18-fields-handoff.md.
- Terminal UI: cascivo-tui 0.5.0. Lists draw through the kit's list (its scroll, selection and keys: `g`/`G`, pages, arrows only under a text field) and the lanes tree through the kit's tree; per-row clicks still reach Neil. The `$EDITOR` hand-over uses the kit's terminal hand-over (the terminal is restored even if the hand-over fails), and the kitty keyboard check is the kit's. Neil keeps its own event loop, tree keys and row columns, because the kit loop only runs kit views. `j` on an empty list does nothing. No visible change. The gaps are in docs/design/tui/18-widgets-handoff.md.
- Review loop contract (docs/design/tui/18-contract-handoff.md, no visible change yet): shared types and ports (`neil_core::review_loop`: `LoopState`, `ThreadPort`, `SessionPort`, mocks), new config sections `[review_loop]`, `[mentions]` and `[focus]` (all off by default) and `[[repos]]` keys `cloud_env`, `cloud_with`, `needs_secrets`, all from your own config only (a project `./neil.toml` and later layers cannot set them), four notify kinds (`review_loop`, `mention`, `reminder`, `digest`) and four tables (migrations 0033 to 0036). `needs_secrets` is the one key with that word the config loader accepts, as a yes/no flag.
- Terminal UI: cascivo-tui 0.4.0. The merged-PR purple is set per theme and shows as magenta at 16 colours through the kit's own fallback (`with_custom_at` / `with_custom_for`); copy to the clipboard cuts a long selection through the kit's `clipboard_copy_truncated`. Backspace and Left cross a joined emoji (ZWJ) as one character in the note and reply fields. Neil keeps its own footer and text fields: the kit's versions still lack `Ctrl+U/K`, selection, and a protected shell-key segment (docs/design/tui/17-look-handoff.md).
- Terminal UI: uses cascivo-tui 0.4.0. Its new list, tree and event-loop features were checked again; Neil keeps its own list, tree and loop, because the kit widgets can only run under the kit's own loop, and that loop has no double click, cursor shape, synchronized output or `$EDITOR` hand-over from a view. No visible change. The gaps are in docs/design/tui/17-widgets-handoff.md.
- Project threads (docs/PROJECTS.md): `Ctrl+K` has `Follow claude.ai session link as a cloud row…` and `Teleport claude.ai session link to this machine…`; paste `https://claude.ai/code/session_…` into the field and `Enter` makes a cloud row (no process) or runs `claude --teleport <id>` in its checkout. The parser is strict (session ids only: not project or routine links, no other host, one link). The row is tagged with its project, as a link of the new kind `project` (no migration), only when clear: the Left column filter, or the one project that lists the repository of the session in focus; ambiguous or none stays untagged and asks nothing. All work is off the UI thread. Neil still cannot list a project's sessions (no public API).
- Claude Code projects (docs/PROJECTS.md): declare a project as a link in your own config, `[[project]]` with `name`, `url` (`https://claude.ai/code/…`, host `claude.ai` only), `repos` and optional `dirs`. Claude Code Projects have no public API, so Neil never lists or reads them and never reads a token. The Left column groups sessions of those repositories or folders under a `◈` project row, `Ctrl+K` has `Open project in browser` (off the UI thread) and a project filter, the `!` palette takes `project:<name>`, and `neil doctor` lists them (name, link, repos). A `./neil.toml` cannot add or change one. New capability `sessions.claude_projects`.
- Terminal UI: the cascivo-tui widgets and runtime were checked for adoption (0.3.0 is still the newest release). Neil keeps its own list, tree, text field and event loop, because the kit versions would lose row columns, mouse per row, undo, soft wrap and the hand-over to `$EDITOR`. No visible change. The gaps are in docs/design/tui/15-runtime-handoff.md.
- UI polish: the Settings section rail is a two-column grid on terminals 100 columns or wider, so every section shows at 120x40 (80x24 keeps the `↑n` / `↓n` cue). The merged-PR purple shows as magenta on 16-colour terminals (it was light blue). Folded title groups in the Left column stay folded after a restart (kept in your own prefs folder, `ui-left.toml`, as hashes only).
- Agents, open items closed (docs/AGENTS.md): Details show `Tokens` for Codex and Gemini sessions, read from their own session files (Codex rollouts, old and new layout; Gemini chat jsonl) on a job thread, counters only, never messages. Neil finds the agent's own session id from its session files (only when exactly one file fits) and resumes with `codex resume <id>` / `gemini --resume <id>`, else the latest of the folder; `[[agent]]` gains `usage` (`codex`, `gemini`, `none`) and `resume_id`. A profile can set its own program per agent: `[profiles.<p>.agent_bin]`. The demo has a Codex and a Gemini row. The old GUI Settings lists Plugins. `ext.state` events keep the newest 200 per session. The formats are checked against the agents' public source (design note 13 §3).
- The terminal UI uses cascivo-tui 0.3.0. The local copy of the kit is gone: the kit now draws focus frame titles and anchored popups itself. Text that starts with spaces keeps its indent when it wraps, so the Instances card, the usage card and the note view show their indents again. The handoff card can use up to 100 columns on a wide terminal. The purple of a merged PR is now the kit's app colour; on 16-colour terminals it shows light blue (the `●` mark is unchanged). Copy to the clipboard (OSC 52) uses the kit's helper and sends at most 74,994 bytes.
- Quick commands and watches (docs/WATCHES.md): `!` in the lanes opens a command palette for the selected project. Commands that ran there before come first, newest first, so `!` `Enter` runs the last one again; then your saved commands (`[[command]]` in your own config: `name`, `argv`, optional `project`, `cwd`, `kind = "watch" | "once"`, `parser`, `ok`, `fail` patterns), then the repository's `.neil/commands.toml` (read only, never written). A typed command runs as written, with no shell. Each command is one service row (`⇄`). Parsers turn output into the row's state: `kubectl get pods` (table, `-w`, `-o wide`, `-A`, `-o json`; `CrashLoopBackOff`, `Error`, `ImagePullBackOff` … need you; restarts counted), `kubectl rollout status`, `docker ps` / `docker compose ps` (table or JSON), and your own `ok` / `fail` regular expressions. The row shows one line (`pods · 3 pods · 2 ready · 1 CrashLoopBackOff · 1 restart`), Details a table of the worst rows. A watch that goes bad needs you and sends one notification (`session_failed` kind). Neil never reads a kubeconfig or token; watches pass `KUBECONFIG`, `DOCKER_HOST`, `DOCKER_CONTEXT`, `DOCKER_CONFIG` and `CONTAINER_HOST` through to your CLI.
- Command palette: rows of commands that run show their state glyph and reading. `Ctrl+E` edits the selected saved command (on a repo command it opens a copy for your config), `Ctrl+N` adds one, `Ctrl+D` twice deletes. Only your own config file is written, in place (comments and other lines stay), through a temporary file, on a background job.
- Watches: `every = "10s"` on a `kind = "once"` command runs it again that long after the last run ended (at least 5 seconds; no overlap; the last reading stays between runs; stops with the row). A `kubectl get pods -w` watch now drops deleted pods: every 30 seconds Neil runs the same `kubectl get pods` once without `-w` and reconciles the list. `notify = false` or `notify = "fail"` per command limits its notifications.
- Open items closed: the agent flags (Codex 0.177.3, Gemini 0.73.0, aider 0.86.2) are checked against real installs and marked in docs/design/tui/13-agents-design.md (Codex has no `--yolo`; session files and usage need a login, so they stay "assumed"). The Settings section rail shows `↑n` / `↓n` when sections are out of view. `neil doctor` lists each `[[agent]]` entry (program found, or a warning). The PTY probe's latency budgets now grow with the run's own median (with a hard cap) so a busy machine does not fail it.
- Note sync (optional, `notes.sync_dir`, off by default, docs/LANES.md): each note is also kept as a markdown file (front matter `id`, `title`, `updated`; checklist as `- [ ]`) in the folder you name. Edits in the folder are picked up in the background; if both sides changed, the newer one wins and the other text is saved as a conflict copy, so nothing is lost. Neil never deletes a file, never follows links and never writes outside that folder.
- Notes: the mouse works in the editor (click places the caret, wheel scrolls, a click on a checklist box ticks it). At 80 columns the row keeps the checklist count (`2/5`) whole and cuts the title instead.
- Other coding agents (docs/AGENTS.md): Codex CLI (`⬢`), Gemini CLI (`◈`) and aider (`◊`) run as local session rows with the session features of opencode (terminal, stall and "maybe waiting", exit, lanes, nesting). One agent table (`neil_core::agents`) says how each starts, where its prompt goes and how it resumes; `[[agent]]` in your own config changes a built-in or adds your own agent. The Agent step lists installed and configured agents and puts the project's last agent first; a missing program shows a one-line hint and cannot be picked. A failed or left-behind session resumes with the agent's own command in its folder (`codex resume --last`, `gemini --resume latest`, `aider --restore-chat-history`). Details show `Tokens —` where Neil has no usage source. Flags checked against the official docs; see docs/design/tui/13-agents-design.md.
- Notes in the lanes (`a n`): a multi-line note whose first line is the title, saved with `Ctrl+S` (at most 4 KiB, local only, never synced; text that looks like a secret is refused). `- [ ]` / `- [x]` lines are a checklist: the row tallies `2/5` and shows `✓` when all are ticked. In Details `j` `k` move by line, `Space` ticks a box, `o` opens the first `https://` address of the line (only on `o`, only `https`), `e` edits. Find matches the text. A note never needs you. `docs/LANES.md` is corrected: `a k` starts a Slack thread, the `O` key is not documented any more (no such key exists), and the hidden `slack` kind is described.
- Issues in the lanes (`a i`, mark `⊙`): a GitHub issue of the project's repository (picked from its open issues, yours first, or typed as `owner/name#12`) shows open `○`, done `●`, not planned `⊘` and `•` for a new comment; it never needs you. `s` starts a local or cloud session from it after you edit the brief (at most 4,000 characters of the body, redacted; nothing is sent before `Ctrl+S`); the session files under the issue and its tokens add up in Details. Read-only through `gh`. Subscriptions gain the conditions "review requested from me" (the PR needs you until your review is on it, announced once) and "issues assigned to me" (files issue rows).
- Workflow runs in the lanes (`a r`, mark `≫`, docs/RUNS.md): a row follows the latest GitHub Actions run of a workflow on a branch (CI, nightly, deploy), read-only. A failed run needs you until seen or a newer run is green and sends one OS notification; Details show the failed job and step, the last five runs, and `Enter` loads the failed log (64 KiB, redacted); `o` opens the run page; `s` opens an editable brief for a cloud session. New read-only shapes `gh_workflow_list` and `gh_run_list`; no re-run, cancel or dispatch.
- Services (`a d` in the lanes, mark `⇄`, docs/SERVICES.md): Neil runs a dev server, a watcher or a one-shot test run (`once: cargo test`) for an activity row, from its argv without a shell, in the project's checkout or a typed folder (`@ ~/src/widgets`). Rows show `◦ ◔ ▶ ✓ ✗ ↻`, `!` when a run failed, `⧉` when another instance runs it; Details show the folder, the port the output named, uptime and the newest 5,000 lines (redacted, in memory only). `s` start/stop, `r` restart, `b` opens `http://localhost:<port>/`, `t` start with Neil (off by default). A `keep` service restarts on failure at most 3 times. Services stop with Neil, also on SIGTERM / SIGHUP (the whole process tree); their environment is scrubbed and never stored, and Neil writes no file in their folder.
- Plugin actions on external item rows: a plugin's `[[action]]` with `kind` (an `[[activity]]` kind), `label`, an optional `key` and `write` is listed in the `.` menu of that kind's rows. Neil calls the plugin's `on-action` with the item id (no shell), off the screen's loop, with a deadline (a hung plugin is stopped; the menu waits at most 15 s). The answer, the item's new state, shows on the row at once; a failure shows in the status line and in Details. An action with `write = true` needs the `request-write` grant: without it the menu marks it "not granted" and nothing runs. The demo plugin `acme-tracker` (0.3.0) has "Close ticket" (`C`) and "Assign to me" (`A`). docs/PLUGINS.md.
- External items (`a e`, mark `⊞`): a plugin with the new capability `activities` (API v2, `[[activity]]` in the manifest, WIT world `plugin-activities` with `list-items`) offers tickets or incidents as activity rows. `a e` searches the plugin off the loop (`…`, then the items or "plugin did not answer"); the row shows the 8 shared states from the plugin's poll (stored in `activity_state`), `o` opens its link, `s` starts a session from a brief shown first. A suspended or changed plugin keeps its rows at `…` and Details say why. The demo plugin `acme-tracker` lists tickets (open, waiting, done); `neil demo` shows three. docs/PLUGINS.md.
- Activity kinds are one table (`neil_core::kind`): each kind is one row and one view file in the lanes, ready for new kinds. Watched PRs are read by a generic poll (selected first, 8 at a time, only the leader instance; others show the stored state, migration 0032 `activity_state` / `activity_spec`). Plans gain the `add_item` step for item kinds (none yet). No visible change otherwise.
- Handoff card `H` in the lanes: a local session continues in the cloud after read-only checks (repository allowed, tree clean, branch pushed, not behind; Neil never pushes, `p` asks the session to), with a brief assembled without a model; a cloud session continues here by teleport or alongside, with the reason in words. Linked rows show `→` / `←`; `o` jumps between them.
- Review (`R`, docs/REVIEW.md): a local session's changes against the merge base, file by file, in Details; hunk marks, notes sent to the session as one prompt (`Ctrl+S`); `Δn` on the row for files not seen; on a cloud session, its PR diff. Read-only `git` only.

### Follow-ups of the activity kinds

- Catch-up (`w`) now survives a restart: Neil keeps the states in `ui-catchup.txt` and shows what changed while it was closed (it opens by itself after 10 minutes or more).
- The Sessions column folds sessions of one group whose titles start alike (3 or more) into one row `fix flaky test in … (4)`; `l`/`h` or `Enter` fold it. Rows keep two columns.
- Settings has a "Plugins" group: installed plugins, whether each is on, granted capabilities, and `Enter` on `docs` opens the guide. Read-only.
- The lane reloads when a plugin changes the state of an external item (bus event `ext.state`), like the other kinds.
- The 80-column footer keeps `Ctrl+Q quit`; the shell keys that come before it are cut first. This also fixes the 80x24 first-frame probe.
- `neil demo`: the workflow-run rows sit under the Widgets project, and there is one Widgets project, not two.
- Tests: the two desktop plugin tests no longer share one host, and `neil plugin install` retries the compile helper when the system says "text file busy".

### Scannable rows (lanes)

- Title groups: 3 or more sibling activities whose titles start alike fold into one row `fix flaky test in … (12)` with a state tally; `l`/`h` open and close it, a member that needs you stays visible, Find and `g` open it. Every lane row has two columns (title, status); branch and PR rows show glyphs, the words are in Details. Catch-up card `w`: what changed since the lanes lost focus; opens by itself after 10 minutes away when something changed (`ui.catch_up`).

### Plugins

- `neil plugin install DIR [--yes]` shows the component sha256 and every capability, host and secret name it asks for, asks once, then grants, enables and runs `neil-plugin-compile` (a missing helper prints the command). A plugin that is suspended for failures or for running over its budget says so in the Feed (`sub.failed`). New demo connector `examples/plugins/acme-tracker` (no network); `neil plugin show` lists the poll budgets. Settings: `subscription.kind` offers `plugin`. The plugin inbox is not done yet (docs/PLUGINS.md).

### Usage in the lanes

- A usage strip on the right of the lanes footer (`5h 62% ▲ limit 13:05 · 7d 31%`; `!` from 90 %; `old` when stale; `usage: unknown` with no data), a `%` usage card with the burn of this hour and the five sessions that used most, and one preflight line under the start forms (`after start: 5h limit about 12:40`). New `limits.hold_queue_on_forecast` (default on): queued workflow and schedule starts wait, shown as `queued: limit forecast`, while a reliable forecast reaches the limit before the reset; a start by hand is never held by it. `neil usage --json` gains `forecast_after` and `top_burners`.

### Instances that know each other

- Neil instances on one machine share a registry (`<data root>/instances.db`): the oldest live instance of a profile runs its workflow schedules and config subscriptions, the others show `schedules: run by <name>`; a killed leader is taken over within 20 s of its last heartbeat and each slot runs once. A session open in another instance shows `⧉` and "live in <name>"; its Details stay read-only and `i` asks before this window takes the keyboard. `I` in the lanes and `neil instances [--json]` list them. A locked or missing registry never delays a frame: the lanes say `instances: unknown`.

### Terminal look (lanes)

- Settings never opens empty: all sections show at once with `…` values, "Reading settings…", an error line with `r` to retry. New sections "Bridges" (removed Slack keys, read-only) and "This device" (`ui-prefs.toml`: theme, auto-advance, send delay, sidebar grouping, first-run card; not synced). GitHub-like status colours: merged is purple (magenta at 16 colours), idle is grey, `‼` needs your decision, `▲` stuck, `◆` ready; one table in `views::status`. The PRs lens uses the lanes' state column. Pull request Details start with "Blocked by: …" or "Ready to merge"; `z` zooms the focused lane; lane errors show in red.

### Layout

- The Stage layout is now the default (`global.layout = "stage"`): one pane of what needs you, lenses (`Alt`+letter) for every list, and a one-line strip. The first-run card explains the keys the first time it opens; `Esc` closes it. `layout = "classic"` still opens the old layout for this release; tell us what you miss (docs/FEEDBACK.md).

### Cloud routines

- Runs of the claude login's scheduled tasks (`list_cloud_sessions {only_runs}`, same helper process as the `cloud_api` poll, no token) are cached locally (migration 0018, 30 days / 20 per routine / 500 per profile, per profile by `cloud_scope`) and shown in the Updates drawer: failed runs are unread and toast, filter `routines` lists one row per routine, `Enter` opens the last run, `o` the routine on claude.ai. Schedule, next run and enable/disable are not available without a token (docs/design/cloud-routines.md).

### Artifacts

- Artifacts drawer (`Shift+W`, palette "Artifacts"): the claude.ai artifacts that your own sessions (local and cloud) published or linked, for the active profile, newest first, with a filter all / published / linked. `Enter` opens one in the profile's browser, `Space` shows a quick look of a published local `.md` / `.txt` source as redacted plain text (≤ 256 KB), `g` goes to the session. The inspector lists up to 3 of the selected session's artifacts after the pull request. Artifacts made elsewhere are not listed (no supported interface lists them); Neil never runs artifact HTML or JS (docs/design/artifacts.md).

### Agents

- "Configure with agent" runs on a cheap model: new `[config_agent] model` (default `haiku`) and `neil config agent --model <m>` (one session only; the title shows the model). If `neil config check` fails twice, the agent tells you to re-run with `--model sonnet`. A resumed session (`claude --resume`) keeps its model and `--allowedTools` rule (stored with the session, migration 0021).
- Config spec for agents: `neil config schema --format json-schema` prints the JSON Schema (draft 2020-12) of `neil.toml` and of workflow files, generated from the real types by the new `neil-schema` crate (schemars derives behind a `schema` feature, not linked into the binary) and committed as `docs/neil.schema.json`; a test fails when it is stale and checks the example configs, workflows and guide snippets against it.
- `neil config explain <key>` adds type, allowed values, keys, required keys, step-kind variants and a TOML example; it also explains sections and workflow keys (`subscription`, `source.kind`, `workflow.step`).
- `neil config check --json` (errors with `path`, `message`, `hint`) and `--file <candidate>` (dry run in place of your user config, or a workflow file).
- `docs/AGENTS-CONFIG.md` (edit loop, worked subscription and workflow, safety rules), a Claude Code skill (`docs/skills/neil-config/SKILL.md`) and a palette action "Copy agent config guide".

### Security

- Security audit, December 2026 (docs/SECURITY-AUDIT-2026-12.md): 34 findings, no critical. Fixed: answers bind to the whole prompt dialog and are refused while output is pending; Enter from Slack or the web only answers a yes / no prompt; the web sign-in link is a single-use code printed on a terminal only, with a separate session cookie; helper `claude` runs get the session environment allowlist; workflow `run` steps cannot reach git remote helpers; more credential formats are redacted; plugins fail closed without their wall-clock ticker and cannot block in WASI poll; a repository `./neil.toml` cannot set `[thresholds]` or force safe mode; paste, image previews, attachments and logs are hardened. The doc lists every behaviour change.
- Signed releases (SA-08, docs/RELEASING.md): every archive and installer is signed with minisign in an owner-approved `sign` job and carries a build provenance attestation; release assets are never replaced. `neil update` verifies the signature with the compiled-in key before extracting and fails closed (until the owner sets the key it refuses to install, pointing to the installer). The installers are fetched from the release (`https://github.com/urbanisierung/neil/releases/latest/download/install.sh`, `install.ps1`), verify with `minisign` and refuse without it unless `--insecure-skip-signature` / `-InsecureSkipSignature`. The updater only follows this repository's paths on github.com.
- Auto-merge only when the PR is approved and all checks are green (SA-10). Per-repo opt-out `repos.review_flow.auto_merge_without_review = true` skips the approval test only.

### Features

- Attachments and inline images (docs/ATTACHMENTS.md). Drop files on a local session's terminal, paste an image (`Ctrl+Shift+V` / `Cmd+V` when the clipboard holds one) or pick files from the palette; each shows as a chip with a preview, removable before your next Enter, which puts the paths on the claude prompt line (images as paths, other files as `@path`). Copies live in `<data_dir>/attachments/<session>/`, never in a repository. Image paths and markdown images in the session's output show as previews below the terminal; a click opens a large view. Copy, decode and delete run off the UI thread; previews are cached and size-capped; no URL is ever loaded.
- UI: inspector Vitals card (docs/design/right-sidebar.md 3.1-3.3). First block of the right sidebar: an activity strip of the last 2 h (working / waiting on you / idle, from the `vt.*` events, with the current run as caption: "Waiting on you · 12m"), the context bar (amber from 70 %, red from 85 %; it replaces the "Context" row of the session card) and a tokens-per-hour sparkline of the last 24 h from `usage_hour_session` (read in the detail loader, not on the UI thread). The total counts input, output and cache writes, not cache reads, and says so. The timeline folds consecutive repeats into one row ("Working ×4") before cutting to 14 rows.
- UI: Claude slash commands. `Ctrl+/`, the palette entry "Claude commands" or the `/ Commands` chip opens the palette with `/` typed; for a live Claude session it lists the built-in commands and the project / user commands and skills found in `.claude/commands` and `.claude/skills` (front matter only, read on a background thread). Arguments open the line prompt prefilled with the hint; `/clear`, `/exit`, `/logout`, `/rewind` ask first; any `/…` line can be sent as typed. Same guarded send path as "Send a line"; no new protocol. See docs/UX.md and docs/design/right-sidebar.md.
- Rail: user groups (`ctrl+n` new, `shift+g` move to group, `f2` rename, `alt+up/down` reorder, pointer drag), fuzzy ranked search over title, repo, branch, `#PR`, group and the last output line (`/`; the index is built off the UI thread), and 24 h token sparklines on session rows and group headers (LLM usage from local transcripts; Neil reads no auth token). See `docs/design/sidebar.md`.
- Performance overlay: `Ctrl+Shift+D` (or palette, or `global.perf_overlay = true`) shows frame time, resident memory, loop wakeups per second and the slowest tick in one line. Off by default; while off it costs one atomic load per frame and per wakeup. Under `--instance NAME` the profile chip is read-only ("pinned") with a tooltip, and the profile picker is gone. The terminal snapshot is read on a blocking thread, not on the UI thread.
- `neil doctor cloud`: for a profile that `cloud_api` serves, the adoption check says "followed via cloud.api" instead of "will be adopted on the next poll" (discovery already adopts nothing there). Trailers and adoption print one summary line per repository; `--verbose` names the session ids and `--json` stays complete. No `cloud.delete` line while `status_ref` is off.
- Cloud sessions from `cloud_api`: a session that waits for you is now red and counts as "need you" (top bar, `g`) instead of "stalled" (the built-in `needs_me` attention rule covers `cloud_waiting`; a config with its own `[[attention]]` rules: add `|| session.state == "cloud_waiting"` to the rule that catches `needs_me`, as in `examples/neil.toml`). These rows carry the `cloud` badge, not `discovered` (that tag stays for rows guessed from GitHub). The centre pane has an attach action, `Shift+D` (`claude --cloud <id>` in a Neil terminal, no token; the primary action when the session waits), next to "open on claude.ai". The timeline says what changed ("busy → waiting for you") instead of "session cloud status".
- Cloud sessions: new source `kind = "cloud_api"` lists the sessions of your claude.ai login through the local `claude` CLI (Neil reads no token). It finds sessions with no commit and on any repository (also organization repositories), with the real state (`cloud_busy`, `cloud_idle`, new: `cloud_waiting`, `cloud_failed`, `cloud_unknown`) and the real parent of child sessions; a session archived at claude.ai is archived in Neil. While it works for a profile, `cloud_discovery` adds no rows for that profile; when it does not (not signed in, organization policy, old `claude`), discovery works as before. See `docs/CLOUD_FOLLOW.md` and `docs/design/cloud-api.md`; check with `scripts/probe-cloud-api.sh`. Profiles that share a claude login are asked once and `cloud_scope` routes their sessions; `neil doctor cloud` has the new check `cloud.api`.
- Profiles: `profiles.<p>.cloud_scope = ["acme/*", "me/tools"]` says which organizations / repositories a profile shows cloud sessions for. Discovery lists the organization's recently pushed repositories, adopts only sessions in scope and puts each in the right profile. Editable in Settings → Profiles.
- `neil doctor cloud` (`--json`, `--repo owner/name`; Settings → Profiles → `t`): a live, read-only check of every cloud sync step with the fix per failure — `gh` login and scopes, SAML SSO per organization, repository listing, event feed, activity, branch list and ETag, commit trailers, adoption and duplicates, status refs, delete permission. See `docs/CLOUD_FOLLOW.md`, `docs/VERIFY-CLOUD.md`.
- UI: "Try cloud discovery", an in-app guide (palette, "What can I do", last setup page): checks `gh` login and `repo` scope, adds the `cloud_discovery` source (with undo), lists the `claude/*` pushes found (private repositories marked), offers a test prompt for a new session and the optional status hook, and explains what is missing. Read-only checks; see docs/ONBOARDING.md.

### Refactor

- UI: one action registry (`neil-ui::registry`) with key scopes now derives the default bindings, config action names, palette availability and both help references; new `LineEdit` line editor. No key or config changes.

### Fixes

- Cloud sessions (`cloud_api`): a child session is drawn with a real link ("child (real link)"), not "same branch (inferred)"; a session whose last turn failed reads "failed", not "exited"; the centre pane says "Last commit: …" only for rows found from their commits. Screenshots 150-153.
- Cloud sessions: `cloud_quiet` (a discovered session with no push for under 24 h) is grey, not blue, so it no longer counts as "review". Push age says nothing about the turn; the `cloud_api` source gives the real state (`cloud_idle` is the blue one). A config that defines its own `cloud_quiet` state keeps its light.
- Rules: compiled expressions are kept in a process-wide cache by their text (at most 512, emptied when full), so compiling a config again (start, reload, validation) parses each expression once. Results are unchanged.
- Cloud discovery: a repository named in `source.repos`, `[[repos]]` or a profile's `repos` no longer makes every `claude/*` branch in it yours. Only branches you pushed (activity API or your own event feed) are adopted, so a colleague's sessions in a shared repository never appear; with no ownership information nothing is adopted. Sessions Neil already follows there keep their activity.
- Text fields: the New session prompt (and every other text input: palette, filters, search, notes, diary, snooze, narro, anu compose, settings, help search, integrations) is now a real editor. Caret moves with arrows, Home/End, `Ctrl`/`Alt`+arrows by word, `Ctrl+Home/End`; `Shift`+motion and `Ctrl+A` select; `Ctrl+C`/`X`/`V` and `Shift+Insert` use the system clipboard (`Cmd` on macOS); `Ctrl+Backspace`/`Ctrl+W` delete a word, `Ctrl+Z` / `Ctrl+Shift+Z` undo and redo; long text soft-wraps inside the field and the prompt grows to 8 lines, then scrolls. Editing keys no longer reach global shortcuts. Previously the field only appended or removed the last character and long lines ran out of the dialog.
- Cloud sessions: the built-in rules had no cloud states, so without the example config a discovered session stayed "in the cloud" (blue, counted as review) forever and a cloud session started from Neil read "exited" while it ran. The cloud states are built in now (a config that defines one keeps its own); `cloud_stale` and `cloud_done` are grey and dimmed. A session Neil started is followed in its repository without the event feed, takes the cloud state, gets no second row, and sessions on its branch become its children.
- Cloud discovery: whose branch it is comes from `repos/<r>/activity?actor=<login>` (immediate) instead of only the event feed (measured hours late); in a shared repository only your `claude/*` branches are read. `adopt_max_age_days` defaults to 3 (was 30) and discovered rows that old are archived.
- Cloud discovery: a `claude/*` branch cut from the default branch no longer takes over the sessions of merged commits (only commits ahead of the default branch count); on one branch only the session that committed last is live, earlier ones are `cloud_stale`; the inspector's "Last push" is the commit time, not the time Neil read it.
- Runner: JSON bodies of `gh api` replies are redacted value by value. The text patterns could cut a quote or a brace (a commit message with `token: "…"`, the key `secret_scanning`) and leave a reply no parser could read, so a branch's commits were silently not read.
- Rules: a state rule of the shape `event.kind == "…" [&& …]` is skipped for events of another kind (same result, less work), the built-in rules are parsed once and compiling no longer clones the config: replaying 1000 events is about 5x faster than right after the built-in cloud states were added.
- Cloud guide ("Try cloud discovery"): steps 1, 3 and 5 take their result, detail and fix from the same checks as `neil doctor cloud`; step titles are no longer clipped and the pass / fail badge is a compact pill (shots 144-146).
- Sessions tree: `h` / `←` on a root folds its group and `l` / `→` unfolds it (before, both did nothing on a session without children, and nothing at all once a group was folded); the folded group's header is the cursor. The chevron of a parent row is an 18 x 42 px click target (was 8 x 5 px).
- Hub views: Diary detail has structure (bold title, muted meta line, italic quoted summary with an accent bar, muted note, children indented); a topic or summary only proposed by the summariser reads "(guessed)" instead of a stray `?`. PR and Feed details are labelled rows in words (Stage, Checks "failing", Diff, Branch, Session, Problem "checks failed"; Event "subscription recovered", Subscription, Source, message). Ledger `$/merged PR` shows "n/a (no cost data)" instead of `~$0.00` when no merged session has cost. Settings shows the config path home-shortened and middle-ellipsised (the demo says "demo (temporary)").
- Hub views: the input prompt of Diary and Ledger (topic, learning, edit learning) was never drawn, so typing was blind; it now shows in the center pane. PRs and Feed no longer leave the center blank on a group header.
- `neil demo` never started the hub, so PRs, Feed, Ledger, Diary and Settings had no data. It now seeds every view (local-only ledger usage, cloud sessions without cost data, review requests, feed events, topics, learnings, memory files, nested child sessions) and starts no background task; Settings uses a config file in the demo's temp dir.

### Docs

- `docs/UX.md`: "Keys per view" from the registry, checked by `crates/neil-ui/tests/docs_ux.rs`; README and site: the six views; `scripts/ui-shots.sh` targets `nav`, `prs`, `feed`, `ledger`, `diary`, `settings` (shots 120-140).

### Features

- Cloud sessions: optional status layer (`status_ref = true` on the `cloud_discovery` source, off by default). A user-level hook (`neil sessions cloud-hook --setup-script`) pushes busy / idle / done and the subagents to `claude/neil-status/<session id>`; Neil reads it (states `cloud_busy` / `cloud_idle` / `cloud_done`), draws children named by the status as true children (same-branch ones stay "inferred"), shows each subagent as a leaf row (running, or done and dimmed) and a `Branch` row in the inspector; Feed details label the subscription `SUB`. Warning: preview deploys (Vercel, Netlify) may build every pushed ref; keep it off there or ignore `claude/neil-status/*`. `profiles.<p>.gh_config_dir` scans with another `gh` login; `scan_account` defaults to on. See `docs/CLOUD_FOLLOW.md`. Shots 141-143, `ONLY=cloud scripts/ui-shots.sh`.
- Diary: opt-in end-of-session summariser (`profiles.<p>.summarise`, off by default). A local `claude -p` with a cheap model and no tools writes a proposed summary, topic and up to three learnings (accept with `y`, learnings stay human-accepted). Input is redacted; budget per run (`diary.summary_budget_usd`) and per day (`diary.summary_max_per_day`); cost in the Ledger as `summariser`. `shift+s` / palette "Summarise session now". See `docs/DIARY.md`.
- UI: Settings now edits every section in the app: Subscriptions (form by kind, `m` pause / resume), Notifications (general, per-kind, quiet hours; `t` sends a test notification), Ledger (price overrides), Web, Backup, Updates and Advanced forms; Keys (read-only table with `/` filter) and Workflows (read-only list; `Enter` run log, `Ctrl+E` opens the file). Rule tables stay read-only TOML with `Ctrl+E` / `c`.
- Diary view: sessions by week and day or by topic (area / topic), search over every session, topics (`shift+t`, inherited by sub-sessions), notes, learnings (`shift+l`; Ledger "Learnings" list mode and per topic in the Diary), a read-only memory overlay (`shift+m`: `CLAUDE.md` and Claude's memory files). Sessions inspector shows tokens / cost, topic and the last push of cloud sessions. See `docs/DIARY.md`.
- Cloud sessions: discovery of sessions Neil did not start (phone, web). Source `kind = "cloud_discovery"` reads your own push events, the `claude/*` branches and the `Claude-Session:` commit trailers with your local `gh` login: no hook, no setup script, nothing written remotely. Rows appear in state `discovered`, then `cloud_active` / `cloud_quiet` / `cloud_stale` / `cloud_done` (push activity, not turn busy/idle); sessions on one branch are drawn as inferred children of the oldest. The Sessions tree marks them `discovered`. See `docs/CLOUD_FOLLOW.md`.
- PRs view: Neil's pull requests (archived sessions included) with the open PRs you authored or must review (`gh search prs`, polled every 5 minutes and on `r`, titles redacted). Groups, list modes (`v`), `shift+f` repos scope, `enter` / `o` / `s` / `r`.
- UI: Settings edits your user config by keyboard through a validated draft: Profiles, Environments (with `cloud_env_id` shown in full) and Repositories as lists with forms, references picked from lists, add / delete with reassign / rename with references / make default, diff, save (`Ctrl+S`, only the user file), undo, read-only values from stronger layers, the changed-on-disk flow, safe-mode repairs and the restart notice. Get started and Integrations open the existing overlays. `neil config schema --json` lists each key's `kind`.
- UI: the window has six views — Sessions, PRs, Feed, Ledger, Diary, Settings — as tabs in the top bar. `Ctrl+1` … `Ctrl+6` (also in terminal focus), `Tab` / `Shift+Tab`, `` ` `` (back) and the palette's "Go to …" switch; each view keeps its selection and filter. `[[bind]] view = "<view>"` limits a chord to one view. The new views are placeholders for now; Settings reaches setup, the integrations hub and the config file.
- Data foundation for the hub: tables for usage, diary and external PRs (migrations 0008-0010), a transcript usage parser with a price table, and the cost of each `claude` subscription run is now kept (`usage_day`).
- Config: new user-only sections `[ledger]` (`show_usd`, `daily_warn_usd`, `[ledger.prices.<model>]`) and `[diary]` (`summary_model`, `summary_budget_usd`, `summary_max_per_day`), `profiles.<p>.summarise`, `[[bind]] view`, and the notification kind `budget_warn`.
- `neil config set|unset|add|rm|rename` edit your user config with a printed diff: `rename` rewrites every reference to the entry, `rm` refuses while references exist (`--reassign-to` moves them). Only the user file is written, never `./neil.toml`, and not when it changed meanwhile.
- Config: adding a first `[[environments]]` entry no longer fails with "global.default_environment: unknown environment". `global.default_environment` and `repos[].environment` are unset by default; a session takes its repository's, its profile's, the global, the entry `default`, the only entry, or the first entry (warning), in that order (docs/CONFIG.md). Several profiles and no `default_profile` is a warning (first by name), not an error. Unknown names in errors now list the defined ones; `cloud_env_id` is shape-checked.

- Ledger view and `neil ledger [--period] [--by] [--json]`: tokens per day, session, model, profile and repo from local Claude transcripts, with a labelled, toggleable (`$`) USD estimate kept apart from reported cost; cloud sessions show `unknown`. Optional `[ledger] daily_warn_usd` sends one `budget_warn` notification per day (docs/LEDGER.md).
- Feed view: subscription events with an unread watermark, list modes (time, subscription, unread), `space` / `shift+space` to mark read, `m` pause, `s` start a session, `o` open the source (docs/SUBSCRIPTIONS.md).

### Breaking

- `Ctrl+,` opens the Settings view instead of the integrations hub (Settings → Integrations, `Enter`, opens the hub; bind `open_integrations` to keep a direct key). The top-bar "setup" and "Integrations" chips are gone; the Settings tab shows `!` instead. `j`/`k`, `h`/`l`, `Enter`, `o`, `/` and `[` `]` are now global keys (each view reads them for its list); `v` and `r` are new global keys.
- Removed: `neil sessions cloud-hook` (also `--write`, `--setup-script`), the `claude/neil-status/<id>` status branch and its poller, `session.cloud_status`, and the example states `cloud_busy` and `cloud_idle`. The cloud git proxy rejects the refs the hook pushed, and the hook never covered phone or web sessions. Cloud discovery replaces it. If you installed the hook: in your repositories delete `.claude/hooks/neil-status.sh` and the three `UserPromptSubmit` / `Stop` / `SessionEnd` entries that run `neil-status.sh` in `.claude/settings.json` (added by `--write`), and remove the setup script from your cloud environment. Neil deletes leftover `claude/neil-status/*` branches once. Old state entries in your config are harmless and can be deleted.
- A repository may change display settings only. `./neil.toml` no longer sets `[notify]` or `[[attention]]` (attention rules decide notifications); `<repo>/.neil/workflows` is no longer loaded (`neil wf trust` exits non-zero; `neil wf untrust` still removes old pins); `<repo>/.neil/subscriptions.toml` is no longer read. Migration: move `[notify]` and `[[attention]]` from a repository's `./neil.toml`, `.neil/workflows/*.toml` and `.neil/subscriptions.toml` into your own config (`neil config path`) or your own `workflows` dir (`~/.config/neil/workflows`). `neil doctor` (`warn local`) and the window banner list what was ignored.
- The help overlay (`?`) has a second tab, "What can I do" (Tab key); Ctrl+Shift+H still opens it directly.
- Terminal UI lanes: `a` then a letter starts any activity (`l o c t p w s k q`, shown on each row); new opencode sessions (`a o`, mark `◇`); attach a file (`@`) or the clipboard image (`Ctrl+V`, `Ctrl+g @`, `Ctrl+g v`) from the lanes.
- Lanes: `/` finds a project, activity, branch or PR across all projects and jumps to it (Tab: this project, Alt+A: archived, Esc restores); every project row shows `●N` for what needs you, the Projects title the total, and `g` jumps to the next needs-you row (docs/FIND.md).
- Session grants (`G` in the lanes, docs/GRANTS.md): let one MCP tool with pinned arguments run without a prompt in one local claude session, for a limited time; visible on the row, in Details and the Allow lens, revocable at once (`d`, Ctrl+K "grants: revoke all"); your own `deny` and `ask` rules still win.

## [0.2.0] - 2026-12-02

### Features

- First-run onboarding wizard, safe mode, neil init/doctor ([#3](https://github.com/urbanisierung/neil/pull/3))



## [0.1.0] - 2026-12-02

### Features

- Workspace scaffold, CI, neil-core, neil-storage (WP1)
- **neil-ui,neil-desktop:** View-model, keymap, wizard, reducer, gui (feature), CLI, web surface, sources, docs (WP6)
- **neil-ui:** UX iteration 1 — working input, visual system, empty states, demo + screenshot harness
- **neil-ui:** UX iteration 2 — decision card, typed toasts, live demo, richer inspector
- **neil-ui,neil-orchestrator:** UX iteration 3 — palette, lifecycle, overlay edits, numbered answers, safer answer path
- **neil-ui,neil-vt,neil-orchestrator:** UX iteration 4 — anchored probe, scrollback, drawer, marks, notices, light theme
- **neil-ui:** UX iteration 5 — inbox, next steps, bulk marks + undo, zoom, fitted footer, inspector paging, history search, contrast checker
- **neil-ui:** UX iteration 6 — inbox depth, persisted prefs, searchable help, wizard validation, follow-up note
- **release:** Versioning, release workflows, installers and `neil update`
- **core,orchestrator,storage:** Profiles — several Claude logins, isolated process env, per-profile allowlists and secrets
- **storage,cli:** Neil backup / neil restore, app lock, automatic rotation
- **tools:** Neil tools add|list|test|remove|preview, MCP stdio server, spawn-time Claude config
- **neil-narro:** Browser checks through Narro (screenshot, smoke UI test)
- **notify:** Configurable native OS notifications with sound, quiet hours, dedupe, click-to-inbox, neil notify test
- **slack-threads:** Follow Claude Tag threads in Slack
- **tools:** Palette entries for registered tools, docs/TOOLS.md, security rows
- **plugins:** Neil plugin CLI, app wiring, palette commands, rules, benches, docs
- **ui:** Slack threads overlay in the desktop app
- **workflows:** Neil wf CLI, host adapter, palette entry + live log overlay, scheduler in the app
- **neil-ui,board,desktop:** Profile chip, picker, filter and grouping; claude.ai jump points

### Bug fixes

- Safety review — echoed web guard + fingerprint, narrowing-only config merge, redacted titles, notify-time inbound guard, Slack sender allowlist, Host/Origin checks
- **demo:** Profile field on the demo spawn request
- **core,storage,backend,desktop:** Close the safety review findings

### Anu

- Neil anu id/status/set/post/drafts/mcp CLI; anu MCP server merged into session tooling (opt-in, keychain-only key)
- Window palette (Post to anu, use identity), compose -> preview -> Enter to post, toast with link

### Desktop

- Register plugin workflow step kinds in the app's workflow engine
- Scheduled runs under the schedule's own profile, neil wf schedule ls|enable|disable|reset|next, palette run-now / toggle with next run

### Env

- Sessions inherit an allowlist; profile secret variables use an unambiguous separator; workflows refuse templating into wrappers and options

### Merge

- Integrate parallel work (profiles, tools, workflows, release) with Narro checks
- Integrate Slack thread following with Narro checks

### Secrets

- Scope workflow NEIL_SECRET_* env overrides by profile, shared with Slack

### Tools

- Flag-aware deny patterns, star no longer admits flags, capped output masked before the cut, keychain-only secrets for MCP tools

### Ui

- Local/cloud fleet badge, inspector where/dir, spawn-local wizard and palette entries; storage tests for migration 4

### Ui-shots

- Retake all shots; local session, schedules and anu in the demo; web surface shots

### Workflows

- Claude step profile is a reviewed literal, default pinned to the run's
- Notify step honours the run profile's notify bridges
- Run steps get the run's profile as NEIL_PROFILE


