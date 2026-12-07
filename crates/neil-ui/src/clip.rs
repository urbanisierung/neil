//! System clipboard through an external helper, argv only: no shell, the text goes to the
//! helper's stdin, never into an argument, a log or an error message. No clipboard crate is
//! available offline, and winit exposes none.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// `(program, args)` candidates, best first for the session type.
pub fn candidates(wayland: bool) -> Vec<(&'static str, &'static [&'static str])> {
    let wl: (&str, &[&str]) = ("wl-copy", &[]);
    let x = [
        ("xclip", &["-selection", "clipboard", "-in"][..]),
        ("xsel", &["--clipboard", "--input"][..]),
    ];
    let mac: (&str, &[&str]) = ("pbcopy", &[]);
    let mut v = vec![];
    if wayland {
        v.push(wl);
    }
    v.extend(x);
    if !wayland {
        v.push(wl);
    }
    v.push(mac);
    v
}

/// The first candidate `exists` accepts.
pub fn choose(
    wayland: bool,
    exists: &dyn Fn(&str) -> bool,
) -> Option<(&'static str, &'static [&'static str])> {
    candidates(wayland).into_iter().find(|(p, _)| exists(p))
}

/// The helper's absolute path, searched in absolute PATH entries only (a relative or empty
/// entry would mean "the current directory": never executed).
pub fn resolve(prog: &str, path: &std::ffi::OsStr) -> Option<std::path::PathBuf> {
    std::env::split_paths(path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(prog))
        .find(|f| f.is_file())
}

fn on_path(prog: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| resolve(prog, &p).is_some())
}

/// How long a clipboard helper may take before it is given up (copy: to take the text;
/// paste: to print it). A stuck helper never holds a caller longer than this.
pub const HELPER_TIMEOUT: Duration = Duration::from_secs(2);

/// The copy helper for this session, or the error to show.
fn copy_helper() -> Result<(&'static str, &'static [&'static str], PathBuf), String> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    let Some((prog, args)) = choose(wayland, &on_path) else {
        return Err("no clipboard helper found (install wl-clipboard or xclip)".into());
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    let exe = resolve(prog, &path).ok_or_else(|| format!("could not start {prog}"))?;
    Ok((prog, args, exe))
}

/// Put `text` on the clipboard without waiting: safe on the UI thread. Only a missing
/// helper is reported here; the helper runs on a detached thread ([`copy_wait`]) and a later
/// failure goes to stderr (the helper's name only, never the text).
pub fn copy(text: &str) -> Result<(), String> {
    let (prog, args, exe) = copy_helper()?;
    let text = zeroize::Zeroizing::new(text.to_string());
    std::thread::Builder::new()
        .name("neil-clip-copy".into())
        .spawn(move || {
            if let Err(e) = copy_with(prog, &exe, args, &text, HELPER_TIMEOUT) {
                eprintln!("neil: clipboard: {e}");
            }
        })
        .map(|_| ())
        .map_err(|_| "could not start the clipboard thread".to_string())
}

/// Put `text` on the clipboard and wait (at most about [`HELPER_TIMEOUT`]) for the helper's
/// verdict. Blocks: call it from `spawn_blocking`, never from the UI thread. The error says
/// only which helper failed, never the text.
pub fn copy_wait(text: &str) -> Result<(), String> {
    let (prog, args, exe) = copy_helper()?;
    copy_with(prog, &exe, args, text, HELPER_TIMEOUT)
}

/// Run `exe args` with `text` on its stdin. The write runs on its own thread, so a helper
/// that never reads cannot block the caller past `timeout`; such a helper is killed.
fn copy_with(
    prog: &str,
    exe: &Path,
    args: &[&str],
    text: &str,
    timeout: Duration,
) -> Result<(), String> {
    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| format!("could not start {prog}"))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| format!("{prog}: no stdin"))?;
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let data = zeroize::Zeroizing::new(text.as_bytes().to_vec());
    std::thread::spawn(move || {
        // Closing stdin (the drop) ends the input.
        let ok = stdin.write_all(&data).is_ok();
        drop(stdin);
        let _ = tx.send(ok);
    });
    let start = Instant::now();
    match rx.recv_timeout(timeout) {
        Ok(true) => {}
        Ok(false) | Err(_) => {
            // Killing the helper closes the pipe, which ends a stuck writer thread.
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{prog} did not take the text"));
        }
    }
    // The helpers keep serving the selection from a forked process, so only a bounded
    // wait; a slow one is left running.
    while start.elapsed() < timeout {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(()),
            Ok(Some(_)) => return Err(format!("{prog} failed")),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => break,
        }
    }
    // Still running: reap it when it ends, so it never stays a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// `(program, args)` that print the clipboard, best first for the session type.
