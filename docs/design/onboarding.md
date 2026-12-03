# First-run onboarding

Status: design, not implemented. Plan: [../plans/onboarding-plan.md](../plans/onboarding-plan.md).
Screens: <https://claude.ai/artifact/JdQfdCKestDA9j5puhHSTd> (private to the owner until shared;
8 artboards, numbered 01–08 and referenced below as **S01…S08**).

## 1. Problem

After install, `neil` prints `error: io: no config file found` and exits
(`crates/neil-core/src/config/load.rs:83`, surfaced by `apps/neil-desktop/src/main.rs:30`).
A new user cannot see the product before writing a TOML file by hand.

Goal: Neil always opens. A setup assistant asks only for what is required, prefills what it
can detect, lets every optional step be skipped, and stays reachable afterwards.

## 2. What the code does today

| Area | Finding |
|---|---|
| Schema | `Config` and every section derive `Default`; every key has a serde default. No key is required by the parser. |
| Hidden requirement | `validate` rejects `Config::default()`: `global.default_environment = "default"` but `[[environments]]` is empty. So "no file" and "empty file" both fail. |
| Load | `load_layered` skips missing files, then errors when zero files exist. Layers: `/etc/neil/neil.toml` < `~/.config/neil/neil.toml` < `./neil.toml` < `--config`. Later layers only narrow. |
| Paths | `default_paths` uses `$HOME` only. No `XDG_CONFIG_HOME`, no `%APPDATA%`. |
| Callers | `wire::load_validated` is called by: `run_app` (GUI or headless host), `config check`, `notify test`, `secret set`, `spawn`, `wf`, `explain`, `slack`, `plugin`, `backup`, `restore`, and the profile lookup for `tools`/`anu`. `tools`/`anu` already tolerate a load failure. `demo` embeds its own config. |
| Errors | The app shows the first load error on stderr and exits 1. `config check` lists all and exits 2. Parse errors carry line and column; validation errors carry a key path but no file or line. |
| Profiles | `--profile` > `NEIL_PROFILE` > `global.default_profile` > the only profile > implicit `default`. Works with zero `[profiles.*]`. |
| Web | Off by default (`surface.web.enabled = false`), loopback only, read and act through `Gate`. It cannot change config. |
| Existing UI pieces to reuse | Spawn wizard with inline validation (`neil-ui/src/wizard.rs`), palette (`palette.rs`), empty states and footer hints (`view.rs`, `hints.rs`), per-profile prefs file (`prefs.rs`). |

### Required versus optional

Nothing in the file is required. One thing on the machine is:

| Item | Class | Why |
|---|---|---|
| A runnable Claude Code program (`global.claude_bin`, default `claude` on `PATH`) | **Required to start a session** | Every session is a `claude` process. |
| A Claude login for the active profile | Required to start a session; Neil cannot create it | Verified when the first session starts. Setup only reports what it can see. |
| Everything else | Optional | Built-in defaults are valid and safe: cloud sessions, 4 at once, web off, Slack off, plugins unaffected. |

"Required" never blocks the window. It blocks *starting a session*, and the screen that
would start one says how to fix it (S02).

## 3. Prior art, distilled

Sources: `gh auth login`, `rustup-init`, starship, lazygit, k9s, Warp, Zed, Raycast,
Tailscale, Docker Desktop, VS Code walkthroughs, Linear (from general knowledge of these
tools; no pages were fetched).

| # | Principle | Seen in | In Neil |
|---|---|---|---|
| P1 | A missing config is a first run, not an error | starship, lazygit, k9s, Zed | Built-in defaults; app opens (S01, S05). |
| P2 | Detect before asking | rustup, k9s, Warp | Detection table §6; answers arrive prefilled. |
| P3 | Show a plan; one key accepts it | rustup (`1) Proceed`) | S01: `Enter` accepts everything. |
| P4 | Ask only what is required | gh, Tailscale | One required step. Four optional ones. |
| P5 | Every optional step can be skipped and reopened | VS Code walkthroughs, Raycast | `s` skips; palette "Setup: …" (S05). |
| P6 | Progress persists; re-running is safe | VS Code, `tailscale up` | `onboarding.toml`; `neil init` is idempotent. |
| P7 | A non-interactive path with the same result | `rustup -y`, `gh --with-token` | `neil init --yes` and flags (S07). |
| P8 | Validate inline, verify at the end | gh, Tailscale `status` | Field checks as you type; `neil doctor`. |
| P9 | An error says what, why, and the next command | rustup, gh | New messages §9. |
| P10 | An empty state has one primary action | lazygit, Linear | "No sessions yet · `n`" (S05). |
| P11 | Ask for credentials just in time, with the reason | Raycast, Docker | Slack and `gh` are never part of the first pass. |
| P12 | Show before writing; make it undoable | rustup, Zed | S04 preview, `.bak`, `u` undo. |
| P13 | Explain each setting where it is set | Zed default settings | One-line copy per key (§7) in UI, CLI and file comments. |

