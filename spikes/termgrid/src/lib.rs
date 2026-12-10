//! The "termgrid" benchmark workload shared by every spike (see ../README.md).
//!
//! A 235x49 terminal (neil-vt over the vendored vt100, the app's real engine) receives,
//! every frame, 1-3 new lines of `ls --color`/compiler-like output using 16-colour,
//! 256-colour and truecolor fg+bg and bold. The PRNG is fixed, so every spike sees the
//! same bytes. `Stats` gathers frame times and prints the shared report line.
pub use neil_vt::{CellRef, Color, Size, Vt100Engine, VtEngine};
use std::time::{Duration, Instant};

pub const COLS: u16 = 235;
pub const ROWS: u16 = 49;
pub const FRAMES: usize = 600;

/// xorshift64*: deterministic, no dependency.
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const WORDS: &[&str] = &[
    "src", "main.rs", "Cargo.toml", "target", "lib.rs", "README.md", "build.sh", "tests",
    "neil-ui", "terminal", "render", "grid", "glyph", "atlas", "shaping", "vello", "wgpu",
    "mismatched", "types", "expected", "found", "struct", "u32", "String", "-->", "|", "^^^^",
];

/// One line of fake output (no trailing newline), wider than the screen half the time.
fn line(r: &mut Rng, out: &mut Vec<u8>) {
    let kind = r.below(4);
    let mut col = 0usize;
    let target = 60 + r.below(240) as usize;
    while col < target {
        let w = WORDS[r.below(WORDS.len() as u64) as usize];
        let sgr = match (kind, r.below(6)) {
            (0, 0) => "\x1b[1;34m".to_string(), // ls: bold blue dir
            (0, 1) => "\x1b[1;32m".to_string(), // ls: bold green exec
            (1, 0) => "\x1b[1;38;5;196m".to_string(), // error, 256-colour
            (1, 1) => "\x1b[1;38;5;214m".to_string(), // warning, 256-colour
            (2, _) => format!(
                "\x1b[38;2;{};{};{};48;2;{};{};{}m",
                r.below(256), r.below(256), r.below(256),
                r.below(64), r.below(64), r.below(64)
            ),
            (_, 2) => format!("\x1b[{};{}m", 30 + r.below(8), 40 + r.below(8)),
            (_, 3) => format!("\x1b[38;5;{};48;5;{}m", r.below(256), r.below(256)),
            _ => String::new(),
        };
        out.extend_from_slice(sgr.as_bytes());
        out.extend_from_slice(w.as_bytes());
        out.extend_from_slice(b"\x1b[0m ");
        col += w.len() + 1;
    }
}

/// The terminal plus its byte source.
pub struct Workload {
    pub vt: Vt100Engine,
    rng: Rng,
    buf: Vec<u8>,
    typed: u32,
}

impl Default for Workload {
    fn default() -> Self {
        Self::new()
    }
}

impl Workload {
    pub fn new() -> Self {
        let mut w = Self {
            vt: Vt100Engine::new(Size { rows: ROWS, cols: COLS }),
            rng: Rng::new(0x5eed_1234_abcd),
            buf: Vec::new(),
            typed: 0,
        };
        // Start with a full screen so frame 0 already has 49 rows.
        for _ in 0..ROWS {
            w.step_lines(1);
        }
        w
    }
    fn step_lines(&mut self, n: u64) {
        self.buf.clear();
        for _ in 0..n {
            line(&mut self.rng, &mut self.buf);
            self.buf.extend_from_slice(b"\r\n");
        }
        self.vt.feed(&self.buf);
    }
    /// One frame of output: 1-3 new lines (the screen scrolls by at least one line).
    pub fn step(&mut self) {
        let n = 1 + self.rng.below(3);
        self.step_lines(n);
    }
    /// "Typing" frame (round 2, damage mode): one coloured character at the cursor on the
    /// bottom row; every 120 characters the row is cleared (`\r\e[K`). No scroll, so one
    /// cell (one row) changes per frame. `WORKLOAD=typing` in the spikes that support it.
    pub fn step_typing(&mut self) {
        self.buf.clear();
        if self.typed % 120 == 0 {
            self.buf.extend_from_slice(b"\r\x1b[K");
        }
        let c = b'a' + self.rng.below(26) as u8;
        let sgr = format!("\x1b[38;5;{}m", self.rng.below(256));
        self.buf.extend_from_slice(sgr.as_bytes());
        self.buf.push(c);
        self.buf.extend_from_slice(b"\x1b[0m");
        self.typed += 1;
        self.vt.feed(&self.buf);
    }
    /// `step` or `step_typing`, per `WORKLOAD` (unset/"flood" = `step`).
    pub fn step_env(&mut self) {
        if typing() { self.step_typing() } else { self.step() }
    }
}

/// `WORKLOAD=typing` selected (round 2).
pub fn typing() -> bool {
    std::env::var("WORKLOAD").is_ok_and(|v| v == "typing")
}

