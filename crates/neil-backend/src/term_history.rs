//! Terminal history on disk: the raw PTY output of an embedded terminal, kept so the tail can be
//! restored when the terminal is reopened. The bytes stay local (never logged or traced) and the
//! files are private (dir 0700, files 0600 on unix). Neil reads no token; errors carry no content.
//!
//! Layout: `<data_dir>/term-history/<key>.log` plus the rotated `<key>.log.1`. The current file
//! rotates when it would pass `cap / 2`, so a terminal holds at most `cap` bytes (+ one write).
//!
//! Blocking (std fs): call it from a reader thread or `spawn_blocking`.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

/// Default bytes kept on disk per terminal.
pub const DEFAULT_CAP: u64 = 2 * 1024 * 1024;
/// A cut tail drops its first partial line when a `\n` shows up within this many bytes.
const RESYNC_WINDOW: usize = 4096;
const DIR: &str = "term-history";
const MAX_KEY: usize = 96;

/// The file key of a session's terminal, or `None` when the session id has nothing usable.
/// Characters outside `[A-Za-z0-9_.-]` become `_`; the result is bounded and never starts with a
/// dot or holds `..`.
pub fn key(session: &str, term: u8) -> Option<String> {
    let suffix = format!("-t{term}");
    let mut base: String = session
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    while base.contains("..") {
        base = base.replace("..", ".");
    }
    let base = base.trim_start_matches('.');
    let take = MAX_KEY - suffix.len();
    let base: String = base.chars().take(take).collect();
    if base.is_empty() {
        return None;
    }
    let k = format!("{base}{suffix}");
    valid_key(&k).then_some(k)
}

fn valid_key(k: &str) -> bool {
    !k.is_empty()
        && k.len() <= MAX_KEY
        && !k.starts_with('.')
        && !k.contains("..")
        && k.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

fn check(k: &str) -> io::Result<()> {
    if valid_key(k) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid history key",
        ))
    }
}

fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join(DIR)
}

fn paths(data_dir: &Path, k: &str) -> (PathBuf, PathBuf) {
    let d = dir(data_dir);
    (d.join(format!("{k}.log")), d.join(format!("{k}.log.1")))
}

fn ensure_dir(data_dir: &Path) -> io::Result<PathBuf> {
    let d = dir(data_dir);
    fs::create_dir_all(&d)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&d, fs::Permissions::from_mode(0o700))?;
    }
    Ok(d)
}

/// Opens for append, 0600 (a pre-existing wider file is narrowed too).
fn open_private(p: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let f = o.open(p)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    Ok(f)
}

/// An open history file of one terminal.
pub struct TermHistory {
    cur: PathBuf,
    old: PathBuf,
    half: u64,
    size: u64,
    out: Option<BufWriter<File>>,
}

impl TermHistory {
    /// Opens (creating the private dir and file) the history `key` under `data_dir`, keeping at
    /// most `cap` bytes.
    pub fn open(data_dir: &Path, key: &str, cap: u64) -> io::Result<Self> {
        check(key)?;
        ensure_dir(data_dir)?;
        let (cur, old) = paths(data_dir, key);
        let f = open_private(&cur)?;
        let size = f.metadata()?.len();
        Ok(Self {
            cur,
            old,
            half: (cap / 2).max(1),
            size,
            out: Some(BufWriter::new(f)),
        })
    }

    /// Buffered append; rotates first when the file would pass `cap / 2`.
    pub fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        if self.size > 0 && self.size + bytes.len() as u64 > self.half {
            self.rotate()?;
        }
        if let Some(o) = self.out.as_mut() {
            o.write_all(bytes)?;
        }
        self.size += bytes.len() as u64;
        Ok(())
    }

    /// Writes buffered bytes to the file.
    pub fn flush(&mut self) -> io::Result<()> {
        match self.out.as_mut() {
            Some(o) => o.flush(),
            None => Ok(()),
        }
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.flush()?;
        self.out = None;
        fs::rename(&self.cur, &self.old)?;
        self.out = Some(BufWriter::new(open_private(&self.cur)?));
        self.size = 0;
        Ok(())
    }
}

impl Drop for TermHistory {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

fn read_last(p: &Path, max: u64) -> io::Result<(Vec<u8>, bool)> {
    let mut f = match File::open(p) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), false)),
        Err(e) => return Err(e),
    };
    let len = f.metadata()?.len();
    let cut = len > max;
    if cut {
        f.seek(SeekFrom::Start(len - max))?;
    }
    let mut v = Vec::new();
    f.take(max).read_to_end(&mut v)?;
    Ok((v, cut))
}

/// The last `max` bytes of `.log.1` + `.log` (missing files give an empty vec). When the tail was
/// cut, it starts after the first `\n` within its first 4 KiB, so a restore never begins in the
/// middle of an escape sequence (no `\n` there: the cut tail is returned as is).
pub fn tail(data_dir: &Path, key: &str, max: usize) -> io::Result<Vec<u8>> {
    check(key)?;
    let (cur, old) = paths(data_dir, key);
    let (mut b, cut_cur) = read_last(&cur, max as u64)?;
    let mut cut = cut_cur;
    if b.len() < max {
        let (mut a, cut_old) = read_last(&old, (max - b.len()) as u64)?;
        cut = cut_old;
        a.append(&mut b);
        b = a;
    }
    if cut {
        let w = b.len().min(RESYNC_WINDOW);
        if let Some(i) = b[..w].iter().position(|&c| c == b'\n') {
            b.drain(..=i);
        }
    }
    Ok(b)
}