pub fn paste_candidates(wayland: bool) -> Vec<(&'static str, &'static [&'static str])> {
    let wl: (&str, &[&str]) = ("wl-paste", &["--no-newline"]);
    let x = [
        ("xclip", &["-selection", "clipboard", "-out"][..]),
        ("xsel", &["--clipboard", "--output"][..]),
    ];
    let mut v = vec![];
    if wayland {
        v.push(wl);
    }
    v.extend(x);
    if !wayland {
        v.push(wl);
    }
    v.push(("pbpaste", &[]));
    v
}

/// The clipboard's text (for pasting a token into the integrations hub), in a buffer that
/// is wiped when dropped. At most 8 KiB; the error never contains clipboard content.
pub fn paste() -> Result<zeroize::Zeroizing<String>, String> {
    paste_max(8 * 1024)
}

/// Largest paste into a session's terminal.
pub const TERM_PASTE_MAX: u64 = 512 * 1024;

/// [`paste`] with another size cap (bytes; longer clipboard text is cut there, at a
/// character boundary).
pub fn paste_max(max: u64) -> Result<zeroize::Zeroizing<String>, String> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    let path = std::env::var_os("PATH").unwrap_or_default();
    let Some((prog, args)) = paste_candidates(wayland)
        .into_iter()
        .find(|(p, _)| on_path(p))
    else {
        return Err("no clipboard helper found (install wl-clipboard or xclip)".into());
    };
    let exe = resolve(prog, &path).ok_or_else(|| format!("could not start {prog}"))?;
    let buf = paste_with(prog, &exe, args, max, HELPER_TIMEOUT)?;
    text_of(&buf)
}

/// `(program, args)` that print the clipboard's image as PNG, best first.
pub fn image_candidates(wayland: bool) -> Vec<(&'static str, &'static [&'static str])> {
    let wl: (&str, &[&str]) = ("wl-paste", &["--no-newline", "--type", "image/png"]);
    let x: (&str, &[&str]) = (
        "xclip",
        &["-selection", "clipboard", "-t", "image/png", "-out"],
    );
    let mut v = if wayland { vec![wl, x] } else { vec![x, wl] };
    v.push(("pngpaste", &["-"]));
    v
}

/// The clipboard's image as PNG bytes (at most `max`), `Ok(None)` when it holds no image
/// (or no image helper is installed: the caller then pastes text). Blocking: call it on a
/// blocking thread.
pub fn paste_image(max: u64) -> Result<Option<Vec<u8>>, String> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    let path = std::env::var_os("PATH").unwrap_or_default();
    let Some((prog, args)) = image_candidates(wayland)
        .into_iter()
        .find(|(p, _)| on_path(p))
    else {
        return Ok(None);
    };
    let exe = resolve(prog, &path).ok_or_else(|| format!("could not start {prog}"))?;
    let buf = paste_with(prog, &exe, args, max + 1, HELPER_TIMEOUT)?;
    if !crate::attach::is_png(&buf) {
        return Ok(None);
    }
    if buf.len() as u64 > max {
        return Err("the image on the clipboard is too large to attach".into());
    }
    Ok(Some(buf.to_vec()))
}