## 4. Decisions

| # | Decision | Reason |
|---|---|---|
| D1 | No config file ⇒ built-in defaults, in memory. Nothing is written until the user confirms. | P1, P12. No surprise files. |
| D2 | With zero `[[environments]]`, an implicit environment `default` exists (same pattern as the implicit `default` profile). | Makes `Config::default()` and an empty file valid. |
| D3 | An **invalid** config never falls back to defaults for new work. The GUI opens in **safe mode**: existing sessions can be viewed, answered and stopped; spawning, workflows, schedules, bridges, web surface, plugins and browser checks are off until the file is valid. | Config narrows guards (`permission_mode`, `work_dirs`, `policy`, surfaces). Running on defaults could be wider than what the user wrote. |
| D4 | CLI subcommands that act (`spawn`, `wf`, `slack`, `plugin`, `backup`, `restore`, `notify test`) keep failing on an invalid config (exit 2, all errors, fix hint). With **no** config they run on defaults and print one stderr hint. | Scripts must not act under a config the user did not write. A missing file is not that case. |
| D5 | Setup state lives in `<data_dir>/onboarding.toml`, not in `neil.toml`. | It is state, not configuration; the config schema rejects unknown keys. |
| D6 | Setup writes only keys that differ from the default, each with its one-line comment, to `~/.config/neil/neil.toml`. Existing files are edited in place with `toml_edit` (comments and order kept), after a `neil.toml.bak` copy. | Small readable file; safe edits. |
| D7 | The web surface shows setup status and CLI commands only. It never writes config. | Keeps the invariant that a remote-ish surface cannot widen anything. |
| D8 | One source of truth for per-key copy and defaults: `neil_core::config::docs`. UI, `neil init`, `neil config explain`, file comments and `docs/CONFIG.md` read it. A test fails when a schema key has no entry. | P13 stays true as the schema grows. |
| D9 | Detection is read-only, has a 1.5 s total budget, runs off the UI thread, and never blocks the window. Late results update S01 in place. | Frictionless and safe. |
| D10 | The first screen is shown once automatically. After that only a top-bar badge "Setup n of 4" and a rail checklist remain, both dismissible. | Never nag. |
| D11 | Config path lookup adds `$XDG_CONFIG_HOME/neil/neil.toml` and, on Windows, `%APPDATA%\neil\neil.toml`, before the `$HOME/.config` entry. New env var `NEIL_CONFIG` equals `--config`. | The Windows installer exists (`scripts/install.ps1`); `HOME` is often unset there. |
| D12 | The file is watched. A valid save applies the settings that are safe to reload and ends safe mode without a restart. Settings that need a restart say so in a toast. | Fix-and-continue loop for S06. |

Assumptions (made without asking, per instruction):

* A1. The primary surface is the desktop GUI (`gui` feature, HTML/CSS through Blitz). "Wizard" means an overlay in that window plus prompts in the terminal for `neil init`.
* A2. Login is detected by file presence only (`<claude_config_dir or ~/.claude>/.credentials.json`, or the macOS keychain item `Claude Code-credentials`). Unknown is shown as "checked when the first session starts". Neil never reads the credential.
* A3. Install hint text is `npm install -g @anthropic-ai/claude-code`. Keep it in one constant; verify against current Claude Code docs before release.
* A4. Multi-profile setup is not part of the first pass. When several `~/.claude-*` folders exist, setup offers "Setup: add a profile" afterwards.
* A5. English copy only.

## 5. Flow

```
start ─ load ─┬─ no file ──────── defaults ─ detect ─┬─ first time ── S01 plan ─┬─ Enter ── S04 review ─ write ─ fleet
              │                                      │                          ├─ c ── steps 1..4 ─ S04
              │                                      │                          └─ Esc ── fleet (S05), nothing written
              │                                      └─ seen before ── fleet (S05) with badge
              ├─ valid file ───── fleet. Badge only while optional steps are open and not dismissed.
              └─ invalid file ─── safe mode (S06)
```

### Screens

