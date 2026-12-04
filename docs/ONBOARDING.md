# Setting up Neil

You never have to write `neil.toml` by hand. Neil detects what it can, asks only for what is
missing or broken, and writes each answer to `~/.config/neil/neil.toml` as you go. Comments,
key order and keys setup does not know stay as they are. Before each write, the old file is
copied to `neil.toml.bak`.

The same checklist drives three places:

| Where | Command |
|---|---|
| The window | opens by itself when needed; palette (`Ctrl+P`) → **Setup** |
| A terminal | `neil init` |
| A report | `neil doctor` |

Design notes: [design/setup-status.md](design/setup-status.md).

## What setup checks

| Page | Checks | Required? |
|---|---|---|
| Config file | The file parses and is valid. Each problem is listed with a fix, for example "Remove `global.claude_bni`" for a typo, or "drop `slack`" for a removed notification bridge. Shown only when there is a problem. | Yes: an invalid file runs Neil in safe mode |
| Profiles | The profile name and label, where sessions run (cloud or local) and the agent (Claude Code, or opencode when it is installed). Asks for `global.default_profile` when you have more than one profile. | Only the default profile when there are several |
| Agents | The Claude Code program and its version, the Claude login, opencode, git and gh. Each missing program shows its install command (`y` copies it). | Claude Code: yes |
| Work folders | The folders where local sessions may run. Detected project folders are offered; `b` opens a folder picker and `a` lets you type a path with completion. Folders that no longer exist are flagged. | For local sessions |
| Repositories | Clones found under your folders, plus your GitHub repositories when `gh` is signed in. The path of each local clone is filled in for you. You can pick a folder by hand when no clone is found. Repositories you added by hand are never removed. | No |
| Integrations | The state of gh and Narro. Settings (`Ctrl+,`) → Integrations opens the integrations hub, which holds their settings and secrets. | Only when a feature uses them |
| Notifications | Desktop notifications on or off, with a test notification. | No |
| Keys | `[[bind]]` entries that replace a built-in key. | No (a warning) |
| Summary | What is done, what is still open, and the file path. | — |

Each page has a state: **done**, **missing**, **broken**, **optional**, **skipped**, or
**blocked**. Blocked means the config file must be fixed first.

The Claude login cannot always be checked: on some systems it is kept in the OS keychain. When
Neil cannot find it, the check is only a note. Setup does not open for it. If a session fails
to start, run `claude` once and sign in.

## In the window

* **First start** (no config file): setup opens by itself.
* **Later**: setup opens by itself only when something required is missing or something is
  broken. An invalid config is one example. The window then starts in safe mode, setup opens on
  the Config page, and the safe-mode panel has **Fix in setup** (`f`).
* **Any time**: Settings (`Ctrl+,`) → **Get started** (`Enter`), palette → **Setup**, or one
  entry per page (for example "Setup: Repositories"). When something is open, the Settings
  tab shows `!`.

Keys (every action also has a button or a clickable row):

| Key | Action |
|---|---|
| `Enter` | save this page and go to the next one; on the Config page, apply the selected fix |
| `a` | Config page: apply every fix |
| `e` | Config page: open the file at the problem's line |
| `s` | skip an optional page (you can come back to it later) |
| `Shift+Tab` | back |
| `↑` `↓`, `Space` | move, tick |
| `r` | check again (programs, logins, folders) |
| `u` | undo the last write (for 10 s) |
| `Esc` | leave setup; everything saved so far stays |

Each page saves when you leave it with `Enter`. Only the keys you changed on that page are
written. Values that are already in the file are shown and kept.

Changes apply while Neil runs, without a restart. This covers profiles, repositories, work
folders, the agent programs and notifications. Only the sections listed in
[CONFIG.md](CONFIG.md) ("Changes while Neil runs") still need a restart.

## In a terminal

```sh
neil init              # asks only the pages that are missing or broken; saves each page
neil init --step repos # one page (config, profiles, agents, workdirs, repos, integrations, notify, keys, review)
neil init --all        # every page
neil init --yes        # no questions: apply the safe repairs, then detected defaults
neil doctor            # the checklist, grouped by page, with a fix line per item
neil doctor --json     # the same, for scripts
```

