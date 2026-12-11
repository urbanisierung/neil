# Profiles: several Claude logins in one Neil

A profile is one Claude login plus everything that belongs to it: which `claude` program and
config directory a spawned session uses, which cloud environments and repos it may run on,
where its processes start, and which bridges may carry its notifications. One Neil window
shows the sessions of every profile; new sessions run under the **active** profile.

## Configure

```toml
[global]
default_profile = "work"          # unset with several profiles: the first by name (warning)

[[environments]]
id = "default"
cloud_env_id = "env_work_xxx"
[[environments]]
id = "oss"
cloud_env_id = "env_oss_xxx"

[profiles.work]
label = "Work"                    # top bar chip, palette, row tag
claude_config_dir = "~/.claude-work"   # CLAUDE_CONFIG_DIR of its processes
environments = ["default"]        # absent = all [[environments]]
repos = ["acme/api", "acme/web"]  # absent = any repo
work_dirs = ["~/src/acme"]        # first entry is the working directory; local sessions stay inside these
default_location = "cloud"        # or "local" (docs/LOCAL.md)
permission_mode = "default"       # local sessions only: default | acceptEdits | plan | bypassPermissions
narro_hosts = ["localhost"]          # browser checks (docs/NARRO.md): only these of integrations.narro.allowed_hosts
notify = ["os"]                   # bridges for its notifications; absent = all; unknown names (e.g. "slack") are ignored with a warning

[profiles.personal]
label = "Personal"
claude_config_dir = "~/.claude-personal"
home = "~/personal-home"          # HOME override (optional)
claude_bin = "/opt/claude/bin/claude"   # optional, default global.claude_bin
default_environment = "oss"       # must be one it may use
data_dir = "~/.local/share/neil/personal"  # this profile's own files (UI prefs)
```

Log each profile in once from a terminal, with the same variables Neil will set:

```sh
CLAUDE_CONFIG_DIR=~/.claude-work claude      # then /login
CLAUDE_CONFIG_DIR=~/.claude-personal claude
```

