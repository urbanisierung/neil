# Neil in the magic command palette

A plugin for [`magic`](https://github.com/boringdevtools/magic)'s command palette. It starts a
local session in a project, manages projects, and opens Neil on a project.

## Install

```sh
magic palette plugin add urbanisierung/neil
```

Needs `neil` (this version or newer) on `PATH`, or `NEIL_BIN=/abs/path/neil`. The shim also
looks in `~/.cargo/bin`, `~/.local/bin`, `/opt/homebrew/bin`, `/usr/local/bin`.

## Modes

| Prefix | Mode | Enter |
|---|---|---|
| `>np` (also the root search, 2+ chars) | Neil projects | open Neil on the project |
| `>nn` | Neil: new local session in… | pick dir + task, start the session |

Project actions (Ctrl+K, or the key): `ctrl+n` new local session, `ctrl+shift+n` new
sub-project, `ctrl+r` rename, `ctrl+m` move, `alt+a` archive/unarchive, `ctrl+d` delete
(with sub-projects; asks to confirm). Global: "Neil: new local session", "Neil: new
project", "Neil: open".

## How a session starts

The plugin runs `neil spawn --local --detach …`, which only writes a request file to the
running instance's `spawn-requests/` inbox and returns. A running Neil (TUI or `--headless`)
starts the session within a second. If none runs, the plugin opens a terminal with `neil`
(needs the `terminal` capability); that Neil takes the queued request. Requests expire after
5 minutes. The task is required; agent, model and title use the profile defaults.

## Instance

Set `NEIL_INSTANCE` for the daemon, or put one line in `<magic config dir>/plugins/neil/instance`.
Default: the unnamed instance.

## Troubleshooting

- `neil not found or too old (need >= X)`: install neil or set `NEIL_BIN`.
- A row shows `neil timed out after 5 s`: a neil command blocked; run it by hand.
- Check the plugin: `magic palette plugin lint .` (in this repo), `magic palette query --plugins=all --mode np`.

## Maintainers

`scripts/palette-hash.sh --write` after any change under `plugins/magic-palette/` (re-hashes into
`palette-index.toml`); `--bump` for a plugin release (plugin version + shim `NEED` = workspace
version). The plugin version is independent of Cargo.toml, so release-plz's version-only release PR
keeps CI green; CI runs `--check`.
The plugin talks to neil only through the CLI JSON contract in
`docs/plans/magic-palette-plugin.md` (C1–C9).

## Backend

`neil palette serve` reads and writes neil storage in-process (no subprocess per request) and works while the Neil UI runs on the same data dir. Set `NEIL_PALETTE_BACKEND=cli` to use the `neil` CLI instead (also the automatic fallback when the database cannot be opened).
