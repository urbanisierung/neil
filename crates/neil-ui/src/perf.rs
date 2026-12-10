//! Performance overlay (roadmap idea 13): frame time, resident memory, loop wakeups per
//! second and the slowest tick. Off by default; toggled by `TogglePerf` or started by
//! `global.perf_overlay`. Off costs one relaxed atomic load per frame and per wakeup: no
//! clock reads, no `/proc` reads, no allocation, no state in the UI.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

static ON: AtomicBool = AtomicBool::new(false);
static FRAMES: AtomicU64 = AtomicU64::new(0);
static FRAME_LAST_US: AtomicU64 = AtomicU64::new(0);
static FRAME_MAX_US: AtomicU64 = AtomicU64::new(0);
/// `NEIL_PERF=1` (the stage probe, PLAN 13.6): frames are timed into a ring and one line a
/// second goes to stderr from a thread of its own (see [`start_probe`]).
static PROBE: AtomicBool = AtomicBool::new(false);
const RING: usize = 1024;
/// Renders of a terminal grid (probe only): with output flowing, its rate per second is the
/// rate the person sees the terminal move.
static TERM_RENDERS: AtomicU64 = AtomicU64::new(0);

/// A terminal grid was rendered (counted while the probe runs).
pub fn term_render() {
    if PROBE.load(Relaxed) {
        TERM_RENDERS.fetch_add(1, Relaxed);
        let f = SNAP_FEED.swap(0, Relaxed);
        if f != 0 {
            let _ = FRAME_FEED.compare_exchange(0, f, Relaxed, Relaxed);
        }
    }
}

/// Latency probe: the oldest output stamp a terminal read took ([`term_snapped`]), then the
/// render that drew it ([`term_render`]), then the paint ([`painted`]).
static SNAP_FEED: AtomicU64 = AtomicU64::new(0);
static FRAME_FEED: AtomicU64 = AtomicU64::new(0);
static PAINTS: AtomicU64 = AtomicU64::new(0);
static LAT_N: AtomicU64 = AtomicU64::new(0);
static LAT_US: [AtomicU32; RING] = [const { AtomicU32::new(0) }; RING];

/// A terminal read is about to start (probe only): it covers the output stamped so far.
pub fn term_snapped() {
    if PROBE.load(Relaxed) {
        let f = neil_core::activity::take_feed();
        if f != 0 {
            let _ = SNAP_FEED.compare_exchange(0, f, Relaxed, Relaxed);
        }
    }
}

/// The renderer painted the window (probe only): output to paint latency of the terminal.
pub fn painted() {
    if PROBE.load(Relaxed) {
        PAINTS.fetch_add(1, Relaxed);
        let f = FRAME_FEED.swap(0, Relaxed);
        if f != 0 {
            let us = neil_core::activity::probe_ns().saturating_sub(f) / 1000;
            let n = LAT_N.fetch_add(1, Relaxed);
            LAT_US[n as usize % RING].store(us.min(u64::from(u32::MAX)) as u32, Relaxed);
            // The same output, on to the present (`presented`); an older one stays.
            if PRESENT_FEED
                .compare_exchange(0, f, Relaxed, Relaxed)
                .is_err()
            {
                PRESENT_FEED.fetch_min(f, Relaxed);
            }
        }
    }
}

/// The latency stamp `painted` closed at the scene encode, kept until the present returned.
static PRESENT_FEED: AtomicU64 = AtomicU64::new(0);

/// A ring of samples (µs) with a running count, read by the probe thread only.
struct Ring {
    n: AtomicU64,
    v: [AtomicU32; RING],
}

impl Ring {
    const fn new() -> Self {
        Self {
            n: AtomicU64::new(0),
            v: [const { AtomicU32::new(0) }; RING],
        }
    }

    // Only the window's paint hook (`gui`) records samples.
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    fn push(&self, us: u64) {
        let n = self.n.fetch_add(1, Relaxed);
        self.v[n as usize % RING].store(us.min(u64::from(u32::MAX)) as u32, Relaxed);
    }

