# Installing neil

Prebuilt binaries are published on every release for:

| Platform | Target | Archive |
|---|---|---|
| Linux x86_64 | `x86_64-unknown-linux-gnu` | `.tar.gz` |
| Linux arm64 | `aarch64-unknown-linux-gnu` | `.tar.gz` |
| macOS Apple silicon | `aarch64-apple-darwin` | `.tar.gz` |
| macOS Intel (best effort) | `x86_64-apple-darwin` | `.tar.gz` |
| Windows x64 | `x86_64-pc-windows-msvc` | `.zip` |

Release builds have the `tui`, `web`, `keychain`, `plugins` and `os-notify` features. Neil is
a terminal program: it needs a terminal at least 80x24 cells (a modern one is best, see
[SHELLS.md](SHELLS.md)) and no window system or GPU libraries. Linux builds are made on
Ubuntu 24.04 and need glibc 2.39 or newer.

## Install

Linux and macOS:

```sh
curl -fsSL https://github.com/urbanisierung/neil/releases/latest/download/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://github.com/urbanisierung/neil/releases/latest/download/install.ps1 | iex
```

The installers come from the release itself, not from `main`. The script finds the latest
release and downloads the archive for your platform, its `.sha256` file and its minisign
signature (`.minisig`). It checks the hash and the signature against the release public
key that the installer carries, and stops if either is wrong. It then puts `neil` in place:

- Linux / macOS: `~/.local/bin/neil`. If that directory is not on your `PATH`, the
  script prints the line to add to your shell profile.
- Windows: `%LOCALAPPDATA%\neil\bin\neil.exe`. The script adds that directory to your
  user `PATH`. Open a new terminal after the install.

The signature check needs [minisign](https://jedisct1.github.io/minisign/) on your `PATH`
(`brew install minisign`, `apt install minisign`, `scoop install minisign`). Without it the
script stops. `--insecure-skip-signature` (`sh -s -- --insecure-skip-signature`; on
Windows `-InsecureSkipSignature`) installs without the signature check and prints a loud
warning. Do not use it unless you understand the risk: then only the `.sha256` from the
same release protects you. The copy of the scripts in the repository has no key and always
stops; use the copy from the release. To check an installer itself before you run it:
`minisign -Vm install.sh -P <key>`, with `install.sh.minisig` from the release and the key
from `crates/neil-update/release-key.pub`. `neil update` checks the same signature with the
key compiled into the binary. Releases also carry a GitHub build provenance attestation
(`gh attestation verify <file> --repo urbanisierung/neil`).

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

From source: `cargo install --git https://github.com/urbanisierung/neil neil-desktop --features tui,web,keychain,plugins,os-notify`.

## First run

Run `neil`. You do not need a config file: Neil opens on built-in defaults and shows a setup plan once. It also prints `neil: no config file, using defaults. Set up: neil init`.

```sh
neil init            # detect Claude, git, gh; show the file; ask before writing
neil init --yes      # same, no questions (exit 3 if the file exists; add --merge or --force)
neil init --print    # show the config, write nothing
neil doctor          # check the setup; every failure has a fix line
neil config path     # where the config is read from and where `init` writes
```

Environment:

- `NEIL_CONFIG`: path of the config file (same as `--config`).
- `NEIL_NO_SETUP=1`: never show the setup plan or the setup badge (kiosks, tests).

Neil remembers that setup was shown in `<data_dir>/onboarding.toml` (default data dir: `~/.local/share/neil` on Linux; see `neil doctor`). Delete the file to see the plan again. If the config is invalid, Neil starts in safe mode and lists every problem; see [SECURITY.md](SECURITY.md). Setup never asks for or stores secrets.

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
rm -rf ~/.local/share/neil      # optional: data (sessions database, prefs, update cache, onboarding.toml)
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

Releases use [release-plz](https://release-plz.dev) (`release-plz.toml`) in
`.github/workflows/release.yml`. Nothing is published to crates.io.

1. Every push to `main` opens or updates one release PR, `chore(release): vX.Y.Z`. It sets
   `workspace.package.version` in `Cargo.toml` (all crates inherit it), refreshes
   `Cargo.lock`, and updates `CHANGELOG.md` from the conventional-commit messages since the
   last `vX.Y.Z` tag ([git-cliff](https://git-cliff.org) template in `cliff.toml`).
2. Review the PR (edit the version or changelog on its branch if needed) and merge it.
3. The merge tags `vX.Y.Z` and creates a draft GitHub Release with the changelog section.
4. `release-build.yml` builds every target, attaches `neil-<version>-<target>.tar.gz|zip` +
   `.sha256`, and publishes the release.

Merging other PRs does not release; only merging the release PR does. A push that changes
no crate (for example only `docs/` or `.github/`) does not open a release PR. While the
version is `0.x`, `feat` and breaking changes bump the minor version and all other changes
bump the patch version. The first release PR proposes the current version, `v0.1.0`. To
rebuild an existing tag, run **release-build** by hand from the Actions tab.

Repository settings this needs:

- A `RELEASE_TOKEN` secret: a fine-grained PAT (or GitHub App token) for this repository
  with **Contents** and **Pull requests** read/write. PRs opened with the default
  `GITHUB_TOKEN` do not trigger workflows, so without it the release PR gets no CI run.
  If `main` or `v*` tags are protected, the token must be allowed to push the release
  branch and the tag.
- Without `RELEASE_TOKEN`, the workflow falls back to `GITHUB_TOKEN`. Then enable
  *Settings → Actions → General → Allow GitHub Actions to create and approve pull
  requests*, and close and reopen the release PR to run CI on it.
- *Settings → Actions → General → Workflow permissions* can stay **Read repository
  contents**: each job asks for the write scopes it needs.

## Which build is this?

`neil --version` prints the version and the git commit it was built from, e.g. `neil 0.2.0 (abc1234)`. A `-dirty` suffix means uncommitted changes. `cargo install --git` builds read the commit from cargo's git checkout. Builds without `.git` can set `NEIL_GIT_HASH` at build time; otherwise the id is `unknown`.
