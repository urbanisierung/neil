# Integrations

One place to see and fix everything Neil talks to: Claude Code, GitHub, Slack (through
Claude), Narro, your CLI tools, workflows and the rest. Each integration says what it is for, whether it works,
what is missing, and how to fix it. Design: [design/integrations-onboarding.md](design/integrations-onboarding.md).

## The hub (desktop app)

Open it with `Ctrl+,` (bindable as `open_integrations`), `Ctrl+P` → "Integrations", or the top-bar pill
"Integrations · N need you" (shown only while something needs you). `Ctrl+P` →
"Connect: <name>" opens one integration directly; the setup steps "Pull requests",
"Browser checks", "Web page" and "Backups" open their card too.

The list is sorted worst first: error, needs setup, connected, off. The header counts them
("3 need you · 7 connected · 3 off"). Each row: name, what was found, the purpose, a status.

| Key (list) | Does |
|---|---|
| `j` `k` / `↑` `↓` | move |
| `Enter` | open the card (on the first missing field when something is missing) |
| `t` | run the live test of the highlighted row |
| `T` | test every connected integration |
| `r` | check again |
| `a` | on the CLI tools row: add a tool (the form below) |
| `Esc` | close |

A card shows **Found** (what was detected and where: `PATH`, `keychain`, `neil.toml`, …),
**Problems** (each with one fix), the secret and the required fields, and the optional fields
under "More".

| Key (card) | Does |
|---|---|
| `Tab` / `Shift+Tab` | next / previous field |
| `Enter` | with edits: store the secret, save the fields, then test. Otherwise: the first problem's fix (fill in, copy the command, open the page, open the file), or the test |
| `t` | test |
| `o` | open the page where the token is made |
| `y` | copy the fix command (`gh auth login --web`, `npm install -g @getnarro/cli`, …) |
| `m` | show / hide the optional fields |
| `d` | turn off / on (settings and the stored secret stay) |
| `x` | forget the secret stored in the keychain |
| `e` | open the file a problem names |
| `?` | which docs page explains it |
| `Ctrl+V` | paste into the focused field |
| `Esc` | back to the list (anything typed is dropped) |

While a field is empty, the card letters above act; once you type, they type. `x` always
types.

Screenshots (`ONLY=integrations scripts/ui-shots.sh`): `docs/screenshots/100-integrations-hub.png`,
`101-integration-connected.png`, `102-integration-token.png`, `103-integration-error.png`,
`104-integrations-light.png` (the hub from Settings → Integrations). The demo uses fixed reports:
`NEIL_DEMO_INTEGRATIONS=mixed neil demo` (or `=<id>` to open on that card); it stores,
writes, opens and sends nothing.

## Add a tool (hub)

`a` on the CLI tools row or card, or `Ctrl+P` → "Tools: add a tool", opens a form with the
steps of `neil tools add`: name, program and purpose (required), then allowed and denied
calls, login variables (`NAME=keychain:<entry>` or `NAME=env:<VAR>`, never a value),
passed-through variables, how Claude reaches it, the health check, folder, time limit and
profiles. Every field says what it is and gives an example. `Tab` moves, `Enter` registers,
`Esc` cancels; no card letters act on this form, so every key types. After it is registered
the CLI tools card opens: a login variable that points at the keychain shows up there as a
secret to store. The registration is the same code as `neil tools add`
(`apps/neil-desktop/src/tools.rs`), so the file is identical. See [TOOLS.md](TOOLS.md).

## `neil connect` (terminal)

```
neil connect                         # table: name, status, summary, next step
neil connect <name>                  # guided: shows what was found, asks only what is missing,
                                     #   stores the secret, writes config, runs the test
neil connect <name> --test           # live test only
neil connect <name> --off | --on     # turn off / on, keeps settings
neil connect <name> --forget         # delete the stored secret
neil connect <name> --set k=v … [--token-stdin] [--yes]   # scripted, no prompts
neil connect --json                  # reports as JSON
```

`<name>` is the id or an alias (`gh`, `notifications`, `browser`, `schedules`).
`neil connect tools <tool>` and `neil connect anu <identity>` address one entry.
`neil connect tools --set name=… --set bin=… --set purpose=…` adds a tool (same keys as the
`neil tools add` flags: `name bin purpose allow deny env pass_env expose test cwd timeout
only_profile`; lists are comma-separated); it writes the same `tools.toml` entry.
`neil connect slack` only reports (see below).

| Exit | Meaning |
|---|---|
| 0 | connected, or done |
| 1 | the test failed (or the integration is in error) |
| 2 | bad input or an invalid config |
| 3 | needs setup and not interactive (the missing flags are printed) |

`neil doctor` adds one line per integration that is not off, ending in its fix
(`neil connect <id>` or a command).

## Per integration

| Id | Connected when | The card asks for |
|---|---|---|
| `claude` | the program is found | nothing; setup's Claude step handles it |
| `github` | `gh` is found and signed in | nothing; `y` copies `gh auth login --web` (`neil connect github` also adds the pull request source) |
| `slack` | Claude has a Slack connector (MCP server) | nothing; read-only. Shown as `via Claude (<server>)`, or `disabled for now` with one line on how to add the connector in Claude. See [SLACK_THREADS.md](SLACK_THREADS.md) |
| `notify` | the build has desktop notifications and they are on | on/off and per-kind settings |
| `anu` | an identity with a stored key | identity name, handle, API key (`anu join --github` prints it) |
| `narro` | on, the program found, at least one allowed site | allowed sites |
| `tools` | every registered tool's program and secrets are there | each missing tool secret. Register a tool from the hub (`a`, or `Ctrl+P` → "Tools: add a tool"), `neil connect tools --set …` or `neil tools add` |
| `web` | on | port (default 7341) |
| `plugins` | every enabled plugin is intact | nothing; see `neil plugin` |
| `workflows` | every file parses, every secret it uses exists | each missing secret |
| `backup` | the folder is writable and backups run | folder, copies kept, interval |
| `update` | the start-up check is on | on/off |

## Secrets

- Typed into a masked field (hub) or a no-echo prompt / `--token-stdin` (terminal). The hub
  never shows a character of it, only its length; it is wiped from memory when stored or
  when you leave the card.
- Checked before anything is stored: one line, no spaces, not too long.
- Stored only in the OS keychain (service `neil`, one entry per profile). Neil shows
  "stored in keychain", never the value. Without the `keychain` build feature nothing is
  stored; the card names the environment variable to set instead (`NEIL_SECRET_<NAME>`).
- A secret found in the environment is shown as a source and never copied to the keychain.
- Config changes go through the same writer as setup: comments kept, a `.bak` copy, atomic.
- The web page cannot open the hub or change anything.
