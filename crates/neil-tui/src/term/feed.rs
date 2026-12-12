//! The feed task (plan 2.3, 2.6): reads the watched terminals off the loop and hands the
//! loop one [`Frame`] at a time.
//!
//! - **Pacing.** A terminal's next frame is read only after the loop applied the last one
//!   ([`Feed::acked`]) and at least [`FRAME_MIN`] after it was read. A flood therefore
//!   costs one grid read and one view per drawn frame, and the wake channel never fills.
//! - **Wake-ups.** The thread sleeps until output arrives (`activity::output_ready`), a
//!   command, an ack or a due time; it never polls an idle terminal (a 1 s fallback read
//!   catches an output wake another reader took).
//! - **Resize.** A pane's new size reaches the PTY [`RESIZE_DEBOUNCE`] after the last
//!   change: a resize burst is one PTY resize.

use super::Map;
use super::host::Host;
use super::{Frame, TermKey};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Notify, mpsc};

/// The shortest time between two reads of one terminal: half the loop's frame budget, so
/// a read is ready when the loop may draw again (the ack already bounds it to one in flight).
/// Shorter buys nothing: under a flood the loop's own 8 ms draw pacing sets the latency.
pub const FRAME_MIN: Duration = Duration::from_millis(4);
/// How long a pane's size must stay put before the PTY follows.
pub const RESIZE_DEBOUNCE: Duration = Duration::from_millis(50);
/// A read when no output woke the thread (another reader may have taken the wake).
const FALLBACK: Duration = Duration::from_secs(1);
/// Retry while a terminal is being fed (its generation cannot be read).
const BUSY: Duration = Duration::from_millis(2);

/// What the thread sends to the loop.
#[derive(Clone, Debug)]
pub enum Out {
    Frame(TermKey, Frame),
    /// Find results for a query: `back` offsets, newest first.
    Hits(TermKey, String, Arc<[usize]>),
    /// The text of the last lines (a copy that left the view).
    Tail(TermKey, String),
}

/// A command from the loop.
pub enum Cmd {
    Watch(TermKey, Arc<dyn Host>),
    Unwatch(TermKey),
    /// Show the view `n` lines into history.
    Back(TermKey, usize),
    /// The pane's grid size (rows, cols); debounced.
    Size(TermKey, u16, u16),
    Write(TermKey, Vec<u8>),
    Search(TermKey, String),
    Tail(TermKey, usize),
    /// End the terminal's program and stop reading it.
    Stop(TermKey),
}

/// The loop's handle on the feed thread. Every call is a channel send: it never blocks.
#[derive(Clone)]
pub struct Feed {
    tx: mpsc::UnboundedSender<Cmd>,
    /// Frames the loop has not applied yet, per terminal.
    flight: Arc<std::sync::Mutex<Vec<TermKey>>>,
    acked: Arc<Notify>,
}

impl Feed {
    /// Starts the feed task on `rt` (the app's runtime); `out` delivers to the loop (the
    /// wake channel).
    pub fn start(rt: &tokio::runtime::Handle, out: impl Fn(Out) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let f = Self {
            tx,
            flight: Arc::default(),
            acked: Arc::new(Notify::new()),
        };
        rt.spawn(run(rx, out, f.flight.clone(), f.acked.clone()));
        f
    }

    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    /// The loop applied the frame of `key`: the next one may be read.
    pub fn acked(&self, key: &TermKey) {
        let mut f = self
            .flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(i) = f.iter().position(|x| x == key) {
            f.swap_remove(i);
            self.acked.notify_one();
        }
    }
}

struct Watch {
    host: Arc<dyn Host>,
    back: usize,
    /// Generation and `back` of the last frame sent.
    sent: Option<(Option<u64>, usize, neil_vt::InputModes)>,
    sent_at: Option<Instant>,
    /// The screen may have changed since the last frame.
    dirty: bool,
    /// A size asked for, and when it was asked.
    size: Option<((u16, u16), Instant)>,
    applied: Option<(u16, u16)>,
}

