# Installing neil

Prebuilt binaries are published on every release for:

| Platform | Target | Archive |
|---|---|---|
| Linux x86_64 | `x86_64-unknown-linux-gnu` | `.tar.gz` |
| Linux arm64 | `aarch64-unknown-linux-gnu` | `.tar.gz` |
| macOS Apple silicon | `aarch64-apple-darwin` | `.tar.gz` |
| macOS Intel (best effort) | `x86_64-apple-darwin` | `.tar.gz` |
| Windows x64 | `x86_64-pc-windows-msvc` | `.zip` |

Release builds have the `gui`, `web` and `keychain` features. Linux builds are made on
Ubuntu 24.04 and need glibc 2.39 or newer, plus the GTK 3 / X11 / Wayland runtime
libraries that a desktop already has.

## Install

Linux and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/urbanisierung/neil/main/scripts/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/urbanisierung/neil/main/scripts/install.ps1 | iex
```

The script finds the latest release, downloads the archive for your platform and its
`.sha256` file, checks the hash, and stops if the hash is wrong. It then puts `neil`
in place:

- Linux / macOS: `~/.local/bin/neil`. If that directory is not on your `PATH`, the
  script prints the line to add to your shell profile.
- Windows: `%LOCALAPPDATA%\neil\bin\neil.exe`. The script adds that directory to your
  user `PATH`. Open a new terminal after the install.

Options (environment variables):

| Variable | Effect |
|---|---|
| `NEIL_INSTALL_DIR` | Install somewhere else. |
| `NEIL_VERSION` | Install a specific tag, e.g. `v0.2.0`. |

Example: `curl -fsSL .../install.sh | NEIL_VERSION=v0.2.0 NEIL_INSTALL_DIR=/usr/local/bin sh`.

The scripts download over HTTPS only (TLS 1.2 or newer). `NEIL_API_URL` and
`NEIL_DOWNLOAD_URL` (used by the installer tests) must also be `https://` URLs. Only the
tests can relax this: `NEIL_INSTALL_ALLOW_FILE_URLS=1` lets `install.sh` read `file://`
URLs, and `NEIL_INSTALL_ALLOW_INSECURE_LOOPBACK=1` lets `install.ps1` use `http://` to
`127.0.0.1` or `localhost`. The scripts take only the `neil` binary from the archive.

From source: `cargo install --git https://github.com/urbanisierung/neil neil-desktop --features gui,web,keychain`.

## Update

```sh
neil update          # download, verify and install the latest release
neil update --check  # only report if a newer release exists
```

`neil update` replaces the running binary atomically. It talks only to `api.github.com`,
`github.com` and GitHub's release-asset hosts over HTTPS. It refuses the update if the
archive's SHA-256 does not match the published `.sha256` file, and it never runs
anything it downloads. The new binary keeps the file mode of the old one (never group- or
world-writable), and a binary larger than 512 MiB in the archive is refused.

### Startup check

When the app starts, it checks GitHub for a newer release at most once a day (the result
is cached in `<data_dir>/update-check.json`). If one exists, it prints a one-line notice.
It never installs anything by itself. The check does not run in debug builds or when
`CI` is set. To turn it off:

```toml
# neil.toml
[update]
auto = false
```

or set `NEIL_NO_UPDATE_CHECK=1`. If any config layer sets `auto = false`, the check is off.

## Verify a download by hand

Each archive has a `<archive>.sha256` file next to it on the release page.

```sh
sha256sum -c neil-0.2.0-x86_64-unknown-linux-gnu.tar.gz.sha256      # Linux
shasum -a 256 -c neil-0.2.0-aarch64-apple-darwin.tar.gz.sha256      # macOS
```

```powershell
(Get-FileHash neil-0.2.0-x86_64-pc-windows-msvc.zip -Algorithm SHA256).Hash
Get-Content neil-0.2.0-x86_64-pc-windows-msvc.zip.sha256
```

## Uninstall

Linux / macOS:

```sh
rm ~/.local/bin/neil            # or "$NEIL_INSTALL_DIR/neil"
rm -rf ~/.local/share/neil      # optional: data (sessions database, prefs, update cache)
rm -rf ~/.config/neil           # optional: config
```

Windows (PowerShell):

```powershell
Remove-Item -Recurse "$env:LOCALAPPDATA\neil"
$p = ([Environment]::GetEnvironmentVariable('Path','User') -split ';') -ne "$env:LOCALAPPDATA\neil\bin"
[Environment]::SetEnvironmentVariable('Path', ($p -join ';'), 'User')
```

Secrets saved with `neil secret set` stay in the OS keychain under the service name
`neil`. Remove them with your keychain tool.

## How releases are made

Every push to `main` runs `.github/workflows/release.yml`. It uses
[git-cliff](https://git-cliff.org) (`cliff.toml`) and the conventional-commit messages
since the last `vX.Y.Z` tag to find the next version. Then it:

1. sets `workspace.package.version` in `Cargo.toml` (all crates inherit it) and refreshes `Cargo.lock`;
2. updates `CHANGELOG.md`;
3. commits `chore(release): vX.Y.Z`, tags `vX.Y.Z`, and pushes both;
4. runs `release-build.yml`: builds every target, packages
   `neil-<version>-<target>.tar.gz|zip` + `.sha256`, and creates the GitHub Release.

While the version is `0.x`, `feat` and breaking changes bump the minor version and all
other changes bump the patch version. The run does nothing if no commits can be
released. To rebuild an existing tag, run **release-build** by hand from the Actions tab.

Repository settings this needs:

- *Settings → Actions → General → Workflow permissions*: **Read and write**.
- If `main` is protected, add a `RELEASE_TOKEN` secret (a fine-grained PAT or GitHub App
  token with `contents: write` that can bypass the protection). Without it, the release
  commit push is rejected.