/// Deletes the history of `key` (missing files are fine).
pub fn remove(data_dir: &Path, key: &str) -> io::Result<()> {
    check(key)?;
    let (cur, old) = paths(data_dir, key);
    for p in [cur, old] {
        match fs::remove_file(p) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Deletes the oldest files (by mtime) until the history dir holds at most `total_cap` bytes;
/// returns the bytes removed.
pub fn prune_total(data_dir: &Path, total_cap: u64) -> io::Result<u64> {
    let rd = match fs::read_dir(dir(data_dir)) {
        Ok(r) => r,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut files = Vec::new();
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.is_file() {
            let t = m.modified().unwrap_or(std::time::UNIX_EPOCH);
            files.push((t, e.path(), m.len()));
        }
    }
    files.sort();
    let mut total: u64 = files.iter().map(|f| f.2).sum();
    let mut removed = 0;
    for (_, p, len) in files {
        if total <= total_cap {
            break;
        }
        if fs::remove_file(&p).is_ok() {
            total -= len;
            removed += len;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total(d: &Path, k: &str) -> u64 {
        let (a, b) = paths(d, k);
        [a, b]
            .iter()
            .filter_map(|p| fs::metadata(p).ok())
            .map(|m| m.len())
            .sum()
    }

    #[test]
    fn reopen_shows_tail() {
        let d = tempfile::tempdir().unwrap();
        let mut h = TermHistory::open(d.path(), "s-t0", DEFAULT_CAP).unwrap();
        h.append(b"hello\n").unwrap();
        h.append(b"world\n").unwrap();
        drop(h);
        assert_eq!(tail(d.path(), "s-t0", 1000).unwrap(), b"hello\nworld\n");
        assert_eq!(tail(d.path(), "s-t0", 1000).unwrap().len(), 12);
        assert!(tail(d.path(), "none", 10).unwrap().is_empty());
    }

    #[test]
    fn cap_holds_and_newest_kept() {
        let d = tempfile::tempdir().unwrap();
        let mut h = TermHistory::open(d.path(), "k", 1000).unwrap();
        for i in 0..500u32 {
            h.append(format!("line {i:04}\n").as_bytes()).unwrap();
            h.flush().unwrap();
            assert!(total(d.path(), "k") <= 1000 + 10);
        }
        drop(h);
        let t = tail(d.path(), "k", 100_000).unwrap();
        assert!(t.ends_with(b"line 0499\n"));
        assert!(t.len() > 400);
    }

    #[test]
    fn cut_tail_starts_after_newline() {
        let d = tempfile::tempdir().unwrap();
        let mut h = TermHistory::open(d.path(), "k", DEFAULT_CAP).unwrap();
        h.append(b"aaaa\x1b[31mbb\nrest\n").unwrap();
        drop(h);
        // Cut lands inside the escape sequence.
        assert_eq!(tail(d.path(), "k", 12).unwrap(), b"rest\n");
        // Not cut: whole content.
        assert_eq!(tail(d.path(), "k", 100).unwrap(), b"aaaa\x1b[31mbb\nrest\n");
    }

    #[test]
    fn tail_spans_rotation() {
        let d = tempfile::tempdir().unwrap();
        let mut h = TermHistory::open(d.path(), "k", 20).unwrap();
        h.append(b"0123456789").unwrap();
        h.append(b"abcdefghij").unwrap();
        drop(h);
        assert_eq!(tail(d.path(), "k", 100).unwrap(), b"0123456789abcdefghij");
    }

    #[cfg(unix)]
    #[test]
    fn private_modes() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join(DIR);
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("k.log");
        fs::write(&f, b"x").unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(0o644)).unwrap();
        let mut h = TermHistory::open(d.path(), "k", 20).unwrap();
        h.append(b"0123456789abcdefghij").unwrap();
        h.append(b"more").unwrap();
        drop(h);
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&f), 0o600);
        assert_eq!(mode(&dir.join("k.log.1")), 0o600);
    }

    #[test]
    fn keys_validated() {
        let d = tempfile::tempdir().unwrap();
        for bad in ["", ".x", "a..b", "a/b", "a b", &"x".repeat(97)] {
            let e = TermHistory::open(d.path(), bad, 10).err().unwrap();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
            assert_eq!(
                tail(d.path(), bad, 1).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
            assert!(remove(d.path(), bad).is_err());
        }
        assert_eq!(key("abc", 2).as_deref(), Some("abc-t2"));
        let k = key("../a/b c", 0).unwrap();
        assert!(valid_key(&k));
        assert!(key("", 0).is_none());
        assert!(key("...", 0).is_none());
        assert!(valid_key(&key(&"y".repeat(500), 255).unwrap()));
    }

    #[test]
    fn prune_removes_oldest() {
        let d = tempfile::tempdir().unwrap();
        for (i, k) in ["a", "b", "c"].iter().enumerate() {
            let mut h = TermHistory::open(d.path(), k, DEFAULT_CAP).unwrap();
            h.append(&[b'x'; 100]).unwrap();
            drop(h);
            let p = paths(d.path(), k).0;
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000 + i as u64);
            File::options()
                .write(true)
                .open(p)
                .unwrap()
                .set_modified(t)
                .unwrap();
        }
        assert_eq!(prune_total(d.path(), 250).unwrap(), 100);
        assert!(!paths(d.path(), "a").0.exists());
        assert!(paths(d.path(), "b").0.exists());
        assert_eq!(prune_total(d.path(), 1000).unwrap(), 0);
        assert_eq!(prune_total(d.path(), 0).unwrap(), 200);
        remove(d.path(), "a").unwrap();
    }
}