async fn run(
    mut rx: mpsc::UnboundedReceiver<Cmd>,
    out: impl Fn(Out) + Send,
    flight: Arc<std::sync::Mutex<Vec<TermKey>>>,
    acked: Arc<Notify>,
) {
    let mut w: Map<TermKey, Watch> = Map::default();
    let mut due: Option<Instant> = None;
    loop {
        let wait = due.unwrap_or_else(|| Instant::now() + FALLBACK);
        let mut cmds = Vec::new();
        tokio::select! {
            c = rx.recv() => match c {
                Some(c) => cmds.push(c),
                None => return,
            },
            () = neil_core::activity::output_ready() => w.values_mut().for_each(|x| x.dirty = true),
            // An ack lets a held frame go: look at every terminal again (cheap reads).
            () = acked.notified() => w.values_mut().for_each(|x| x.dirty = true),
            () = tokio::time::sleep_until(wait.into()) => {
                if due.is_none() {
                    w.values_mut().for_each(|x| x.dirty = true);
                }
            }
        }
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        for c in cmds {
            apply(&mut w, c, &out);
        }
        due = pass(&mut w, &out, &flight, Instant::now());
    }
}

fn apply(w: &mut Map<TermKey, Watch>, c: Cmd, out: &impl Fn(Out)) {
    match c {
        Cmd::Watch(k, host) => {
            w.insert(
                k,
                Watch {
                    host,
                    back: 0,
                    sent: None,
                    sent_at: None,
                    dirty: true,
                    size: None,
                    applied: None,
                },
            );
        }
        Cmd::Unwatch(k) => {
            w.remove(&k);
        }
        Cmd::Stop(k) => {
            if let Some(x) = w.remove(&k) {
                x.host.stop();
            }
        }
        Cmd::Back(k, n) => {
            if let Some(x) = w.get_mut(&k) {
                x.back = n;
                x.dirty = true;
            }
        }
        Cmd::Size(k, r, c) => {
            if let Some(x) = w.get_mut(&k)
                && x.size.map(|s| s.0) != Some((r, c))
            {
                x.size = Some(((r, c), Instant::now()));
            }
        }
        Cmd::Write(k, b) => {
            if let Some(x) = w.get(&k) {
                x.host.write(b);
            }
        }
        Cmd::Search(k, q) => {
            if let Some(x) = w.get(&k) {
                let hits: Arc<[usize]> = x.host.search(&q).into();
                out(Out::Hits(k, q, hits));
            }
        }
        Cmd::Tail(k, n) => {
            if let Some(x) = w.get(&k) {
                out(Out::Tail(k.clone(), x.host.tail(n)));
            }
        }
    }
}

