//! Process-tree cleanup for stopped sessions. Only fixed programs, argv only.
use std::process::{Command, Stdio};

/// How long the `ps` fallback (Unix without `/proc`, e.g. macOS) may run before it is killed.
#[cfg(unix)]
const PS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Every live descendant of `root` (not `root` itself), from one process-table snapshot:
/// `/proc` on Linux (no sub-process), else `ps`, bounded by [`PS_TIMEOUT`] and killed after it.
#[cfg(unix)]
pub(crate) fn descendants(root: u32) -> Vec<u32> {
    if root == 0 {
        return vec![];
    }
    let pairs = proc_pairs().unwrap_or_else(ps_pairs);
    children_of(root, &pairs)
}

/// (pid, ppid) of every process from `/proc/<pid>/stat`; `None` when `/proc` is not there.
#[cfg(unix)]
fn proc_pairs() -> Option<Vec<(u32, u32)>> {
    let dir = std::fs::read_dir("/proc").ok()?;
    let mut out = vec![];
    for e in dir.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        // Gone in the meantime: skipped.
        let Ok(stat) = std::fs::read_to_string(e.path().join("stat")) else {
            continue;
        };
        if let Some(ppid) = stat_ppid(&stat) {
            out.push((pid, ppid));
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The parent pid from a `/proc/<pid>/stat` line: the 2nd field after the command name,
/// which is in parentheses and may itself contain spaces or `)`.
#[cfg(any(unix, test))]
pub(crate) fn stat_ppid(stat: &str) -> Option<u32> {
    let rest = &stat[stat.rfind(')')? + 1..];
    let mut it = rest.split_whitespace();
    it.next()?; // state
    it.next()?.parse().ok()
}

/// (pid, ppid) pairs from `ps`, bounded by [`PS_TIMEOUT`]; empty on any failure.
#[cfg(unix)]
fn ps_pairs() -> Vec<(u32, u32)> {
    use std::io::Read;
    let Ok(mut child) = Command::new("ps")
        .args(["-A", "-o", "pid=", "-o", "ppid="])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return vec![];
    };
    let Some(mut stdout) = child.stdout.take() else {
        return vec![];
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        let _ = tx.send(s);
    });
    let text = rx.recv_timeout(PS_TIMEOUT).unwrap_or_default();
    let _ = child.kill();
    let _ = child.wait();
    text.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
        })
        .collect()
}

#[cfg(not(unix))]
pub(crate) fn descendants(_root: u32) -> Vec<u32> {
    vec![] // taskkill /T walks the tree itself
}

/// Pure: transitive children of `root` in (pid, ppid) pairs.
pub(crate) fn children_of(root: u32, pairs: &[(u32, u32)]) -> Vec<u32> {
    let mut out = vec![];
    let mut frontier = vec![root];
    while let Some(p) = frontier.pop() {
        for &(c, pp) in pairs {
            if pp == p && c != root && !out.contains(&c) {
                out.push(c);
                frontier.push(c);
            }
        }
    }
    out
}

/// SIGTERM (or SIGKILL when `hard`) to `root`'s process group (a PTY child leads its own
/// session and group) and to every pid in `tree`.
#[cfg(unix)]
pub(crate) fn signal_tree(root: u32, tree: &[u32], hard: bool) {
    use nix::sys::signal::{Signal, kill, killpg};
    use nix::unistd::Pid;
    let sig = if hard {
        Signal::SIGKILL
    } else {
        Signal::SIGTERM
    };
    let Ok(r) = i32::try_from(root) else { return };
    if r <= 1 {
        return;
    }
    let _ = killpg(Pid::from_raw(r), sig);
    for &p in tree {
        if let Ok(p) = i32::try_from(p)
            && p > 1
        {
            let _ = kill(Pid::from_raw(p), sig);
        }
    }
}

#[cfg(windows)]
pub(crate) fn signal_tree(root: u32, _tree: &[u32], _hard: bool) {
    // At once (while the leader still exists, so /T can find its children), and again later.
    if root == 0 {
        return;
    }
    let _ = Command::new("taskkill")
        .args(["/T", "/F", "/PID", &root.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn signal_tree(_root: u32, _tree: &[u32], _hard: bool) {}

#[cfg(test)]
mod tests {
    #[test]
    fn transitive_children() {
        let pairs = [(10, 1), (11, 10), (12, 11), (13, 1), (14, 12)];
        let mut d = super::children_of(10, &pairs);
        d.sort();
        assert_eq!(d, vec![11, 12, 14]);
    }

    #[test]
    fn ppid_from_stat_with_odd_command_names() {
        assert_eq!(super::stat_ppid("42 (sh) S 7 42 42 0"), Some(7));
        assert_eq!(super::stat_ppid("42 (a) b) (c) R 9 1"), Some(9));
        assert_eq!(super::stat_ppid("garbage"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn proc_snapshot_finds_this_process_parent() {
        let pairs = super::proc_pairs().expect("/proc");
        let me = std::process::id();
        assert!(pairs.iter().any(|&(p, _)| p == me));
    }
}