Paths must be absolute or start with `~/` (`~` is your own home, never a profile's `home`).
Profile names: `[a-z0-9][a-z0-9_-]{0,31}`, no consecutive `-`/`_`, and unique after
`-` → `_` (see Secrets). Without any `[profiles.*]`, Neil behaves as before
with one implicit profile named `default`.

## Choose the active profile

`--profile NAME` > `NEIL_PROFILE=NAME` > `global.default_profile` > the first profile by
name (with a warning when there are several). An unknown name is an error, not a fallback. In the window: the profile chip in the top bar or
`Shift+P` (a picker in the palette: `Ctrl+P` → "Switch profile"). Switching affects only new sessions; a running session keeps
the profile it was started with. A child or follow-up session always runs under its parent's
profile (asking for another one is refused).

## Isolation (what a session of profile A can never see)

| Guarantee | Enforced in | Test |
|---|---|---|
| The process environment is built from scratch (`env_clear`): only an allowlist of Neil's environment (below; never `CLAUDE_*` / `ANTHROPIC_*`), then the profile's `CLAUDE_CONFIG_DIR` / `HOME`, then Neil's own variables, then Bash-exposed tool auth vars | `neil_core::config::process_env`, `CloudCliBackend::command_with_env` | `neil-core/tests/profiles.rs` (`process_env_inherits_only_the_allowlist`), `neil-backend/tests/cloud_cli.rs` |
| Program, config dir, working dir and cloud environment come from the session's profile | `Orchestrator::spawn` | `neil-orchestrator/tests/profiles.rs` |
| Environments and repos outside the profile's allowlist are refused before anything is spawned | `Orchestrator::spawn` | `profile_allowlists_refuse_other_envs_and_repos` |
| A child runs under its parent's profile | `Orchestrator::spawn` | `child_inherits_parent_profile_and_cannot_switch` |
| Notifications only over the profile's `notify` bridges (a profile removed from config gets none); a workflow's `notify` step uses its run's profile (`os` bridge) | `Orchestrator::notify`, `WfHost::notify` | `notifications_only_over_the_profiles_bridges`, `workflow_notify_follows_profile_bridges` |
| Each session is stored with its profile (migration `0002`; older rows become `default`) | `neil-storage` | `storage.rs` |

### What a session inherits from Neil's environment

Only these (`neil_core::config::profile::INHERITED_ENV`; names compared case-insensitively
on Windows): `PATH`, `HOME`, `USER`, `LOGNAME`, `SHELL`, `LANG`, `LANGUAGE`, `LC_*`, `TERM`,
`COLORTERM`, `TMPDIR`, `TZ`, the XDG base dirs (`XDG_CONFIG_HOME`, `XDG_DATA_HOME`,
`XDG_CACHE_HOME`, `XDG_STATE_HOME`, `XDG_RUNTIME_DIR`, `XDG_CONFIG_DIRS`, `XDG_DATA_DIRS`),
`DBUS_SESSION_BUS_ADDRESS` (OS keychain for `neil tools mcp`), proxy and CA settings
(`HTTPS_PROXY`, `HTTP_PROXY`, `NO_PROXY`, `ALL_PROXY` and their lower-case forms,
`NODE_EXTRA_CA_CERTS`, `SSL_CERT_FILE`, `SSL_CERT_DIR`), and on Windows `SYSTEMROOT`,
`SYSTEMDRIVE`, `WINDIR`, `USERPROFILE`, `USERNAME`, `APPDATA`, `LOCALAPPDATA`,
`PROGRAMDATA`, `PROGRAMFILES`, `TEMP`, `TMP`, `PATHEXT`, `COMSPEC`, `HOMEDRIVE`, `HOMEPATH`.

Everything else is dropped — in particular `NEIL_*` (incl. `NEIL_SECRET_*`), tokens such as
`GH_TOKEN` / `GITHUB_TOKEN` other profiles' scoped overrides,
`GH_*` and `SSH_AUTH_SOCK`. Sessions are `claude --cloud`: git pushes happen in the cloud
environment with its own credentials, so the local process needs no GitHub token or SSH
agent. To give a session a credential deliberately, register a tool with
`expose = "bash"` and an `env` entry ([TOOLS.md](TOOLS.md)); it is set on the child
explicitly, after the allowlist.

## Secrets

Secrets never go into `neil.toml` (keys named like `token|secret|password|api_key` are
rejected, inside profiles too). They live in the OS keychain, service `neil`, one entry per
profile: account `<profile>/<name>` (the implicit `default` profile uses the bare name).
Secret names are `[a-z0-9][a-z0-9_-]*` — no `/`, so one profile's name can never reach
another's entry. `neil secret set` refuses when the config does not load (it will not guess
the profile). Environment-variable overrides are scoped the same way: outside `default`,
workflow secrets read `NEIL_SECRET_<NAME>__<PROFILE>`
(`VAR__<PROFILE>`) — two underscores; `<NAME>` / `<PROFILE>` are upper-cased with `-` → `_`
(`neil_core::config::profile::profile_env_var`). The `__` separator never occurs inside a
name, so the mapping is unambiguous: a variable or secret name containing `__` (or
consecutive `-`/`_`) never resolves, profile names with consecutive `-`/`_` are rejected,
and two profiles that differ only in `-` vs `_` (`a-b`, `a_b`) cannot both be configured. Extra variables from tools may not use `HOME`, `NEIL_*`, `CLAUDE_*` or
`ANTHROPIC_*` (the spawn is refused).

```sh
neil --profile work secret set my-secret       # reads one line from stdin
neil --profile personal secret set my-secret
```

## Layering: config may only narrow

Profiles follow the same rule as every guard: a later layer (`/etc` → `~/.config` →
`./neil.toml` → `--config`) can only narrow.

- A later layer **cannot introduce** a profile — define profiles in your user config. A
  `neil.toml` in the working directory (e.g. inside a cloned repo) never defines profiles,
  even when it is the only config file.
- Identity is fixed by the layer that introduced the profile: `claude_bin`,
  `claude_config_dir`, `home`, `data_dir` set later are ignored. A profile without its own
  `claude_bin` is pinned to the program the introducing layer launches, so a later
  `global.claude_bin` cannot change it.
- `[[environments]]` merge per id: what an id points at (`cloud_env_id`, `prompt`) is fixed
  by the earlier layer, so an allowlist entry cannot be repointed; later layers may only
  drop ids.
