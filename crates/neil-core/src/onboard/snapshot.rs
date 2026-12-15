//! "Configure with Claude" safety net: remember a config file before an agent edits it, tell
//! whether it changed, show what changed (secret values masked) and put it back.

use super::write::{is_secret, sibling, write_atomic};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// A config file as it was before the edit. `<file>.bak` holds the same bytes (like setup).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub path: PathBuf,
    pub bak: PathBuf,
    pub sha256: String,
    pub existed: bool,
    /// The original text (lossy for non-UTF-8), kept for the diff.
    before: String,
    bytes: Vec<u8>,
}

fn hex(b: &[u8]) -> String {
    use std::fmt::Write;
    Sha256::digest(b).iter().fold(String::new(), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

fn read(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Remember `path`: hash it and, when it exists, copy it to `<file>.bak` (mode 0600).
///
/// # Errors
/// I/O failures other than "not found".
pub fn snapshot(path: &Path) -> std::io::Result<Snapshot> {
    let bytes = read(path)?;
    let bak = sibling(path, ".bak");
    if let Some(b) = &bytes {
        write_atomic(&bak, b).map_err(|e| std::io::Error::other(e.to_string()))?;
    }
    let existed = bytes.is_some();
    let bytes = bytes.unwrap_or_default();
    Ok(Snapshot {
        path: path.to_path_buf(),
        bak,
        sha256: hex(&bytes),
        existed,
        before: String::from_utf8_lossy(&bytes).into_owned(),
        bytes,
    })
}

/// The file differs from the snapshot (content, or created / deleted).
pub fn changed(s: &Snapshot) -> bool {
    match read(&s.path) {
        Ok(Some(b)) => !s.existed || hex(&b) != s.sha256,
        Ok(None) => s.existed,
        Err(_) => false,
    }
}

/// Mask the value of a `key = value` line whose key looks secret, and any `ghp_`-style token.
fn mask_line(l: &str) -> String {
    let mut out = l.to_string();
    if let Some((k, _)) = l.split_once('=')
        && is_secret(k.trim())
    {
        out = format!("{}= \"***\"", &l[..l.find('=').unwrap_or(0)]);
    }
    // Token-looking words anywhere (also inside arrays / comments).
    const PREFIXES: [&str; 6] = ["ghp_", "gho_", "ghs_", "github_pat_", "sk-", "xox"];
    for p in PREFIXES {
        while let Some(i) = out.find(p) {
            let end = out[i..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                .map_or(out.len(), |n| i + n);
            out.replace_range(i..end, "***");
        }
    }
    out
}

/// Unified-style line diff (whole file as one hunk, 2 lines of context) of the snapshot against
/// the file now; secret-like values are masked on both sides. Empty when nothing changed.
pub fn diff(s: &Snapshot) -> String {
    let now =
        String::from_utf8_lossy(&read(&s.path).ok().flatten().unwrap_or_default()).into_owned();
    let a: Vec<String> = s.before.lines().map(mask_line).collect();
    let b: Vec<String> = now.lines().map(mask_line).collect();
    unified(&a, &b, &s.path.display().to_string())
}

fn unified(a: &[String], b: &[String], name: &str) -> String {
    // LCS table.
    let (n, m) = (a.len(), b.len());
    let mut t = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if a[i] == b[j] {
                t[i + 1][j + 1] + 1
            } else {
                t[i + 1][j].max(t[i][j + 1])
            };
        }
    }
    let mut ops: Vec<(char, &str)> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            ops.push((' ', &a[i]));
            i += 1;
            j += 1;
        } else if j < m && (i == n || t[i][j + 1] >= t[i + 1][j]) {
            ops.push(('+', &b[j]));
            j += 1;
        } else {
            ops.push(('-', &a[i]));
            i += 1;
        }
    }
    if ops.iter().all(|(c, _)| *c == ' ') {
        return String::new();
    }
    // Keep changed lines and 2 lines of context around them.
    let keep: Vec<bool> = (0..ops.len())
        .map(|k| {
            let lo = k.saturating_sub(2);
            let hi = (k + 3).min(ops.len());
            ops[lo..hi].iter().any(|(c, _)| *c != ' ')
        })
        .collect();
    let mut out = format!("--- {name} (before)\n+++ {name} (now)\n");
    let mut gap = false;
    for (k, (c, l)) in ops.iter().enumerate() {
        if keep[k] {
            if gap {
                out.push_str("...\n");
                gap = false;
            }
            out.push(*c);
            out.push_str(l);
            out.push('\n');
        } else {
            gap = true;
        }
    }
    out
}

/// Put the file back exactly as it was (temp + rename), or remove it when it did not exist.
///
/// # Errors
/// I/O failures.
pub fn undo(s: &Snapshot) -> std::io::Result<()> {
    if s.existed {
        write_atomic(&s.path, &s.bytes).map_err(|e| std::io::Error::other(e.to_string()))
    } else {
        match std::fs::remove_file(&s.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn snapshot_writes_bak_and_detects_change() {
        let d = tmp();
        let p = d.path().join("neil.toml");
        std::fs::write(&p, "a = 1\n").unwrap();
        let s = snapshot(&p).unwrap();
        assert!(s.existed);
        assert_eq!(std::fs::read(&s.bak).unwrap(), b"a = 1\n");
        assert!(!changed(&s));
        std::fs::write(&p, "a = 2\n").unwrap();
        assert!(changed(&s));
        assert!(diff(&s).contains("-a = 1") && diff(&s).contains("+a = 2"));
    }

    #[test]
    fn diff_masks_secret_values() {
        let d = tmp();
        let p = d.path().join("neil.toml");
        std::fs::write(&p, "x = 1\n").unwrap();
        let s = snapshot(&p).unwrap();
        std::fs::write(
            &p,
            "x = 1\ntoken = \"hunter2\"\nnote = [\"ghp_abcdef123456\"]\n",
        )
        .unwrap();
        let t = diff(&s);
        assert!(t.contains("+token = \"***\""), "{t}");
        assert!(!t.contains("hunter2") && !t.contains("ghp_abcdef"), "{t}");
        assert!(t.contains("***"));
    }

    #[test]
    fn undo_restores_bytes() {
        let d = tmp();
        let p = d.path().join("neil.toml");
        std::fs::write(&p, "# keep\r\na = 1\n").unwrap();
        let s = snapshot(&p).unwrap();
        std::fs::write(&p, "broken").unwrap();
        undo(&s).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"# keep\r\na = 1\n");
        assert!(!changed(&s));
    }

    #[test]
    fn undo_of_new_file_removes_it() {
        let d = tmp();
        let p = d.path().join("neil.toml");
        let s = snapshot(&p).unwrap();
        assert!(!s.existed && !changed(&s) && diff(&s).is_empty());
        std::fs::write(&p, "a = 1\n").unwrap();
        assert!(changed(&s));
        undo(&s).unwrap();
        assert!(!p.exists());
    }
}