| ID | When | Content | Keys |
|---|---|---|---|
| S01 Plan | First start without a config, once | Five lines: Claude (required), Where sessions run, Repositories, Notifications, Pull requests. Each: detected value, one-line purpose, status tag. | `Enter` accept all → S04 · `c` customize · `r` re-check · `Esc` skip |
| S02 Claude | Step 1, or S01 when Claude is missing | Found: path, version, login state. Missing: install command, list of places searched, a path field with inline check and "did you mean". Auto re-check every 5 s. | `r` re-check · `y` copy command · `Tab` accept suggestion · `Esc` continue without |
| S03 Where sessions run | Step 2 | `default_location` (cloud/local); `work_dirs` as a checklist of detected folders plus "add". | `1`/`2` · `Space` · `a` · `Enter` next · `s` skip · `Shift+Tab` back |
| — Repositories | Step 3 | Checklist of detected repositories (max 50 shown, filter by typing). All preselected when ≤ 10, none when more. | same |
| — Notifications | Step 4 | Desktop notifications on/off, "Send a test" button; a link line "Slack: set up later". | same, `t` test |
| S04 Review | End of the steps, or straight from S01 | The exact file text with comments, the path, new/changed marker, count of keys left at default. For an existing file: a diff. | `Enter` write · `y` copy · `Shift+Tab` back · `Esc` do not write |
| S05 Empty fleet | Fleet with no sessions | "No sessions yet", primary action `n`. Rail: setup checklist (dismissible). Palette group "Setup". | `n` · `Ctrl+K` |
| S06 Safe mode | Any layer fails to parse or validate | Banner; list of every problem with file, line, key, plain explanation and a quick fix where one is certain (unknown key with a close match, dangling reference with one candidate). Quick fixes show the change and ask before writing. | `e` open in `$VISUAL`/`$EDITOR`/OS default at the line · `1..9` quick fix · `r` re-check · `b` restore `.bak` · `Esc` close panel (safe mode stays) |
| S07 CLI | `neil init`, `neil init --yes`, `neil doctor` | See §8. | |
| S08 Web/headless | `neil` without `gui`, or the web surface | Read-only status and commands. | |

Rules for every step:

* The current value is shown first; `Enter` keeps it.
* The one-line explanation and the default are always visible (§7).
* `s` skips the step: nothing is written for it; it is recorded as skipped and stays in the palette.
* `Esc` leaves setup and keeps the answers given so far (resumable, D5).
* Invalid input is reported under the field while typing. `Enter` is refused with the same message. This reuses `InputCheck` from the spawn wizard.
* After a write: toast "Config written · `u` undo" for 10 s. Undo deletes a new file or restores `neil.toml.bak`.

### Reopening later

Palette (`Ctrl+K`) entries, always present: `Setup: continue (n left)`, `Setup: Claude`,
`Setup: Where sessions run`, `Setup: Repositories`, `Setup: Notifications`,
`Setup: Pull requests (gh)`, `Setup: Slack`, `Setup: Browser checks (Narro)`,
`Setup: Web page`, `Setup: Backups`, `Setup: add a profile`,
`Settings: open config file`, `Settings: explain a setting…`, `Settings: check config`.
The top-bar badge opens `Setup: continue`. `neil init` does the same in a terminal.

### Empty states

| Place | Text | Action |
|---|---|---|
| Fleet, no sessions, Claude ok | No sessions yet. | `n` New session |
| Fleet, no sessions, Claude missing | Neil cannot start sessions yet: Claude Code was not found. | `Enter` Fix it (S02) |
| New-session picker, no repositories | No repositories listed. Type `owner/name`, or let Neil find them. | `Tab` Find repositories (step 3) |
| New local session, no `work_dirs` | Local sessions may run anywhere in your home folder. Limit them? | `Enter` Choose folders (S03) |
| Pull request panel, `gh` not ready | Pull request state is off: `gh` is not logged in. | `y` copy `gh auth login` · `r` re-check |
| Notifications denied by the OS | The system blocks notifications from Neil. | Open system settings |

## 6. Detection

All probes are read-only, run in parallel, and time out individually (500 ms) and in total
(1.5 s). A probe that fails or times out yields "unknown", never an error. Probes go through
one trait (`Probe`) so tests inject results.

