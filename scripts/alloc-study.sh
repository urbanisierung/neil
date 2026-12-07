#!/usr/bin/env bash
# Allocator study (docs/design/alloc-study.md): system vs mimalloc vs jemalloc vs system+M_ARENA_MAX=2.
#
#   scripts/alloc-study.sh              # build the 3 binaries (features alloc-mimalloc / alloc-jemalloc), measure
#   scripts/alloc-study.sh --no-build   # reuse binaries in $BINDIR (neil-sys, neil-mimalloc, neil-jemalloc)
#   scripts/alloc-study.sh --bench      # also run the criterion quick profile per allocator via LD_PRELOAD
#                                       # (needs MIMALLOC_SO and/or JEMALLOC_SO = path to the shared lib)
#   GUI=1 scripts/alloc-study.sh        # build with the gui feature too (measure on real hardware!)
#
# Env: RUNS (start-time runs, 20) IDLE_SECS (6) REPS (3, idle/peak repetitions; median taken)
# Output: Markdown table on stdout. Paste it in docs/design/alloc-study.md with the machine labelled.
set -euo pipefail
cd "$(dirname "$0")/.."
build=1 bench=0 patched=0 home=""
cleanup() { [ "$patched" = 1 ] && git apply -R scripts/alloc-study.patch; [ -n "$home" ] && rm -rf "$home"; return 0; }
trap cleanup EXIT
for a in "$@"; do case "$a" in
  --no-build) build=0 ;; --bench) bench=1 ;;
  -h|--help) sed -n 2,12p "$0"; exit 0 ;; *) echo "unknown option: $a" >&2; exit 2 ;; esac; done

BINDIR=${BINDIR:-target/alloc-study}; RUNS=${RUNS:-20}; IDLE_SECS=${IDLE_SECS:-6}; REPS=${REPS:-3}
FEAT=${FEAT:-}; [ "${GUI:-0}" = 1 ] && FEAT="gui,web,keychain,plugins,os-notify"
mkdir -p "$BINDIR"
if [ "$build" = 1 ]; then
  # The allocator features are not in the tree (study rejected them): apply the patch, revert on exit.
  if ! grep -q alloc-mimalloc apps/neil-desktop/Cargo.toml; then
    git apply scripts/alloc-study.patch && patched=1
  fi
  for v in sys mimalloc jemalloc; do
    f=""; [ "$v" != sys ] && f="alloc-$v"
    all=$(printf '%s' "$f${FEAT:+,$FEAT}" | sed 's/^,//')
    args=(--release -p neil-desktop); [ -n "$FEAT" ] && args+=(--no-default-features)
    [ -n "$all" ] && args+=(--features "$all")
    cargo build "${args[@]}" >/dev/null
    cp target/release/neil "$BINDIR/neil-$v"
  done
fi

median() { sort -n | awk '{a[NR]=$1} END {printf "%.1f", a[int((NR+1)/2)]}'; }
start_ms() { local t=() i s e; for ((i=0;i<RUNS;i++)); do s=$(date +%s%N); "$@" >/dev/null 2>&1 || true; e=$(date +%s%N); t+=($(((e-s)/1000))); done
  printf '%s\n' "${t[@]}" | median | awk '{printf "%.1f", $1/1000}'; }
# peak RSS (kB) of a one-shot command, from wait4 via python (no /usr/bin/time needed)
cmd_peak() { python3 -c 'import resource,subprocess,sys;subprocess.run(sys.argv[1:],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL);print(resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss)' "$@"; }
# prints "VmRSS VmHWM" in kB of the empty headless host after $IDLE_SECS (median over REPS)
rss() { local r=() h=() i pid
  for ((i=0;i<REPS;i++)); do "$@" >/dev/null 2>&1 & pid=$!; sleep "$IDLE_SECS"
    r+=($(awk '/VmRSS/{print $2}' /proc/$pid/status)); h+=($(awk '/VmHWM/{print $2}' /proc/$pid/status))
    kill $pid 2>/dev/null || true; wait $pid 2>/dev/null || true; done
  echo "$(printf '%s\n' "${r[@]}" | median) $(printf '%s\n' "${h[@]}" | median)"; }

home=$(mktemp -d)

export HOME=$home XDG_CONFIG_HOME=$home/.config XDG_DATA_HOME=$home/.local/share
echo "host: $(uname -srm), $(nproc) cpus, $(awk '/MemTotal/{printf "%d MB", $2/1024}' /proc/meminfo 2>/dev/null)"
echo; echo "| allocator | size MB | --version ms | sessions list ms | host idle RSS kB | host peak RSS kB | sessions-list peak RSS kB |"; echo "|---|---|---|---|---|---|---|"
for v in sys sys+arena2 mimalloc jemalloc; do
  b="$BINDIR/neil-${v%%+*}"; pre=(env)
  [ "$v" = sys+arena2 ] && pre=(env M_ARENA_MAX=2)
  sz=$(( $(stat -c %s "$b" 2>/dev/null || stat -f %z "$b") / 1048576 ))
  vv=$(start_ms "${pre[@]}" "$b" --version); sl=$(start_ms "${pre[@]}" "$b" sessions list)
  read -r r h < <(rss "${pre[@]}" "$b" --foreground)
  pk=$(cmd_peak "${pre[@]}" "$b" sessions list)
  echo "| $v | $sz | $vv | $sl | $r | $h | $pk |"
done

if [ "$bench" = 1 ]; then
  echo; echo "Criterion (quick profile) per allocator via LD_PRELOAD; compare with critcmp."
  run() { LD_PRELOAD="$2" cargo bench --workspace --bench vt --bench board --bench rules --bench storage --bench ui \
    -- --warm-up-time 1 --measurement-time 2 --sample-size 20 --save-baseline "$1" >/dev/null; }
  cargo bench --workspace --bench vt --bench board --bench rules --bench storage --bench ui \
    -- --warm-up-time 1 --measurement-time 2 --sample-size 20 --save-baseline sys >/dev/null
  [ -n "${MIMALLOC_SO:-}" ] && run mimalloc "$MIMALLOC_SO"
  [ -n "${JEMALLOC_SO:-}" ] && run jemalloc "$JEMALLOC_SO"
  command -v critcmp >/dev/null && critcmp sys ${MIMALLOC_SO:+mimalloc} ${JEMALLOC_SO:+jemalloc} || echo "install critcmp"
fi
