//! The UI loop thread guard (TUI plan H3): the loop thread only receives, reduces, builds the
//! view and draws. Storage, processes and the network run elsewhere and answer as messages.
//!
//! The loop marks its thread with [`mark`]; storage and the command runner call
//! [`assert_off`] at their entry points. Debug builds (and so every test) panic when a
//! blocking call reaches the marked thread; release builds compile the check away.

use std::cell::Cell;

thread_local! {
    static UI: Cell<bool> = const { Cell::new(false) };
}

/// Marks (or unmarks) the current thread as the UI loop thread.
pub fn mark(on: bool) {
    UI.with(|c| c.set(on));
}

/// Whether the current thread is the UI loop thread.
pub fn is_ui() -> bool {
    UI.with(Cell::get)
}

/// Debug builds: panics when called on the UI loop thread. `what` names the blocking call.
#[inline]
#[track_caller]
pub fn assert_off(what: &str) {
    if cfg!(debug_assertions) && is_ui() {
        panic!("{what} called on the UI loop thread (plan H3: run it as a job)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_marked_thread_trips() {
        assert_off("storage");
        mark(true);
        let r = std::panic::catch_unwind(|| assert_off("storage"));
        mark(false);
        assert!(r.is_err() == cfg!(debug_assertions));
        std::thread::spawn(|| assert_off("storage")).join().unwrap();
    }
}
