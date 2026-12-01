# Neil

Desktop mission control for Claude Code cloud sessions: a fleet tree with traffic lights, a live terminal per session, and a keyboard-first "needs me" queue. Pure Rust.

## Build & run

```sh
cargo build --workspace            # headless, no GPU/Zig needed
cargo test --workspace
cargo run -p neil-desktop -- config check examples/neil.toml
cargo run -p neil-desktop --features gui   # dioxus-native GUI (heavy, pre-release deps)
```

Binary: `neil`.

## Features

- Spawn sessions via `claude --cloud` in a PTY; FIFO queue past `max_concurrent_sessions`.
- Zero-token watchdog: stall, decision prompt and context% detected from the terminal screen.
- Rule-driven state/light/attention/queues (CEL), PR flow tracking, `neil explain <session>`.
- Guarded input: answers/lines need a fresh PTY guard; writes only via compiled `gh` shapes, CAS-verified.
- Slack/OS notifications, optional loopback-only web surface, per-surface field/verb allowlists.

Cargo features: `gui`, `ghostty` (needs Zig), `web` (default), `keychain`, `full`.

## CLI

```
neil [--config PATH]                 # GUI (or headless host without `gui`)
neil spawn --repo o/r --task "..." [--env ID] [--parent SID] [--title T]
neil explain <SESSION_ID> [--json]
neil config check [PATH]             # exit 0 ok / 2 with all errors
neil secret set slack-webhook        # stdin -> keychain (feature `keychain`)
```

## Config

`neil.toml`, layered `/etc/neil` < `~/.config/neil` < `./neil.toml` < `--config`. Layers can only narrow guards. See [docs/CONFIG.md](docs/CONFIG.md), [examples/neil.toml](examples/neil.toml), [docs/SECURITY.md](docs/SECURITY.md).