| What | How | Feeds |
|---|---|---|
| Claude binary | `global.claude_bin` if set; else `PATH`; else `~/.claude/local/claude`, `~/.local/bin/claude`, `/opt/homebrew/bin/claude`, `/usr/local/bin/claude`, `%APPDATA%\npm\claude.cmd` | `global.claude_bin` (written only when not plain `claude` on `PATH`) |
| Claude version | `<bin> --version` | Shown; warn below the minimum Neil supports |
| Claude login | A2 | Status line only |
| Extra logins | Folders `~/.claude-*` holding a credentials file | Offer "add a profile" |
| Cloud environment id | `CLAUDE_CODE_REMOTE_ENVIRONMENT_ID` in the environment | `[[environments]] cloud_env_id` prefill |
| Work folders | Git root of the current directory → its parent; existing `~/src`, `~/code`, `~/projects`, `~/dev`, `~/work`, `~/repos`, `~/git`, `~/Developer`. Ranked by number of git repositories (depth ≤ 2). Never `~` itself, never a hidden folder. | `profiles.<p>.work_dirs` |
| Repositories | `origin` URL of git repositories under the chosen work folders (depth ≤ 2, max 200 folders read), GitHub remotes only, de-duplicated, most recently changed first | `[[repos]] slug` |
| `git` | `PATH` | Needed for the two rows above; otherwise they show "git not found" |
| `gh` | `PATH`, then `gh auth status` exit code | Pull request source on/off |
| Keychain | Feature compiled in and a harmless availability probe | Whether Slack setup offers `keychain:` or `env:` |
| Desktop notifications | Feature `os-notify` and the OS permission state where it can be read | `notify.enabled` |
| Narro | `narro` on `PATH` | Offer browser checks later |
| Display | `gui` feature; `DISPLAY`/`WAYLAND_DISPLAY` on Linux | GUI versus headless path |
| Terminal | stdin and stderr are TTYs | `neil init` interactive or not |
| Existing config | Every layer path, including `./neil.toml` | "new file" versus "edit"; warns that `./neil.toml` is restricted |

Privacy: detection reads names and exit codes only. Nothing leaves the machine. No
credential file content is read.

## 7. Per-key copy

Format: `key` — one line a user reads — default. Tier: **R** required to start a session,
**W** asked in the first-pass wizard (optional), **L** reachable later through
"Setup: …" or "Settings: explain", **A** advanced (file only; still explained).
This table is the seed for `neil_core::config::docs` (D8).

