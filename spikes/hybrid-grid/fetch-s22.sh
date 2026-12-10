#!/usr/bin/env bash
# fetch-s22.sh [REF]  -- copy S22's terminal widget into this harness (P0.3, src/s22.rs).
#   REF: default origin/stage/term-paint (fetched first). Writes src/s22/term_paint.rs and
#   prints the commit it came from. Exit 2 when the file is not on REF yet.
set -eu
cd "$(dirname "$0")"
ref=${1:-origin/stage/term-paint}
f=crates/neil-ui/src/gui/term_paint.rs
git fetch -q origin "${ref#origin/}" 2>/dev/null || true
if ! git cat-file -e "$ref:$f" 2>/dev/null; then
  echo "S22 widget not on $ref ($(git rev-parse --short "$ref" 2>/dev/null || echo missing)): $f" >&2
  exit 2
fi
mkdir -p src/s22
git show "$ref:$f" > src/s22/term_paint.rs
echo "copied $f from $(git rev-parse --short "$ref") ($(wc -c < src/s22/term_paint.rs) bytes)"
echo "next: fill imp::make in src/s22.rs, then: cargo build --release --features s22"
echo "      SCREEN=2800x1100x24 RUNS=3 HYBRID=s22 NO_BUILD=1 ../run.sh hybrid-grid"
