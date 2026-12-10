//! Measurements (headless) and `--interactive` (real terminal, mouse capture on).
//! Prints `[tui-cascivo] name: mean/p50/p99 us` lines. See docs/design/tui/01-study.md.
use std::io::Write;
use std::time::{Duration, Instant};

use cascivo_tui::prelude::*;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use tui_cascivo::*;

const N: usize = 400;

fn report(name: &str, mut v: Vec<Duration>) {
    v.sort();
    let us = |d: Duration| d.as_secs_f64() * 1e6;
    let mean = v.iter().map(|d| us(*d)).sum::<f64>() / v.len() as f64;
    println!(
        "[tui-cascivo] {name}: mean {mean:.0} us  p50 {:.0} us  p99 {:.0} us",
        us(v[v.len() / 2]),
        us(v[v.len() * 99 / 100])
    );
}

fn time(name: &str, mut f: impl FnMut(usize)) {
    for i in 0..20 {
        f(i);
    }
    let v = (0..N)
        .map(|i| {
            let t = Instant::now();
            f(i + 20);
            t.elapsed()
        })
        .collect();
    report(name, v);
}

/// Counts bytes instead of writing to a tty: what one frame costs on the wire.
#[derive(Default, Clone)]
struct Sink(std::rc::Rc<std::cell::Cell<usize>>);
impl Write for Sink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.set(self.0.get() + b.len());
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Fixed viewport: no per-draw size query (there is no tty here).
fn fixed(sink: &Sink, area: Rect) -> Terminal<CrosstermBackend<Sink>> {
    let opts = ratatui::TerminalOptions {
        viewport: ratatui::Viewport::Fixed(area),
    };
    Terminal::with_options(CrosstermBackend::new(sink.clone()), opts).unwrap()
}

fn key(c: char) -> Event {
    Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
}

