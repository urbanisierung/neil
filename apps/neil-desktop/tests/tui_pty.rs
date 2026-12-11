//! TUI plan 0.10: `neil demo` in a pseudo-terminal opens the TUI, shows the shell, quits on
//! Ctrl+Q with exit code 0 and leaves the terminal as it found it. Demo data only; HOME and
//! the XDG dirs point at a throwaway dir.
#![cfg(all(unix, feature = "tui"))]

use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::io::{Read, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn run_demo(cols: u16, rows: u16) {
    let home = tempfile::tempdir().unwrap();
    let pty = native_pty_system()
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_neil"));
    cmd.arg("demo");
    cmd.env_clear();
    cmd.env("PATH", std::env::var_os("PATH").unwrap_or_default());
    cmd.env("TERM", "xterm-256color");
    cmd.env("HOME", home.path());
    for k in [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
    ] {
        cmd.env(k, home.path());
    }
    let mut child = pty.slave.spawn_command(cmd).unwrap();
    drop(pty.slave);
    let mut reader = pty.master.try_clone_reader().unwrap();
    let mut writer = pty.master.take_writer().unwrap();
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut b = [0u8; 8192];
        while let Ok(n) = reader.read(&mut b) {
            if n == 0 || tx.send(b[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut out = Vec::new();
    let wait_for = |out: &mut Vec<u8>,
                    writer: &mut Box<dyn Write + Send>,
                    needle: &[u8],
                    within: Duration|
     -> bool {
        let end = Instant::now() + within;
        while Instant::now() < end {
            if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(50)) {
                out.extend_from_slice(&chunk);
                // crossterm asks for the cursor position (kitty probe): answer like a terminal
                if chunk.windows(4).any(|w| w == b"\x1b[6n") {
                    let _ = writer.write_all(b"\x1b[1;1R");
                }
                if chunk.windows(3).any(|w| w == b"\x1b[c") {
                    let _ = writer.write_all(b"\x1b[?6c");
                }
            }
            if out.windows(needle.len()).any(|w| w == needle) {
                return true;
            }
        }
        false
    };
    assert!(
        wait_for(
            &mut out,
            &mut writer,
            b"Ctrl+K menu",
            Duration::from_secs(30)
        ),
        "no shell at {cols}x{rows}: {}",
        String::from_utf8_lossy(&out)
    );
    let start = out.len();
    writer.write_all(b"\x11").unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        assert!(Instant::now() < end, "neil did not quit on Ctrl+Q");
        if let Ok(c) = rx.recv_timeout(Duration::from_millis(50)) {
            out.extend_from_slice(&c);
        }
    };
    while let Ok(c) = rx.recv_timeout(Duration::from_millis(200)) {
        out.extend_from_slice(&c);
    }
    assert!(status.success(), "exit {status:?}");
    let tail = String::from_utf8_lossy(&out[start..]);
    for seq in ["\x1b[?1049l", "\x1b[?2004l", "\x1b[?1000l", "\x1b[?25h"] {
        assert!(tail.contains(seq), "{seq:?} not restored: {tail:?}");
    }
}

#[test]
fn demo_opens_and_quits_cleanly_at_200x60() {
    run_demo(200, 60);
}

#[test]
fn demo_opens_and_quits_cleanly_at_80x24() {
    run_demo(80, 24);
}