/// Run `exe args` and read at most `max` bytes of its output, for at most `timeout`; a
/// helper that does not finish in time is killed (no stuck caller, no leaked thread past
/// the helper's end). The buffer is wiped when dropped.
fn paste_with(
    prog: &str,
    exe: &Path,
    args: &[&str],
    max: u64,
    timeout: Duration,
) -> Result<zeroize::Zeroizing<Vec<u8>>, String> {
    use std::io::Read;
    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| format!("could not start {prog}"))?;
    let mut out = child
        .stdout
        .take()
        .ok_or_else(|| format!("{prog}: no stdout"))?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = zeroize::Zeroizing::new(Vec::with_capacity(256));
        let r = (&mut out).take(max).read_to_end(&mut buf).map(|_| ());
        let _ = tx.send(r.map(|()| buf));
    });
    let r = rx.recv_timeout(timeout);
    // Done or not: the helper goes (a kill also ends a reader stuck on its pipe).
    let _ = child.kill();
    let _ = child.wait();
    match r {
        Ok(Ok(buf)) => Ok(buf),
        _ => Err(format!("{prog} did not answer")),
    }
}

/// The clipboard bytes as text.
fn text_of(buf: &[u8]) -> Result<zeroize::Zeroizing<String>, String> {
    // A cut in the middle of a character keeps the valid prefix.
    let s = match std::str::from_utf8(buf) {
        Ok(s) => s,
        Err(e) if e.error_len().is_none() => {
            std::str::from_utf8(&buf[..e.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => return Err("the clipboard holds no text".to_string()),
    };
    Ok(zeroize::Zeroizing::new(s.to_string()))
}

/// The line a history-search match sits on: by contract (`Orchestrator::vt_search`) the
/// page read at the match's `back` offset shows it on its top row. `None` for a blank row.
pub fn matched_line(page: &str) -> Option<String> {
    let l = page.lines().next()?.trim_end();
    (!l.trim().is_empty()).then(|| l.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_absolute_path_entries_resolve() {
        let d = std::env::temp_dir().join(format!("neil-clip-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("xclip"), "").unwrap();
        let abs = std::env::join_paths([d.clone()]).unwrap();
        assert_eq!(resolve("xclip", &abs), Some(d.join("xclip")));
        // relative and empty entries are skipped even when the file exists there
        let rel = std::env::join_paths(["", ".", "relative/bin"]).unwrap();
        assert_eq!(resolve("xclip", &rel), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    /// Writes a script that `/bin/sh` reads; it is never exec'd itself, so a sibling test's
    /// fork can't make the spawn fail with ETXTBSY ("text file busy").
    fn script(name: &str, body: &str) -> String {
        let d = std::env::temp_dir().join(format!("neil-clip-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join(name);
        std::fs::write(&f, format!("{body}\n")).unwrap();
        f.to_str().unwrap().to_owned()
    }

    fn sh() -> &'static Path {
        Path::new("/bin/sh")
    }

    #[cfg(unix)]
    #[test]
    fn copy_gives_up_on_a_helper_that_never_reads() {
        // 1 MiB fills any pipe; the helper sleeps instead of reading.
        let exe = script("stuck-copy", "sleep 30");
        let big = "x".repeat(1 << 20);
        let t = Instant::now();
        let r = copy_with("stuck", sh(), &[&exe], &big, Duration::from_millis(300));
        assert!(r.is_err());
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    }

    #[cfg(unix)]
    #[test]
    fn copy_reports_the_helper_verdict() {
        let ok = script("ok-copy", "cat >/dev/null");
        assert_eq!(copy_with("ok", sh(), &[&ok], "hi", HELPER_TIMEOUT), Ok(()));
        let bad = script("bad-copy", "cat >/dev/null; exit 3");
        assert!(copy_with("bad", sh(), &[&bad], "hi", HELPER_TIMEOUT).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn paste_gives_up_on_a_helper_that_never_ends() {
        let exe = script("stuck-paste", "printf abc; sleep 30");
        let t = Instant::now();
        let r = paste_with("stuck", sh(), &[&exe], 1024, Duration::from_millis(300));
        assert!(r.is_err());
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    }

    #[cfg(unix)]
    #[test]
    fn paste_reads_and_caps() {
        let exe = script("ok-paste", "printf 'h\\303\\251llo'");
        let b = paste_with("ok", sh(), &[&exe], 2, HELPER_TIMEOUT).unwrap();
        // "h" + half of "é": the valid prefix stays.
        assert_eq!(text_of(&b).unwrap().as_str(), "h");
        let b = paste_with("ok", sh(), &[&exe], 64, HELPER_TIMEOUT).unwrap();
        assert_eq!(text_of(&b).unwrap().as_str(), "héllo");
    }
}
