# FAQ

Short answers to common questions about Neil.

## Does Neil use tokens to watch my sessions?

No. The watchdog reads the terminal screen. It detects stalls, decision prompts and context use from the screen text. It makes no model calls.

## What does red mean?

The session needs you. A decision prompt is pending, or checks failed. Red is the only loud colour. See the [traffic lights](desktop-app.md).

## Can Neil merge or force-push?

No. Neil writes to GitHub only through a closed set of compiled `gh` shapes. There is no shape for `--force`, `--delete-branch`, direct merge, tags or releases. Every write is verified before it counts. See the [security model](../../docs/SECURITY.md).

## How does Neil answer a prompt safely?

Answer keys go only to a prompt that is pending on the live terminal screen, through a guard that must be fresh (at most 30 seconds old). If the screen changed, nothing is sent and a toast says why.

## Where are secrets stored?

Secrets are read from stdin or the OS keychain only, never from the config file. Keys named like `token`, `secret` or `password` are rejected in `neil.toml`. Secrets are never logged or stored by Neil. Set one with `neil secret set slack-webhook` (build with the `keychain` feature).

## Is the web surface reachable from the network?

No. It binds to 127.0.0.1 only, and there is no setting to change that. It is built in by default (feature `web`) and you choose which fields and verbs it exposes.

## Which platforms does Neil run on?

Install scripts exist for Linux and macOS (shell) and Windows (PowerShell). See [Install and update](install.md).

## Do I need the GUI?

No. Without the `gui` feature, `neil` runs as a headless host. The GUI is a heavy build with pre-release dependencies, and it is experimental.

## How do I use several Claude accounts?

Use profiles. They are documented under Profiles when available.

## How do I back up my data?

Backup is documented under Backup when available. Your data lives in the `data_dir` from your config, and your config in `~/.config/neil`.

## Is Neil stable?

No. It is pre-release software. The GUI build is experimental and the binaries are not signed yet.

## Where do I find all config keys?

In the [config reference](../../docs/CONFIG.md). Run `neil config check` to validate your file. [Getting started](getting-started.md) shows the first steps.
