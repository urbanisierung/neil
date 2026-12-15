# Config reference (`neil.toml`)

Unknown keys are rejected. Keys named like `token|secret|password|api_key` are rejected anywhere (secrets come from stdin/keychain only). `neil config check` reports every error as `path: message`; `--json` adds a `hint` per error and `--file X` checks a candidate file in place of your user config without writing (see [AGENTS-CONFIG.md](AGENTS-CONFIG.md)). The JSON Schema of the whole file is [neil.schema.json](neil.schema.json) (`neil config schema --format json-schema`).

| Section | Keys |
|---|---|
| `[global]` | `layout` (`stage`, the only layout; `classic` opens Stage with one notice), `data_dir` (sqlite lives here), `max_concurrent_sessions` (FIFO beyond), `claude_bin`, `default_environment` (unset by default; see "Which environment a session gets"), `default_profile` (unset with > 1 profile: the first by name, with a warning) |
| `[notes]` | `sync_dir` (absolute or `~/…`; default off): keep each note as a markdown file in this folder and pick up edits made there. User config only: a later layer cannot set it. See [LANES.md](LANES.md#note-sync-folder-optional) |
| `[backup]` | `dir` (absolute or `~/…`; default `<data_dir>/backups`), `keep` (rotation, default 7, ≥1), `interval_secs` (0 = off). Layers can only narrow: a later layer cannot introduce or move it. See [BACKUP.md](BACKUP.md) |
| `[light]` | `rank` — permutation of `red blue yellow unknown pending green grey`, worst → best |
| `[thresholds]` | `watchdog_secs` (no VT change ⇒ `vt.stall`), `context_warn_pct`, `poll_secs`, `auto_archive_after_secs` |
| `[retention]` | `enabled` (off by default: nothing is deleted unless set to `true`), `archived_events_keep` (newest events kept per archived session; default 200, 20 to 100000), `learnings_max` (decided learnings kept; default 2000), `summaries_max` (machine summaries of archived sessions kept; default 5000). Live sessions, questions and your own text are never deleted |
| `[ui]` | `stale_days` (stage layout: age in days from which a session is in the stale fold; default 14, 1 to 3650), `stuck_after_h` (stage layout: hours without an event after which a running cloud session is stuck; default 2, 1 to 720), `reduce_motion` (no animation, transitions or smooth scrolling; default true), `catch_up` (the lanes' catch-up card opens by itself after 10 minutes without focus; default true) |
| `[overlay]` | `allow` ⊆ `pin mute note snooze` |
| `[prompts]` | `base`, `layers` (`base < environment < repo < task`) |
| `[[environments]]` | `id`, `cloud_env_id`, `prompt` |
| `[[repos]]` | `slug`, `environment` (unset by default), `match` (globs), `prompt`, `policy` (`keelstack\|bosun\|none`), `[repos.review_flow]` `steps`, `reviewers`, `auto_merge`, `approve` |
| `[[source]]` | `id`, `kind` (`github_pr`, `cloud_discovery`, `cloud_api` and `pr_watch`), `every_secs`; `pr_watch` also `repos`, `label`; `enabled` (`false` turns a source off), `cloud_discovery` also `repos`, `scan_account`, `all_branches`, `adopt_max_age_days`, `status_ref` |
| `[[state]]` | `name`, `light`, `enter`, `exit` (CEL; first matching `enter` wins, top-down) |
| `[flow.<name>]` | `stages`, `stage.<s>.when`, `[[flow.<name>.problems]]` `name`, `when`, `light` |
| `[[attention]]` | `name`, `when`, `priority`, `notify` |
| `[[queue]]` | `name`, `filter`, `order` (`oldest\|newest\|priority`) |
| `[group.<id>]` | `by` (`repo\|environment\|state\|light\|parent\|profile`), `title`, `order` |
| `[surface.web]` / `[surface.remote]` | `enabled`, `port` (web; always 127.0.0.1), `fields`, `verbs` ⊆ compiled ceiling |
| `[[web.view]]` | `id`, `title`, `queue` |
| `[[bind]]` | `key` (e.g. `ctrl+shift+m`), `view` (optional: `sessions\|prs\|feed\|ledger\|diary\|settings`), `action` (`next_needs_me toggle_unread answer_yes answer_no answer_enter line_input compact toggle_archived select_up select_down cancel open_wizard:<id> open_integrations[:<id>] add_tool open_capabilities`) |
| `[[wizard]]` | `id`, `key`, `steps` (`ask`, `kind` = `choice\|text`, `from` = `repos\|environments\|queues\|locations`; `ask = "where"` (`local\|cloud`) and `ask = "dir"` (a local working directory; left empty when the form also asks `where`, it uses the repository's checkout), see [LOCAL.md](LOCAL.md)), `run = "spawn"` |
| `[write.<name>]` | `shape` (compiled shape name), `verify` |
| `[profiles.<name>]` | `label`, `claude_bin`, `claude_config_dir`, `home`, `data_dir`, `default_environment`, `environments`, `repos`, `work_dirs`, `notify` (`os`), `default_location` (`cloud\|local`), `permission_mode`, `local_env`, `summarise` (diary summaries; default off) — see [PROFILES.md](PROFILES.md) and [LOCAL.md](LOCAL.md). Names: `[a-z0-9][a-z0-9_-]{0,31}`, no consecutive `-`/`_`, unique after `-` → `_` (env overrides are `<VAR>__<PROFILE>`). A session inherits only an allowlist of Neil's environment (PROFILES.md, "What a session inherits") |
| `[integrations.narro]` | `enabled` (default off), `bin` (the `narro` CLI; fixed by the first layer), `allowed_hosts` (exact or `*.domain.tld`; empty ⇒ none), `viewport` (`WxH`), `timeout_secs` (5–900, per command). Later layers can only disable, intersect hosts, shorten the timeout; they cannot introduce it. See [NARRO.md](NARRO.md) |
| `[bridges.slack]`, `[bridges.slack_threads]` | Removed. Slack now comes through Claude's own Slack connector (see [INTEGRATIONS.md](INTEGRATIONS.md)). An old section still loads and is ignored. |
| `[limits]` | `hold_queue_on_forecast` (default true): queued workflow and schedule starts wait while a reliable forecast says the plan limit is reached before its reset. A start by hand is never held by a forecast. User config only |
| `[ledger]` | `show_usd` (default true), `daily_warn_usd` (unset = off; when set, more than 0; notification kind `budget_warn` once a day), `[ledger.prices.<model>]` `input output cache_read cache_write_5m cache_write_1h` (US dollars per million, ≥ 0). User config only |
| `[diary]` | `summary_model` (default `haiku`), `summary_budget_usd` (default 0.02, more than 0), `summary_max_per_day` (default 50). Only profiles with `summarise = true` are summarised. User config only |
| `[config_agent]` | `model` (default `haiku`): the Claude model "Configure with agent" starts with (`--model`, this one session only). `neil config agent --model <m>` overrides it once. User config only |
| `[organize]` | `naming` (default false), `suggest` (default false), `model` (default `haiku`), `budget_usd` (default 0.01, more than 0), `max_per_day` (default 100, one shared cap for naming and grouping runs). A manual name always wins. See [ORGANIZE.md](ORGANIZE.md). User config only |
| `[rail]` | `relevance` (default true), `recent_mins` (default 120, 0–10080), `pinned_active` (default true), `muted_active` (default false), `group_by` (`repo` default, or `status`). The session rail lists an ACTIVE section first: sessions that need you, are stuck, are ready, are running, changed within `recent_mins`, or are pinned. Everything else sits in collapsed groups with counts, by repo or (`group_by = "status"`) by status: Idle, Done, Stale, Archived, Muted; each group's open state is remembered per mode. The sidebar header and the palette switch the mode without restart and remember the choice. `relevance = false` restores the older rail with open groups. See [design/sidebar-relevance.md](design/sidebar-relevance.md). User config only |
| `[open]` | `browser` (`system` default, or `chrome`), `chrome_profile` (the Chrome profile folder, `Default` or `Profile 2`; Settings > Advanced > open lists your profiles by name), `browser_cmd` (your own command as a list, `{url}` marks the link; wins over `browser`). Every link Neil opens (pull requests, claude.ai pages, setup pages) goes through it: macOS `open -na "Google Chrome" --args --profile-directory=<dir> <url>`, Linux `google-chrome --profile-directory=<dir> <url>`, Windows `chrome.exe …`. One config or `--instance` can so use its own Chrome profile. No shell is used and the link must be http(s). If it cannot start, Neil opens the system browser and shows the error. `global.browser` and `profiles.<p>.browser` still win. User config only |
| `[keys]` | `go_modifier` (`alt` default, `super`, `super!`): the modifier of the go chords (`Alt+G`, `Alt+V`, …) on Linux. `super` reads them with Super, for window managers that take `Alt` (i3, sway with `Mod1`); on GNOME, KDE, Cinnamon, COSMIC, Hyprland, Budgie and Unity (read from `XDG_CURRENT_DESKTOP`) the desktop takes Super chords itself, so Neil keeps `Alt` and says so once per start. `super!` uses Super without that check. Windows and macOS always use `Alt` / Option. A chord in `[[bind]]` may name `super` or `cmd` (the same key) as a modifier. User config only |
| `[shell]` | `history` (default true): record the commands typed in a session's shell terminals (bash, zsh, fish; commands only, redacted, local database). See [design/session-terminals-eval.md](design/session-terminals-eval.md). User config only |
| `[notify]` | `enabled`, `only_when_unfocused`, `dedupe_secs`, `max_per_minute`, `urgency`, `sound`, `sound_name`, `sound_file`, `[notify.quiet]` `start end utc_offset_minutes allow_critical`, `[notify.kinds.<kind>]` `enabled sound sound_name sound_file urgency`, `[notify.rules]` rule → kind, `mute_repos`, `mute_sessions`; see NOTIFICATIONS.md |

**Changes while Neil runs.** The files are watched. A change that touches only `[profiles]`,
`[[repos]]`, `[[environments]]`, `[global]` (all but `data_dir`), `[notify]`, `[thresholds]`,
`[light]`, `[overlay]`, `[prompts]`, `[ledger]`, `[diary]` or the rules (`state`, `flow`, `attention`, `queue`,
`group`) applies at once; running sessions keep their settings. A change to `data_dir`,
`[[source]]`, `[surface]`, `[web]`, `[[bind]]`, `[[wizard]]`, `[write]`, `[bridges]`,
`[integrations]`, `[backup]` or `[update]` applies after a restart (the window says so).

## Editing in the app

The Settings view (`Ctrl+,` or `Ctrl+6`) edits the same user file by keyboard. Pick a
section with `j`/`k` and `Enter`: Profiles, Environments and Repositories open a list of
entries, `Enter` opens an entry's fields, `Enter` on a field edits it (a switch toggles, a
reference or a choice opens a picker, a list of references a tick list with `Space`).
`a` adds an entry, `d` deletes one (an entry in use offers "reassign to … and delete"),
`Shift+R` renames one (every reference follows), `*` makes it the default, `x` resets a
field (removes the key).

Nothing is written until `Ctrl+S`. Until then the changes are a draft: the header counts
them, `Shift+D` shows the draft as a diff of the file, the inspector shows whether it is
valid, and an invalid draft is not saved. `Esc` on the section list asks once (save,
discard with `x`, keep editing); leaving the view keeps the draft (`●` on the tab).
`Ctrl+Z` undoes the last save, `Ctrl+E` opens the file, `c` asks Claude.

- The first environment you add becomes the default. `cloud_env_id` is shown in full: it
  is an identifier, not a secret. Empty means Claude's own default cloud environment.
- A value set by a stronger layer (`$NEIL_CONFIG`, `--config`) is shown read-only with the
  file that sets it. A `./neil.toml` is never written; its ignored keys are listed.
- When the file changed on disk under a draft, saving stops: `r` reloads the file and
  re-applies the draft, `x` discards it.
- In safe mode (the config does not load) Settings opens first; a save is accepted when it
  adds no new problem.

## Sync the config with git

Settings → "Config sync..." (or Ctrl+K "config sync") keeps `neil.toml`, `prompts/*.md` and
`session-profiles/*.md` of the user config folder in a private git repository of yours: type
`owner/name` or a git URL, pick one of your GitHub repositories, or let Neil create a private
one with `gh` (after you confirm). Neil commits and pushes each change by itself and pulls
on start and every 5 minutes, with your own git credentials. Nothing else in the folder is
shared (a `.gitignore` allows only those files). When two machines change the same file,
sync pauses and asks which version wins; the other one is kept next to the file. Details:
docs/design/tui/09-config-sync.md.
- A saved change to a restart-only section (see above) shows "Restart to apply" and `!` on
  the tab.
- Get started and Integrations open the setup checklist and the integrations hub.

The other sections:

- **Subscriptions**: a list and a form by kind (`github` shows repos, events, labels and
  ignored authors; `claude` shows connector, target, tools, model, budget and runs per
  day). `a` adds a GitHub subscription (switch `kind` with `Enter`). Each row shows whether
  it is running or paused; `m` pauses or resumes it. A change applies after a restart.
- **Workflows**: a read-only list of your workflow files with their schedule, newest run
  and trust. `Enter` opens the run log, `Ctrl+E` opens the selected file.
- **Notifications**: `general` (on/off, only when unfocused, urgency, sound, dedupe, rate
  limit, quiet hours), one group per kind (`kind: ci_failed`: on/off, sound, urgency) and
  the rules table (read-only). `t` sends a test notification with the saved settings.
- **Keys**: a read-only table of every action with its keys (yours from `[[bind]]` first)
  and where it applies. `/` filters it.
- **Ledger**: `show_usd`, `daily_warn_usd` and price overrides: `a` adds a model, its
  prices are fields, `d` removes the override.
- **Web, Backup, Updates**: forms of `[surface.web]`, `[surface.remote]`, `[backup]` and
  `[update]`.
- **Advanced**: forms of `global`, `thresholds`, `overlay`, `prompts`, `diary` and
  `integrations.narro`; the rule tables (`state`, `flow`, `attention`, `queue`, `group`,
  `bind`, `wizard`, `write`, `web`, `source`, `light`, `bridges`) as read-only TOML. Change
  those with `Ctrl+E` or `c`. The keys a `./neil.toml` tried to set are listed here.

A field set by a stronger layer is read-only in every section. Config holds no secrets:
tokens live in the keychain (`neil secret set`), so no Settings field shows one.

## Editing from the command line

These commands change only your user config file (`neil config path` shows it; never a
`./neil.toml`). Each one checks the result, prints the changed lines and writes the file
with mode 0600. An invalid result, or a file that changed while the command ran, writes
nothing and exits 1.

```
neil config set <key> <value>          # neil config set ledger.daily_warn_usd 20
neil config unset <key>
neil config add <section> [--id x] [k=v …]   # environments, repos, subscription, profiles
neil config rm <section> <id> [--reassign-to y]
neil config rename <section> <old> <new>
```

A value is read as TOML when it is one (`6`, `true`, `["a", "b"]`), else as text. `rename`
also rewrites every key that names the entry: `global.default_environment`,
`repos[].environment`, `profiles.<p>.default_environment`, `profiles.<p>.environments`,
`global.default_profile` and `profiles.<p>.repos`. `rm` refuses while such keys exist and
lists them; `--reassign-to` moves them to another entry first. Keys named like a secret are
refused. `cloud_env_id` is an identifier, not a secret, and is shown in the diff.

## Which environment a session gets

A default never names something an edit can remove. `global.default_environment` and
`repos[].environment` are unset unless you set them. A new session takes the first of:

1. its repository's `environment`;
2. its profile's `default_environment`;
3. `global.default_environment`;
4. the `[[environments]]` entry with id `default`;
5. the only `[[environments]]` entry;
6. the first entry, with the warning "several environments, none is the default";
7. the implicit environment `default`, when there are no `[[environments]]` at all.

Only environments the profile may use (`profiles.<p>.environments`) count, in every step.
So adding a first `[[environments]]` entry (for example `id = "staging"`) is valid on its
own, and sessions go there. A value you write is checked: an unknown id is an error that
names it and lists the defined ones (with no entries, that is `"default"`). A repository's
or profile's choice that the profile may not use is an error too; the global default is
then skipped instead. `cloud_env_id` is checked for shape only (letters, digits, `_`, `-`).

The same rule holds for profiles: several `[profiles.*]` and no `global.default_profile`
gives a warning and the first profile by name.

## Every setting: what it does and its default

No file is needed: with no config Neil runs on these defaults. `neil config explain [KEY]` prints the same text with the current value and the layer that set it; `neil init` writes only the keys you change. This table is generated from the code (`neil_core::config::docs`) and a test keeps it current. `neil config schema [--format md|json|json-schema]` prints the whole schema for tools (`json-schema`: JSON Schema draft 2020-12 generated from the code, with workflow files under `$defs/Workflow`; `neil config explain <key>` also prints its type, allowed values and an example), and `neil config prompt [--item ID] [--file PATH]` prints a ready prompt for asking Claude to edit your config (secret-like values shown as "set", output redacted). `neil config agent [--profile P] [--model M] [REQUEST…]` (palette: "Configure with agent") starts a local Claude session of that profile in your config directory with [AGENTS-CONFIG.md](AGENTS-CONFIG.md) as its first message, the path of the running `neil` binary and your request (without one the agent asks what to change); say e.g. "only include acme/api and acme/web in the work profile". The session runs `claude --model <M>` (`--model`, else `config_agent.model`, default `haiku`) and shows the model in its title; no other session changes, opencode ignores it. Neil stores the model and the `--allowedTools` rule with the session, so a session resumed after a restart (`claude --resume`) runs on the same model with the same rule (sessions without them resume as before). If `config check` fails twice, the guide tells the person to re-run with `--model sonnet` (no automatic switch). The session uses the profile's permission mode (default: asks before edits), except that this one session is also started with `--allowedTools "Bash(<neil exe> config:*)"`, so it runs only the `config` subcommand of the exact running binary without asking (everything else still asks; the profile and other sessions are unchanged; no rule if the path is relative or contains a comma). It writes only your user config, never a repository's `./neil.toml`, and the "config changed" bar and diff apply as for "Configure with Claude".

`global.layout` is kept so old files load: `stage` is the only layout. `classic` (in the file or in `NEIL_LAYOUT`) opens Stage and shows one notice.

`global.browser` and `profiles.<p>.browser` choose the browser for links Neil opens: a command list (`{url}` placeholder, else the link is added last), no shell, user config only. Recipes: [PROFILES.md](PROFILES.md#browser-per-profile).

`global.keep_sessions` (default `false`, user config only, macOS and Linux): each local session runs under a small holder process, so closing, restarting or updating Neil does not end it; the next start attaches again. `neil sessions holders` lists them, `--stop` ends them. Details and limits: [LOCAL.md](LOCAL.md#keep-sessions-across-a-restart).

<!-- config-docs:begin -->
| Key | Explanation | Default |
|---|---|---|
| `global.claude_bin` | The Claude Code program Neil runs for every session. | `claude` (on PATH) |
| `global.layout` | Window layout: `stage` only; `classic` opens Stage with one notice. | `stage` |
| `global.opencode_bin` | The opencode program Neil runs for opencode sessions. | `opencode` (on PATH) |
| `global.data_dir` | Folder for Neil's database, logs and backups (`--instance NAME`: its `instances/NAME`). | `~/.local/share/neil` |
| `global.max_concurrent_sessions` | How many sessions run at once; more wait in line. | `4` |
| `global.default_environment` | The environment a new session uses when you name none. | `default` |
| `global.perf_overlay` | Start with the performance overlay on; the key ctrl+shift+d toggles it. | `false` |
| `global.keep_sessions` | Keep local sessions running while Neil is closed or updated (macOS, Linux). | `false` |
| `global.default_profile` | The Claude login used when you name none; needed with several profiles. | the only profile |
| `global.browser` | Browser command for links Neil opens; `{url}` marks where the link goes. | the system default browser |
| `profiles.<p>.label` | Name shown for this login in the window. | the profile name |
| `profiles.<p>.claude_bin` | A different Claude program for this login. | `global.claude_bin` |
| `profiles.<p>.claude_config_dir` | Folder holding this login's Claude settings and credentials. | `~/.claude` |
| `profiles.<p>.browser` | Browser command for this login's links, such as one Chrome profile. | `global.browser`, else the system default |
| `profiles.<p>.gh_config_dir` | Folder of another GitHub login (`gh`) used to find this login's cloud sessions. | the default `gh` login |
| `profiles.<p>.cloud_scope` | Repos whose cloud sessions it shows: `owner/*`, `owner/name`; `!` excludes (empty: all). | none |
| `profiles.<p>.opencode_bin` | A different opencode program for this login. | `global.opencode_bin` |
| `profiles.<p>.agent_bin` | Per-agent programs for this login (`{ codex = "/opt/codex" }`); beat `[[agent]] bin`. | `[[agent]] bin` |
| `profiles.<p>.default_agent` | Agent a new session runs when you do not say: `claude`, `codex` or another (AGENTS.md). | `claude` |
| `profiles.<p>.home` | Home folder sessions of this login see. | your home |
| `profiles.<p>.data_dir` | Separate Neil data folder for this login. | `global.data_dir` |
| `profiles.<p>.default_environment` | Environment new sessions of this login use. | `global.default_environment` |
| `profiles.<p>.environments` | Environments this login may use. | all |
| `profiles.<p>.repos` | Repos it may use: `owner/name`, `owner/*`; `!` excludes and wins (unset: all; `[]`: none). | all |
| `profiles.<p>.default_location` | Where a new session runs when you do not say: `cloud` or `local`. | `cloud` |
| `profiles.<p>.work_dirs` | Folders local sessions may work in; the first is the default. | your home |
| `profiles.<p>.permission_mode` | How much a local session may do without asking you. | `default` (ask) |
| `profiles.<p>.local_env` | Extra environment variables local sessions may see. | none |
| `profiles.<p>.notify` | Where this login's notifications go: `os` (other names are ignored with a warning). | all configured |
| `profiles.<p>.summarise` | Write a short diary summary of this login's finished sessions (costs money). | `false` |
| `profiles.<p>.narro_hosts` | Sites this login's browser checks may open. | integration list |
| `repos.slug` | A repository offered in the new-session picker (`owner/name`). | none |
| `repos.path` | Checkout of this repository; optional: found under work_dirs by its origin, else cloned. | none |
| `repos.environment` | Environment sessions for this repository use. | `default` |
| `repos.match` | Folder patterns that count as this repository. | none |
| `repos.prompt` | Extra instructions added for sessions in this repository. | empty |
| `repos.policy` | A stricter review rule set for this repository. | `none` |
| `repos.review_flow.steps` | Review steps a pull request must pass. | none |
| `repos.review_flow.reviewers` | Who reviews a pull request in this repository. | none |
| `repos.review_flow.auto_merge` | Whether a pull request merges by itself once it passes. | `false` |
| `repos.review_flow.approve` | Allow a confirmed approve of other people's ready watched PRs; never automatic. | `false` |
| `repos.review_flow.auto_merge_without_review` | Allow auto-merge without an approving review (checks must still be green). | `false` |
| `repos.cloud_env` | Cloud environment id its cloud sessions start in (user config only). | none |
| `repos.cloud_with` | Other repos (`owner/name`) its cloud sessions also need (user config only). | none |
| `repos.needs_secrets` | Needs credentials kept on this machine: never sent to the cloud (user config only). | `false` |
| `environments.id` | Short name of a place sessions run in. | implicit `default` |
| `environments.cloud_env_id` | The Claude cloud environment behind that name. | Claude's own default |
| `environments.prompt` | Extra instructions for sessions in this environment. | empty |
| `prompts.base` | Instructions added to every session. | empty |
| `prompts.layers` | Order in which instruction parts are joined. | `base, environment, repo, task` |
| `notify.enabled` | Desktop notifications when a session needs you. | `true` |
| `notify.only_when_unfocused` | Stay silent while the Neil window is in front. | `true` |
| `notify.dedupe_secs` | Do not repeat the same notification within this time. | `60` |
| `notify.max_per_minute` | Upper limit of notifications per minute. | `6` |
| `notify.urgency` | How insistent notifications are: `low`, `normal`, `critical`. | `normal` |
| `notify.sound` | Play a sound with each notification. | `true` |
| `notify.sound_name` | Which system sound to play. | system |
| `notify.sound_file` | A sound file of your own to play instead. | none |
| `notify.quiet.start` | Time of day when quiet hours begin, as `HH:MM`. | none |
| `notify.quiet.end` | Time of day when quiet hours end, as `HH:MM`. | none |
| `notify.quiet.utc_offset_minutes` | Time zone of quiet hours, as minutes from UTC. | local |
| `notify.quiet.allow_critical` | Whether critical notifications still come through in quiet hours. | `false` |
| `notify.kinds.<kind>.enabled` | Turn notifications for this kind of event on or off. | inherit |
| `notify.kinds.<kind>.sound` | Play a sound for this kind of event. | inherit |
| `notify.kinds.<kind>.sound_name` | Which system sound to play for this kind of event. | inherit |
| `notify.kinds.<kind>.sound_file` | A sound file of your own for this kind of event. | inherit |
| `notify.kinds.<kind>.urgency` | How insistent notifications of this kind are. | inherit |
| `notify.rules.<n>` | Which rule name raises which kind of notification. | built-in |
| `notify.mute_repos` | Repositories (`owner/name`) whose sessions never raise a desktop notification. | none |
| `notify.mute_sessions` | Session ids that never raise a desktop notification. | none |
| `thresholds.watchdog_secs` | A session with no screen change for this long is marked stalled. | `900` |
| `thresholds.context_warn_pct` | Warn when a session's context is this full. | `80` |
| `thresholds.poll_secs` | How often Neil reads each session's screen. | `5` |
| `thresholds.auto_archive_after_secs` | A finished session leaves the list after this long. | `3600` |
| `ui.stale_days` | A session this many days old is in the stale fold of the Sessions lens (stage layout). | `14` |
| `ui.stuck_after_h` | A running cloud session with no event for this many hours is stuck (stage layout). | `2` |
| `ui.reduce_motion` | Keep the UI free of animation, transitions and smooth scrolling (stage layout). | `true` |
| `ui.catch_up` | The lanes' catch-up card (`w`) opens by itself after 10 minutes without focus. | `true` |
| `grants.enabled` | Offer session grants (G): a scoped, expiring auto-allow for one MCP tool of one session. | `true` |
| `grants.max_minutes` | Longest life of a session grant in minutes; only lowers the 8 h cap. | `480` |
| `retention.enabled` | Turn on the history cleanup below; off by default, nothing is deleted unless set. | `false` |
| `retention.archived_events_keep` | Newest events kept per archived session; older terminal noise goes. | `200` |
| `retention.learnings_max` | Decided learnings kept; the oldest go first (undecided stay). | `2000` |
| `retention.summaries_max` | Machine summaries of archived sessions kept; the oldest go first. | `5000` |
| `light.rank` | Which status colour wins when a group mixes several, worst first. | red ... grey |
| `overlay.allow` | Personal marks you may put on a session. | `pin, mute, note, snooze` |
| `source.id` | Short name of an outside feed Neil reads (pull requests). | none |
| `source.kind` | The kind of outside feed: `github_pr`, `cloud_discovery`, `cloud_api` or `pr_watch`. | none |
| `source.every_secs` | How often Neil reads that feed. | `60` |
| `source.label` | `pr_watch`: list only open pull requests with this label. | none |
| `source.repos` | Repositories (owner/name) to watch, for `cloud_discovery` or `pr_watch`. | none |
| `source.scan_account` | `cloud_discovery`: also find repositories from your own push events. | `true` |
| `source.all_branches` | `cloud_discovery`: not implemented yet. | `false` |
| `source.adopt_max_age_days` | Cloud sources: older sessions are not added; finished adopted ones are archived. | `3` |
| `source.enabled` | `false` turns the source off; for `cloud_api`, also the implicit one. | `true` |
| `source.status_ref` | `cloud_discovery`: also read the optional status branch a cloud-session hook writes. | `false` |
| `subscription.id` | Short name of something outside Neil you watch. | none |
| `subscription.kind` | What to watch: `github` repositories, a `claude` connector or a `plugin`. | none |
| `subscription.enabled` | Turn this subscription on or off. | `true` |
| `subscription.every_secs` | Seconds between two looks. | `60` github, `900` claude |
| `subscription.notify` | Also show a desktop notification for each new event. | `false` |
| `subscription.repos` | GitHub repositories to watch, as owner/name. | none |
| `subscription.events` | Which GitHub events to report. | all |
| `subscription.labels` | Report label events only for these labels. | any |
| `subscription.ignore_authors` | Ignore events by these GitHub logins, for example bots. | none |
| `subscription.plugin` | The installed plugin to poll (kind `plugin`), see `neil plugin show`. | none |
| `subscription.connector` | The Claude connector (MCP server) to read, for example `slack`. | none |
| `subscription.target` | What to read with it, for example a channel name. | none |
| `subscription.tools` | Read tools of that connector Claude may use. | Slack read tools |
| `subscription.model` | The Claude model for each look. | `haiku` |
| `subscription.max_budget_usd` | Most US dollars one look may spend. | `0.05` |
| `subscription.max_runs_per_day` | Most looks per day; it stops for the day after that. | `48` |
| `state.name` | Name of a session state. | built-in set |
| `state.light` | The status colour of that state. | none |
| `state.enter` | The rule that puts a session into that state. | empty |
| `state.exit` | The rule that takes a session out of that state. | none |
| `flow.<n>.stages` | Stages a pull request moves through, in order. | none |
| `flow.<n>.stage.<s>.when` | The rule that detects this stage of a pull request. | none |
| `flow.<n>.problems.name` | Name of a problem a pull request can have. | none |
| `flow.<n>.problems.when` | The rule that detects that problem. | none |
| `flow.<n>.problems.light` | The status colour shown for that problem. | none |
| `attention.name` | Name of a rule for "this needs you". | built-in set |
| `attention.when` | The condition under which a session needs you. | none |
| `attention.priority` | How urgent this rule is; higher comes first. | `0` |
| `attention.notify` | Where to announce this rule, for example `os`. | none |
| `queue.name` | Name of a saved list of sessions. | none |
| `queue.filter` | The rule choosing which sessions are in that list. | none |
| `queue.order` | How that list is sorted. | `oldest` |
| `group.<id>.by` | What the fleet list is grouped by. | by repository |
| `group.<id>.title` | Title shown for each group. | empty |
| `group.<id>.order` | Position of this grouping among the others. | `0` |
| `bind.key` | Your own key for an action. | built-in keys |
| `bind.action` | The action that key runs. | none |
| `bind.view` | Only in this view: sessions, prs, feed, ledger, diary or settings. | every view |
| `wizard.id` | Short name of your own "new session" form. | built-in form |
| `wizard.key` | The key that opens your own form. | none |
| `wizard.steps.ask` | What this form step asks for. | none |
| `wizard.steps.kind` | How this form step takes its answer: `choice` or `text`. | none |
| `wizard.steps.from` | Where a choice step takes its options from. | none |
| `wizard.run` | What the form does when you finish it. | none |
| `write.<n>.shape` | A kind of text Neil may type into a session. | built-in set |
| `write.<n>.verify` | The check Neil runs after typing that kind of text. | built-in set |
| `surface.web.enabled` | A read-only page of your fleet on this computer only. | `false` |
| `surface.web.port` | Port of that page (always 127.0.0.1); `0` = a free port (see `web.port`). | `7341`; `0` in a named instance |
| `surface.web.fields` | What the page may show; can only be less than the built-in limit. | none |
| `surface.web.verbs` | What the page may do; can only be less than the built-in limit. | none |
| `surface.remote.enabled` | Remote control through bridges. | `false` |
| `surface.remote.port` | Port for remote control. | none |
| `surface.remote.fields` | What remote control may show; can only be less than the built-in limit. | none |
| `surface.remote.verbs` | What remote control may do; can only be less than the built-in limit. | none |
| `bridges.slack` | Removed: Slack comes through Claude's own connector; an old section is ignored. | none |
| `bridges.slack_threads` | Removed with Slack threads; an old section is ignored. | none |
| `web.view.id` | Short name of a tab on the web page. | none |
| `web.view.title` | Title of that tab. | none |
| `web.view.queue` | The saved list that tab shows. | none |
| `integrations.narro.enabled` | Browser checks through the Narro program. | `false` |
| `integrations.narro.bin` | The Narro program to run. | `narro` |
| `integrations.narro.allowed_hosts` | Sites a browser check may open. | none |
| `integrations.narro.viewport` | Window size of the browser, as width x height. | `1280x800` |
| `integrations.narro.timeout_secs` | Time limit for each browser check. | `120` |
| `backup.dir` | Where database copies go. | `<data_dir>/backups` |
| `backup.keep` | How many database copies are kept. | `7` |
| `backup.interval_secs` | How often a database copy is made, in seconds; 0 is off. | off |
| `update.auto` | Check for a new Neil version at start. | `true` |
| `limits.hold_queue_on_forecast` | Hold queued workflow starts while the forecast reaches the plan limit before its reset. | `true` |
| `ledger.show_usd` | Show an estimated US dollar cost next to usage counts. | `true` |
| `ledger.daily_warn_usd` | Notify once a day when the day's estimated cost passes this. | off |
| `ledger.prices.<model>.input` | US dollars per million input units for this model. | built-in |
| `ledger.prices.<model>.output` | US dollars per million output units for this model. | built-in |
| `ledger.prices.<model>.cache_read` | US dollars per million cache-read units for this model. | built-in |
| `ledger.prices.<model>.cache_write_5m` | US dollars per million 5-minute cache-write units. | built-in |
| `ledger.prices.<model>.cache_write_1h` | US dollars per million 1-hour cache-write units. | built-in |
| `diary.summary_model` | The Claude model that writes diary summaries. | `haiku` |
| `diary.summary_budget_usd` | Most US dollars one diary summary may spend. | `0.02` |
| `diary.summary_max_per_day` | Most diary summaries per day. | `50` |
| `notes.sync_dir` | Folder that also holds each note as a markdown file; edits there are picked up. | off |
| `organize.naming` | Let a cheap Claude model name sessions (costs money). | `false` |
| `organize.suggest` | Let a cheap Claude model suggest session groups (costs money). | `false` |
| `organize.model` | The Claude model that names and groups sessions. | `haiku` |
| `organize.budget_usd` | Most US dollars one naming or grouping run may spend. | `0.01` |
| `organize.max_per_day` | Most cheap-model runs per day, naming and grouping together (one shared cap). | `100` |
| `rail.relevance` | Put an ACTIVE section on top of the rail; the rest sit in collapsed groups. | `true` |
| `rail.recent_mins` | Minutes a changed session stays in ACTIVE (0 = only running ones). | `120` |
| `rail.pinned_active` | Pinned sessions always stay in ACTIVE. | `true` |
| `rail.muted_active` | Let muted or snoozed sessions be in ACTIVE (else their group, unless they need you). | `false` |
| `rail.group_by` | Split collapsed groups by `repo` or `status`; the sidebar switch is remembered. | `repo` |
| `keys.go_modifier` | Linux: modifier of the go chords; `super` keeps `alt` where the desktop takes Super. | `alt` |
| `keys.commit` | The commit key: accepts a confirm, sends a field (any terminal; Ctrl+J, Alt+Enter stay). | `ctrl+s` |
| `open.browser` | Browser for links Neil opens: `system` or `chrome`. | `system` |
| `open.chrome_profile` | Chrome profile folder (`Profile 2`); enter lists your profiles. | Chrome's last used |
| `open.browser_cmd` | Your own browser command, with `{url}` where the link goes (wins over `browser`). | none |
| `shell.history` | Record commands typed in session shells (bash, zsh, fish; redacted, local only). | `true` |
| `allow_rules.suggest` | Suggest an exact read-only command after you answered yes to it in 3 sessions on 2 days. | `true` |
| `allow_rules.rule` | Exact read-only commands new local sessions in that folder run without asking. | none |
| `agent.name` | A coding agent to change (`opencode`, `codex`, `gemini`, `aider`) or add. | none |
| `agent.label` | Name of that agent in the picker and Details. | the built-in label, else the name |
| `agent.bin` | The agent's program: a path or a name on PATH. | the built-in name, else the name |
| `agent.args` | Arguments on every start, before the prompt. | none |
| `agent.prompt` | Where the first prompt goes: `arg`, `flag:<flag>`, `type` or `none`. | built-in, else `none` |
| `agent.resume` | Arguments that resume the folder's last session; `[]`: no resume. | built-in, else none |
| `agent.resume_id` | Arguments that resume one known session; `{id}` marks its id. | built-in (codex, gemini), else none |
| `agent.usage` | Where usage numbers come from: `codex`, `gemini` (session files) or `none` (—). | built-in, else `none` |
| `command.name` | A saved command's name in the `!` palette (WATCHES.md). | none |
| `command.argv` | The program and its arguments; no shell unless you write `sh -c`. | none |
| `command.project` | A project name or `owner/name` it is for; without it, every project. | none |
| `command.cwd` | Folder it runs in (`~/` allowed). | the project's first repository checkout |
| `command.kind` | `watch` (runs until stopped) or `once` (a non-zero exit needs you). | `watch` |
| `command.parser` | How output becomes state: `auto`, `kubectl-pods`, `docker-ps`, `rules` … (WATCHES.md). | `auto` |
| `command.ok` | Regular expressions: a matching line means all is well. | none |
| `command.fail` | Regular expressions: a matching line means it failed and needs you. | none |
| `command.every` | `once` only: run again this long after the last run ended (`"10s"`, `"1h"`; min 5s). | run once |
| `command.notify` | Notify when it needs you (`true`), never (`false`) or only when it failed (`"fail"`). | `true` |
| `project.name` | A declared Claude Code project: its name in the Left column and palette (PROJECTS.md). | none |
| `project.url` | Its page, `https://claude.ai/code/<id>` (https, claude.ai only); Neil only opens it. | none |
| `project.repos` | Repositories (`owner/name`) whose sessions group under it. | none |
| `project.dirs` | Folders (`~/` allowed) whose sessions group under it. | none |
| `review_loop.enabled` | Run review loops on your own pull requests (user config only). | `false` |
| `review_loop.bot_logins` | Logins that count as review bots; checked against `gh` bot type. | none |
| `review_loop.max_rounds` | Copilot rounds per pull request; the loop stops at the cap. | `3` |
| `review_loop.auto_copilot` | Let Neil re-request a Copilot review itself. | `false` |
| `review_loop.auto_reply` | Let Neil post the "fixed" reply itself. | `false` |
| `review_loop.channel` | Public Slack channel for the review thread; none turns the Slack half off. | none |
| `mentions.enabled` | Look for Slack mentions of you (user config only). | `false` |
| `mentions.user_id` | Your Slack user id; a result counts only when its text holds `<@id>`. | none |
| `mentions.handle` | Your Slack handle; the other text that counts as a mention. | none |
| `mentions.every_secs` | Seconds between mention polls (at least 60). | `300` |
| `mentions.max_runs_per_day` | Most mention polls per day. | `48` |
| `focus.default_minutes` | Length of focus mode when you give no number. | `45` |
| `config_agent.model` | The Claude model for Configure with agent (`--model` overrides once). | `haiku` |
<!-- config-docs:end -->

**Scope always holds.** `cloud_scope` (cloud sessions) and `repos` (all sessions) of a profile
apply to everything Neil shows, also to sessions stored before the change: every lens, count,
search, notification, the web view and `neil sessions list` (`--all` lists them anyway). Rows
outside the scope are hidden, never deleted, and are not polled; they show again when the scope
changes back, with no restart. Sessions with no known repository always show. The Sessions lens
says "N hidden by profile scope"; click it to open the setting.

### Cloud discovery source

`[[source]] kind = "cloud_api"` (`id`, `every_secs`, `adopt_max_age_days`) reads the session list of your claude.ai login from the local `claude` CLI, once per login (profiles with their own `claude_config_dir` are asked separately). Neil reads no token and sends nothing to a session. It runs by default (every 60 s) when none is configured and `claude` is signed in; `enabled = false` on a `cloud_api` source turns it off. It finds sessions with no commit and on any repository, with the states `cloud_busy`, `cloud_idle`, `cloud_waiting` (the session waits for you), `cloud_failed`, `cloud_unknown`, `cloud_done`, and the real parent of a session another session started. A session archived at claude.ai is archived in Neil. While it works for a profile, `cloud_discovery` adds no rows for that profile. When it does not work (not signed in, organization policy, old `claude`), Neil says so once in the log and `cloud_discovery` works as before. Details: [design/cloud-api.md](design/cloud-api.md).

`[[source]] kind = "pr_watch"` (`id`, `repos`, `label`, `every_secs`, at least 60, default 60) lists the open pull requests of `repos` that carry `label` in the PRs view (Watched), yours and other people's: yours = you are the author or an assignee. It reads GitHub with your local `gh` login on the PRs view's own poll (no extra loop) and writes nothing. For each PR it shows whether it is ready to approve and, if not, why: draft, merge conflicts, behind base, required checks failing or pending, changes requested, unresolved conversations. Approving is a separate, deliberate action (a key and a confirm dialog, never automatic) and needs `review_flow.approve = true` on the repository plus `[write.approve] shape = "gh_pr_approve"`; your own PRs are never approved (GitHub forbids it) — auto-merge is offered for them instead (`review_flow.auto_merge`, `[write.auto_merge] shape = "gh_pr_auto_merge"`). See [UX.md](UX.md) and [WORKFLOWS.md](WORKFLOWS.md#approve-never-unattended).

```toml
[[source]]
id = "ready-prs"
kind = "pr_watch"
repos = ["acme/api", "acme/web"]
label = "ready for review"
every_secs = 120

[[repos]]
slug = "acme/api"
# path = "~/src/api"   # optional: found under work_dirs by its origin remote when unset
policy = "keelstack"
[repos.review_flow]
approve = true

[write.approve]
shape = "gh_pr_approve"
verify = "gh_pr_approved"
```

`[[source]] kind = "cloud_discovery"` finds cloud sessions you started outside Neil (phone, web). It reads GitHub with your local `gh` login and writes nothing. It adds a row for each session it finds, in state `discovered`, and then follows it with the states `cloud_active`, `cloud_quiet`, `cloud_stale`, `cloud_done` (events `session.discovered`, `session.cloud_activity`). `repos` lists repositories to watch always (repositories of your profiles are added). A listed repository is watched, but only `claude/*` branches that you pushed yourself are added: a colleague's sessions in a shared repository are never adopted. `scan_account` (default on) also finds repositories from your own push events. `adopt_max_age_days` (default 3) skips sessions whose last commit is older, and archives adopted rows that old once they are finished. Ownership comes from the repository activity API (your own pushes), not only the event feed. `profiles.<p>.cloud_scope = ["owner/*", "owner/name"]` assigns repositories to a profile: the first profile whose scope matches adopts the session; with any scope set, event-feed repositories that match no scope are ignored (unless the default profile has no scope). `all_branches` is read but not used yet. `status_ref = true` also reads the optional status branch `claude/neil-status/<id>` that a hook in the cloud session writes (install it with `neil sessions cloud-hook --setup-script`): states `cloud_busy` / `cloud_idle` / `cloud_done`, real parent/child links and subagents; Neil deletes the branches of the sessions it follows when they are done. A profile with `gh_config_dir` is scanned with that other `gh` login (`GH_CONFIG_DIR`). How it works and its limits: [CLOUD_FOLLOW.md](CLOUD_FOLLOW.md).

### Built-in states and attention rules

If no layer defines any `[[state]]`, Neil uses built-in states: `needs_me` (red, on
`vt.decision` or `vt.blocked`), `working` (green, `vt.working`/`vt.activity`), `stalled`
(yellow, `vt.stall`), `idle` (blue, `vt.idle`), `pending`, `done` (exit code 0), `failed`
(non-zero exit or `session.failed`), `terminated` and `unknown` (`session.lost`).
Two more cover screens Neil cannot read: `unknown_screen` (red, `detect.unknown_screen`,
part of the `needs_me` attention rule) and `maybe_waiting` (blue, `vt.maybe_waiting`,
opencode only, no notification).
If no layer defines any `[[attention]]`, built-in rules with `notify = ["os"]` cover
`needs_me` (asked: needs input) and `failed` only; a finished turn (`idle`), `stalled`,
`done` and `terminated` do not notify. Add your own `[[attention]]` rule with `notify = ["os"]`
(e.g. `when = 'session.state == "idle"'`) to get them back; your rules replace the built-ins. The two are independent: defining even one rule of a kind replaces all
built-in rules of that kind, so existing configs behave as before. Source:
`crates/neil-core/src/config/defaults.toml`.

### Events the state rules see (`event.kind`)

Read off the session's screen once per `poll_secs` tick, each reported once per edge:

| Kind | When | `event.data` |
|---|---|---|
| `vt.decision` / `vt.decision_cleared` | a numbered or y/n prompt appears / leaves the screen | `line`, `kind`, `question` |
| `vt.blocked` / `vt.blocked_cleared` | a first-run screen waits for you (theme, folder trust, login, "Press Enter to continue") / goes away | `kind` (`ThemePicker`, `TrustFolder`, `PressEnter`, `Login`), `summary` |
| `vt.working` | a turn starts running (`esc to interrupt`), once per turn | |
| `vt.idle` | the turn finished: the input box sat idle for 0.7 s after work was seen; a session idle like this is never reported as stalled | `turn_done` (the `✻ … for 3s` line, or null) |
| `vt.activity` | the screen changed after a decision, block or stall | |
| `vt.stall` / `vt.resumed` | no screen change for `watchdog_secs` while not idle, blocked or deciding / changed again | `secs` |
| `vt.context_high` | context use crossed `context_warn_pct` | `pct` |
| `vt.maybe_waiting` | opencode only: no output for 3 s with the cursor showing (low confidence; ends with the next output) | |
| `detect.unknown_screen` | a claude hook said a permission prompt is up and no prompt was read off the screen for 2 s (local claude; see [LOCAL.md](LOCAL.md#hooks-and-the-version-probe)) | `hook` |
| `detect.untested_version` | the session's `claude --version` is not a version Neil's screen reading was tested with; once per version and run; changes no state | `version`, `tested`, `message` |
| `detect.health` | a hook-vs-screen disagreement, or a session believed working with no output and no hook for 10 min; counted by `neil doctor`; changes no state | `reason` (`hook_only`, `silent`), `mins`, `hook_only`, `silent` |
| `session.spawned`, `session.failed`, `session.exited`, `session.terminated`, `session.lost` | lifecycle; `session.status` is already updated when the event is seen | `pid`; `error`; `code`, `reason` |


Where the file lives: `neil config path` lists every layer, marks which exist and shows where `neil init` writes. Lookup order, each later layer only narrowing the earlier ones: `/etc/neil/neil.toml`, `$XDG_CONFIG_HOME/neil/neil.toml`, `~/.config/neil/neil.toml`, `%APPDATA%\neil\neil.toml` (Windows), `./neil.toml` (restricted), the file named by `NEIL_CONFIG`, then `--config`. An invalid file puts Neil in safe mode (see [SECURITY.md](SECURITY.md)).

Layer order and origin: `default < /etc (system) < user < ./neil.toml (project) < $NEIL_CONFIG (env) < --config`. List items merge by key (`repos.slug`, `source.id`, `profiles.<p>`, `environments.id`, `wizard.id`, `bind.key`); `[[state]]`, `[[attention]]` (user and system layers only) and `[[queue]]` are replaced as a whole by the last layer that defines any. `neil config explain <key>` prints `set by: <layer> (<file>)` (`default`, `system`, `user`, `project`, `env`, `--config`): the last layer that sets the key; a project key that is not allowed there is skipped and the layer below is shown. User workflows also live in `<config dir>/workflows` (see [WORKFLOWS.md](WORKFLOWS.md)).

`./neil.toml` (the working directory, e.g. a cloned repository) may only set display and narrowing keys: `global.max_concurrent_sessions`, `[light]`, `[overlay]`, `[[state]]`, `[flow.*]`, `[[queue]]`, `[group.*]`, `[web]` and `update.auto`. `[notify]` and `[[attention]]` are not allowed (they decide what interrupts you), nor are subscriptions, sources or `[thresholds]` (a repository must not archive or stall-mark your sessions). A `./neil.toml` that is broken, larger than 256 KiB or not a regular file is skipped with a warning; it never puts Neil into safe mode. Every other key (program paths, data and backup dirs, profiles, prompts, environments, repos, sources, surfaces, keys, wizards, writes, bridges, integrations) is ignored, keeps the value of the layers below it, and is named by `neil doctor` (`warn local`) and the window's config banner, which also name the repository workflow files (`.neil/workflows`, never loaded) and `.neil/subscriptions.toml` (never read) they found.

**Migration.** A repository may change display settings only. To keep what a repository used to set: move `[notify]` and `[[attention]]` from a repository's `./neil.toml`, `.neil/workflows/*.toml` and `.neil/subscriptions.toml` into your own config (`neil config path`) or your own `workflows` dir (`~/.config/neil/workflows`). `neil doctor` (`warn local`) and the window banner list what was ignored.

Layering (`/etc` → `~/.config` → `./neil.toml` → `--config`; later layers may only narrow): surfaces stay enabled only if every layer enables them; `[write.*]` entries survive only if identical in the earlier layer; `[[repos]]` merge per slug — `policy` may only stay or drop to `none`, `auto_merge` = earlier ∧ later, slugs new in a later layer get `none`/no auto-merge; `claude_bin` is fixed by the first layer that sets it

Web surface: requests must carry `Host: 127.0.0.1:<port>` or `localhost:<port>`; a POST with an `Origin` must be same-origin. Every request also needs this launch's random token (new on each start, never written to disk or the log, never in a URL); without it the answer is `401`. At start Neil prints `neil: open the web surface at http://127.0.0.1:<port>/auth/<code>` once, and only when stderr is a terminal (in the background the log gets the plain address; run `neil --foreground` for the link). The code is single use and is not the token: opening the link sets an `HttpOnly; SameSite=Strict` cookie `neil_token_<port>` with a separate random value and redirects to `/`, a list of the `[[web.view]]` pages. A script opens the link once and keeps the cookie. Requests whose `Sec-Fetch-Site` is neither `same-origin` nor `none` are refused. `POST /api/answer` needs `{id, answer, guard}` where `guard` is the single-use nonce from `GET /api/guard/{id}` (response `{guard, session_id, state, expires_in_secs}`); the server keeps the guard itself, so a nonce is refused (`409`) once used, after 30 s, or if unknown. Responses carry `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and a `default-src 'none'; style-src 'self'` content security policy (the one stylesheet, `/assets/web.css`, is same-origin and needs the token like every route).

Compiled ceiling (config may only narrow): verbs `view answer send_line compact archive spawn terminate`; fields `id title light state repo unread pinned`; write shapes = `neil_runner::Shape::NAMES`.

Registered CLI tools live in a separate file, `tools.toml` (`neil tools …`): see [TOOLS.md](TOOLS.md).

## Instances

`neil --instance NAME` (or `NEIL_INSTANCE=NAME`) moves `global.data_dir` to
`<data_dir>/instances/NAME` and makes the web port default to `0` (a free port, written to
`<data_dir>/web.port`). The config files stay shared. See [PROFILES.md](PROFILES.md).