| Key | Explanation | Default | Tier |
|---|---|---|---|
| `global.claude_bin` | The Claude Code program Neil runs for every session. | `claude` (on PATH) | R |
| `global.data_dir` | Folder for Neil's database, logs and backups. | `~/.local/share/neil` | L |
| `global.max_concurrent_sessions` | How many sessions run at once; more wait in line. | `4` | L |
| `global.default_environment` | The environment a new session uses when you name none. | `default` | A |
| `global.default_profile` | The Claude login used when you name none. Needed only with several profiles. | the only profile | L |
| `profiles.<p>.label` | Name shown for this login in the window. | the profile name | L |
| `profiles.<p>.claude_bin` | A different Claude program for this login. | `global.claude_bin` | A |
| `profiles.<p>.claude_config_dir` | Folder holding this login's Claude settings and credentials. | `~/.claude` | L |
| `profiles.<p>.home` | Home folder sessions of this login see. | your home | A |
| `profiles.<p>.data_dir` | Separate Neil data folder for this login. | `global.data_dir` | A |
| `profiles.<p>.default_environment` | Environment new sessions of this login use. | `global.default_environment` | A |
| `profiles.<p>.environments` | Environments this login may use. | all | A |
| `profiles.<p>.repos` | Repositories this login may use. | all | A |
| `profiles.<p>.default_location` | Where a new session runs when you do not say: `cloud` or `local`. | `cloud` | W |
| `profiles.<p>.work_dirs` | Folders local sessions may work in. The first is the default. | your home | W |
| `profiles.<p>.permission_mode` | How much a local session may do without asking you. | `default` (ask) | L |
| `profiles.<p>.local_env` | Extra environment variables local sessions may see. | none | A |
| `profiles.<p>.notify` | Where this login's notifications go: `os`, `slack`. | all configured | L |
| `profiles.<p>.narro_hosts` | Sites this login's browser checks may open. | integration list | A |
| `[[repos]] slug` | A repository offered in the new-session picker (`owner/name`). | none | W |
| `[[repos]] environment` | Environment sessions for this repository use. | `default` | A |
| `[[repos]] match` | Folder patterns that count as this repository. | none | A |
| `[[repos]] prompt` | Extra instructions added for sessions in this repository. | empty | L |
| `[[repos]] policy` | A stricter review rule set for this repository. | `none` | A |
| `[repos.review_flow] steps` / `reviewers` / `auto_merge` | Review steps a pull request must pass, who reviews, and whether it merges by itself. | none / none / `false` | A |
| `[[environments]] id` | Short name of a place sessions run in. | implicit `default` | A |
| `[[environments]] cloud_env_id` | The Claude cloud environment behind that name. | Claude's own default | L |
| `[[environments]] prompt` | Extra instructions for sessions in this environment. | empty | A |
| `prompts.base` | Instructions added to every session. | empty | L |
| `prompts.layers` | Order in which instruction parts are joined. | `base, environment, repo, task` | A |
| `notify.enabled` | Desktop notifications when a session needs you. | `true` | W |
| `notify.only_when_unfocused` | Stay silent while the Neil window is in front. | `true` | L |
| `notify.dedupe_secs` | Do not repeat the same notification within this time. | `60` | A |
| `notify.max_per_minute` | Upper limit of notifications per minute. | `6` | A |
| `notify.urgency` | How insistent notifications are: `low`, `normal`, `critical`. | `normal` | L |
| `notify.sound` / `sound_name` / `sound_file` | Play a sound, and which one. | off / system / none | L |
| `[notify.quiet] start` / `end` / `utc_offset_minutes` / `allow_critical` | Hours without notifications, their time zone, and whether critical ones still come through. | none / none / local / `false` | L |
| `[notify.kinds.<kind>] …` | The same switches for one kind of event (question, done, failed, CI, review, workflow, Slack). | inherit | L |
| `[notify.rules]` | Which rule name raises which kind of notification. | built-in | A |
| `thresholds.watchdog_secs` | A session with no screen change for this long is marked stalled. | `900` | L |
| `thresholds.context_warn_pct` | Warn when a session's context is this full. | `80` | L |
| `thresholds.poll_secs` | How often Neil reads each session's screen. | `5` | A |
| `thresholds.auto_archive_after_secs` | A finished session leaves the list after this long. | `3600` | L |
| `light.rank` | Which status colour wins when a group mixes several, worst first. | red … grey | A |
| `overlay.allow` | Personal marks you may put on a session. | `pin, mute, note, snooze` | A |
| `[[source]] id` / `kind` / `every_secs` | An outside feed Neil reads (pull requests), and how often. | none / — / `60` | L (`gh` step) |
| `[[state]] name` / `light` / `enter` / `exit` | A named session state, its colour, and the rules that start and end it. | built-in set | A |
| `[flow.<n>] stages` / `stage.<s>.when` / `problems` | Stages of a pull request and the rules that detect each stage or problem. | none | A |
| `[[attention]] name` / `when` / `priority` / `notify` | A rule for "this needs you", how urgent it is, and where to announce it. | built-in set | A |
| `[[queue]] name` / `filter` / `order` | A saved list of sessions and how it is sorted. | none / — / `oldest` | A |
| `[group.<id>] by` / `title` / `order` | How the fleet list is grouped. | by repository | L |
| `[[bind]] key` / `action` | Your own key for an action. | built-in keys | L |
| `[[wizard]] id` / `key` / `steps` / `run` | Your own "new session" form. | built-in form | A |
| `[write.<n>] shape` / `verify` | A kind of text Neil may type into a session, and its check. | built-in set | A |
| `surface.web.enabled` | A read-only page of your fleet on this computer only. | `false` | L |
| `surface.web.port` | Port of that page (always 127.0.0.1). | none | L |
| `surface.web.fields` / `verbs` | What the page may show and do. Can only be less than the built-in limit. | none | A |
| `surface.remote.*` | The same for remote control through bridges. | off | A |
| `[[web.view]] id` / `title` / `queue` | A tab on the web page showing one queue. | none | A |
| `[bridges.slack] enabled` / `mode` / `channel` / `allowed_user_ids` | Send notifications to Slack, how, where, and whose replies count. | off | L |
| `[bridges.slack_threads] enabled` / `claude_user_id` / `channels` / `credential` / `poll_secs` / `lookback_hours` / `workspace_host` | Follow Slack threads where Claude is active: which, with which stored credential, how often, how far back. | off / — / none / `keychain:slack-user` / `60` / `72` / — | L |
| `[integrations.narro] enabled` / `bin` / `allowed_hosts` / `viewport` / `timeout_secs` | Browser checks: on/off, the program, sites it may open, window size, time limit. | off / `narro` / none / `1280x800` / `120` | L |
| `[backup] dir` / `keep` / `interval_secs` | Where database copies go, how many are kept, how often. | `<data_dir>/backups` / `7` / off | L |
| `update.auto` | Check for a new Neil version at start. | `true` | L |

Copy rules: one sentence, no jargon the product has not introduced, says what the setting
*does for the user*, ≤ 90 characters, default stated separately. Secrets are never asked
for in a config step; Slack setup hands over to `neil secret set …` (stdin or keychain).

## 8. CLI

```
neil init [--yes] [--print] [--merge | --force]
          [--claude-bin PATH] [--location cloud|local] [--work-dir DIR]...
          [--repo OWNER/NAME]... [--no-repos] [--no-notify] [--web [PORT]]
          [--step NAME]            # run one step only: claude|location|repos|notify|gh|slack|narro|web|backup|profile
neil doctor [--json]               # every check from §6 with a fix line; exit 0 ok, 1 problems
neil config explain [KEY]          # the §7 line, default, current value and which layer set it
neil config path                   # the layer paths, marking which exist
neil config check [PATH]           # unchanged, plus: "no config file: built-in defaults in effect" (exit 0)
```

