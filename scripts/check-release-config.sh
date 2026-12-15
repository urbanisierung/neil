#!/bin/sh
# Every crate under crates/ must be in release-plz.toml `changelog_include`, or its
# commits are left out of CHANGELOG.md. Run by ci.yml.
set -eu
cd "$(dirname "$0")/.."
missing=0
for dir in crates/*/; do
  name="$(sed -n 's/^name = "\(.*\)"$/\1/p' "$dir/Cargo.toml" | head -n 1)"
  grep -q "^  \"$name\",\$" release-plz.toml || { echo "release-plz.toml: changelog_include lacks $name"; missing=1; }
done
exit "$missing"
