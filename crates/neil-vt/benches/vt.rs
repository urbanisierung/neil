//! Hot paths of the terminal engine: feed, screen reads, HTML, probe / decision locate.
use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use neil_vt::decision::extract_vt;
use neil_vt::shellmarks::Scanner;
use neil_vt::{HtmlOpts, ProbePatterns, Size, Vt100Engine, VtEngine, probe, render_html};
use std::hint::black_box;

const FIXTURES: &[&str] = &[
    "cc_bash_boxed.txt",
    "cc_bash_footer.txt",
    "cc_old_menu_then_input.txt",
    "yes_no_plain.txt",
    "lookalike_quoted_menu_then_footer.txt",
];

/// `n` bytes of colourful, log-like output (SGR runs, long lines that wrap).
fn log_bytes(n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(n + 256);
    let mut i = 0u64;
    while out.len() < n {
        let line = format!(
            "\x1b[32m[{i:06}]\x1b[0m \x1b[1minfo\x1b[0m compiling crate-{} v0.{}.{} (/work/crate-{i}) \x1b[33mwarning\x1b[0m: unused variable `x{i}` in src/lib.rs\r\n",
            i % 97,
            i % 13,
            i % 7
        );
        out.extend_from_slice(line.as_bytes());
        i += 1;
    }
    out
}

pub fn screen(name: &str) -> String {
    let p = format!("{}/tests/screens/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

fn engine_with(bytes: &[u8], rows: u16, cols: u16) -> Vt100Engine {
    let mut e = Vt100Engine::new(Size { rows, cols });
    e.feed(bytes);
    e
}

fn feed(c: &mut Criterion) {
    let mut g = c.benchmark_group("vt/feed");
    for kb in [64usize, 1024] {
        let data = log_bytes(kb * 1024);
        g.throughput(Throughput::Bytes(data.len() as u64));
        g.bench_with_input(
            BenchmarkId::new("log_50x200", format!("{kb}KiB")),
            &data,
            |b, d| {
                b.iter(|| {
                    let mut e = Vt100Engine::new(Size {
                        rows: 50,
                        cols: 200,
                    });
                    e.feed(black_box(d));
                    e
                })
            },
        );
    }
    // The steady state: a TUI redraws a small chunk onto an already warm engine.
    let chunk = log_bytes(4096);
    let mut e = engine_with(&log_bytes(512 * 1024), 50, 200);
    g.throughput(Throughput::Bytes(chunk.len() as u64));
    g.bench_function("warm_chunk_4KiB", |b| b.iter(|| e.feed(black_box(&chunk))));
    g.finish();
}

/// ~1 MiB of log output with a few shell marks, scanned in 4 KiB chunks.
fn shellmarks(c: &mut Criterion) {
    let mut data = log_bytes(512 * 1024);
    data.extend_from_slice(b"\x1b]633;P;Cwd=/w;tok\x07\x1b]633;E;make test;tok\x07");
    data.extend_from_slice(&log_bytes(512 * 1024));
    data.extend_from_slice(b"\x1b]633;D;0;tok\x07");
    let mut g = c.benchmark_group("vt/shellmarks");
    g.throughput(Throughput::Bytes(data.len() as u64));
    g.bench_function("scan_1MiB", |b| {
        b.iter(|| {
            let mut s = Scanner::new("tok");
            let mut out = Vec::new();
            for ch in black_box(&data).chunks(4096) {
                s.feed(ch, &mut out);
            }
            out
        })
    });
    g.finish();
}

fn reads(c: &mut Criterion) {
    let e = engine_with(&log_bytes(2 * 1024 * 1024), 50, 200);
    let mut g = c.benchmark_group("vt/read_50x200_with_scrollback");
    g.bench_function("screen_text", |b| b.iter(|| black_box(e.screen_text())));
    g.bench_function("render_html", |b| {
        b.iter(|| black_box(render_html(&e, &HtmlOpts::default())))
    });
    g.bench_function("history_lines", |b| b.iter(|| black_box(e.history_lines())));
    g.bench_function("scrollback_view_500", |b| {
        b.iter(|| black_box(e.scrollback_view(500).map(|(v, _)| v.screen_text())))
    });
    g.bench_function("generation+cursor", |b| {
        b.iter(|| black_box((e.generation(), e.cursor(), e.cursor_visible())))
    });
    g.finish();
    let big = engine_with(&log_bytes(64 * 1024), 120, 400);
    c.bench_function("vt/render_html_120x400", |b| {
        b.iter(|| black_box(render_html(&big, &HtmlOpts::default())))
    });
}

fn decisions(c: &mut Criterion) {
    let pats = ProbePatterns::default();
    let mut g = c.benchmark_group("vt/probe");
    for name in FIXTURES {
        let mut e = Vt100Engine::new(Size {
            rows: 30,
            cols: 100,
        });
        e.feed(screen(name).replace('\n', "\r\n").as_bytes());
        g.bench_function(BenchmarkId::new("probe", name), |b| {
            b.iter(|| black_box(probe(&e, &pats)))
        });
        g.bench_function(BenchmarkId::new("locate", name), |b| {
            b.iter(|| black_box(extract_vt(&e)))
        });
    }
    // Full-screen of output with no prompt: the common (negative) case, every tick.
    let e = engine_with(&log_bytes(256 * 1024), 50, 200);
    g.bench_function("probe_busy_screen_50x200", |b| {
        b.iter(|| black_box(probe(&e, &pats)))
    });
    g.finish();
}

criterion_group!(benches, feed, shellmarks, reads, decisions);
criterion_main!(benches);
