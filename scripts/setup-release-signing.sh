#!/usr/bin/env bash
# One-time release signing setup (security audit SA-08). Run it on your own machine,
# from the repository root, with `gh` logged in as the repository owner.
#
#   scripts/setup-release-signing.sh
#
# It does steps 1-4 of docs/RELEASING.md:
#   1. makes a minisign key pair with a random password, both saved locally (mode 600)
#   2. creates the GitHub environment `release` (you as required reviewer, branch main)
#   3. stores MINISIGN_SECRET_KEY and MINISIGN_PASSWORD as environment secrets
#   4. writes the public key into crates/neil-update/release-key.pub
# Nothing secret is printed, logged or committed. Step 5 (immutable releases) and the
# commit stay with you; the script prints them at the end.
#
# Env: NEIL_RELEASE_KEY_DIR (default ~/.minisign), NEIL_REPO (default urbanisierung/neil).
set -euo pipefail

dir="${NEIL_RELEASE_KEY_DIR:-$HOME/.minisign}"
repo="${NEIL_REPO:-urbanisierung/neil}"
key="$dir/neil-release.key"
pwf="$dir/neil-release.password"
pub="$dir/neil-release.pub"
target="crates/neil-update/release-key.pub"

die() { echo "error: $*" >&2; exit 1; }
for c in minisign gh; do command -v "$c" >/dev/null || die "$c is not installed"; done
[ -f "$target" ] || die "run this from the neil repository root"
gh auth status >/dev/null 2>&1 || die "gh is not logged in (gh auth login)"

umask 077
mkdir -p "$dir"
chmod 700 "$dir"

# 1. Key pair. An existing key is reused, never overwritten.
if [ -f "$key" ]; then
  [ -f "$pwf" ] && [ -f "$pub" ] || die "$key exists but $pwf or $pub is missing; move it away first"
  echo "1/4 reusing the existing key in $dir"
else
  pw="$(head -c 48 /dev/urandom | base64 | tr -d '\n=+/' | head -c 40)"
  [ "${#pw}" -ge 32 ] || die "could not make a password"
  printf '%s' "$pw" > "$pwf"
  printf '%s\n%s\n' "$pw" "$pw" | minisign -G -p "$pub" -s "$key" >/dev/null 2>&1 \
    || { rm -f "$pwf" "$key" "$pub"; die "minisign -G failed"; }
  unset pw
  echo "1/4 key pair made in $dir"
fi
# Prove key + password + public key belong together before anything leaves the machine.
probe="$(mktemp)"; trap 'rm -f "$probe" "$probe.minisig"' EXIT
echo neil > "$probe"
minisign -S -s "$key" -m "$probe" < "$pwf" >/dev/null 2>&1 || die "the password does not open $key"
minisign -Vq -p "$pub" -m "$probe" >/dev/null || die "$pub does not match $key"

# 2. Environment `release`: you as required reviewer, deployments only from branch main.
me="$(gh api user --jq .id)"
printf '{"reviewers":[{"type":"User","id":%s}],"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}' "$me" \
  | gh api -X PUT "repos/$repo/environments/release" --input - >/dev/null
if ! gh api "repos/$repo/environments/release/deployment-branch-policies" --jq '.branch_policies[].name' | grep -qx main; then
  gh api -X POST "repos/$repo/environments/release/deployment-branch-policies" -f name=main -f type=branch >/dev/null
fi
echo "2/4 environment 'release' ready (reviewer: you, branch: main)"

# 3. Secrets, read from the files (nothing on the command line or screen).
gh secret set MINISIGN_SECRET_KEY --env release --repo "$repo" < "$key" >/dev/null
gh secret set MINISIGN_PASSWORD --env release --repo "$repo" < "$pwf" >/dev/null
echo "3/4 secrets MINISIGN_SECRET_KEY and MINISIGN_PASSWORD stored in 'release'"

# 4. Public key into the repository (the one source of truth).
line="$(grep -v '^untrusted comment:' "$pub" | head -n1)"
[ -n "$line" ] || die "no key line in $pub"
tmp="$(mktemp)"
awk -v k="$line" '/^PLACEHOLDER-/ { print k; done=1; next } { print } END { if (!done) exit 3 }' "$target" > "$tmp" \
  && mv "$tmp" "$target" || { rm -f "$tmp"; grep -qxF "$line" "$target" || die "no placeholder in $target and the key differs"; }
sed -i.bak '/^# TODO(owner)/,/^# to install and the installers refuse/d' "$target" && rm -f "$target.bak"
echo "4/4 public key written to $target"
if command -v cargo >/dev/null; then
  if cargo test -q -p neil-update >/dev/null 2>&1; then echo "    cargo test -p neil-update: ok"; else echo "    WARNING: cargo test -p neil-update failed; check before you commit"; fi
fi

cat <<EOF

Done. Store these in your password manager (the files are mode 600):
  secret key: $key
  password:   $pwf      (show it: cat "$pwf"; echo)
  public key: $pub

Left for you:
  - commit and push: git add $target && git commit -m "chore(release): set release signing key" && git push
  - Settings > General > Releases > "Enable release immutability"
EOF