| Case | Behaviour |
|---|---|
| `neil init`, TTY | Prints findings, then `1) use these  2) customize  3) cancel` (S07). Prompts show the default in brackets; `Enter` accepts; `s` skips a step. |
| `neil init`, no TTY, no `--yes` | Exit 2: "not a terminal: run `neil init --yes` (accept detected values) or pass flags". |
| `neil init --yes` | Detect, apply flags over detection, write, print one line per written key. No prompt ever. |
| File exists | Interactive: edits current values. `--yes`: exit 3 and name `--merge` (add only keys not present) and `--force` (replace; `.bak` kept). |
| `--print` | TOML to stdout, nothing written, exit 0. |
| Claude not found with `--yes` | Still writes; warns on stderr; exit 0. `neil doctor` reports it with exit 1. |
| Environment | `NEIL_CONFIG` (= `--config`), `NEIL_PROFILE` (existing), `NEIL_NO_SETUP=1` (never show S01 or the badge; for kiosks and tests), `NO_COLOR`. |
| Exit codes | 0 ok · 1 runtime failure · 2 usage or invalid config · 3 would overwrite |

Headless host (`neil` without `gui`): no config ⇒ run on defaults, print
`neil: no config file, using defaults. Set up: neil init`. Invalid config ⇒ safe mode as in
D3, problems on stderr in `path:line:col: key: message` form, and the process keeps running
(it hosts existing sessions) while watching the file.

## 9. Messages

| Before | After |
|---|---|
| `error: io: no config file found` | (GUI) S01. (CLI) `neil: no config file, using defaults. Set up: neil init` on stderr, once per run, then the command runs. |
| `error: parse error at 14:1: unknown field …` and exit | (GUI) S06. (CLI) `~/.config/neil/neil.toml:14:1: global.max_sessions: unknown setting (did you mean max_concurrent_sessions?)` + `Fix the file or run: neil config check`. Exit 2. |
| `invalid global.default_environment: unknown environment` | Cannot occur for the default any more (D2). Otherwise: file, line, key, the defined names. |
| `error: invalid profile: unknown "wrok"` | `profile "wrok" is not defined. Defined: default, work.` |
| `Neil is already running (or its data dir is not writable)` | Two distinct messages; the second names the folder and the failing operation. |

Every message: what happened, where (file:line when known), the next command.

## 10. Acceptance criteria

1. With no config file in any layer, `neil` (GUI) opens a window; exit code is not 1; nothing is written to `~/.config/neil` before the user confirms.
2. With no config file, `neil spawn --task x` starts a session on defaults (given a working `claude`) and prints exactly one setup hint on stderr.
3. An empty file and `Config::default()` both pass `validate`.
4. With a config that fails to parse or validate, the GUI opens in safe mode: existing sessions are listed and answerable; `Orchestrator::spawn` is refused with a message naming the config problem; web surface, bridges, plugins, workflow scheduler and sources are not started.
5. Saving a corrected file ends safe mode within 2 s without a restart.
6. S01 appears on the first GUI start without a config and never again automatically. `NEIL_NO_SETUP=1` suppresses it.
7. From S01, one `Enter` plus one `Enter` on S04 produces a valid file (`neil config check` exits 0) containing only non-default keys, each preceded by its comment.
8. Every optional step can be left with `s`; the written file has no key from a skipped step; the step is listed as open in the palette.
9. Leaving setup with `Esc` and reopening it restores the answers already given.
10. Every key reachable in the schema has an entry in `config::docs` (test), and `neil config explain <key>` prints it with the default.
11. `neil init --yes` on a machine with `claude` on `PATH` exits 0 without reading stdin and writes a valid file; run again it exits 3 and changes nothing; with `--merge` it exits 0 and keeps every existing key and comment.
12. `neil init` without a TTY and without `--yes` exits 2 with the message in §8.
13. Editing an existing file through setup keeps its comments and key order and leaves `neil.toml.bak`; `u` within 10 s restores the previous bytes exactly.
14. Detection finishes or is abandoned within 1.5 s; the window is interactive before it finishes; no probe writes anything.
15. When `claude` is missing: the app opens, S02 is shown as the fix path, and after the binary appears on `PATH` the state turns to "found" without a restart.
16. `neil doctor` exits 0 when all required checks pass and 1 otherwise; each failing line has a `fix:` line.
17. The web surface exposes no route that changes config; its status card shows the same step states as the GUI.
18. No secret is requested, stored or echoed by any setup step.
19. Validation errors from a file carry file path and line.
20. All existing tests keep passing; `examples/neil.toml` still loads and validates.

