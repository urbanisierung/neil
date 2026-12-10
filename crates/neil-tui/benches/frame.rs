//! Frame budgets of the shell (plan 0.12, E7): key -> buffer at 200x60 with 10k and 100k
//! rows, key -> terminal bytes (ratatui diff + crossterm encoding), and one view build.
//! Demo data only. Budgets: `.github/workflows/bench.yml` (`BUDGETS_MS`).

#[path = "../tests/support/stage.rs"]
mod stage;

use criterion::{Criterion, criterion_group, criterion_main};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::{Core, Input, Program};
use neil_tui::ui::Theme;
use ratatui::backend::CrosstermBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use std::time::Instant;

fn core(n: usize) -> Core<App> {
    let mut c = Core::new(App::with_fleet(Fleet::demo(n)), Theme::default());
    c.input(Input::Resize(200, 60), Instant::now());
    c
}

fn key(c: char) -> Input {
    Input::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
}

/// Counts the bytes a frame writes and drops them.
struct Sink(usize);

impl std::io::Write for Sink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0 += b.len();
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn bench(cr: &mut Criterion) {
    let mut g = cr.benchmark_group("tui");
    for (name, n) in [
        ("key_to_buffer_10k", 10_000),
        ("key_to_buffer_100k", 100_000),
    ] {
        let mut c = core(n);
        let mut buf = Buffer::empty(Rect::new(0, 0, 200, 60));
        c.draw(&mut buf);
        let mut down = true;
        g.bench_function(name, |b| {
            b.iter(|| {
                c.input(key(if down { 'j' } else { 'k' }), Instant::now());
                down = !down;
                c.draw(&mut buf);
            })
        });
    }
    {
        let mut c = core(10_000);
        let backend = CrosstermBackend::new(Sink(0));
        let mut term = ratatui::Terminal::with_options(
            backend,
            ratatui::TerminalOptions {
                viewport: ratatui::Viewport::Fixed(Rect::new(0, 0, 200, 60)),
            },
        )
        .expect("terminal");
        let mut down = true;
        g.bench_function("key_to_bytes_10k", |b| {
            b.iter(|| {
                c.input(key(if down { 'j' } else { 'k' }), Instant::now());
                down = !down;
                term.draw(|f| c.draw(f.buffer_mut())).expect("draw");
            })
        });
    }
    {
        let app = App::with_fleet(Fleet::demo(2_000));
        g.bench_function("view_build", |b| {
            b.iter(|| std::hint::black_box(app.view()))
        });
    }
    {
        // Gate G1: the stage running on fixture F (2,000 sessions, 75 queue items), two
        // panes: one view build. Budget p99 <= 200 us.
        let (mut t, clock) = stage::tui(stage::fixture_f(), 200, 60);
        t.msg(neil_tui::Msg::Stage(neil_tui::views::stage::Msg::Tick(
            clock.get(),
        )));
        t.press("alt+v");
        let app = &t.core.app;
        g.bench_function("stage_view_2000", |b| {
            b.iter(|| std::hint::black_box(app.view()))
        });
    }
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
