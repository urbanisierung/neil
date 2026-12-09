# Getting started

This page takes you from nothing to a first supervised Claude Code cloud session.

## Prerequisites

- The Claude Code CLI (`claude`) installed and logged in. Neil starts sessions with `claude --cloud` in a PTY.
- The GitHub CLI (`gh`) if you want PR actions. Neil writes to GitHub only through compiled `gh` shapes.

## Install

Run one command. The full steps for every platform are in [Install and update](install.md).

```sh
curl -fsSL https://github.com/urbanisierung/neil/releases/latest/download/install.sh | sh
```

## Try the demo

You can look around before you configure anything. The demo needs a build with the `gui` feature.

```sh
neil demo
neil demo --inbox   # start in the inbox
```

The demo runs scripted, in-memory sessions through the real orchestrator. Nothing leaves a throwaway temp directory. No process is spawned.

## Minimal config

Neil reads `neil.toml`. Layers are read in this order: `/etc/neil`, `~/.config/neil`, `./neil.toml`, then `--config PATH`. Later layers can only narrow guards.

Start from [examples/neil.toml](../../examples/neil.toml) and check it:

```sh
neil config check examples/neil.toml
```

The command exits 0 when the file is fine. It exits 2 and lists every error otherwise. All keys are described in the [config reference](../../docs/CONFIG.md).

## Your first session

Open the new-session dialog with `Ctrl+K`, pick a repo, then type the prompt (`Enter` moves on, `Ctrl+Enter` starts with the defaults, `Esc` closes). Or use the CLI:

```sh
neil spawn --repo owner/repo --task "Fix the flaky login test"
```

If more sessions run than `max_concurrent_sessions` allows, the rest wait in a FIFO queue.

## The triage loop

Neil opens on Triage: the oldest item that waits for you is on the stage, with its question and the keys that answer it.

![Triage: the oldest ask on the stage](../../docs/screenshots/302-stage-triage-ask.png)

1. Red means a session needs you. Nothing else is loud.
2. Press `g` to jump to the next session that needs you.
3. Press `Shift+I` to open the inbox. It lists everything that needs you, longest waiting first.
4. Answer with `y`, `n`, `Enter`, or `1` to `9` for a numbered menu.
5. Neil moves on to the next waiting session.

Answer keys only reach a prompt that is pending on the live screen. A toast tells you "sent" or why nothing was sent.

## Where next

- [Desktop app](desktop-app.md): the panes, lights, inbox and housekeeping.
- [Keyboard reference](keyboard.md): every key.
- [Config reference](../../docs/CONFIG.md): all `neil.toml` keys.
- [Security model](../../docs/SECURITY.md): what Neil can and cannot do.
- [FAQ](faq.md)