## 11. Open risks

| Risk | Mitigation / question |
|---|---|
| Safe mode (D3) is stricter than "just use defaults"; some users will find it heavy for a typo. | Quick fixes and file watching make recovery one key. Revisit after use. |
| Login detection (A2) depends on Claude Code's storage layout, which may change. | Treat as a hint only; the authoritative check is the first spawn. |
| Hot reload (D12) of a running orchestrator is the largest engineering item; rules, gate and keymap are built once from `Arc<Config>`. | Plan splits it: phase 1 reloads only on leaving safe mode (full re-wire before anything was started; done: the open window swaps to the new wiring); live reload of a valid→valid change is a follow-up. |
| `./neil.toml` in a cloned repository is restricted but can still make the whole config invalid, putting the user in safe mode from a hostile checkout. | In safe mode name the offending layer and offer "ignore ./neil.toml for this run" (still narrowing-only, so safe). |
| Repository scan can be slow on huge home folders. | Depth, count and time limits (§6); scan only chosen work folders. |
| Windows: paths, `claude.cmd`, no `$EDITOR`. | D11; open with the OS default handler; covered in plan task T2/T4. |
| The install hint (A3) and minimum Claude version need an owner. | One constant, checked at release. |

## 12. Picking folders and repositories (v2)

Status: implemented (`neil_core::onboard::pick`, `neil_ui::setup`, `neil_ui::wizard`, `neil_ui::recents`).

Goal: nobody types a path or a slug from memory. Detect first, browse second, type last.
Setup is for the active profile. Every step header shows `Profile: <name>` at the right.
Keys from §5 stay. New: `b` browse, and the path box keys below. §6 limits still apply.

Checked folders go to `profiles.<p>.work_dirs`. Checked repositories become `[[repos]]` entries, and join `profiles.<p>.repos` when that allow-list exists.

### 12.1 S03 Where sessions run

Layout, top to bottom: `default_location` (`1` cloud / `2` local), then one checklist in three groups.

| Group | Rows | Row text |
|---|---|---|
| Work folders | Detected common folders, ranked by repository count | `[x] ~/src` · tag `12 repositories` |
| Recent repositories | Git repositories under home, most recently changed, max 8 | `[ ] ~/play/neil` · tag `changed 2 days ago` |
| Added by you | Folders from `b` or `a`, newest last, checked | `[x] ~/clients/acme` · tag `added` |

A group with no rows is hidden, heading included. Under the list: buttons `Browse…` (`b`) and `Type a path` (`a`).

| State | Copy |
|---|---|
| Still detecting | Looking for your folders… |
| Nothing detected | No project folders found. Press `b` to browse or `a` to type a path. |
| `git` missing | git not found: folders are listed without repository counts. |
| Nothing checked | No folder checked: local sessions may run anywhere in your home folder. |
| No picker available | Toast: No folder picker here — press a to type a path |
| Pick already listed | The row is checked and gets the cursor. Toast: Already in the list. |
| Pick is `~` or not a folder | Toast: Pick a folder inside your home folder, not home itself. |

Path box (`a`): one input, label `Folder`, placeholder `~/src`. Up to 6 completions under it, tilde form with a trailing `/`; the first is highlighted. Hidden folders appear only when the typed part starts with `.`.

| Under the box | Copy |
|---|---|
| Folder exists | Folder found · `Enter` adds it |
| No such folder, close match | Not found. Did you mean `~/src/`? · `Tab` accepts |
| No such folder, no match | No folder with this name. |

Footer, list: `1`/`2` where · `Space` check · `b` browse · `a` type a path · `Enter` next · `s` skip · `Shift+Tab` back
Footer, box: `Up`/`Down` move · `Tab` complete · `Enter` add · `Esc` close

### 12.2 Repositories step

One checklist. Local rows first (most recently changed first), then GitHub rows. A repository found both ways shows once, as local.

| Row | Text |
|---|---|
| Local | `[x] acme/api` · `local · ~/src/api` |
| GitHub | `[ ] acme/billing` · tag `GitHub` |

Filter line on top, placeholder `Type to filter`. Typing filters all rows (fuzzy); the filter runs before the 50-row cap.
Preselect is unchanged: all local rows when ≤ 10, else none. GitHub rows are never preselected.
GitHub rows load in the background on entering the step; their arrival moves neither checks nor cursor.