    /// Samples from count `since` to `now` (the last [`RING`] at most): count, p50, p95.
    fn summary(&self, since: u64, now: u64) -> (u64, u32, u32) {
        let mut v: Vec<u32> = (since.max(now.saturating_sub(RING as u64))..now)
            .map(|i| self.v[i as usize % RING].load(Relaxed))
            .collect();
        v.sort_unstable();
        (now - since, pct(&v, 50), pct(&v, 95))
    }
}

/// Window paints, shell redraw start -> present returned (style, layout, paint, GPU
/// submit, present), and terminal output -> present returned; in µs (native plan P0.1,
/// P0.2). The stage probe's `p50_us` times the `App` body only.
static PAINT: Ring = Ring::new();
static LAT_PRESENT: Ring = Ring::new();

/// The shell presented a frame whose redraw started at `start` (vendor/blitz-shell
/// `ON_PAINT`, set by [`start_probe`] only). On the UI thread: a clock read, two ring stores.
#[cfg(feature = "gui")]
fn presented(start: Instant) {
    PAINT.push(start.elapsed().as_micros() as u64);
    let f = PRESENT_FEED.swap(0, Relaxed);
    if f != 0 {
        LAT_PRESENT.push(neil_core::activity::probe_ns().saturating_sub(f) / 1000);
    }
}

/// Probe counters (probe only): 0 loop passes, 1 snapshots applied, 2 pane terminal
/// renders, 3 output wakes, 4 terminal surface paints with a new scene, 5 with the kept
/// one. Printed as `c=a/b/c/d/e/f` per second.
static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
/// Output to applied snapshot (probe only): sum and count of the second, in µs.
static SET_US: AtomicU64 = AtomicU64::new(0);
static SET_N: AtomicU64 = AtomicU64::new(0);

/// Count event `i` (see [`COUNTS`]).
pub fn count(i: usize) {
    if PROBE.load(Relaxed)
        && let Some(c) = COUNTS.get(i)
    {
        c.fetch_add(1, Relaxed);
    }
}

/// A snapshot was applied to the window's state (probe only).
pub fn term_applied() {
    if PROBE.load(Relaxed) {
        let f = SNAP_FEED.load(Relaxed);
        if f != 0 {
            SET_US.fetch_add(
                neil_core::activity::probe_ns().saturating_sub(f) / 1000,
                Relaxed,
            );
            SET_N.fetch_add(1, Relaxed);
        }
    }
}

/// Whether the probe runs (the window mounts its paint probe then).
pub fn probing() -> bool {
    PROBE.load(Relaxed)
}
static RING_US: [AtomicU32; RING] = [const { AtomicU32::new(0) }; RING];

pub fn enabled() -> bool {
    ON.load(Relaxed)
}

pub fn set_enabled(on: bool) {
    ON.store(on, Relaxed);
}

/// Start of a render: `None` (and no clock read) while the overlay is off.
pub fn frame_start() -> Option<Instant> {
    (enabled() || PROBE.load(Relaxed)).then(Instant::now)
}

/// End of a render started with [`frame_start`].
pub fn frame_end(start: Option<Instant>) {
    if let Some(t) = start {
        let us = t.elapsed().as_micros() as u64;
        let n = FRAMES.fetch_add(1, Relaxed);
        RING_US[n as usize % RING].store(us.min(u64::from(u32::MAX)) as u32, Relaxed);
        FRAME_LAST_US.store(us, Relaxed);
        FRAME_MAX_US.fetch_max(us, Relaxed);
    }
}

/// Percentile `p` (0..=100) of a sorted slice, nearest rank.
fn pct(sorted: &[u32], p: usize) -> u32 {
    sorted
        .get((sorted.len() * p).div_ceil(100).saturating_sub(1))
        .copied()
        .unwrap_or(0)
}

/// Frames timed since `since` (a [`FRAMES`] count; the last [`RING`] at most): count, median,
/// p95 and slowest, in microseconds.
fn frame_summary(since: u64, now: u64) -> (u64, u32, u32, u32) {
    let n = now - since;
    let mut v: Vec<u32> = (since.max(now.saturating_sub(RING as u64))..now)
        .map(|i| RING_US[i as usize % RING].load(Relaxed))
        .collect();
    v.sort_unstable();
    (n, pct(&v, 50), pct(&v, 95), v.last().copied().unwrap_or(0))
}