fn main() {
    if std::env::args().any(|a| a == "--interactive") {
        return interactive();
    }
    let area = Rect::new(0, 0, COLS, ROWS);
    let rows: usize = std::env::var("ROWS_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000);
    println!("[tui-cascivo] screen {COLS}x{ROWS}, list rows {rows}, {N} samples");

    // 1. cascivo Runtime + cascivo `list`: the library as shipped.
    let mut rt = Runtime::new(
        Model::new(rows, ListKind::Cascivo),
        Theme::default(),
        COLS,
        ROWS,
    );
    let mut buf = Buffer::empty(area);
    rt.draw(area, &mut buf).unwrap();
    rt.apply(Cmd::focus("list"), Duration::ZERO);
    time("A1 cascivo list: view() only", |_| {
        std::hint::black_box(rt.app().view());
    });
    time("A2 cascivo list: Runtime::draw (view+layout+paint)", |_| {
        buf.reset();
        rt.draw(area, &mut buf).unwrap();
    });
    time("A3 cascivo list: key j -> step + draw (2 views)", |_| {
        rt.step(key('j'), Duration::ZERO);
        buf.reset();
        rt.draw(area, &mut buf).unwrap();
    });

    // 2. cascivo Runtime + Neil VList leaf.
    let mut rt = Runtime::new(
        Model::new(rows, ListKind::Virtual),
        Theme::default(),
        COLS,
        ROWS,
    );
    rt.draw(area, &mut buf).unwrap();
    rt.apply(Cmd::focus("list"), Duration::ZERO);
    time("B1 VList: view() only", |_| {
        std::hint::black_box(rt.app().view());
    });
    time("B2 VList: Runtime::draw", |_| {
        buf.reset();
        rt.draw(area, &mut buf).unwrap();
    });
    time("B3 VList: key j -> Runtime step + draw", |_| {
        rt.step(key('j'), Duration::ZERO);
        buf.reset();
        rt.draw(area, &mut buf).unwrap();
    });

    // 3. Neil loop (one view per change) + VList.
    let mut l = Loop::new(Model::new(rows, ListKind::Virtual));
    l.draw(area, &mut buf);
    l.focus.set("list");
    time("C1 Neil loop + VList: key j -> event + draw", |_| {
        l.event(key('j'));
        buf.reset();
        l.draw(area, &mut buf);
    });

    // 4. Floor: raw ratatui, no tree.
    let items = demo_items(rows);
    time("D1 raw ratatui: same screen", |i| {
        buf.reset();
        raw_draw(&items, i, i.saturating_sub(10), area, &mut buf);
    });

    // 5. End to end through ratatui's diff and the crossterm encoder into a byte counter.
    let sink = Sink::default();
    let mut term = fixed(&sink, area);
    let mut l = Loop::new(Model::new(rows, ListKind::Virtual));
    term.draw(|f| l.draw(f.area(), f.buffer_mut())).unwrap();
    l.focus.set("list");
    let b0 = sink.0.get();
    time(
        "E1 Neil loop + VList: key j -> event + Terminal::draw (diff+encode)",
        |_| {
            l.event(key('j'));
            term.draw(|f| l.draw(f.area(), f.buffer_mut())).unwrap();
        },
    );
    let per = (sink.0.get() - b0) / (N + 20);
    println!("[tui-cascivo] E1 bytes/frame (one-row move, scrolling at the bottom): {per}");
    let b0 = sink.0.get();
    time("E2 same, page down (whole list changes)", |_| {
        l.event(Event::Key(KeyEvent::new(
            KeyCode::PageDown,
            KeyModifiers::NONE,
        )));
        term.draw(|f| l.draw(f.area(), f.buffer_mut())).unwrap();
    });
    println!(
        "[tui-cascivo] E2 bytes/frame: {}",
        (sink.0.get() - b0) / (N + 20)
    );

    // 6. Terminal pane: neil-vt 168x56 inside the shell, flood workload (1-3 lines per frame).
    let mut l = Loop::new(Model::new(rows, ListKind::Virtual).with_term());
    let sink = Sink::default();
    let mut term = fixed(&sink, area);
    term.draw(|f| l.draw(f.area(), f.buffer_mut())).unwrap();
    time("F1 term pane: vt feed only", |_| {
        l.app.term.as_ref().unwrap().borrow_mut().step();
    });
    time("F2 term pane: paint to buffer only (view cached)", |_| {
        buf.reset();
        l.draw(area, &mut buf);
    });
    let b0 = sink.0.get();
    time(
        "F3 term pane: feed + view + Terminal::draw (flood, full scroll)",
        |_| {
            l.msg(Msg::Feed);
            term.draw(|f| l.draw(f.area(), f.buffer_mut())).unwrap();
        },
    );
    println!(
        "[tui-cascivo] F3 bytes/frame: {}",
        (sink.0.get() - b0) / (N + 20)
    );

    // 7. Mouse: hit test + update + draw.
    let mut l = Loop::new(Model::new(rows, ListKind::Virtual));
    l.draw(area, &mut buf);
    println!("[tui-cascivo] hit regions on screen: {}", l.app.hits.len());
    time("G1 mouse click row -> event + draw", |i| {
        use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
        l.event(Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 60,
            row: 2 + (i % 50) as u16,
            modifiers: KeyModifiers::NONE,
        }));
        buf.reset();
        l.draw(area, &mut buf);
    });
    println!("[tui-cascivo] peak_rss_kb: {}", termgrid::peak_rss_kb());
}

/// Real terminal: mouse capture + bracketed paste on, blocking read, a feeder thread stands in
/// for a PTY reader and wakes the loop through a channel (no polling, idle = 0 CPU).
fn interactive() {
    use ratatui::crossterm::{event, execute};
    use std::sync::mpsc;
    let mut term = ratatui::init();
    let _ = execute!(
        std::io::stdout(),
        event::EnableMouseCapture,
        event::EnableBracketedPaste
    );
    let (tx, rx) = mpsc::channel::<Option<Event>>();
    let tx2 = tx.clone();
    std::thread::spawn(move || {
        while let Ok(ev) = event::read() {
            if tx.send(Some(ev)).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(50));
            if tx2.send(None).is_err() {
                break;
            }
        }
    });
    let mut l = Loop::new(Model::new(10_000, ListKind::Virtual).with_term());
    l.app.show_term = false;
    let mut dirty = true;
    while !l.quit {
        if dirty {
            let _ = term.draw(|f| l.draw(f.area(), f.buffer_mut()));
        }
        let Ok(first) = rx.recv() else { break };
        dirty = false;
        // drain: coalesce a burst into one draw
        for m in std::iter::once(first).chain(rx.try_iter()) {
            match m {
                Some(ev) => dirty |= l.event(ev),
                None if l.app.show_term => {
                    l.msg(Msg::Feed);
                    dirty = true;
                }
                None => {}
            }
        }
    }
    let _ = execute!(
        std::io::stdout(),
        event::DisableMouseCapture,
        event::DisableBracketedPaste
    );
    ratatui::restore();
}