`neil init` is safe to run again. When nothing is open, it prints "nothing to ask" and exits 0.
`neil doctor` exits 1 when something needs attention, and 0 otherwise.

## When setup opens by itself

Setup opens on start, at the first page that needs action, when the file is valid but something
**required** is missing or anything is broken. Examples: a local profile without work folders,
a missing Claude program or login, several profiles without a default, a folder that does not
exist. Gaps in optional features (repositories, GitHub, Narro, notifications) only show the
`!` on the Settings tab; open setup from Settings → Get started or the palette when you want them.

## Resuming

Setup reads the file and the machine every time; it does not trust remembered answers. A
partly written file, a file you edited by hand, and a file with a removed key all work. Setup
starts at the first page that is missing or broken. Skipped pages are remembered in
`<data_dir>/onboarding.toml`. To ask them again, open them from the palette.

## Try cloud discovery

An optional guide that checks, step by step, that Neil finds cloud sessions you start on the phone
or the web. It never makes setup "open": without a `cloud_discovery` source it is a gentle
suggestion. Open it from the palette (`Try cloud discovery`), from "What can I do" (row
"Cloud discovery"), or from the last setup page (key `g`). Each step shows a live chip: pending,
checking, pass, fail or skipped. The checks only read (`gh`, your config); the one write is the
config block, with undo.

| Step | What it checks | Keys |
|---|---|---|
| 1. gh login | `gh` is logged in with the `repo` scope (login and scope only are kept, never the token) | `r` recheck, `c` copy `gh auth login -s repo` |
| 2. Turn discovery on | a `[[source]] kind = "cloud_discovery"` is in your config | `a` add it (`id = "cloud"`, `every_secs = 60`), `u` undo for 10 s |
| 3. Cloud pushes | your event feed lists `claude/*` pushes; repositories are listed, private ones marked | `r` recheck |
| 4. Test session | a cloud row for one of those repositories is in the session list | `n` new session with the test prompt, `c` copy it |
| 5. Status hook (optional) | a `claude/neil-status/*` branch exists in one of the repositories | `t` toggle `status_ref`, `c` copy the setup script, `s` skip |
| 6. If something is missing | a fixed list; the line that matches your results is marked | none |

Keys: `j k` or arrows move, `Enter` acts, `r` rechecks, `c` copies, `u` undoes, `Esc` closes. Every
key is also a button. A write needs a restart of Neil (there is no restart button yet; quit and
start Neil again). The test prompt makes the cloud session start two child sessions and two
subagents; without the hook rows show cloud_active / quiet / stale and children as "same branch
(inferred)", with the hook busy / idle / done, true children and subagents.

| | |
|---|---|
| Top | ![guide](screenshots/144-cloud-guide.png) |
| A failing step | ![failing](screenshots/145-cloud-guide-failing.png) |
| The hook step | ![hook](screenshots/146-cloud-guide-hook.png) |

## Screenshots

| | |
|---|---|
| First start | ![plan](screenshots/80-setup-plan.png) |
| Profiles | ![profiles](screenshots/82-setup-profiles.png) |
| Agents (saved, undo) | ![agents](screenshots/86-setup-agents.png) |
| Agents, Claude missing | ![claude missing](screenshots/81-setup-claude-missing.png) |
| Work folders | ![work folders](screenshots/110-setup-workdirs.png) |
| Repositories | ![repos](screenshots/83-setup-repos.png) |
| Integrations | ![integrations](screenshots/111-setup-integrations.png) |
| Notifications | ![notify](screenshots/84-setup-notify.png) |
| Keys | ![keys](screenshots/112-setup-keys.png) |
| Summary | ![summary](screenshots/85-setup-summary.png) |
| Partial config: badge and checklist | ![partial](screenshots/98-setup-partial.png) |
| Invalid config: repair | ![repair](screenshots/99-setup-repair.png) |
| After the first fix | ![repair next](screenshots/79-setup-repair-next.png) |
| Safe mode | ![safe mode](screenshots/88-safe-mode.png) |
| Palette | ![palette](screenshots/89-palette-setup.png) |
