# Profiles: several Claude logins in one Neil

A profile is one Claude login plus everything that belongs to it: which `claude` program and
config directory a spawned session uses, which cloud environments and repos it may run on,
where its processes start, and which bridges may carry its notifications. One Neil window
shows the sessions of every profile; new sessions run under the **active** profile.

## Configure

```toml
[global]
default_profile = "work"          # required once there is more than one profile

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
work_dirs = ["~/src/acme"]        # first entry is the working directory
narro_hosts = ["localhost"]          # browser checks (docs/NARRO.md): only these of integrations.narro.allowed_hosts
notify = ["os", "slack"]          # bridges for its notifications; absent = all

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
Profile names: `[a-z0-9][a-z0-9_-]{0,31}`. Without any `[profiles.*]`, Neil behaves as before
with one implicit profile named `default`.

## Choose the active profile

`--profile NAME` > `NEIL_PROFILE=NAME` > `global.default_profile` > the only profile. An
unknown name is an error, not a fallback. In the window: the profile chip in the top bar or
`Shift+P` (a picker in the palette: `Ctrl+P` → "Switch profile"). Switching affects only new sessions; a running session keeps
the profile it was started with. A child or follow-up session always runs under its parent's
profile (asking for another one is refused).

## Isolation (what a session of profile A can never see)

| Guarantee | Enforced in | Test |
|---|---|---|
| The process environment is built from scratch (`env_clear`): Neil's environment minus every `CLAUDE_*` / `ANTHROPIC_*` variable, then the profile's `CLAUDE_CONFIG_DIR` / `HOME`, then Neil's own variables | `neil_core::config::process_env`, `CloudCliBackend::command_with_env` | `neil-core/tests/profiles.rs`, `neil-backend/tests/cloud_cli.rs` |
| Program, config dir, working dir and cloud environment come from the session's profile | `Orchestrator::spawn` | `neil-orchestrator/tests/profiles.rs` |
| Environments and repos outside the profile's allowlist are refused before anything is spawned | `Orchestrator::spawn` | `profile_allowlists_refuse_other_envs_and_repos` |
| A child runs under its parent's profile | `Orchestrator::spawn` | `child_inherits_parent_profile_and_cannot_switch` |
| Notifications only over the profile's `notify` bridges (a profile removed from config gets none); a workflow's `notify` step uses its run's profile (`os` bridge) | `Orchestrator::notify`, `WfHost::notify` | `notifications_only_over_the_profiles_bridges`, `workflow_notify_follows_profile_bridges` |
| Each session is stored with its profile (migration `0002`; older rows become `default`) | `neil-storage` | `storage.rs` |

## Secrets

Secrets never go into `neil.toml` (keys named like `token|secret|password|api_key` are
rejected, inside profiles too). They live in the OS keychain, service `neil`, one entry per
profile: account `<profile>/<name>` (the implicit `default` profile uses the bare name).
Secret names are `[a-z0-9][a-z0-9_-]*` — no `/`, so one profile's name can never reach
another's entry. `neil secret set` refuses when the config does not load (it will not guess
the profile). Environment-variable overrides are scoped the same way: outside `default`,
workflow secrets read `NEIL_SECRET_<NAME>_<PROFILE>` and Slack's `env:VAR` reads
`VAR_<PROFILE>` (`neil_core::config::profile::profile_env_var`). Extra variables from tools may not use `HOME`, `NEIL_*`, `CLAUDE_*` or
`ANTHROPIC_*` (the spawn is refused).

```sh
neil --profile work secret set slack-webhook       # reads one line from stdin
neil --profile personal secret set slack-webhook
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
- `label` and `default_environment` may change; validation keeps the default inside the
  allowlist.
- `global.default_profile` may change (it only picks among existing profiles); a layer
  that omits it keeps the earlier one.

## Fleet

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
so use one browser profile per Claude login if you switch often. The URL is built in one
place (`neil_core::claude_ai`), the host is fixed to `claude.ai`, the id must be
`session_` + 8–64 letters/digits, and the browser is started with the URL as a single
argument (no shell).