/// Starts the probe: from now frames are timed, and a thread prints once a second
/// `neil-perf probe resizes=<total PTY resizes> frames=<n> p50_us=<> p95_us=<> max_us=<> term=<n>
/// paints=<n> lat_p50_us=<> lat_p95_us=<> c=<a/b/c/d/e/f> set_us=<> win_paints=<n>
/// paint_p50_us=<> paint_p95_us=<> lat_present_p50_us=<> lat_present_p95_us=<>`
/// for that second: `lat_*` is output -> the terminal's scene encode, `lat_present_*` output
/// -> present returned, `paint_*` a whole window redraw (shell start -> present returned). Nothing runs on the UI thread besides the ring store.
pub fn start_probe() {
    if PROBE.swap(true, Relaxed) {
        return;
    }
    neil_core::activity::probe_feeds();
    #[cfg(feature = "gui")]
    let _ = blitz_shell::ON_PAINT.set(presented);
    let _ = std::thread::Builder::new()
        .name("neil-probe".into())
        .spawn(|| {
            let mut last = FRAMES.load(Relaxed);
            let mut last_term = TERM_RENDERS.load(Relaxed);
            let (mut last_paint, mut last_lat) = (0, 0);
            let (mut last_win, mut last_pres) = (0, 0);
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let now = FRAMES.load(Relaxed);
                let (n, p50, p95, max) = frame_summary(last, now);
                last = now;
                let t = TERM_RENDERS.load(Relaxed);
                let (p, ln) = (PAINTS.load(Relaxed), LAT_N.load(Relaxed));
                let mut lat: Vec<u32> = (last_lat.max(ln.saturating_sub(RING as u64))..ln)
                    .map(|i| LAT_US[i as usize % RING].load(Relaxed))
                    .collect();
                lat.sort_unstable();
                let c: Vec<String> = COUNTS.iter().map(|c| c.swap(0, Relaxed).to_string()).collect();
                let (su, sn) = (SET_US.swap(0, Relaxed), SET_N.swap(0, Relaxed));
                let (w, pr) = (PAINT.n.load(Relaxed), LAT_PRESENT.n.load(Relaxed));
                let (wn, w50, w95) = PAINT.summary(last_win, w);
                let (_, l50, l95) = LAT_PRESENT.summary(last_pres, pr);
                (last_win, last_pres) = (w, pr);
                // Appended key=value pairs (scripts/stage-probe.sh reads fields by name).
                eprintln!(
                    "neil-perf probe resizes={} frames={n} p50_us={p50} p95_us={p95} max_us={max} term={} paints={} lat_p50_us={} lat_p95_us={} c={} set_us={} \
                     win_paints={wn} paint_p50_us={w50} paint_p95_us={w95} lat_present_p50_us={l50} lat_present_p95_us={l95}",
                    neil_core::activity::pty_resizes(),
                    t - last_term,
                    p - last_paint,
                    pct(&lat, 50),
                    pct(&lat, 95),
                    c.join("/"),
                    su / sn.max(1),
                );
                (last_term, last_paint, last_lat) = (t, p, ln);
            }
        });
}

/// One sample of the numbers, taken about once per second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PerfStats {
    /// Duration of the last render, and the slowest one in the window (ms).
    pub frame_ms: f32,
    pub frame_max_ms: f32,
    pub frames_per_s: f32,
    pub rss_mb: Option<f32>,
    pub wakes_per_s: f32,
    /// The slowest pass of the UI loop in the window (ms).
    pub tick_max_ms: f32,
}

/// The loop's side: counts wakeups and tick times, and cuts a sample per window.
#[derive(Debug)]
pub struct Window {
    since: Instant,
    wakes: u32,
    tick_max: Duration,
    frames_seen: u64,
}

impl Window {
    pub fn new(now: Instant) -> Self {
        Self {
            since: now,
            wakes: 0,
            tick_max: Duration::ZERO,
            frames_seen: FRAMES.load(Relaxed),
        }
    }