/// Applies due resizes and sends the frames that may go; returns when to look again.
fn pass(
    w: &mut Map<TermKey, Watch>,
    out: &impl Fn(Out),
    flight: &std::sync::Mutex<Vec<TermKey>>,
    now: Instant,
) -> Option<Instant> {
    let mut due: Option<Instant> = None;
    let mut at = |t: Instant| due = Some(due.map_or(t, |d| d.min(t)));
    for (k, x) in w.iter_mut() {
        if let Some((s, t)) = x.size {
            let ready = t + RESIZE_DEBOUNCE;
            if now >= ready {
                x.size = None;
                if x.applied != Some(s) {
                    x.applied = Some(s);
                    x.host.resize(s.0, s.1);
                    x.dirty = true;
                }
            } else {
                at(ready);
            }
        }
        if !x.dirty {
            continue;
        }
        if flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(k)
        {
            // Waits for the loop's ack (which wakes the thread).
            continue;
        }
        if let Some(t) = x.sent_at.map(|t| t + FRAME_MIN).filter(|t| *t > now) {
            at(t);
            continue;
        }
        let g = x.host.generation();
        if g.is_none() && x.sent.is_some() {
            // Being fed: read again in a moment.
            at(now + BUSY);
            continue;
        }
        x.dirty = false;
        let m = x.host.modes();
        if x.sent == Some((g, x.back, m)) && g.is_some() {
            continue;
        }
        let fed_ns = neil_core::activity::take_feed();
        let mut f = x.host.frame(x.back).unwrap_or(Frame {
            ended: true,
            ..Frame::default()
        });
        f.fed_ns = fed_ns;
        x.sent = Some((g, x.back, m));
        x.sent_at = Some(now);
        flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(k.clone());
        out(Out::Frame(k.clone(), f));
    }
    due
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::Tab;
    use crate::term::host::Engine;
    use std::sync::mpsc::{Receiver, channel};

    fn key() -> TermKey {
        TermKey {
            session: neil_core::SessionId::new(),
            tab: Tab::Shell(1),
        }
    }

    fn rt() -> &'static tokio::runtime::Runtime {
        static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
        RT.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_time()
                .build()
                .unwrap()
        })
    }

    fn frames(rx: &Receiver<Out>, wait: Duration) -> Vec<Frame> {
        let end = Instant::now() + wait;
        let mut v = vec![];
        while let Ok(o) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            if let Out::Frame(_, f) = o {
                v.push(f);
            }
        }
        v
    }

    #[test]
    fn a_flood_is_one_frame_in_flight() {
        let (tx, rx) = channel();
        let feed = Feed::start(rt().handle(), move |o| {
            let _ = tx.send(o);
        });
        let (k, e) = (key(), Engine::test(24, 80));
        feed.send(Cmd::Watch(k.clone(), e.clone()));
        let first = frames(&rx, Duration::from_millis(100));
        assert_eq!(first.len(), 1, "the first frame");
        for i in 0..20_000 {
            e.feed(format!("line {i}\r\n").as_bytes());
        }
        // Not acked: nothing more, however much output arrives.
        assert!(frames(&rx, Duration::from_millis(100)).is_empty());
        feed.acked(&k);
        let next = frames(&rx, Duration::from_millis(100));
        assert_eq!(next.len(), 1);
        let text: String = next[0].grid.rows[22].text().0.into_iter().collect();
        assert_eq!(text.trim_end(), "line 19999");
    }

    #[test]
    fn a_resize_burst_is_one_pty_resize() {
        let (tx, rx) = channel();
        let feed = Feed::start(rt().handle(), move |o| {
            let _ = tx.send(o);
        });
        let (k, e) = (key(), Engine::test(24, 80));
        feed.send(Cmd::Watch(k.clone(), e.clone()));
        for c in 60..90 {
            feed.send(Cmd::Size(k.clone(), 20, c));
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(RESIZE_DEBOUNCE + Duration::from_millis(100));
        assert_eq!(*e.resizes.lock().unwrap(), vec![(20, 89)]);
        // The same size again: no second resize.
        feed.send(Cmd::Size(k.clone(), 20, 89));
        std::thread::sleep(RESIZE_DEBOUNCE + Duration::from_millis(50));
        assert_eq!(e.resizes.lock().unwrap().len(), 1);
        drop(rx);
    }

    #[test]
    fn writes_keep_their_order_and_back_reads_history() {
        let (tx, rx) = channel();
        let feed = Feed::start(rt().handle(), move |o| {
            let _ = tx.send(o);
        });
        let (k, e) = (key(), Engine::test(5, 20));
        feed.send(Cmd::Watch(k.clone(), e.clone()));
        for b in [b"a".to_vec(), b"b".to_vec(), b"\x03".to_vec()] {
            feed.send(Cmd::Write(k.clone(), b));
        }
        for i in 0..30 {
            e.feed(format!("l{i}\r\n").as_bytes());
        }
        // Wait on conditions with a generous timeout, never a fixed window (compile load).
        let limit = Instant::now() + Duration::from_secs(20);
        while e.written.lock().unwrap().len() < 3 {
            assert!(Instant::now() < limit, "writes were not delivered");
            std::thread::sleep(Duration::from_millis(5));
        }
        // The first frame is in flight; ack it, then ask for history.
        let first = rx
            .recv_timeout(Duration::from_secs(20))
            .expect("a first frame");
        assert!(matches!(first, Out::Frame(..)));
        feed.acked(&k);
        feed.send(Cmd::Back(k.clone(), 10));
        let mut f = vec![];
        while f.last().is_none_or(|l: &Frame| l.back != 10) {
            if let Out::Frame(_, fr) = rx
                .recv_timeout(Duration::from_secs(20))
                .expect("the history frame")
            {
                f.push(fr);
            }
            if f.len() > 50 {
                break;
            }
        }
        assert_eq!(*e.written.lock().unwrap(), b"ab\x03");
        let last = f.last().expect("a frame");
        assert_eq!(last.back, 10);
        assert!(last.max_back >= 10);
    }
}
