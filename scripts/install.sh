#!/bin/sh
# Install the latest neil release (Linux / macOS).
#
#   curl -fsSL https://github.com/urbanisierung/neil/releases/latest/download/install.sh | sh
#
# Use the copy attached to a release (as above): it carries the release public key and is
# itself signed (install.sh.minisig). The copy in the repository has no key and refuses.
#
# Options:
#   --insecure-skip-signature  install without checking the minisign signature (NOT
#                              recommended; only the sha256 from the same release is checked)
#
# Environment:
#   NEIL_INSTALL_DIR   install directory (default: ~/.local/bin)
#   NEIL_VERSION       release tag to install, e.g. v0.2.0 (default: latest)
#   NEIL_API_URL       "latest release" JSON endpoint (testing; default GitHub API)
#   NEIL_DOWNLOAD_URL  base for <tag>/<asset> downloads (testing; default GitHub releases)
#   NEIL_TARGET        override the detected target triple (testing)
#   NEIL_INSTALL_ALLOW_FILE_URLS=1  also accept file:// URLs (tests only)
#
# The archive is verified against its published .sha256 and its minisign signature
# (<archive>.minisig, checked with `minisign` and the key below) before anything is
# installed; any failure aborts. Without `minisign` on PATH the install is refused unless
# --insecure-skip-signature is given. Nothing downloaded is ever executed.
set -eu

REPO="urbanisierung/neil"
# Stamped by release-build.yml from crates/neil-update/release-key.pub.
PUBKEY='@NEIL_RELEASE_PUBKEY@'
API_URL="${NEIL_API_URL:-https://api.github.com/repos/$REPO/releases/latest}"
DOWNLOAD_URL="${NEIL_DOWNLOAD_URL:-https://github.com/$REPO/releases/download}"
INSTALL_DIR="${NEIL_INSTALL_DIR:-$HOME/.local/bin}"

say() { printf 'neil-install: %s\n' "$*" >&2; }
die() { say "error: $*"; exit 1; }

need() { command -v "$1" >/dev/null 2>&1 || die "'$1' is required"; }

fetch() { # url dest
  proto='=https'
  case "$1" in
    https://*) ;;
    file://*)
      # Local fake releases for scripts/test-install.sh only.
      [ "${NEIL_INSTALL_ALLOW_FILE_URLS:-}" = 1 ] || die "refusing file: URL: $1"
      proto='=https,file'
      ;;
    *) die "refusing non-https URL: $1" ;;
  esac
  curl --proto "$proto" --proto-redir '=https' --tlsv1.2 -fsSL --retry 3 -o "$2" "$1"
}

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d ' ' -f 1
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | cut -d ' ' -f 1
  else
    die "need sha256sum or shasum to verify the download"
  fi
}

detect_target() {
  os="$(uname -s)"
  arch="$(uname -m)"
  case "$arch" in
    x86_64 | amd64) arch=x86_64 ;;
    aarch64 | arm64) arch=aarch64 ;;
    *) die "unsupported architecture: $arch" ;;
  esac
  case "$os" in
    Linux) echo "$arch-unknown-linux-gnu" ;;
    Darwin)
      # Rosetta shells report x86_64 on Apple silicon; prefer the native build.
      if [ "$arch" = x86_64 ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ]; then
        arch=aarch64
      fi
      echo "$arch-apple-darwin"
      ;;
    *) die "unsupported OS: $os (on Windows use install.ps1)" ;;
  esac
}

warn_loud() {
  say "##################################################################"
  say "WARNING: $*"
  say "##################################################################"
}

# Usable key, or empty when this copy is unstamped or still has the placeholder.
release_key() {
  case "$PUBKEY" in
    @*@ | PLACEHOLDER* | '') echo '' ;;
    *) echo "$PUBKEY" ;;
  esac
}