    /// One pass of the loop took `work`. Does nothing while the overlay is off.
    pub fn tick(&mut self, work: Duration) {
        if enabled() {
            self.wakes += 1;
            self.tick_max = self.tick_max.max(work);
        }
    }

    /// A sample once at least `period` has passed since the last one; resets the window.
    pub fn sample(
        &mut self,
        now: Instant,
        period: Duration,
        rss_mb: Option<f32>,
    ) -> Option<PerfStats> {
        let dt = now.duration_since(self.since);
        if dt < period {
            return None;
        }
        let secs = dt.as_secs_f32();
        let frames = FRAMES.load(Relaxed);
        let s = PerfStats {
            frame_ms: FRAME_LAST_US.load(Relaxed) as f32 / 1000.0,
            frame_max_ms: FRAME_MAX_US.swap(0, Relaxed) as f32 / 1000.0,
            frames_per_s: (frames - self.frames_seen) as f32 / secs,
            rss_mb,
            wakes_per_s: self.wakes as f32 / secs,
            tick_max_ms: self.tick_max.as_secs_f32() * 1000.0,
        };
        *self = Self {
            since: now,
            wakes: 0,
            tick_max: Duration::ZERO,
            frames_seen: frames,
        };
        Some(s)
    }
}

/// Resident set size of this process in MB (`/proc/self/status`); `None` off Linux.
pub fn rss_mb() -> Option<f32> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let kb: f32 = s
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    Some(kb / 1024.0)
}

/// The overlay's one line.
pub fn line(s: &PerfStats) -> String {
    let rss = s.rss_mb.map_or("n/a".to_string(), |m| format!("{m:.0} MB"));
    format!(
        "frame {:.1} ms (max {:.1}) · {:.0} fps · RSS {rss} · {:.0} wakeups/s · slowest tick {:.1} ms",
        s.frame_ms, s.frame_max_ms, s.frames_per_s, s.wakes_per_s, s.tick_max_ms
    )
}

/// When the process started (Linux: from /proc, so the time before `main` and before a
/// re-exec counts); elsewhere, now.
pub fn process_start() -> Instant {
    let up = std::fs::read_to_string("/proc/self/stat")
        .ok()
        .and_then(|t| {
            // field 22, `starttime`, in clock ticks since boot (USER_HZ, 100 on Linux)
            let f: Vec<&str> = t.rsplit_once(')')?.1.split_whitespace().collect();
            let ticks: f64 = f.get(19)?.parse().ok()?;
            let boot: f64 = std::fs::read_to_string("/proc/uptime")
                .ok()?
                .split_whitespace()
                .next()?
                .parse()
                .ok()?;
            Some((boot - ticks / 100.0).max(0.0))
        });
    let now = Instant::now();
    now.checked_sub(Duration::from_secs_f64(up.unwrap_or(0.0)))
        .unwrap_or(now)
}

/// The first frame with data: `neil-perf first-frame <ms>` is the time from process start to
/// the first render committed after the window applied its first board read (an empty read
/// counts). The window's first render, often before any read, is `first-paint`.
/// Disarmed (no `NEIL_PERF`) each call is one relaxed atomic load.
pub struct FirstFrame(AtomicU8);

const FF_OFF: u8 = 0;
const FF_WAIT: u8 = 1;
const FF_READ: u8 = 2;
const FF_DONE: u8 = 3;

impl FirstFrame {
    pub const fn new() -> Self {
        Self(AtomicU8::new(FF_OFF))
    }

    /// `NEIL_PERF` is set: wait for the first board read.
    pub fn arm(&self) {
        let _ = self.0.compare_exchange(FF_OFF, FF_WAIT, Relaxed, Relaxed);
    }

    /// The window applied a board read. True once, for the first read after [`Self::arm`]:
    /// the caller then makes a render follow (a read that changed nothing writes nothing).
    pub fn read_applied(&self) -> bool {
        self.step(FF_WAIT, FF_READ)
    }

    /// A render was committed. True once, for the first one after [`Self::read_applied`].
    pub fn committed(&self) -> bool {
        self.step(FF_READ, FF_DONE)
    }

    fn step(&self, from: u8, to: u8) -> bool {
        self.0.load(Relaxed) == from && self.0.compare_exchange(from, to, Relaxed, Relaxed).is_ok()
    }
}

