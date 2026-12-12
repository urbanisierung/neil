#!/usr/bin/env python3
"""PTY probe for the Neil TUI (docs/design/tui/03-plan.md task 0.12, evaluation E7).

Spawns `neil demo` in a pseudo-terminal of a given size and measures: first frame,
key-to-bytes latency (inside neil, from its NEIL_TUI_STATS file) and the PTY round trip,
bytes per frame, idle CPU / context switches, RSS, and a clean quit
(exit 0, terminal restored). Linux only (/proc). Python 3 standard library only.

    python3 scripts/tui_probe.py target/release/neil [--cols 200 --rows 60] [--json]

Environment passed through (the probe sets HOME and XDG_* to a throwaway directory):
NEIL_DEMO_FLEET, NEIL_TUI_INJECT_VIEW_SLEEP_MS, ... Exits non-zero listing every failed budget.
"""
import argparse, fcntl, json, math, os, re, select, shutil, signal, struct, subprocess
import sys, tempfile, termios, time

MARKER = b"Ctrl+Q quit"
CSI = re.compile(rb"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[()][A-Za-z0-9]")
ALT_OFF = b"\x1b[?1049l"
MOUSE_OFF = (b"\x1b[?1000l", b"\x1b[?1002l", b"\x1b[?1003l", b"\x1b[?1006l")
PASTE_OFF = b"\x1b[?2004l"


def pct(sorted_vals, p):
    """Nearest-rank percentile."""
    if not sorted_vals:
        return float("nan")
    k = max(1, math.ceil(p / 100.0 * len(sorted_vals)))
    return sorted_vals[k - 1]


class Pty:
    def __init__(self, argv, env, cols, rows):
        self.master, slave = os.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))

        def child():
            os.setsid()
            fcntl.ioctl(0, termios.TIOCSCTTY, 0)

        self.proc = subprocess.Popen(argv, stdin=slave, stdout=slave, stderr=slave,
                                     env=env, preexec_fn=child, close_fds=True)
        os.close(slave)
        os.set_blocking(self.master, False)
        self.log = bytearray()      # everything the child printed
        self.t_spawn = time.perf_counter()

    def _answer_queries(self, chunk):
        # Terminals answer these; TUI libraries may wait for the reply before drawing.
        try:
            for _ in range(chunk.count(b"\x1b[6n")):
                os.write(self.master, b"\x1b[1;1R")
            for _ in range(len(re.findall(rb"\x1b\[c", chunk))):
                os.write(self.master, b"\x1b[?6c")
        except OSError:
            pass

    def read_some(self, timeout):
        """Read what is available within timeout seconds. Returns (bytes, time of first byte)."""
        r, _, _ = select.select([self.master], [], [], timeout)
        if not r:
            return b"", None
        t = time.perf_counter()
        try:
            data = os.read(self.master, 65536)
        except (BlockingIOError, InterruptedError):
            return b"", None
        except OSError:        # EIO: child closed the pty
            return b"", None
        self.log += data
        self._answer_queries(data)
        return data, t

    def drain(self, quiet, limit):
        """Read until the output has been quiet for `quiet` s (or `limit` s passed).
        Returns (bytes read, time of first byte or None)."""
        end = time.perf_counter() + limit
        got, first = 0, None
        while True:
            now = time.perf_counter()
            if now >= end:
                break
            data, t = self.read_some(min(quiet, end - now))
            if not data:
                break
            if first is None:
                first = t
            got += len(data)
        return got, first

    def send(self, b):
        os.write(self.master, b)


def read_ticks(pid):
    with open(f"/proc/{pid}/stat") as f:
        s = f.read()
    rest = s[s.rindex(")") + 2:].split()
    return int(rest[11]) + int(rest[12])          # utime + stime, all threads


def read_ctx(pid):
    total = 0
    for t in os.listdir(f"/proc/{pid}/task"):
        try:
            with open(f"/proc/{pid}/task/{t}/status") as f:
                for line in f:
                    if line.startswith(("voluntary_ctxt_switches", "nonvoluntary_ctxt_switches")):
                        total += int(line.split()[1])
        except (FileNotFoundError, ProcessLookupError):
            pass
    return total


def read_rss_kb(pid):
    with open(f"/proc/{pid}/status") as f:
        for line in f:
            if line.startswith("VmRSS:"):
                return int(line.split()[1])
    return 0