- `environments`, `repos`, `notify`, `work_dirs`, `narro_hosts` intersect (an absent list keeps the earlier
  one; disjoint lists become empty, never "all").
- Local sessions (docs/LOCAL.md): `default_location` is fixed, `permission_mode` can only
  get stricter, `local_env` only narrows.
- `label` and `default_environment` may change; validation keeps the default inside the
  allowlist.
- `global.default_profile` may change (it only picks among existing profiles); a layer
  that omits it keeps the earlier one.

## Sessions

Sessions carry a quiet profile tag when more than one profile exists. Group by profile with
`[group.<id>] by = "profile"`, or show only the active profile's sessions with the
"this profile only" chip, `Ctrl+Shift+P`, or the palette. All profile UI appears only when
more than one profile is configured. `[[bind]]` actions: `switch_profile:<name>`,
`profile_picker`, `toggle_profile_filter`, `open_claude`, `open_claude_home`.

## claude.ai

Every session started with `claude --cloud` prints its claude.ai link; Neil reads the first
`https://claude.ai/code/session_…` on the session's screen and keeps it (never overwritten).
`Shift+O` (or the inspector button, or the palette) opens it in your browser. The browser
uses whichever claude.ai account it is signed in to — Neil cannot switch browser accounts,
so give each login its own browser (see [Browser per profile](#browser-per-profile)). The URL is built in one
place (`neil_core::claude_ai`), the host is fixed to `claude.ai`, the id must be
`session_` + 8–64 letters/digits, and the browser is started with the URL as a single
argument (no shell).

## Browser per profile

Links Neil opens (claude.ai session pages, pull requests) go to the system default browser.
If you use two Claude logins in two browser profiles, set a browser per profile:

```toml
[global]
browser = ["firefox", "--new-tab", "{url}"]    # optional fallback for every profile

[profiles.work]
browser = ["google-chrome", "--profile-directory=Profile 2"]
```

A profile's `browser` wins over `global.browser`; with neither, the OS default opens the
link. The value is a command as a list: the program, then its arguments. There is no shell.
`{url}` in any argument becomes the link; without it, the link is added as the last
argument. A claude.ai link of a session uses the browser of **that session's profile**;
a pull request, the claude.ai home page, integration pages (token and install pages) and
the feedback issue in the window use the **active** profile. `neil feedback` on the command
line uses the OS default.

Safety: only `http(s)://` links start a browser, checked before the start; the link is one
argument (never parsed by a shell); the browser is started in the background (a slow or
missing browser never freezes the window); errors name the program, not the link.
`browser` is user-config only: a project file cannot change it. `neil doctor` warns when
the program is not found.

Recipes (put the list in `browser = [...]`):

| Browser | Command list |
|---|---|
| Chrome / Chromium / Brave / Edge (Linux) | `["google-chrome", "--profile-directory=Profile 2"]` (`chromium`, `brave-browser`, `microsoft-edge`); the folder name is under `chrome://version` → "Profile Path" |
| Firefox (named profile) | `["firefox", "-P", "work", "--new-tab"]` |
| Firefox (profile folder) | `["firefox", "--profile", "/home/me/.mozilla/firefox/work", "--new-tab"]` |
| macOS, Chrome | `["open", "-na", "Google Chrome", "--args", "--profile-directory=Profile 2"]` (the link is added last; `open` hands it to the browser) |
| macOS, Firefox | `["open", "-na", "Firefox", "--args", "-P", "work", "--new-tab"]` |
| Windows, Chrome | `["C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", "--profile-directory=Profile 2"]` |
| Windows, Edge | `["C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe", "--profile-directory=Profile 2"]` |

Firefox with `-P` starts a new instance if that profile is not running; if Firefox runs
with another profile, use `--no-remote` or close it first. This was checked by unit tests of
the command building; real browsers were not started in CI.

## Several instances at once (`--instance`)

One Neil window shows every profile. To run **several Neils side by side, one per profile**,
give each a name:

```sh
neil --instance work      # profile "work"
neil --instance home      # profile "home", at the same time
NEIL_INSTANCE=work neil   # the same, from the environment
```

A named instance is a separate app with its own state. Nothing is shared that could block
another instance:

| What | Where, for instance `NAME` |
|---|---|
| Data dir (database, `neil.log`, prefs, plugins, backups) | `<global.data_dir>/instances/NAME` (default `~/.local/share/neil/instances/NAME`) |
| App lock | `<data dir>/neil.lock`, one per instance. A try-lock: nothing waits for it |
| Web page | a free port by default (`surface.web.port` unset or `0`), written to `<data dir>/web.port` |
| Config files, keychain | shared, read-only at run time |

* **Profile pin.** The instance runs one profile: `--profile P` if you give it, else the
  profile called `NAME` when `[profiles.NAME]` exists, else the normal default. Switching
  profile in the window (or by key) is refused with a message that names the pin.
* **Same name twice.** The second start exits at once with
  `Neil instance "NAME" is already running (data dir …)`. It never waits and never touches
  the first. A different name starts normally.
* **Names.** 1-32 characters of `a-z 0-9 - _`, starting with a letter or digit.
* **Every command** accepts `--instance`: `neil --instance work sessions list` reads that
  instance's database.
* **Workflows and subscriptions.** Instances have separate databases but share one small
  registry, so a schedule fires once however many instances run (next section).
* A taken web port never leaves the page dead: Neil says so on stderr and uses a free port.

## Instances that know each other

Every instance on the machine, named or not, keeps one row in a shared registry,
`<data root>/instances.db` (the data dir without its `instances/NAME` tail; default
`~/.local/share/neil/instances.db`). The row holds the instance name (`main` without
`--instance`), its profile, its pid, a random start nonce (so a reused pid is never taken
for the old process), its start and heartbeat times and the ids of the sessions whose
terminal it hosts. Nothing secret is stored.

| What | How |
|---|---|
| Heartbeat | every 5 s, on a job; a row older than 20 s is dead and removed; a clean exit removes its row at once |
| Leader | per profile: the oldest live instance running that profile (when none runs it, the oldest live instance) |
| Workflow schedules | the leader claims each due slot in the registry (one atomic insert) and runs it; the others count a claimed slot as done and keep an unclaimed one due for 60 s, so a leader killed before its slot is taken over and the slot runs once, late but not lost |
| Config subscriptions (`[[subscription]]`) | polled by the leader of the instance's profile only |
| Status line | under Projects: `schedules: run by <name>` when another instance leads this one's profile |
| `⧉` | a session row whose terminal another instance hosts; Details say `⧉ live in <name>` |
| Read-only | Details of such a session do not take the keyboard; `Enter`/`i` asks first (`y` takes it, any other key keeps it there), or says that the terminal is only in that window |
| `I` | the instances card: name, profile, the profiles whose schedules it runs, sessions open |
| `neil instances [--json]` | the same, read only (a missing registry is "no Neil instance is running" and is not created) |

**Never waits.** The registry has its own connection; each statement gives up after 50 ms
and runs on a job, never on the UI thread. A locked, slow or unreadable registry shows
`instances: unknown` under Projects. One failed heartbeat keeps the last rows; after 20 s
without a good read an instance runs its schedules alone, as Neil did before instances
knew each other. A file that is not a database is moved aside to `instances.db.corrupt`
and a new one is made; a deleted one is made again on the next heartbeat.

What still runs in every instance: event-triggered workflows and command watches (they come
from the instance's own database), and `neil wf serve` (a separate process with no row).
`neil demo` joins no registry.

Known limits (by design for now):

- The schedule toggle (`neil wf schedule enable/disable`) lives in each instance's own database, but
  only the leader runs the schedule: toggle it in the instance that leads its profile
  (`neil instances`). A toggle in a follower changes nothing until that follower leads.
- A new leader polls a config subscription from its own last cursor, so events the old
  leader already reported since then can be reported again once after a takeover.
- An instance that restarts within 20 s of a crash sees its old row until it is dead:
  for those seconds it may show `schedules: run by <its own name>` and `⧉` on its own
  sessions. Schedules are late, not lost.
- A process paused for longer than 20 s (a suspended laptop) leads again when it comes back
  if it is the oldest; the slot claims keep each run single.
- `neil instances` opens the registry read only: it never creates, repairs or changes it.