/// Resolve a terminal colour to RGB (xterm palette); `None` = default.
pub fn rgb(c: Color) -> Option<[u8; 3]> {
    const BASE: [[u8; 3]; 16] = [
        [0, 0, 0], [205, 49, 49], [13, 188, 121], [229, 229, 16], [36, 114, 200],
        [188, 63, 188], [17, 168, 205], [229, 229, 229], [102, 102, 102], [241, 76, 76],
        [35, 209, 139], [245, 245, 67], [59, 142, 234], [214, 112, 214], [41, 184, 219],
        [255, 255, 255],
    ];
    match c {
        Color::Default => None,
        Color::Rgb(r, g, b) => Some([r, g, b]),
        Color::Idx(i) if i < 16 => Some(BASE[i as usize]),
        Color::Idx(i) if i < 232 => {
            let i = i - 16;
            let v = |x: u8| if x == 0 { 0 } else { 55 + x * 40 };
            Some([v(i / 36), v((i / 6) % 6), v(i % 6)])
        }
        Color::Idx(i) => {
            let g = 8 + (i - 232) * 10;
            Some([g, g, g])
        }
    }
}

/// Frame-time bookkeeping: total frame plus named parts.
#[derive(Default)]
pub struct Stats {
    pub frames: Vec<Duration>,
    pub parts: Vec<(&'static str, Vec<Duration>)>,
    open: Option<(Instant, Duration)>,
    proc_cpu0: Option<f64>,
}

/// CPU time of the calling thread (ns precision, /proc/thread-self/schedstat). Software
/// rasterisers (llvmpipe/lavapipe) raster on their own worker threads, so the main
/// thread's CPU time is the app's CPU-side cost (plus driver submit work on that thread).
pub fn thread_cpu() -> Duration {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
    Duration::from_nanos(s.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0))
}

impl Stats {
    /// Start a frame: wall clock and main-thread CPU.
    pub fn begin(&mut self) {
        self.proc_cpu0.get_or_insert_with(cpu_time_s);
        self.open = Some((Instant::now(), thread_cpu()));
    }
    /// End the frame started with `begin`.
    pub fn end(&mut self) {
        if let Some((t, c)) = self.open.take() {
            self.frames.push(t.elapsed());
            self.add_part("main_thread_cpu", thread_cpu().saturating_sub(c));
        }
    }
    pub fn add_part(&mut self, name: &'static str, d: Duration) {
        match self.parts.iter_mut().find(|p| p.0 == name) {
            Some(p) => p.1.push(d),
            None => self.parts.push((name, vec![d])),
        }
    }
    pub fn report(&self, label: &str) {
        let f = |v: &[Duration]| {
            let mut ms: Vec<f64> = v.iter().map(|d| d.as_secs_f64() * 1e3).collect();
            ms.sort_by(|a, b| a.total_cmp(b));
            let n = ms.len().max(1);
            let mean = ms.iter().sum::<f64>() / n as f64;
            let p = |q: f64| ms.get(((n as f64 * q) as usize).min(n - 1)).copied().unwrap_or(0.0);
            format!("mean={mean:.2} p50={:.2} p99={:.2}", p(0.5), p(0.99))
        };
        println!("[{label}] frames={} frame_ms {}", self.frames.len(), f(&self.frames));
        for (name, v) in &self.parts {
            println!("[{label}]   {name}_ms {}", f(v));
        }
        if let Some(c0) = self.proc_cpu0 {
            let per = (cpu_time_s() - c0) * 1e3 / self.frames.len().max(1) as f64;
            println!("[{label}] process_cpu_ms_per_frame={per:.2} (all threads, incl. software raster)");
        }
        println!("[{label}] peak_rss_kb={}", peak_rss_kb());
    }
}

/// VmHWM from /proc/self/status (Linux).
pub fn peak_rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmHWM:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
        })
        .unwrap_or(0)
}

/// Milliseconds since `SPIKE_T0_NS` (wall clock ns set by the launcher right before exec;
/// see ../run.sh). `None` when unset.
pub fn ms_since_launch() -> Option<f64> {
    let t0: u128 = std::env::var("SPIKE_T0_NS").ok()?.parse().ok()?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some((now.saturating_sub(t0)) as f64 / 1e6)
}

/// Print `first_frame_ms` once (call after the first frame was presented).
pub fn first_frame(label: &str) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| match ms_since_launch() {
        Some(ms) => println!("[{label}] first_frame_ms={ms:.0}"),
        None => println!("[{label}] first_frame_ms=? (SPIKE_T0_NS unset)"),
    });
}

/// User+system CPU seconds of this process so far (/proc/self/stat, 100 Hz ticks).
pub fn cpu_time_s() -> f64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let f: Vec<f64> = stat.rsplit(')').next().unwrap_or("").split_whitespace()
        .filter_map(|s| s.parse().ok()).collect();
    // after ")": state(0, not numeric -> filtered) ... utime is field 14 overall = index 11 here
    (f.get(10).unwrap_or(&0.0) + f.get(11).unwrap_or(&0.0)) / 100.0
}

/// Idle probe: call `start` when output stops, `finish` IDLE_SECS later.
pub struct Idle(pub Instant, pub f64);
pub const IDLE_SECS: u64 = 10;
impl Idle {
    pub fn start() -> Self {
        Idle(Instant::now(), cpu_time_s())
    }
    pub fn due(&self) -> Instant {
        self.0 + Duration::from_secs(IDLE_SECS)
    }
    pub fn finish(&self, label: &str) {
        let wall = self.0.elapsed().as_secs_f64();
        let pct = (cpu_time_s() - self.1) / wall * 100.0;
        println!("[{label}] idle_cpu_pct={pct:.2} over {wall:.1}s");
    }
}

/// A stopwatch helper: time `f`, record it under `name`.
pub fn timed<T>(s: &mut Stats, name: &'static str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    s.add_part(name, t.elapsed());
    r
}
