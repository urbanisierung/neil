# Neil

Mission control for Claude Code cloud sessions, in your terminal: a fleet of sessions with state marks, a live terminal pane per session, and a keyboard-first "needs me" queue. Pure Rust.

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
cargo build --workspace            # the terminal UI is a default feature; no GPU or Zig
cargo test --workspace
cargo run -p neil-desktop -- config check examples/neil.toml
cargo run -p neil-desktop          # the terminal UI
```

Binary: `neil`. It runs in the terminal you start it from and needs at least 80x24 cells.

### Build locally (release binary)

```sh
cargo build --release --locked -p neil-desktop --no-default-features \
  --features "tui,web,keychain,plugins,os-notify"
./target/release/neil              # the terminal UI; logs: <data dir>/neil.log
./target/release/neil --headless   # every service without a UI (always-on host)
```

No window system, GPU or GUI libraries are needed. These are the features the release builds use. Log level: `NEIL_LOG=debug` raises Neil's own
crates to `debug` and keeps libraries at `warn` (default: Neil at `info`, libraries only on
errors). `NEIL_LOG=trace-all` (or `debug-all`, `all`) sets every crate to that level; any
other value is a full `target=level` list, e.g. `NEIL_LOG=info,hyper=warn`.

## Features

- Lanes: Projects, Activities, Details. `a` + letter adds any activity (local, opencode, cloud, terminal, PR watch, command watch, subscription, discovered, quick session); `/` finds across all projects, `g` jumps to the next row that needs you ([docs/LANES.md](docs/LANES.md)).
- Status glyphs per row (PRs, sessions, command watches), attach files and images, session profiles, scoped expiring grants for MCP prompts of local sessions.
- Spawn sessions via `claude --cloud` in a PTY; FIFO queue past `max_concurrent_sessions`.
- Zero-token watchdog: stall, decision prompt and context% detected from the terminal screen.
- Rule-driven state/light/attention/queues (CEL), PR flow tracking, `neil explain <session>`.
- Guarded input: answers/lines need a fresh PTY guard; writes only via compiled `gh` shapes, CAS-verified.
- Optional browser checks through [Narro](https://getnarro.com) (screenshot, smoke UI test) on a URL you confirm, results in the inspector ([docs/NARRO.md](docs/NARRO.md)); off by default.
- OS notifications, optional loopback-only web surface (per-launch token; open the `/auth/<token>` URL Neil prints at start), per-surface field/verb allowlists.
- WebAssembly plugins (any language → component): sandboxed, capability-granted, off the hot path. See [docs/PLUGINS.md](docs/PLUGINS.md).

Cargo features: `tui` (default), `ghostty` (needs Zig), `web` (default), `plugins` (default), `keychain`, `full`.

## Terminal UI

`neil` shows the Stage: a one-row Line (what waits for you, fleet counts), one pane for the oldest item that needs you (Triage) or up to three panes (Focus), and full-screen lists called lenses. The layout follows the terminal width: under 100 columns one pane, 200 and more three. Layout, keys and safety invariants: [docs/UX.md](docs/UX.md).

Review loop (Copilot and a Slack thread for your own PRs, manual keys, visible caps): [docs/REVIEW_LOOP.md](docs/REVIEW_LOOP.md). Slack mention inbox: [docs/MENTIONS.md](docs/MENTIONS.md). Cloud environments, secrets and Slack with the laptop closed: [docs/CLOUD_SETUP.md](docs/CLOUD_SETUP.md).

Feedback (a bug, a feature, an idea): menu entry **Send feedback to Neil…** or `neil feedback`. It opens a prefilled GitHub issue for you to review; nothing is sent by Neil. See [docs/FEEDBACK.md](docs/FEEDBACK.md).
Integrations (GitHub, Slack through Claude's connector, Narro, tools, workflows, …) are set up and tested in one
place: the hub (`Ctrl+,`) or `neil connect`, see [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md).


- **Triage**: red means "needs you" and nothing else is loud. `Down` goes to the next item; `Alt+G` opens the queue, longest waiting first.
- **Answer safely**: `y` / `n` / `Enter` / `1`-`9` are only sent to a prompt that is pending on the live screen, through a fresh guard; a toast says "sent" or why not.
- **Everything by keyboard, mouse where the terminal reports it**: an action row for the object in front of you, `.` lists its keys, `?` is help, `Ctrl+K` the menu.
- **Housekeeping**: pin, mute, snooze, notes, marks for bulk actions, archive with undo.
- **Read**: scrollback, history search, copy; rule trace (`w`), PR flow and policy tags.
- **Profiles** (several Claude logins): a chip in the Line names who new sessions run as
  (`Shift+P` picks another; running sessions keep theirs), the profile filter narrows the fleet
  to that profile (`Alt+Shift+P` turns it off), rows carry a quiet profile tag. `Shift+O` opens the selected session on
  claude.ai once it printed its link; the menu also opens claude.ai itself. Setup's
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
  Sessions lens says "N hidden by profile scope"; open it to see the setting.
- Light / dark theme (`Ctrl+T`), responsive layout; theme and order are remembered.

| Key | Action |
|---|---|
| `Ctrl+K` · `,` · `Ctrl+P` | menu (every action, find by name) |
| `Down` | next item that needs you |
| `y` `n` `Enter` `1`-`9` | answer the prompt; `i` sends a line |
| `Alt+Enter` · `t` | type straight into the session's terminal · view it |
| `Ctrl+g` then `Esc` | leave the terminal (`Ctrl+g` is the prefix there) |
| `Alt+G` `Alt+S` `Alt+R` `Alt+O` `Alt+F` `Alt+L` `Alt+D` · `Ctrl+,` | queue, sessions, pull requests, workflows, feed, ledger, diary, settings (also `1`-`8`) |
| `Ctrl+N` | new session |
| `Alt+V` · `Alt+C` · `Tab` | split pane · close pane · next pane |
| `.` · `?` · `F1` | keys of this object · help · how do I... |
| `Ctrl+Z` | take back the last act |
| `Ctrl+Q` | quit |

Every key is listed by `.` and `?` and rebindable with `[[bind]]`; the full tables are in [docs/UX.md](docs/UX.md).

Try it without any setup: `neil demo` runs scripted in-memory sessions through the real orchestrator in a fresh, randomly named, owner-only temp directory.

### Lenses

Eight lenses (`1`-`8`, or the `Alt` keys above): Queue, Sessions, PRs, Workflows, Feed, Ledger, Diary and Settings. PRs lists yours, Neil's and those waiting for your review; Feed shows what your subscriptions saw; Ledger what the sessions cost; Diary what they did, by week or by topic, with learnings; Settings edits the config file in place. Keys per view: [docs/UX.md](docs/UX.md#keys-per-view). `neil demo` shows every lens with invented data.

## CLI

```
neil [--config PATH] [--headless]    # the terminal UI; --headless: services only, no UI
neil demo                            # the UI on scripted in-memory sessions
neil open <link>                     # show a session, PR or view in Neil; starts the TUI here if none runs (neil:// link, PR URL or session id)
neil spawn --repo o/r --task "..." [--env ID] [--parent SID] [--title T]
neil explain <SESSION_ID> [--json]
neil init [--step PAGE|--all] [--yes] [--print] [--merge|--force]   # ask only what is missing or broken; saves per page
neil doctor [--json]                 # setup checklist; exit 1 when something needs attention
neil config check [PATH]             # exit 0 ok / 2 with all errors
neil config explain [KEY]            # what a setting does, its default, current value, which layer set it
neil config path                     # the config layers, which exist, where `neil init` writes
neil backup [--out PATH]             # consistent db snapshot (safe while running)
neil reset [--yes] [--with-config]    # move the data dir (and user config) aside as .bak-<UTC time> for a fresh first run; Neil must be quit
neil restore PATH                    # replace the db from a backup (Neil must be quit)
neil secret set <name>               # stdin -> keychain (feature `keychain`)
neil connect [NAME] [--test|--on|--off|--forget|--set k=v --token-stdin] [--json]   # integrations: see, set up, test
neil plugin install DIR | list [--json] | enable NAME --grant a,b|--grant-all | disable NAME | remove NAME
```

Command palette: `magic palette plugin add urbanisierung/neil` adds Neil's projects and local sessions to the [magic](https://github.com/boringdevtools/magic) palette. See [docs/MAGIC.md](docs/MAGIC.md).

## Config

`neil.toml` is optional. Layers, lowest first: `/etc/neil`, `$XDG_CONFIG_HOME/neil`, `~/.config/neil`, `%APPDATA%\neil` (Windows), `./neil.toml`, `NEIL_CONFIG`, `--config`. Layers can only narrow guards. See [docs/CONFIG.md](docs/CONFIG.md), [examples/neil.toml](examples/neil.toml), [docs/SECURITY.md](docs/SECURITY.md).

CLI tools for sessions (gh, kubectl, psql, scripts): `neil tools add|list|test|preview|remove`, with allow/deny argv patterns and keychain-backed auth. See [docs/TOOLS.md](docs/TOOLS.md).

Workflows (repeatable tasks: Claude sessions, argv commands, waits, answers, notifications, safe `gh` writes; manual, cron or event triggered): `neil wf list|show|run|history|log|trust|serve`, palette **Run workflow: …**. See [docs/WORKFLOWS.md](docs/WORKFLOWS.md) and [examples/workflows](examples/workflows).