| State | Copy |
|---|---|
| GitHub loading | Loading GitHub repositories… (last line of the list) |
| `gh` missing or not logged in | Sign in with gh auth login to list GitHub repositories |
| GitHub request failed | Could not load GitHub repositories. Local ones are listed. |
| No rows at all | No repositories found. Go back and add a folder, or type `owner/name` when you start a session. |
| Filter matches nothing | No repository matches "<text>". |
| More than 50 match | Showing 50 of <n>. Type to narrow. |

Footer: type to filter · `Up`/`Down` move · `Space` check · `Enter` next · `s` skip (empty filter) · `Shift+Tab` back. While the filter has text, `s` is a letter and `Esc` clears the filter first.

### 12.3 New session: repository combobox

Prompt bar at the bottom. Step chips: `repo → where → task`. The chip row takes its steps from a list, so an `agent` chip fits without a layout change.
The list opens upward from the bar, max 8 rows visible, and scrolls. Placeholder: `Repository — type to search`.

| Group | Rows | Tag |
|---|---|---|
| (no heading) | Recent picks of this profile, max 5 | `recent` |
| (no heading) | Configured repositories, not repeating a recent one | none |
| Found (divider) | Background search results, not repeating a row above | `local` or `GitHub` |

Typing fuzzy-filters the first two groups at once. After 250 ms without a key the search runs: work folders, plus `gh search repos` when `gh` is logged in.
The search never blocks typing. A newer search replaces an older one; late results are dropped. The highlight does not move when results arrive.

| State | Copy |
|---|---|
| Search running | Searching… (last line) |
| Search found nothing | Nothing else found. |
| No configured repositories, empty input | No repositories listed. Type `owner/name`, or let Neil find them. (`Tab` opens step 3, as in §5) |
| Typed text is a valid `owner/name` in no list | Row: Use `owner/name` · `Enter` |
| Typed text is not a slug and matches nothing | No match. Type `owner/name`. |
| `gh` not ready | Searching local folders only. (quiet, once per wizard) |

Picking a `Found` row does not change the config. Every pick becomes the profile's top recent; recents live in per-profile state, not the config file.
Footer: `Up`/`Down` move · `Enter` pick · `Esc` cancel

### 12.4 CLI `neil init` (TTY)

```
Profile: work
Folders for local sessions
  1) ~/src        12 repositories
  2) ~/code        3 repositories
Numbers (1,2), a path, Enter for [1], s to skip:
Repositories: 4 local, 37 on GitHub
  1) local only  2) local and GitHub  3) choose  s) skip  [1]:
```

Without a `gh` login the GitHub count and option 2 are absent, and one line says: `GitHub: not signed in (gh auth login)`.
A wrong number or path repeats the question with: `Not a folder: <input>`. `--yes` takes local repositories only; `--gh-repos` adds the GitHub ones.

### 12.5 Acceptance criteria (continues §10)

21. Every setup step header shows `Profile: <name>`. Checked folders land in `profiles.<p>.work_dirs` of that profile only.
22. Checked repositories become `[[repos]]` entries. When the profile has a `repos` allow-list, each pick is in it after the write; without one, no list is created.
23. S03 shows the groups in the order work folders, recent repositories (≤ 8), added. An empty group has no heading.
24. `b` or `Browse…` opens the OS picker; the pick appears checked under "Added by you"; cancel changes nothing. Without a picker, `b` shows the toast from 12.1 and the step stays usable.
25. The path box shows ≤ 6 completions in tilde form with a trailing `/`. Hidden folders show only after a typed `.`.
26. In the box: `Tab` accepts the highlighted completion or the "did you mean"; `Enter` adds only an existing folder and is refused otherwise with the line shown; `Esc` closes and keeps the list. No list key acts while the box is open.
27. The Repositories step is interactive before GitHub rows arrive; their arrival moves neither cursor nor checks. With `gh` missing or logged out the quiet line shows and no error appears.
28. A filter that matches row 51 or later shows that row. `s` skips only with an empty filter.
29. Wizard, empty input: ≤ 5 `recent` rows first, then configured repositories, no duplicates.
30. Wizard: no search starts before 250 ms of silence. Keys typed during a search are never lost or delayed. Old results never replace newer ones.
31. `Enter` on a valid `owner/name` in no list goes to the next step. Picking a found repository leaves `neil.toml` byte-identical.
32. Recents are per profile: a pick in profile A is absent from profile B.
33. `neil init` accepts a number, several numbers, or a path at the folder question. `--yes` reads no stdin and adds GitHub repositories only with `--gh-repos`.

Screenshots: `92-setup-where-browse.png`, `93-setup-where-complete.png`, `94-setup-repos-github.png`, `95-new-session-repo-search.png`, `96-new-session-repo-recent.png`, `97-setup-repos-no-gh.png`.
