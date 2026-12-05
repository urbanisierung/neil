//! Per-op budgets for the terminal engine. `cargo bench -p neil-vt --bench budgets`
//! exits non-zero when one is exceeded. Budgets sit several times above the measured baseline so noisy
//! shared CI runners do not flake; see docs/BENCHMARKS.md.
use neil_vt::{HtmlOpts, ProbePatterns, Size, Vt100Engine, VtEngine, probe, render_html};
use std::time::{Duration, Instant};

fn median(mut f: impl FnMut(), n: usize) -> Duration {
    let mut v: Vec<Duration> = (0..n)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    v.sort();
    v[n / 2]
}

fn main() {
    let mut log = Vec::new();
    for i in 0..20_000 {
        log.extend_from_slice(
            format!("\x1b[32m[{i}]\x1b[0m line of build output with some text wrapping\r\n")
                .as_bytes(),
        );
    }
    let mut e = Vt100Engine::new(Size {
        rows: 50,
        cols: 200,
    });
    e.feed(&log);
    let pats = ProbePatterns::default();
    let chunk = &log[..4096];
    let checks: Vec<(&str, Duration, Duration)> = vec![
        // The per-tick probe of one session must stay far below the 40 ms tick.
        (
            "probe 50x200",
            median(
                || {
                    std::hint::black_box(probe(&e, &pats));
                },
                50,
            ),
            Duration::from_millis(3),
        ),
        (
            "screen_text 50x200",
            median(
                || {
                    std::hint::black_box(e.screen_text());
                },
                50,
            ),
            Duration::from_millis(2),
        ),
        (
            "render_html 50x200",
            median(
                || {
                    std::hint::black_box(render_html(&e, &HtmlOpts::default()));
                },
                50,
            ),
            Duration::from_millis(10),
        ),
        (
            "feed 4KiB warm",
            median(|| e.feed(chunk), 50),
            Duration::from_millis(3),
        ),
        // The generation (screen digest) is settled when read, once per frame.
        (
            "feed 4KiB warm + generation",
            median(
                || {
                    e.feed(chunk);
                    std::hint::black_box(e.generation());
                },
                50,
            ),
            Duration::from_millis(4),
        ),
        // Search and copy read the whole history (2000 lines); the scrolled pane one view.
        (
            "history_lines 50x200 + 2000 lines",
            median(
                || {
                    std::hint::black_box(e.history_lines());
                },
                20,
            ),
            Duration::from_millis(10),
        ),
        (
            "scrollback_view(500) + screen_text",
            median(
                || {
                    std::hint::black_box(e.scrollback_view(500).map(|(v, _)| v.screen_text()));
                },
                50,
            ),
            Duration::from_millis(3),
        ),
    ];
    let mut bad = false;
    for (name, got, budget) in checks {
        let ok = got <= budget;
        bad |= !ok;
        println!(
            "{} {name}: {got:?} (budget {budget:?})",
            if ok { "ok  " } else { "FAIL" }
        );
    }
    if bad {
        std::process::exit(1);
    }
}
