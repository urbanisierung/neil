# Neil

Desktop mission control for Claude Code cloud sessions: a fleet tree with traffic lights, a live terminal per session, and a keyboard-first "needs me" queue. Pure Rust.

Website and docs: built from [`site/`](site/README.md), deployed to Cloudflare Pages.

## Quick start

```sh
neil                 # opens on built-in defaults; setup opens on first start
neil init            # or set up in the terminal (--yes: no questions)
neil doctor          # the same setup checklist, with a fix per item
```

No config file is needed. Without one, `neil` prints `neil: no config file, using defaults. Set up: neil init` and runs. A broken config never stops it: Neil starts in safe mode ([docs/SECURITY.md](docs/SECURITY.md)) and setup offers a fix for each problem. You never have to edit `neil.toml` by hand: see [docs/ONBOARDING.md](docs/ONBOARDING.md).

## Build & run

```sh
cargo build --workspace            # headless, no GPU/Zig needed
cargo test --workspace
cargo run -p neil-desktop -- config check examples/neil.toml
cargo run -p neil-desktop --features gui   # dioxus-native GUI (heavy, pre-release deps)
```

Binary: `neil`.

### Build locally (release binary with the GUI)

Fedora:

```sh
sudo dnf install -y gcc pkgconf-pkg-config wayland-devel libxkbcommon-devel \
  libxkbcommon-x11 libX11-devel gtk3-devel
cargo build --release --locked -p neil-desktop --no-default-features \
  --features "gui,web,keychain,plugins,os-notify"
./target/release/neil              # starts the GUI in the background, logs: <data dir>/neil.log
./target/release/neil --foreground # stay attached to the terminal (also: NEIL_FOREGROUND=1)
```

Debian/Ubuntu: `sudo apt-get install -y libwayland-dev libxkbcommon-dev libx11-dev libgtk-3-dev`.
These are the features the release builds use. Log level: `NEIL_LOG=debug` raises Neil's own
crates to `debug` and keeps libraries at `warn` (default: Neil at `info`, libraries only on
errors). `NEIL_LOG=trace-all` (or `debug-all`, `all`) sets every crate to that level; any
other value is a full `target=level` list, e.g. `NEIL_LOG=info,wgpu=warn`.

## Features

