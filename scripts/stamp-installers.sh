#!/bin/sh
# Copy scripts/install.sh and scripts/install.ps1 to <out-dir> with the release public key
# (from <key-file>, minisign.pub format; default crates/neil-update/release-key.pub)
# stamped in. Used by release-build.yml and scripts/test-install.sh.
#   sh scripts/stamp-installers.sh <out-dir> [key-file]
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
out="$1"
keyfile="${2:-$here/../crates/neil-update/release-key.pub}"
key="$(grep -v -e '^#' -e '^untrusted comment:' -e '^[[:space:]]*$' "$keyfile" | tail -n 1 | tr -d '[:space:]')"
case "$key" in
  '' | PLACEHOLDER*) echo "stamp-installers: no release key in $keyfile (see docs/RELEASING.md)" >&2; exit 1 ;;
  *[!A-Za-z0-9+/=]*) echo "stamp-installers: malformed key in $keyfile" >&2; exit 1 ;;
esac
mkdir -p "$out"
for f in install.sh install.ps1; do
  sed "s|@NEIL_RELEASE_PUBKEY@|$key|" "$here/$f" > "$out/$f"
  grep -q "$key" "$out/$f" || { echo "stamp-installers: key not stamped into $f" >&2; exit 1; }
done
