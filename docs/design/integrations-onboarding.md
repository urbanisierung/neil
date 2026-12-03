# Integrations onboarding

Status: design and implementation in the same change. Builds on [onboarding.md](onboarding.md)
(first-run setup). Screens: <https://claude.ai/artifact/JMmvaGJNDXs9fkYYnQSNzK> (private to the owner until shared; artboards
**H01…H06**, referenced below).

## 1. Problem

First-run setup covers Claude, where sessions run, repositories and desktop notifications.
Everything else is "set up later", and later means: read a doc page, hand-edit TOML, run
`neil secret set` with a name you have to know, and find out at runtime whether it works.
Steps `gh`, `narro`, `backup`, `profile` exist in setup as titles only.

Goal: one place, one pattern. For every integration a user can see what it is for, whether it
works, what is missing, and fix it in under a minute without opening a doc.

## 2. Inventory

Read from `docs/*.md` and the code. "Config" is `neil.toml` unless a file is named.

| Id | Name in UI | Needs | Config | Secret | Live test |
|---|---|---|---|---|---|
| `claude` | Claude Code | `claude` binary, a login | `global.claude_bin` | none (Claude's own login) | `claude --version`, login file present |
| `github` | GitHub (pull requests) | `gh` binary, `gh auth login` | `[[source]] kind="github_pr"` | none (gh's own login) | `gh auth status` |
| `slack` | Slack | a Slack connector (MCP server) set up in Claude | none: read-only | none (Claude holds the sign-in) | `claude mcp list` health, when it reports one |
| `notify` | Desktop notifications | build feature `os-notify` | `notify.enabled` (+ per-kind keys) | none | `neil notify test` |
| `anu` | anu.network | an identity | `anu.toml` `[[identity]]` | `anu-<identity>` API key | `GET /v1/me` |
| `narro` | Browser checks (Narro) | `narro` binary, a Chromium | `integrations.narro.{enabled, allowed_hosts}` | none | `narro --version` |
| `tools` | CLI tools | each tool's binary | `tools.toml` `[[tool]]` | per tool `env[].from = "keychain:<entry>"` | `neil tools test` (per tool) |
| `web` | Web page | build feature `web` | `surface.web.{enabled, port}` | none (per-launch token) | port can be bound on 127.0.0.1 |
| `plugins` | Plugins | build feature `plugins` | `<data_dir>/plugins/` | none | every enabled plugin's hash matches its grant |
| `workflows` | Workflows and schedules | workflow files | `~/.neil/workflows/*.toml` | `{ secret = "name" }` references | files parse; referenced secrets exist; repo files trusted |
| `backup` | Backups | a writable folder | `backup.{dir, keep, interval_secs}` | none | folder is writable |
| `update` | Updates | network | `update.auto` | none | `neil update --check` |

Findings that shape the design:

* Secrets are plain references (`keychain:<name>` / `env:<VAR>`); the keychain service is always
  `neil`, the account is `secret_account(profile, name)`. `neil secret set` is the only writer
  and there is no way to ask "is it there?".
* `neil doctor` has no check for Slack, Narro, tools, anu, plugins or workflows.
* The config loader rejects any key that looks like a secret. That stays.
* Neil does no Slack sign-in, webhook or thread following of its own for now (all removed;
  see [SLACK_THREADS.md](../SLACK_THREADS.md)). Slack is used through Claude's own Slack
  connector. Neil only detects it (`claude mcp list`, then Claude's JSON files) and says
  "via Claude (<server>)", or "disabled for now" with one line on how to add the connector.
  It is the one read-only integration: no fields, no secret, no switch.

## 3. Prior art, distilled

From general knowledge of these tools; no pages were fetched.

| # | Principle | Seen in | In Neil |
|---|---|---|---|
| I1 | One list, one status word per row, worst first | Raycast extensions, Linear integrations | H01: hub sorted error → needs setup → connected → off. |
| I2 | A card says what you get before what it needs | Linear, Slack app directory | One-line purpose first; requirements below. |
| I3 | Detect an existing login instead of asking again | `gh auth login`, Vercel CLI, 1Password CLI shell plugins | §6: gh login, env tokens, keychain entries, binaries, existing files. |
| I4 | Never make the user find the token page | `gh` (prefilled scopes URL), Vercel (`vercel login` device link) | Deep link with scopes prefilled; scopes also listed in words (H03). |
| I5 | Required fields first, optional behind one key | VS Code settings UI, Raycast preferences (required marked) | Required fields are the form; optional ones fold under "More". |
| I6 | A secret is typed once, masked, and never shown again | 1Password CLI, `gh auth login --with-token` | Masked input; goes to the OS keychain; the UI shows only "stored". |
| I7 | "Test connection" next to "Save", with the real answer | Zed/VS Code extension settings, Linear | `t` runs the live test and shows who you are connected as (H02). |
| I8 | Same flow in the terminal, scriptable | `gh auth login`, `vercel link`, `op plugin init` | `neil connect <name>`; flags and `--token-stdin` for scripts (H05). |
| I9 | A problem names its fix, and the fix is one action | `brew doctor`, `flutter doctor` | `neil doctor` lines end in `neil connect <name>`; the hub's first key does it (H04, H06). |
| I10 | Turning something off is as easy as turning it on, and keeps its settings | Raycast (disable extension), VS Code | `d` disables; values and the stored secret stay; `x` forgets the secret. |

## 4. The pattern

Every integration is described once, in `neil_core::integrations`, and rendered by three
surfaces from that description: the hub (GUI), `neil connect` (terminal), `neil doctor`.

```
Spec    (static)   id, name, purpose, docs page, requirements, fields, secrets, install hint
Facts   (gathered) detection results, config, which secrets exist, files on disk
Report  (derived)  status, one-line summary, facts with their source, problems with a Fix
Test    (on demand) ok/failed, lines the user can read, duration
```

`assess(id, &Facts) -> Report` is pure. Gathering facts and running tests is done by the app
(`apps/neil-desktop/src/connect.rs`), which owns the keychain, processes and the network.

### Status

| Status | Meaning | Colour |
|---|---|---|
| `connected` | Everything required is present. | green |
| `needs_setup` | Turned on or partly filled, and something required is missing. Also: a required integration (`claude`) that is not ready. | amber |
| `error` | It was set up and a check fails (login expired, binary gone, token rejected, file does not parse). | red |
| `off` | Optional and not turned on. Nothing is wrong. | grey |
| `unavailable` | This build cannot do it (feature not compiled in). Says which build can. | grey |

A report never claims `connected` from a live call: status comes from cheap local facts
(1.5 s budget, same as setup detection). Proof is the test, which the user runs.

### A card (H02)

1. Name, status tag, one-line purpose.
2. **Found**: what was detected and where it came from (`gh 2.63 · logged in as …`,
   `token: keychain`, `token: environment NEIL_SECRET_ANU_ME`).
3. **Problems**, each with one fix. The first fix is bound to `Enter`.
4. **Required** fields, then **optional** fields under "More" (`m`). Each field: label, current
   value, the one-line explanation from `config::docs`, the default.
5. **Secret** rows: label, where to create it (`o` opens the exact page), the scopes in words,
   a masked field. After saving: "stored in keychain", never the value.
6. Actions: `t` test · `Enter` save · `d` turn off / on · `x` forget secret · `?` docs · `Esc` back.

### Fix kinds

| Fix | Hub | Terminal |
|---|---|---|
| `Connect(id)` | opens the card on the missing field | `neil connect <id>` |
| `Run(cmd)` | `y` copies the command | prints it; `neil connect` offers to run it when it is interactive (`gh auth login`) |
| `Open(url)` | `o` opens the browser | prints the URL |
| `Edit(path)` | `e` opens the file | prints the path |

### Secrets

* Entered in a masked field (GUI) or a no-echo prompt / `--token-stdin` (terminal).
* Stored only in the OS keychain: service `neil`, account `secret_account(profile, name)`.
* Without the `keychain` build feature nothing is stored. The card says so and shows the
  environment variable to set instead (`NEIL_SECRET_<NAME>`).
* A secret found in the environment is reported as a source; it is never copied to the
  keychain without the user choosing "store in keychain".
* Shape is checked before anything is stored (one line, no spaces, not too long). The
  value is zeroized after the call.
* Config writes go through `onboard::write` (comment-preserving, `.bak`, atomic, undo). The
  writer keeps rejecting secret-looking keys.

## 5. Surfaces

### Hub (GUI) — H01…H04

Open with `Ctrl+P` → "Integrations", or the key `Ctrl+,` (`I` was planned, but `Shift+I` is the inbox; `Shift+C`, the first
choice, is a plain-letter chord that a typo or a held Shift reaches; `Ctrl+,` is Ctrl-held, a
control code in no terminal or shell, free in every keymap, and arrives on a Mac, where
Option+letter types another character; bindable as `open_integrations[:<id>]`; the chord is
`neil_ui::INTEGRATIONS_KEY`, tested against the terminal, shell and session keys in
`crates/neil-ui/tests/keymap_conflicts.rs`), or the top-bar pill
"Integrations · N need you" (only while N > 0; hidden with `NEIL_NO_SETUP=1`). Palette also
lists "Connect: <name>" for every integration (group `connect`, status as the detail), and the
setup steps `gh`, `narro`, `web`, `backup` open the matching card instead of a
title-only screen (palette "Setup: …" entries and the empty states that point at them).

| Screen | Keys |
|---|---|
| H01 list: one row per integration, status tag, purpose, summary. Header counts: "2 need you · 6 connected · 5 off". | `j`/`k` move · `Enter` open · `t` test selected · `T` test all connected · `r` re-check · `Esc` close |
| H02 card, connected (GitHub) | §4 card keys |
| H03 card, needs setup (anu: steps, masked key, required fields) | `Tab` next field · `o` open token page · `Enter` save and test |
| H04 card, error + test output (Narro missing, or token rejected) | `Enter` first fix · `y` copy command · `t` test again |

Rules: the hub is modal like setup; re-check runs off the UI thread; a test shows a
"testing…" line and never blocks keys; saving runs the test automatically and reports both.

As built: `Enter` on a card with edits stores the secret, saves the changed fields and tests,
in that order, stopping at the first failure; without edits it does the first problem's fix
(focus the missing field, copy the command, open the page, open the file), else tests. A
focused field takes typed text and `Ctrl+V` (paste); while it is empty the card letters
(`o t m d y e ?`) act instead, and `x` always types. The masked
field shows bullets and a length, never a character; the buffer is moved out of the state on
submit and wiped when the card is left.

### Add a tool — H07

`a` on the CLI tools row or card, or the palette entry "Tools: add a tool" (`add_tool`,
bindable), opens a card-shaped form whose fields are `neil_core::integrations::tool_add_fields()`:
the same keys as the `neil tools add` flags (`name bin purpose` required; `allow deny env
pass_env expose test cwd timeout only_profile` optional, all shown). `Enter` checks the required
ones, then sends `HubCmd::Save { id: tools, sets }`; the app maps it to `connect::save` →
`tools::add_from_sets` → `tools::register`, the function `neil tools add` calls, so the entry
is identical (tested). No test follows. On success the CLI tools card opens with the result
line (a `keychain:` login variable shows as a secret to store); on failure the form stays with
the reason. Card letters (`t d m o y e ?`) do not act on this form: it is all typing.

### Terminal — H05

```
neil connect                     # the table: name, status, summary, next step
neil connect <name>              # guided: shows what was found, asks only what is missing,
                                 #   stores the secret, writes config, runs the test
neil connect <name> --test       # live test only; exit 0 ok, 1 failed
neil connect <name> --off | --on # turn off / on, keeps settings
neil connect <name> --forget     # delete the stored secret
neil connect <name> --set k=v … [--token-stdin] [--yes]   # scripted, no prompts
neil connect --json              # reports as JSON
```

`<name>` accepts the id or an alias (`gh`, `notifications`, `browser`, `schedules`; the old
`slack-threads` and `threads` mean `slack`). `neil connect slack` only reports.
For `tools` and `anu`, which hold several entries, `neil connect tools [tool]` and
`neil connect anu [identity]` address one entry; without it the first one that needs setup.

Exit codes: 0 connected or done; 1 test failed; 2 bad input or invalid config; 3 needs setup
and not interactive (prints the exact flags that are missing).

### Doctor — H06

`neil doctor` appends one line per integration that is not `off`/`unavailable`:
`ok|warn|fail  <id>  <summary>` and `fix: neil connect <id>` (or the command of the first
problem). Only `claude` can `fail`; an optional integration in `error` is `warn`. `--json`
carries the same, with `"kind": "integration"` (built-in checks have `"kind": "check"`).

## 6. Auto-detection

| Integration | Looked for | Never |
|---|---|---|
| claude | as in setup | reads the credential |
| github | `gh` on `PATH`, `gh auth status` (exit code and account line) | reads gh's token |
| slack | `claude mcp list` (4 s limit, tolerant of a missing `claude`); then `~/.claude.json`, `<claude config dir>/settings.json`, `.mcp.json`, `.claude/settings*.json` of the current folder; a server named or addressed as Slack | prints a header or an env value; makes a request of its own |
| anu | identities in `anu.toml`; keychain entry or `NEIL_SECRET_ANU_<NAME>` per identity; `anu` on `PATH` | |
| narro | `narro` on `PATH` or `integrations.narro.bin`; `NARRO_CHROMIUM` / `CHROME_PATH` | starts a browser |
| tools | `tools.toml`; each `bin` on `PATH`; each `keychain:` entry present | runs a tool (only the test does) |
| web | feature compiled in; configured port | binds the port (only the test does) |
| plugins | installed folders, state file, feature compiled in | loads a component |
| workflows | files in `~/.neil/workflows`, schedules, secret references, trust state | runs a step |
| backup | folder exists and is writable; newest copy's age | |
| update | `update.auto`; current version | calls the network (only the test does) |

## 7. Per-integration flow

| Id | Required to be `connected` | Connect asks | Deep link / hint |
|---|---|---|---|
| claude | binary found (a missing login file is shown, not required: the login may be in the OS keychain) | nothing; hands to "Setup: Claude" | install command from setup |
| github | `gh` found and logged in (`off` when gh is missing and no source is configured) | nothing; offers to run `gh auth login --web` (gh's own device flow), then to add the `github_pr` source if no `[[source]]` exists (appended as a block: `onboard::write` cannot add arrays of tables; the result is validated before it is written) | <https://cli.github.com> |
| slack | a Slack server found in Claude (`needs_auth` → `needs_setup`, `failed` → `error`); none found → `unavailable`, "disabled for now" | nothing | `Add a Slack connector in Claude (claude.ai Settings > Connectors, or claude mcp add); Neil picks it up.` |
| notify | feature compiled in, `notify.enabled` | on/off; sends a test | OS notification settings hint |
| anu | ≥ 1 identity with a key | identity name, handle, API key | no key page exists: `anu join --github` (anu's own CLI) prints the key |
| narro | `enabled`, binary found, ≥ 1 allowed host | allowed hosts (one per line, checked while typing) | `npm install -g @getnarro/cli` |
| tools | every registered tool's binary and secrets present (`off` when no tool is registered) | per missing secret: the value; registration itself stays `neil tools add` / the file | `docs/TOOLS.md` |
| web | `enabled` (port unset means 7341) | port (default 7341, checked free) | prints the URL form |
| plugins | every enabled plugin intact (`off` when none installed) | nothing; lists `neil plugin` commands | `docs/PLUGINS.md` |
| workflows | every file parses, every referenced secret exists (`off` when no files) | per missing secret: the value; untrusted repo files → `neil wf trust` | `docs/WORKFLOWS.md` |
| backup | folder writable (`off` when `interval_secs = 0`, so `--off` keeps `dir`; `--on` sets daily) | folder, how many to keep, how often | |
| update | always `connected` or `off` (`update.auto = false`) | on/off | |

## 8. Architecture

| Piece | Where | Notes |
|---|---|---|
| `Spec`, `Id`, `Status`, `Report`, `Problem`, `Fix`, `Facts`, `assess`, aliases | `crates/neil-core/src/integrations/` | Pure, no I/O. Unit tests cover every status of every integration. |
| Fact gathering, tests, secret store, config edits, `neil connect` | `apps/neil-desktop/src/connect.rs` | Uses `onboard::detect`/`Probe`, `onboard::write`, existing health code (`tools::health`, `HttpApi::me`, `Notifier`). |
| Doctor lines | `apps/neil-desktop/src/doctor.rs` | Calls the same `assess`. |
| Hub state, reducer, view model | `crates/neil-ui/src/integrations.rs` | `HubUi`, `HubEvent`, `HubCmd`, `reduce`; mirrors `setup.rs`. |
| Hub shell and component | `crates/neil-ui/src/gui/integrations.rs` | `GuiHandle.integrations: Option<IntegrationsHooks>` with `reports`, `card` (field values and secret presence, `connect::card`), `test`, `save`, `set_secret`, `forget_secret`, `set_enabled`, `open_url` (https only), `open_file`, `hidden`, `start`. The app adapts `connect::Hooks` with `connect::gui_hooks`. |
| Demo fixture | `NEIL_DEMO_INTEGRATIONS=mixed` (or `=<id>`: opens on that card) in `neil demo` | Fixed reports covering every status; fake test (Narro fails); writes, stores, opens nothing. |
| Screenshots | `docs/screenshots/100…105` via `scripts/ui-shots.sh` (`ONLY=integrations`) | 92…97 were already the picking shots. |

Invariants kept: the web surface cannot open the hub or write anything; `./neil.toml` still
cannot set bridges or integrations; setup and init still never handle secrets (the hub and
`neil connect` do, through the keychain only); a secret value never reaches a log, a report,
the reducer's state after submit, or `--json`.

## 9. Copy

One sentence of purpose per integration, written for the person, shown identically in the
hub, the terminal table and the docs:

| Id | Purpose line |
|---|---|
| claude | The program Neil starts for every session. |
| github | Shows CI and review state of a session's pull request. |
| slack | Slack for agent sessions, through the Slack connector in Claude. Read-only here. |
| notify | Desktop notifications when a session needs you. |
| anu | Post signed field notes to anu.network from a session. |
| narro | Let a session check a web page in a real browser. |
| tools | Your own command-line tools, offered to sessions with limits. |
| web | A read-only page of your fleet on this computer. |
| plugins | Sandboxed add-ons that extend Neil. |
| workflows | Repeatable multi-step jobs, on demand or on a schedule. |
| backup | Regular copies of Neil's database. |
| update | Check for a new Neil version at start. |

## 10. Open decisions

* O1. Slack of Neil's own (sign-in, notifications, thread following) is removed for now; Slack goes through Claude's connector. Bring back a Neil-side Slack only with a reason Claude's connector cannot meet.
* O3. *Resolved:* `neil tools add` is guided from the hub (§5, "Add a tool"). One function
  (`tools::register`) serves the CLI, `neil connect tools --set …` and the hub form.
