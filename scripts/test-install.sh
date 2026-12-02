#!/bin/sh
# Exercise scripts/install.sh against a fake release served from file:// URLs.
#   sh scripts/test-install.sh
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
w="$(mktemp -d)"
trap 'rm -rf "$w"' EXIT

target=x86_64-unknown-linux-gnu
ver=9.8.7
name="neil-$ver-$target"
mkdir -p "$w/rel/v$ver" "$w/pkg/$name"
printf '#!/bin/sh\necho fake-neil\n' > "$w/pkg/$name/neil"
tar -czf "$w/rel/v$ver/$name.tar.gz" -C "$w/pkg" "$name"
(cd "$w/rel/v$ver" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
printf '{\n  "url": "x",\n  "tag_name": "v%s",\n  "name": "neil"\n}\n' "$ver" > "$w/latest.json"

run() {
  NEIL_INSTALL_ALLOW_FILE_URLS=1 \
    NEIL_API_URL="file://$w/latest.json" NEIL_DOWNLOAD_URL="file://$w/rel" \
    NEIL_TARGET="$target" NEIL_INSTALL_DIR="$w/bin" sh "$here/install.sh" 2>"$w/log"
}

# 0. file: URLs are refused unless the test switch is set; http: always.
if NEIL_API_URL="file://$w/latest.json" NEIL_DOWNLOAD_URL="file://$w/rel" \
  NEIL_TARGET="$target" NEIL_INSTALL_DIR="$w/bin" sh "$here/install.sh" 2>"$w/log"; then
  echo "FAIL: file: URL accepted without NEIL_INSTALL_ALLOW_FILE_URLS"; exit 1
fi
grep -q "refusing file: URL" "$w/log" || { echo "FAIL: file: refusal message"; cat "$w/log"; exit 1; }
[ ! -e "$w/bin/neil" ] || { echo "FAIL: installed from a refused URL"; exit 1; }
if NEIL_INSTALL_ALLOW_FILE_URLS=1 NEIL_API_URL="http://127.0.0.1:9/latest.json" \
  NEIL_TARGET="$target" NEIL_INSTALL_DIR="$w/bin" sh "$here/install.sh" 2>"$w/log"; then
  echo "FAIL: http: URL accepted"; exit 1
fi
grep -q "refusing non-https URL" "$w/log" || { echo "FAIL: http: refusal message"; cat "$w/log"; exit 1; }

# 1. happy path: latest lookup, verify, install, PATH hint.
run || { cat "$w/log"; exit 1; }
[ "$("$w/bin/neil")" = fake-neil ] || { echo "FAIL: installed binary"; exit 1; }
grep -q "not on your PATH" "$w/log" || { echo "FAIL: PATH hint"; exit 1; }

# 2. pinned version without the leading v.
rm -f "$w/bin/neil"
NEIL_VERSION="$ver" run || { cat "$w/log"; exit 1; }
[ -x "$w/bin/neil" ] || { echo "FAIL: pinned install"; exit 1; }

# 3. checksum mismatch fails closed and leaves the old binary alone.
printf 'old\n' > "$w/bin/neil"
echo "0000000000000000000000000000000000000000000000000000000000000000  $name.tar.gz" \
  > "$w/rel/v$ver/$name.tar.gz.sha256"
if run; then echo "FAIL: mismatch accepted"; exit 1; fi
grep -q "checksum mismatch" "$w/log" || { echo "FAIL: mismatch message"; cat "$w/log"; exit 1; }
[ "$(cat "$w/bin/neil")" = old ] || { echo "FAIL: binary replaced on mismatch"; exit 1; }

# 4. hostile tag is rejected.
printf '{"tag_name": "v1.0.0/../../x"}' > "$w/latest.json"
if run; then echo "FAIL: bad tag accepted"; exit 1; fi

echo "install.sh: all tests passed"
