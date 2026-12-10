#!/bin/sh
# Exercise scripts/install.sh against a fake release served from file:// URLs.
#   sh scripts/test-install.sh
# Needs `minisign`. The signing key is a throwaway made in a temp dir for this run only
# (no password) and deleted on exit; it is not the release key.
set -eu
command -v minisign >/dev/null 2>&1 || { echo "test-install: minisign is required"; exit 1; }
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
minisign -G -W -p "$w/test.pub" -s "$w/test.key" >/dev/null
minisign -S -s "$w/test.key" -m "$w/rel/v$ver/$name.tar.gz" -x "$w/rel/v$ver/$name.tar.gz.minisig" >/dev/null
sh "$here/stamp-installers.sh" "$w/stamped" "$w/test.pub"
inst="$w/stamped/install.sh"
printf '{\n  "url": "x",\n  "tag_name": "v%s",\n  "name": "neil"\n}\n' "$ver" > "$w/latest.json"

run() {
  NEIL_INSTALL_ALLOW_FILE_URLS=1 \
    NEIL_API_URL="file://$w/latest.json" NEIL_DOWNLOAD_URL="file://$w/rel" \
    NEIL_TARGET="$target" NEIL_INSTALL_DIR="$w/bin" sh "$inst" "$@" 2>"$w/log"
}

# 0. file: URLs are refused unless the test switch is set; http: always.
if NEIL_API_URL="file://$w/latest.json" NEIL_DOWNLOAD_URL="file://$w/rel" \
  NEIL_TARGET="$target" NEIL_INSTALL_DIR="$w/bin" sh "$inst" 2>"$w/log"; then
  echo "FAIL: file: URL accepted without NEIL_INSTALL_ALLOW_FILE_URLS"; exit 1
fi
grep -q "refusing file: URL" "$w/log" || { echo "FAIL: file: refusal message"; cat "$w/log"; exit 1; }
[ ! -e "$w/bin/neil" ] || { echo "FAIL: installed from a refused URL"; exit 1; }
if NEIL_INSTALL_ALLOW_FILE_URLS=1 NEIL_API_URL="http://127.0.0.1:9/latest.json" \
  NEIL_TARGET="$target" NEIL_INSTALL_DIR="$w/bin" sh "$inst" 2>"$w/log"; then
  echo "FAIL: http: URL accepted"; exit 1
fi
grep -q "refusing non-https URL" "$w/log" || { echo "FAIL: http: refusal message"; cat "$w/log"; exit 1; }

# 1. happy path: latest lookup, verify, install, PATH hint.
run || { cat "$w/log"; exit 1; }
[ "$("$w/bin/neil")" = fake-neil ] || { echo "FAIL: installed binary"; exit 1; }
grep -q "not on your PATH" "$w/log" || { echo "FAIL: PATH hint"; exit 1; }
grep -q "signature ok" "$w/log" || { echo "FAIL: signature not checked"; cat "$w/log"; exit 1; }

# 2. pinned version without the leading v.
rm -f "$w/bin/neil"
NEIL_VERSION="$ver" run || { cat "$w/log"; exit 1; }
[ -x "$w/bin/neil" ] || { echo "FAIL: pinned install"; exit 1; }

# 2b. signature failures fail closed and leave the old binary alone.
sig="$w/rel/v$ver/$name.tar.gz.minisig"
cp "$sig" "$w/good.minisig"
printf 'old\n' > "$w/bin/neil"
# Signature from another key.
minisign -G -W -p "$w/other.pub" -s "$w/other.key" >/dev/null
minisign -S -s "$w/other.key" -m "$w/rel/v$ver/$name.tar.gz" -x "$sig" >/dev/null
if run; then echo "FAIL: foreign signature accepted"; exit 1; fi
grep -q "signature verification failed" "$w/log" || { echo "FAIL: bad-sig message"; cat "$w/log"; exit 1; }
# Valid signature, but for another file name (trusted comment binds the file).
minisign -S -s "$w/test.key" -m "$w/rel/v$ver/$name.tar.gz" -x "$sig" -t "timestamp:0 file:neil-0.0.1-$target.tar.gz" >/dev/null
if run; then echo "FAIL: signature for another file accepted"; exit 1; fi
grep -q "signature is for another file" "$w/log" || { echo "FAIL: other-file message"; cat "$w/log"; exit 1; }
# Missing signature.
rm -f "$sig"
if run; then echo "FAIL: missing signature accepted"; exit 1; fi
[ "$(cat "$w/bin/neil")" = old ] || { echo "FAIL: binary replaced on bad signature"; exit 1; }
cp "$w/good.minisig" "$sig"
# Unstamped installer (repository copy) refuses.
if NEIL_INSTALL_ALLOW_FILE_URLS=1 NEIL_API_URL="file://$w/latest.json" NEIL_DOWNLOAD_URL="file://$w/rel" \
  NEIL_TARGET="$target" NEIL_INSTALL_DIR="$w/bin" sh "$here/install.sh" 2>"$w/log"; then
  echo "FAIL: unstamped installer installed"; exit 1
fi
grep -q "no release signing key" "$w/log" || { echo "FAIL: unstamped message"; cat "$w/log"; exit 1; }
# Without minisign on PATH: refused, unless --insecure-skip-signature (with a loud warning).
mkdir -p "$w/nominisign"
for t in sh curl tar gzip uname mktemp sed awk cut head rm mkdir cp chmod mv sha256sum shasum cat dirname; do
  # System binaries first (a shell function or wrapper on PATH would not survive).
  for p in "/usr/bin/$t" "/bin/$t" "$(command -v "$t" 2>/dev/null || true)"; do
    if [ -x "$p" ]; then ln -sf "$p" "$w/nominisign/$t"; break; fi
  done
done
run_nominisign() {
  env PATH="$w/nominisign" NEIL_INSTALL_ALLOW_FILE_URLS=1 \
    NEIL_API_URL="file://$w/latest.json" NEIL_DOWNLOAD_URL="file://$w/rel" \
    NEIL_TARGET="$target" NEIL_INSTALL_DIR="$w/bin" sh "$inst" "$@" 2>"$w/log"
}
if run_nominisign; then echo "FAIL: installed without minisign"; exit 1; fi
grep -q "'minisign' is required" "$w/log" || { echo "FAIL: no-minisign message"; cat "$w/log"; exit 1; }
run_nominisign --insecure-skip-signature || { cat "$w/log"; exit 1; }
grep -q "WARNING: --insecure-skip-signature" "$w/log" || { echo "FAIL: no loud warning"; exit 1; }
[ "$("$w/bin/neil")" = fake-neil ] || { echo "FAIL: skip-signature install"; exit 1; }
if run --bogus; then echo "FAIL: unknown option accepted"; exit 1; fi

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
