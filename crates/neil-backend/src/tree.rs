//! Process-tree cleanup for stopped sessions. Only fixed programs, argv only.
use std::process::{Command, Stdio};

/// Every live descendant of `root` (not `root` itself), from one `ps` snapshot.
#[cfg(unix)]
pub(crate) fn descendants(root: u32) -> Vec<u32> {
    if root == 0 {
        return vec![];
    }
    let Ok(out) = Command::new("ps")
        .args(["-A", "-o", "pid=", "-o", "ppid="])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return vec![];
    };
    let pairs: Vec<(u32, u32)> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
        })
        .collect();
    children_of(root, &pairs)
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
}