def run(args):
    fails = []
    res = {"cols": args.cols, "rows": args.rows}
    tmp = tempfile.mkdtemp(prefix="neil-tui-probe-")
    env = dict(os.environ)
    env.update({"TERM": "xterm-256color", "HOME": tmp,
                "XDG_CONFIG_HOME": f"{tmp}/config", "XDG_DATA_HOME": f"{tmp}/data",
                "XDG_STATE_HOME": f"{tmp}/state", "XDG_CACHE_HOME": f"{tmp}/cache",
                "COLUMNS": str(args.cols), "LINES": str(args.rows),
                # The binary writes its own key -> flushed-bytes times here at exit.
                "NEIL_TUI_STATS": f"{tmp}/stats.json"})
    for k in ("NO_COLOR",):
        env.pop(k, None)
    argv = [args.binary] + args.args
    p = Pty(argv, env, args.cols, args.rows)
    try:
        # first frame: spawn -> marker
        deadline = p.t_spawn + args.first_frame_timeout
        first_ms = None
        while time.perf_counter() < deadline:
            p.read_some(0.01)
            if MARKER in p.log or MARKER in CSI.sub(b"", bytes(p.log)):
                first_ms = (time.perf_counter() - p.t_spawn) * 1000
                break
            if p.proc.poll() is not None:
                break
        if first_ms is None:
            fails.append(f"first frame: marker {MARKER.decode()!r} not seen "
                         f"(exit={p.proc.poll()}, {len(p.log)} bytes)")
            res["first_frame_ms"] = None
            return res, fails, p
        res["first_frame_ms"] = first_ms
        p.drain(0.3, 5.0)                                   # settle

        # terminal pane (plan 2.6), first (the key phase moves the stage's item): the session's
        # terminal (Alt+Enter), a shell tab in it, then
        # typing echo and an output flood. The binary records frame and output-to-frame times.
        if args.flood_lines > 0:
            p.send(b"\x1b\r"); p.drain(0.3, 3.0)            # Alt+Enter: the session's terminal
            p.send(b"\x07s"); p.drain(0.8, 8.0)              # Ctrl+g s: a shell tab, typed into
            echo = []
            for i in range(args.echo_keys):
                t0 = time.perf_counter()
                p.send(b"a")
                _, first = p.drain(0.03, 2.0)
                if first is not None:
                    echo.append((first - t0) * 1000)
            p.send(b"\x15"); p.drain(0.1, 2.0)               # Ctrl+U: clear the line
            if echo:
                es = sorted(echo)
                res.update(echo_p50_ms=pct(es, 50), echo_p99_ms=pct(es, 99))
            else:
                fails.append("echo: no output for keys typed into the shell tab")
            p.send(f"seq 1 {args.flood_lines}\r".encode())
            p.drain(1.0, 60.0)
            p.send(b"\x07\x1b"); p.drain(0.5, 5.0)          # Ctrl+g Esc: leave the terminal

        # keys: alternate j/k, one at a time, wait for quiet
        for i in range(args.warmup):
            p.send(b"j" if i % 2 == 0 else b"k")
            p.drain(0.02, 2.0)
        lat, nbytes, silent = [], [], 0
        for i in range(args.keys):
            key = b"j" if i % 2 == 0 else b"k"
            t0 = time.perf_counter()
            p.send(key)
            got, first = p.drain(0.02, 2.0)
            if first is None:
                silent += 1
                lat.append(2000.0)
            else:
                lat.append((first - t0) * 1000)
            nbytes.append(got)
        ls = sorted(lat)
        res.update(pty_p50_ms=pct(ls, 50), pty_p99_ms=pct(ls, 99), pty_max_ms=ls[-1],
                   bytes_per_frame=sum(nbytes) / len(nbytes), silent_keys=silent, keys=args.keys)
        if silent:
            fails.append(f"{silent}/{args.keys} keys produced no output (j/k must change the screen)")

        # idle
        p.drain(0.3, 5.0)
        pid = p.proc.pid
        t0, c0, x0 = time.perf_counter(), read_ticks(pid), read_ctx(pid)
        idle_bytes = 0
        while time.perf_counter() - t0 < args.idle_secs:
            data, _ = p.read_some(0.05)
            idle_bytes += len(data)
        t1, c1, x1 = time.perf_counter(), read_ticks(pid), read_ctx(pid)
        wall = t1 - t0
        hz = os.sysconf("SC_CLK_TCK")
        res.update(idle_cpu_pct=(c1 - c0) / hz / wall * 100, idle_ctx_per_s=(x1 - x0) / wall,
                   idle_bytes=idle_bytes, rss_mb=read_rss_kb(pid) / 1024.0)

        # quit
        mark = len(p.log)
        p.send(b"\x11")
        end = time.perf_counter() + 5.0
        while time.perf_counter() < end and p.proc.poll() is None:
            p.read_some(0.02)
        if p.proc.poll() is None:
            fails.append("quit: Ctrl+Q did not exit within 5 s")
        else:
            while p.read_some(0.05)[0]:
                pass
            if p.proc.returncode != 0:
                fails.append(f"quit: exit code {p.proc.returncode}, want 0")
            tail = bytes(p.log[mark:])
            if ALT_OFF not in tail:
                fails.append("restore: no leave-alt-screen \\e[?1049l after Ctrl+Q")
            if not any(m in tail for m in MOUSE_OFF):
                fails.append("restore: no mouse-off (\\e[?1000l/1002l/1003l/1006l) after Ctrl+Q")
            if PASTE_OFF not in tail:
                fails.append("restore: no bracketed-paste-off \\e[?2004l after Ctrl+Q")
        res["exit_code"] = p.proc.poll()
        # In-process key -> flushed bytes (the binary's own clock; no PTY or probe in it).
        try:
            with open(f"{tmp}/stats.json") as f:
                st = json.load(f)
            ks = sorted(us / 1000.0 for us in st["key_to_bytes_us"])
            res.update(key_p50_ms=pct(ks, 50), key_p99_ms=pct(ks, 99), frames=len(ks),
                       wakeups=st.get("wakeups"))
            tf = sorted(us / 1000.0 for us in st.get("term_frame_us", []))
            of = sorted(us / 1000.0 for us in st.get("out_to_frame_us", []))
            if args.flood_lines > 0:
                if tf:
                    res.update(term_frames=len(tf), flood_frame_p99_ms=pct(tf, 99),
                               out_to_frame_p50_ms=pct(of, 50), out_to_frame_p99_ms=pct(of, 99))
                else:
                    fails.append("flood: no terminal frames recorded")
        except (OSError, ValueError, KeyError, IndexError):
            fails.append("key-to-bytes: no stats from the binary (NEIL_TUI_STATS)")
            res.update(key_p50_ms=None, key_p99_ms=None)

        # budgets
        def chk(name, val, budget, unit):
            if budget is not None and budget > 0 and val > budget:
                fails.append(f"budget {name}: {val:.3f} {unit} > {budget} {unit}")
        chk("first-frame", res["first_frame_ms"], args.budget_first_frame_ms, "ms")
        if res.get("key_p99_ms") is not None:
            # The tail jitters with the machine (a shared container showed 1.2-2.2 ms for a 0.75 ms
            # median), so the budget grows with this run's own median: at least 4x p50. A hard cap
            # of 3x the budget keeps a real regression visible whatever the median: a 5 ms view
            # stall (perf.yml self-test) must stay above it, so the cap is below 5 ms at 1.5 ms.
            kb = args.budget_key_p99_ms
            if kb and kb > 0:
                kb = min(max(kb, 4.0 * res["key_p50_ms"]), 3.0 * kb)
            chk("key-p99", res["key_p99_ms"], kb, "ms")
        pb = args.budget_pty_p99_ms
        if pb and pb > 0:
            pb = min(max(pb, 4.0 * res["pty_p50_ms"]), 3.0 * pb)     # same idea as key-p99
        chk("pty-p99", res["pty_p99_ms"], pb, "ms")
        chk("idle-cpu", res["idle_cpu_pct"], args.budget_idle_cpu, "%")
        chk("ctx", res["idle_ctx_per_s"], args.budget_ctx, "/s")
        chk("rss", res["rss_mb"], args.budget_rss_mb, "MB")
        chk("bytes-per-frame", res["bytes_per_frame"], args.budget_bytes_per_frame, "B")
        if res.get("flood_frame_p99_ms") is not None:
            fb = args.budget_flood_frame_p99_ms
            if fb and fb > 0 and res.get("key_p50_ms"):
                fb = min(max(fb, 4.0 * res["key_p50_ms"]), 3.0 * fb)   # same idea as key-p99
            chk("flood-frame-p99", res["flood_frame_p99_ms"], fb, "ms")
            chk("out-to-frame-p50", res["out_to_frame_p50_ms"], args.budget_out_to_frame_p50_ms, "ms")
        if res.get("echo_p99_ms") is not None:
            # G2: typing echo adds at most one frame (8 ms) over the PTY round trip.
            chk("echo-p50", res["echo_p50_ms"], res["pty_p50_ms"] + 8.0, "ms")
        return res, fails, p
    finally:
        if p.proc.poll() is None:
            p.proc.send_signal(signal.SIGKILL)
            p.proc.wait()
        os.close(p.master)
        shutil.rmtree(tmp, ignore_errors=True)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("binary")
    ap.add_argument("args", nargs="*", default=["demo"], help="arguments for the binary (default: demo)")
    ap.add_argument("--cols", type=int, default=200)
    ap.add_argument("--rows", type=int, default=60)
    ap.add_argument("--keys", type=int, default=500)
    ap.add_argument("--warmup", type=int, default=10)
    ap.add_argument("--idle-secs", type=float, default=3.0)
    ap.add_argument("--first-frame-timeout", type=float, default=15.0)
    ap.add_argument("--json", action="store_true", help="print the result as JSON (after the table)")
    ap.add_argument("--budget-key-p99-ms", type=float, default=1.5,
                    help="key -> flushed frame bytes inside neil (NEIL_TUI_STATS), p99")
    ap.add_argument("--budget-pty-p99-ms", type=float, default=4.0,
                    help="key written -> first byte read through the PTY, p99 (includes the "
                         "probe's own floor, ~1.8 ms p99 with a trivial echo program)")
    ap.add_argument("--budget-first-frame-ms", type=float, default=1500)
    ap.add_argument("--budget-idle-cpu", type=float, default=0.75)
    ap.add_argument("--budget-ctx", type=float, default=14)
    ap.add_argument("--budget-rss-mb", type=float, default=120)
    ap.add_argument("--budget-bytes-per-frame", type=float, default=8192)
    ap.add_argument("--flood-lines", type=int, default=200000,
                    help="lines a shell tab prints in the flood phase (0: skip the terminal phase)")
    ap.add_argument("--echo-keys", type=int, default=100)
    ap.add_argument("--budget-flood-frame-p99-ms", type=float, default=2.0)
    ap.add_argument("--budget-out-to-frame-p50-ms", type=float, default=10.0)
    args = ap.parse_args()
    if not sys.platform.startswith("linux"):
        print("tui_probe: Linux only (/proc)", file=sys.stderr)
        return 2
    res, fails, _ = run(args)
    rows = [("first frame", "first_frame_ms", "ms", args.budget_first_frame_ms),
            ("key p50", "key_p50_ms", "ms", None),
            ("key p99", "key_p99_ms", "ms", args.budget_key_p99_ms),
            ("pty p50", "pty_p50_ms", "ms", None),
            ("pty p99", "pty_p99_ms", "ms", args.budget_pty_p99_ms),
            ("bytes/frame", "bytes_per_frame", "B", args.budget_bytes_per_frame),
            ("idle CPU", "idle_cpu_pct", "%", args.budget_idle_cpu),
            ("idle ctx", "idle_ctx_per_s", "/s", args.budget_ctx),
            ("RSS", "rss_mb", "MB", args.budget_rss_mb)]
    print(f"tui probe {args.cols}x{args.rows}: {' '.join(args.binary.split()[-1:] + args.args)}")
    print(f"{'metric':<12} {'value':>10}  {'budget':>8}")
    for name, key, unit, b in rows:
        v = res.get(key)
        print(f"{name:<12} {('-' if v is None else f'{v:.2f}'):>10}  {('' if not b else f'{b:g}'):>8} {unit}")
    if args.json:
        print(json.dumps(res))
    if fails:
        print("FAILED:")
        for f in fails:
            print("  - " + f)
        return 1
    print("ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
