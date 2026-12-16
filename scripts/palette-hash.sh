#!/bin/sh
# sha256 of plugins/magic-palette as `magic palette plugin` computes it (publishing.md):
# per file, sorted by relative path: <rel>\0<x|->\0<len>\0<bytes>.
#   palette-hash.sh           print the hash
#   palette-hash.sh --check   fail when palette-index.toml is stale (hash/version) or NEED > workspace version
#   palette-hash.sh --write   re-hash into palette-index.toml (after editing the plugin dir)
#   palette-hash.sh --bump    also set plugin version + shim NEED to the workspace version (a plugin release)
set -eu
cd "$(dirname "$0")/.."
DIR=plugins/magic-palette
hash() {
  python3 - "$DIR" <<'PY'
import hashlib, os, sys
root = sys.argv[1]; files = []
for d, _, fs in os.walk(root):
    for f in fs:
        p = os.path.join(d, f); files.append((os.path.relpath(p, root).replace(os.sep, "/"), p))
h = hashlib.sha256()
for rel, p in sorted(files):
    b = open(p, "rb").read(); x = b"x" if os.stat(p).st_mode & 0o100 else b"-"
    h.update(rel.encode() + b"\0" + x + b"\0" + str(len(b)).encode() + b"\0" + b)
print(h.hexdigest())
PY
}
# The plugin version is its own: release-plz bumps Cargo.toml only, so --check must not depend
# on it (the release PR would fail CI). The shim's NEED is the minimum neil that has
# `palette serve`; it must not exceed the workspace version.
ver=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
pv=$(sed -n 's/^version = "\(.*\)"/\1/p' "$DIR/plugin.toml" | head -1)
need=$(sed -n 's/^NEED=//p' "$DIR/neil-palette.sh" | head -1)
case "${1:-}" in
--write)
  sed -i "s/^version = \".*\"/version = \"$pv\"/; s/^sha256 = \".*\"/sha256 = \"$(hash)\"/" palette-index.toml
  ;;
--bump)
  # New plugin release: version = NEED = workspace version, then re-hash.
  sed -i "s/^version = \".*\"/version = \"$ver\"/" "$DIR/plugin.toml"
  sed -i "s/^NEED=.*/NEED=$ver/" "$DIR/neil-palette.sh"
  sed -i "s/^version = \".*\"/version = \"$ver\"/; s/^sha256 = \".*\"/sha256 = \"$(hash)\"/" palette-index.toml
  ;;
--check)
  grep -q "^version = \"$pv\"" palette-index.toml || { echo "index version != plugin.toml $pv (run --write)"; exit 1; }
  [ "$(printf '%s\n%s\n' "$need" "$ver" | sort -V | head -1)" = "$need" ] || { echo "shim NEED $need > workspace $ver"; exit 1; }
  grep -q "^sha256 = \"$(hash)\"" palette-index.toml || { echo "palette-index.toml sha256 is stale (run --write)"; exit 1; }
  ;;
*) hash ;;
esac