verify_signature() { # file name
  if [ "$skip_sig" = 1 ]; then
    warn_loud "--insecure-skip-signature: NOT verifying the release signature of $2. Anyone able to change the release assets can run code on this machine."
    return 0
  fi
  key="$(release_key)"
  [ -n "$key" ] || die "this installer has no release signing key. Use the copy attached to the release: https://github.com/$REPO/releases/latest/download/install.sh (or pass --insecure-skip-signature, not recommended)"
  command -v minisign >/dev/null 2>&1 || die "'minisign' is required to verify the release signature (https://jedisct1.github.io/minisign/; e.g. 'brew install minisign' or 'apt install minisign'). To install without the check pass --insecure-skip-signature (not recommended)."
  fetch "$DOWNLOAD_URL/$tag/$2.minisig" "$1.minisig"
  minisign -V -q -P "$key" -m "$1" -x "$1.minisig" >/dev/null 2>&1 || die "signature verification failed for $2"
  # The trusted comment is covered by the signature: it must name this very file, so a
  # signature for another target or version is refused.
  awk -v want="file:$2" '/^trusted comment:/ { for (i = 3; i <= NF; i++) if ($i == want) ok = 1 } END { exit !ok }' "$1.minisig" \
    || die "signature is for another file than $2"
  say "signature ok"
}

main() {
  skip_sig=0
  for a in "$@"; do
    case "$a" in
      --insecure-skip-signature) skip_sig=1 ;;
      *) die "unknown option: $a" ;;
    esac
  done
  need curl
  need tar
  need uname
  target="${NEIL_TARGET:-$(detect_target)}"

  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT INT TERM

  tag="${NEIL_VERSION:-}"
  if [ -z "$tag" ]; then
    fetch "$API_URL" "$tmp/latest.json"
    tag="$(sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$tmp/latest.json" | head -n 1)"
    [ -n "$tag" ] || die "could not determine the latest release"
  fi
  case "$tag" in v*) ;; *) tag="v$tag" ;; esac
  case "$tag" in
    *[!A-Za-z0-9._-]*) die "invalid tag: $tag" ;;
  esac
  version="${tag#v}"
  asset="neil-$version-$target.tar.gz"

  say "installing neil $version ($target)"
  fetch "$DOWNLOAD_URL/$tag/$asset" "$tmp/$asset"
  fetch "$DOWNLOAD_URL/$tag/$asset.sha256" "$tmp/$asset.sha256"

  expected="$(awk 'NR==1 { print tolower($1) }' "$tmp/$asset.sha256")"
  actual="$(sha256_of "$tmp/$asset")"
  [ ${#expected} -eq 64 ] || die "malformed checksum file"
  [ "$expected" = "$actual" ] || die "checksum mismatch for $asset (expected $expected, got $actual)"
  say "checksum ok"
  verify_signature "$tmp/$asset" "$asset"

  # release-build packages neil-<version>-<target>/neil (plus README.md) in the archive.
  entry="neil-$version-$target/neil"
  mkdir -p "$tmp/x"
  tar -xzf "$tmp/$asset" -C "$tmp/x" "$entry" 2>/dev/null || die "archive does not contain $entry"
  bin="$tmp/x/$entry"
  [ -f "$bin" ] || die "archive does not contain $entry"

  mkdir -p "$INSTALL_DIR"
  # Copy then rename: atomic, and safe while an old neil is running.
  cp "$bin" "$INSTALL_DIR/.neil.new.$$"
  chmod 755 "$INSTALL_DIR/.neil.new.$$"
  mv -f "$INSTALL_DIR/.neil.new.$$" "$INSTALL_DIR/neil"
  say "installed $INSTALL_DIR/neil"

  case ":${PATH:-}:" in
    *":$INSTALL_DIR:"*) ;;
    *)
      say "$INSTALL_DIR is not on your PATH; add this to your shell profile:"
      say "  export PATH=\"$INSTALL_DIR:\$PATH\""
      ;;
  esac
  say "Run: neil    ('neil update' keeps it current)"
}

main "$@"