impl Default for FirstFrame {
    fn default() -> Self {
        Self::new()
    }
}

/// The window's [`FirstFrame`] (process-wide: a safe-mode swap does not report again).
pub static FIRST_FRAME: FirstFrame = FirstFrame::new();

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Backlog "first-frame hook": the number counts to the first frame showing the first
    /// board read, not the first (empty) render; nothing happens unarmed.
    #[test]
    fn first_frame_waits_for_the_first_read_then_one_commit() {
        let f = FirstFrame::new();
        // unarmed (no NEIL_PERF): never reports
        assert!(!f.committed());
        assert!(!f.read_applied());
        assert!(!f.committed());
        f.arm();
        // the first render, before any read: not the first frame
        assert!(!f.committed());
        assert!(f.read_applied(), "the first read");
        assert!(!f.read_applied(), "only the first");
        assert!(f.committed(), "the render after it reports");
        assert!(!f.committed(), "once");
        // a second arm (a safe-mode swap) does not start over
        f.arm();
        assert!(!f.read_applied());
        assert!(!f.committed());
    }

    // The counters are process-wide: the tests take turns.
    static LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn off_records_nothing() {
        let _g = LOCK.lock().unwrap_or_else(|p| p.into_inner());
        set_enabled(false);
        let before = FRAMES.load(Relaxed);
        assert!(frame_start().is_none());
        frame_end(None);
        let t0 = Instant::now();
        let mut w = Window::new(t0);
        w.tick(Duration::from_millis(5));
        assert_eq!((w.wakes, w.tick_max), (0, Duration::ZERO));
        assert_eq!(FRAMES.load(Relaxed), before);
    }

    #[test]
    fn on_counts_a_window() {
        let _g = LOCK.lock().unwrap_or_else(|p| p.into_inner());
        set_enabled(true);
        let t0 = Instant::now();
        let mut w = Window::new(t0);
        for ms in [2u64, 9, 4, 1] {
            w.tick(Duration::from_millis(ms));
        }
        frame_end(Some(Instant::now()));
        assert!(
            w.sample(
                t0 + Duration::from_millis(500),
                Duration::from_secs(1),
                None
            )
            .is_none()
        );
        let s = w
            .sample(
                t0 + Duration::from_secs(2),
                Duration::from_secs(1),
                Some(80.0),
            )
            .unwrap();
        set_enabled(false);
        assert_eq!(s.wakes_per_s, 2.0);
        assert_eq!(s.tick_max_ms, 9.0);
        assert_eq!(s.frames_per_s, 0.5);
        assert_eq!(w.wakes, 0, "the window starts over");
        let l = line(&s);
        assert!(l.contains("RSS 80 MB") && l.contains("2 wakeups/s"), "{l}");
        assert!(line(&PerfStats::default()).contains("RSS n/a"));
    }

    #[test]
    fn frame_summary_ranks() {
        let _g = LOCK.lock().unwrap_or_else(|p| p.into_inner());
        for i in 0..100u64 {
            RING_US[i as usize].store(i as u32 + 1, Relaxed);
        }
        assert_eq!(frame_summary(0, 100), (100, 50, 95, 100));
        assert_eq!(frame_summary(0, 0), (0, 0, 0, 0));
    }

    #[test]
    fn ring_ranks_and_wraps() {
        let r = Ring::new();
        for i in 1..=100 {
            r.push(i);
        }
        assert_eq!(r.summary(0, 100), (100, 50, 95));
        assert_eq!(r.summary(100, 100), (0, 0, 0));
        // Past the ring: the last RING samples are ranked, the count is whole.
        for _ in 0..RING {
            r.push(7);
        }
        let n = r.n.load(Relaxed);
        assert_eq!(r.summary(0, n), (n, 7, 7));
        r.push(u64::MAX);
        assert_eq!(r.summary(n, n + 1), (1, u32::MAX, u32::MAX));
    }

    #[test]
    fn rss_is_read_on_linux() {
        if cfg!(target_os = "linux") {
            assert!(rss_mb().unwrap() > 0.0);
        }
    }
}
