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
}

impl Stats {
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

/// Milliseconds since process start (for cold-start measurement), via /proc/self/stat.
pub fn ms_since_process_start() -> f64 {
    // starttime is field 22 in clock ticks since boot; compare with /proc/uptime.
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let after = stat.rsplit(')').next().unwrap_or("");
    let start_ticks: f64 = after.split_whitespace().nth(19).and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let up: f64 = std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse().ok())
        .unwrap_or(0.0);
    (up - start_ticks / 100.0) * 1e3
}

/// A stopwatch helper: time `f`, record it under `name`.
pub fn timed<T>(s: &mut Stats, name: &'static str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    s.add_part(name, t.elapsed());
    r
}
