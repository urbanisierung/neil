# Releasing

Releases are automatic: release-plz (`.github/workflows/release.yml`) tags `vX.Y.Z` and
creates a draft release, then `.github/workflows/release-build.yml` builds, signs and
publishes it. This page covers release signing (security audit SA-08) and the one-time
setup it needs from the owner.

## How a release is signed

| Job | Runs | Has |
|---|---|---|
| `build` (matrix) | build and package each target | read-only token, no secrets |
| `installers` | stamp the public key into `scripts/install.sh` / `install.ps1` | read-only token, no secrets |
| `sign` | environment `release`, waits for the owner's approval | `MINISIGN_SECRET_KEY`, `MINISIGN_PASSWORD` only |
| `publish` | verify, attest, upload, publish | `contents: write`, attestation token |

- `sign` checks out no code and installs no build tools. It downloads the run's
  artifacts, checks every file against the sha256 that `build` and `installers` gave as
  job outputs, installs minisign 0.12 from a pinned URL with a pinned sha256 and signs each
  archive and installer (`<file>.minisig`, trusted comment names the file).
- `publish` checks the signatures against `crates/neil-update/release-key.pub` at the tag
  (so a wrong secret key stops the release), adds a GitHub build provenance attestation
  (`actions/attest-build-provenance`) and uploads. Assets are never replaced (no
  `--clobber`); a release that already has assets is refused.
- `sign` (and so `publish`) runs only when every required target built. A failed or
  cancelled required leg leaves the release a draft: re-run release-build by hand for
  the tag (Actions -> release-build -> Run workflow). `x86_64-apple-darwin` is optional
  and is simply absent when it fails. The size budget step reports only (as in perf.yml).
- release-plz processes only `neil-desktop`; all crates inherit its version. A new crate
  needs no release-plz entry except `changelog_include` (ci.yml checks it with
  `scripts/check-release-config.sh`).
- `neil update` checks the signature with the key compiled into the binary, before it
  extracts anything, and fails closed. The installers check it with `minisign`.

The public key lives in one place: `crates/neil-update/release-key.pub`. `neil-update`
compiles it in; `scripts/stamp-installers.sh` stamps it into the released installers.
While it holds the placeholder, `neil update` refuses to install (with a message that
points to the installer), the repository copy of the installers refuses, and the
`installers` job fails, so no release is published.

## One-time setup (owner, on your own machine)

Do these steps locally. The secret key never goes into the repository, a chat or a log.

**Shortcut:** `scripts/setup-release-signing.sh` (repository root, `gh` logged in) does steps
1-4: random password, key pair, password and public key saved mode 600 in `~/.minisign/`
(store them in your password manager), environment, secrets and `release-key.pub`. It
prints nothing secret. Then commit, push and do step 5.

1. Install minisign (`brew install minisign`, `apt install minisign`, …) and make a key
   pair. Use a strong password:

   ```sh
   minisign -G -p neil-release.pub -s ~/.minisign/neil-release.key
   ```

   Keep `~/.minisign/neil-release.key` and its password offline and backed up. A lost key
   means a new key and a release of a binary that carries it.

2. Create the GitHub environment `release` with yourself as required reviewer
   (Settings → Environments → New environment → `release` → Required reviewers; also
   restrict "Deployment branches and tags" to the branch `main`, where release.yml and
   manual runs of release-build.yml start). Or with `gh`:

   ```sh
   gh api -X PUT repos/urbanisierung/neil/environments/release \
     -F "reviewers[][type]=User" -F "reviewers[][id]=$(gh api user --jq .id)"
   ```

3. Store the secret key and its password as environment secrets (the commands read them
   from the file and the prompt; nothing is echoed):

   ```sh
   gh secret set MINISIGN_SECRET_KEY --env release < ~/.minisign/neil-release.key
   gh secret set MINISIGN_PASSWORD --env release   # paste the password at the prompt
   ```

   Without a password (`minisign -G -W`) skip `MINISIGN_PASSWORD`. Not recommended.

4. Replace the placeholder: copy the contents of `neil-release.pub` into
   `crates/neil-update/release-key.pub` in place of the `PLACEHOLDER-…` line (the
   `untrusted comment:` line may stay). Run `cargo test -p neil-update` (the
   `embedded_key_parses_or_is_the_placeholder` test checks that it parses) and
   `sh scripts/test-install.sh`, then commit and release as usual.

5. Turn on immutable releases (Settings → General → Releases → "Enable release
   immutability"), so published assets and tags cannot change.

## Notes

- The first release after step 4 is the first one that `neil update` can install. Older
  binaries (without signature checks) still update to it by checksum only; from then on,
  every update is signed.
- The installers are fetched from the latest release
  (`https://github.com/urbanisierung/neil/releases/latest/download/install.sh`), not from
  `main`. Until a release carries them, that URL answers 404.
- Approving the `sign` job is the release decision: check that the run is for the tag you
  expect before you approve.
- To rotate the key: new key pair, update both secrets and `release-key.pub` in one
  release. Binaries before that release only accept the old key, so `neil update` from
  them fails closed; users reinstall once with the installer from the new release.
