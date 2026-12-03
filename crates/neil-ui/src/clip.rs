//! System clipboard through an external helper, argv only: no shell, the text goes to the
//! helper's stdin, never into an argument, a log or an error message. No clipboard crate is
//! available offline, and winit exposes none.
use std::io::Write;
use std::process::{Command, Stdio};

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

/// Put `text` on the clipboard. The error says only which helper failed, never the text.
pub fn copy(text: &str) -> Result<(), String> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    let Some((prog, args)) = choose(wayland, &on_path) else {
        return Err("no clipboard helper found (install wl-clipboard or xclip)".into());
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    let Some(exe) = resolve(prog, &path) else {
        return Err(format!("could not start {prog}"));
    };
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
    if stdin.write_all(text.as_bytes()).is_err() {
        // Reap the helper: no zombie on a failed write.
        drop(stdin);
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("{prog} did not take the text"));
    }
    // Closing stdin ends the input. The helpers keep serving the selection from a forked
    // process, so only a bounded wait; a slow one is left running.
    drop(stdin);
    for _ in 0..40 {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(()),
            Ok(Some(_)) => return Err(format!("{prog} failed")),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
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
    use std::io::Read;
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    let path = std::env::var_os("PATH").unwrap_or_default();
    let Some((prog, args)) = paste_candidates(wayland)
        .into_iter()
        .find(|(p, _)| on_path(p))
    else {
        return Err("no clipboard helper found (install wl-clipboard or xclip)".into());
    };
    let exe = resolve(prog, &path).ok_or_else(|| format!("could not start {prog}"))?;
    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| format!("could not start {prog}"))?;
    let mut buf = zeroize::Zeroizing::new(Vec::with_capacity(256));
    let mut out = child
        .stdout
        .take()
        .ok_or_else(|| format!("{prog}: no stdout"))?;
    let r = (&mut out).take(max).read_to_end(&mut buf);
    drop(out);
    let _ = child.kill();
    let _ = child.wait();
    r.map_err(|_| format!("{prog} did not answer"))?;
    // A cut in the middle of a character keeps the valid prefix.
    let s = match std::str::from_utf8(&buf) {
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
}
