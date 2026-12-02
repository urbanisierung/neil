# Install and update

This page shows how to install Neil, update it, build it from source, and remove it.

## Install

Linux and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/urbanisierung/neil/main/scripts/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/urbanisierung/neil/main/scripts/install.ps1 | iex
```

Read a script before you pipe it to a shell. You can view them on GitHub: [install.sh](https://github.com/urbanisierung/neil/blob/main/scripts/install.sh) and [install.ps1](https://github.com/urbanisierung/neil/blob/main/scripts/install.ps1).

## Prebuilt binaries

Download a binary from [GitHub Releases](https://github.com/urbanisierung/neil/releases). Put it on your `PATH`.

Binaries are not signed yet.

## Update

Run the install command again, unless the install script says otherwise.

## Build from source

You need a Rust toolchain. The binary is called `neil`.

```sh
cargo build --workspace                    # headless, no GPU or Zig needed
cargo run -p neil-desktop --features gui   # desktop GUI
```

Cargo features:

| Feature | What it adds |
|---|---|
| `gui` | The desktop GUI (dioxus-native). Heavy build. |
| `ghostty` | The ghostty terminal engine. Needs Zig. |
| `web` | The loopback-only web surface. On by default. |
| `keychain` | Secret storage in the OS keychain (`neil secret set`). |
| `full` | All of the above. |

The `gui` build uses pre-release dependencies. Treat it as experimental.

## Verify

```sh
neil config check
```

## Uninstall

Delete the `neil` binary. Your config is in `~/.config/neil`. Your data is in the `data_dir` set in your config (`~/.local/share/neil` in the example config). Delete them too if you want a clean removal.

## Next

[Getting started](getting-started.md)