- Spawn sessions via `claude --cloud` in a PTY; FIFO queue past `max_concurrent_sessions`.
- Zero-token watchdog: stall, decision prompt and context% detected from the terminal screen.
- Rule-driven state/light/attention/queues (CEL), PR flow tracking, `neil explain <session>`.
- Guarded input: answers/lines need a fresh PTY guard; writes only via compiled `gh` shapes, CAS-verified.
- Optional browser checks through [Narro](https://getnarro.com) (screenshot, smoke UI test) on a URL you confirm, results in the inspector ([docs/NARRO.md](docs/NARRO.md)); off by default.
- OS notifications, optional loopback-only web surface (per-launch token; open the `/auth/<token>` URL Neil prints at start), per-surface field/verb allowlists.
- WebAssembly plugins (any language → component): sandboxed, capability-granted, off the hot path. See [docs/PLUGINS.md](docs/PLUGINS.md).

Cargo features: `gui`, `ghostty` (needs Zig), `web` (default), `plugins` (default), `keychain`, `full`.

## Desktop app

`cargo run -p neil-desktop --features gui` — three panes: fleet, terminal, inspector.
Design, interaction model and safety invariants: [docs/UX.md](docs/UX.md).

Feedback (a bug, a feature, an idea): palette **Send feedback to Neil…** or `neil feedback`. It opens a prefilled GitHub issue for you to review; nothing is sent by Neil. See [docs/FEEDBACK.md](docs/FEEDBACK.md).
Integrations (GitHub, Slack through Claude's connector, Narro, tools, workflows, …) are set up and tested in one
place: the hub (`Ctrl+,`) or `neil connect`, see [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md).

![The Stage on Triage: the oldest ask with its question, what the session did and changed, and what is up next](docs/screenshots/302-stage-triage-ask.png)

- **Triage**: red means "needs you" and nothing else is loud. `g` jumps to the next one;
  the inbox (`Shift+I`) lists them longest waiting first with the question, its terminal
  context and the answer keys, then moves on after each answer.
- **Answer safely**: `y` / `n` / `Enter` / `1`–`9` are only sent to a prompt that is pending
  on the live screen, through a fresh guard; a toast says "sent ✓" or why not.
- **Everything by keyboard, everything by pointer**: footer hints for the current mode,
  searchable help (`?`), command palette (`Ctrl+P`).
- **Housekeeping**: pin, mute, snooze, notes, marks for bulk actions, archive with undo.
- **Read**: scrollback, history search, copy; rule trace (`w`), PR flow and policy tags.
- **Profiles** (several Claude logins): a top-bar chip names who new sessions run as
  (`Shift+P` picks another; running sessions keep theirs), `Ctrl+Shift+P` narrows the fleet
  to that profile, rows carry a quiet profile tag. `Shift+O` opens the selected session on
  claude.ai once it printed its link; the palette also opens claude.ai itself. Setup's
  "Add a profile" also asks for the profile's own Claude login folder (default
  `~/.claude-<name>`, saved as `claude_config_dir`; two profiles never share one) and shows the
  line to sign in once: `CLAUDE_CONFIG_DIR=~/.claude-<name> claude`, then `/login`. Neil never
  runs the login or reads a token; it only notes that a login file is already there.
  A profile's `cloud_scope` and `repos` take `owner/*` and `owner/name`; put `!` before either to
  exclude it (`["acme/*", "!acme/secret"]`). An exclude always wins, a list of only excludes
  means everything else. An unset `repos` means every repository and `repos = []` means none;
  an empty `cloud_scope` means every repository. The scope always holds: sessions and
  PRs already stored for a repository outside it are hidden in every lens, count, search, the
  web view and `neil sessions list` (never deleted, and no longer polled), and show again when
  the scope changes back — no restart. Sessions whose repository is unknown always show. The
  Sessions lens says "N hidden by profile scope"; click it to open the setting.
- Light / dark theme, zoom, responsive layout; theme, order and auto-advance are remembered.

| | |
|---|---|
| ![Queue lens: everything that waits, in rank order](docs/screenshots/318-stage-lens-queue.png) | ![The menu: find field, the item the strip names, every action with its key](docs/screenshots/312-stage-menu-band.png) |
| ![Sessions lens: an ended session with its next steps](docs/screenshots/373-stage-terminal-ended.png) | ![Light theme](docs/screenshots/366-stage-triage-light.png) |

| Key | Action | Key | Action |
|---|---|---|---|
| `j` / `k` | move | `g` | next session that needs you |
| `y` `n` `Enter` `1`–`9` | answer the prompt | `i` | send a line |
| `t` or click the terminal | type straight into the session (every key, paste, wheel) | `Ctrl+Shift+T` | leave the terminal |
| `Shift+I` | inbox (`s` skip, `z` snooze, `Ctrl+Y` copy question) | `Shift+A` | answer-and-next everywhere |
| `Ctrl+K` | new session | `f` | follow-up on an ended session |
| `Ctrl+P` | command palette | `/` · `u` | filter · unread only |
| `p` `m` `z` `e` | pin · mute · snooze · note | `Space` | mark (bulk `p` `m` `z` `a`) |
| `a` · `x` | archive (`Ctrl+Z` undo) · terminate | `Ctrl+Shift+A` | archived drawer |
| `PgUp` / `PgDn` / `End` | terminal history / live | `Ctrl+F` · `Ctrl+G` | search history · next match |
| `Ctrl+Y` · `Ctrl+Shift+Y` | copy page · matched line | `w` · `o` | why this state · open PR |
| `s` · `c` · `h` / `l` | order by name · fold group · fold children | `Shift+N` | notification trace |
| `Ctrl+T` · `Ctrl+=` / `-` / `0` | theme · zoom | `?` | help (type to search) |
| `Shift+P` · `Ctrl+Shift+P` | switch profile · this profile only | `Shift+O` | open session on claude.ai |
| `b` · `Shift+B` | browser UI test · screenshot (Narro, if enabled) | | |

Try it without any setup: `neil demo` (feature `gui`) runs scripted in-memory sessions
through the real orchestrator in a fresh, randomly named, owner-only temp directory; `neil demo --inbox` starts in the
inbox. `scripts/ui-shots.sh` (`INSTALL_DEPS=1` the first time) drives that demo under Xvfb
and writes `docs/screenshots/`; `CHECK=1` compares against the committed shots.

### Six views

One window, six views: Sessions, PRs, Feed, Ledger, Diary and Settings (`Ctrl+1` … `Ctrl+6`, or `Tab` /
`Shift+Tab`). PRs lists yours, Neil's and those waiting for your review; Feed shows what your subscriptions
saw; Ledger what the sessions cost; Diary what they did, by week or by topic, with learnings; Settings edits
the config file in place (`Ctrl+S` saves, `Ctrl+Z` undoes). Keys per view: [docs/UX.md](docs/UX.md#keys-per-view).
`neil demo` shows every view with invented data.

![Ledger](docs/screenshots/126-ledger-days.png)

## CLI

```
neil [--config PATH] [--inbox]       # GUI (or headless host without `gui`); --inbox opens the inbox
neil demo [--inbox]                  # GUI on scripted in-memory sessions (feature `gui`)
neil spawn --repo o/r --task "..." [--env ID] [--parent SID] [--title T]
neil explain <SESSION_ID> [--json]
neil init [--step PAGE|--all] [--yes] [--print] [--merge|--force]   # ask only what is missing or broken; saves per page
neil doctor [--json]                 # setup checklist; exit 1 when something needs attention
neil config check [PATH]             # exit 0 ok / 2 with all errors
neil config explain [KEY]            # what a setting does, its default, current value, which layer set it
neil config path                     # the config layers, which exist, where `neil init` writes
neil backup [--out PATH]             # consistent db snapshot (safe while running)
neil restore PATH                    # replace the db from a backup (Neil must be quit)
neil secret set <name>               # stdin -> keychain (feature `keychain`)
neil connect [NAME] [--test|--on|--off|--forget|--set k=v --token-stdin] [--json]   # integrations: see, set up, test
neil plugin install DIR | list [--json] | enable NAME --grant a,b|--grant-all | disable NAME | remove NAME
```

## Config

`neil.toml` is optional. Layers, lowest first: `/etc/neil`, `$XDG_CONFIG_HOME/neil`, `~/.config/neil`, `%APPDATA%\neil` (Windows), `./neil.toml`, `NEIL_CONFIG`, `--config`. Layers can only narrow guards. See [docs/CONFIG.md](docs/CONFIG.md), [examples/neil.toml](examples/neil.toml), [docs/SECURITY.md](docs/SECURITY.md).

CLI tools for sessions (gh, kubectl, psql, scripts): `neil tools add|list|test|preview|remove`, with allow/deny argv patterns and keychain-backed auth. See [docs/TOOLS.md](docs/TOOLS.md).

Workflows (repeatable tasks: Claude sessions, argv commands, waits, answers, notifications, safe `gh` writes; manual, cron or event triggered): `neil wf list|show|run|history|log|trust|serve`, palette **Run workflow: …**. See [docs/WORKFLOWS.md](docs/WORKFLOWS.md) and [examples/workflows](examples/workflows).
