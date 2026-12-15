//! The wake channel (plan 0.3): one `std::sync::mpsc` queue into the loop thread. Terminal
//! input (from the reader thread), messages from jobs and other threads, and quit all arrive
//! here; the loop blocks on it, so an idle Neil wakes up zero times.

use crate::rt::input::{Input, from_event};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

/// One thing that wakes the loop.
#[derive(Debug)]
pub enum Wake<M> {
    Input(Input),
    Msg(M),
    Quit,
}

/// The sending end; clone it into jobs and threads.
pub struct Waker<M>(mpsc::Sender<Wake<M>>);

impl<M> Clone for Waker<M> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<M> Waker<M> {
    /// Sends a message to the loop; false once the loop is gone.
    pub fn send(&self, m: M) -> bool {
        self.0.send(Wake::Msg(m)).is_ok()
    }
    pub fn input(&self, i: Input) -> bool {
        self.0.send(Wake::Input(i)).is_ok()
    }
    pub fn quit(&self) -> bool {
        self.0.send(Wake::Quit).is_ok()
    }
}

/// A new wake channel.
pub fn channel<M>() -> (Waker<M>, mpsc::Receiver<Wake<M>>) {
    let (tx, rx) = mpsc::channel();
    (Waker(tx), rx)
}

/// Pauses the reader thread (while the terminal is handed to `$EDITOR`).
#[derive(Clone, Default)]
pub struct ReaderGate {
    paused: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl ReaderGate {
    pub fn pause(&self, on: bool) {
        self.paused.store(on, Ordering::SeqCst);
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// How long the reader waits for input before it checks its gate. The reader is not the
/// loop thread: its rare wake-ups never reach the loop.
const READER_POLL: Duration = Duration::from_millis(500);

/// Spawns the thread that reads terminal events and forwards them to the loop.
pub fn spawn_reader<M: Send + 'static>(
    w: Waker<M>,
    gate: ReaderGate,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    use ratatui::crossterm::event;
    std::thread::Builder::new()
        .name("neil-tui-input".into())
        .spawn(move || {
            while !gate.stop.load(Ordering::SeqCst) {
                if gate.paused.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                match event::poll(READER_POLL) {
                    Ok(true) => match event::read() {
                        Ok(ev) => {
                            if let Some(i) = from_event(ev)
                                && !w.input(i)
                            {
                                return;
                            }
                        }
                        Err(_) => return,
                    },
                    Ok(false) => {}
                    Err(_) => return,
                }
            }
        })
}
