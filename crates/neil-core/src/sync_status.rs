//! Last outcome of each polled source, for the footer's source ages (UI redesign round 3,
//! WP8). Process-wide and in memory: the source loop records, the window reads. No I/O.
use std::{collections::BTreeMap, sync::Mutex};

/// One source's last good read and, when the newest read failed, why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceAge {
    pub id: String,
    /// Unix seconds of the last good read (`None`: none yet).
    pub ok_at: Option<i64>,
    /// The newest read failed: when and the (already redacted) reason.
    pub failed: Option<(i64, String)>,
}

static REG: Mutex<BTreeMap<String, SourceAge>> = Mutex::new(BTreeMap::new());

fn with<R>(f: impl FnOnce(&mut BTreeMap<String, SourceAge>) -> R) -> R {
    f(&mut REG.lock().unwrap_or_else(|e| e.into_inner()))
}

/// A read of `id` succeeded at `at`.
pub fn ok(id: &str, at: i64) {
    with(|m| {
        let e = m.entry(id.to_string()).or_insert_with(|| SourceAge {
            id: id.to_string(),
            ok_at: None,
            failed: None,
        });
        e.ok_at = Some(at);
        e.failed = None;
    });
}

/// A read of `id` failed at `at` (Neil backs off). `why` must already be redacted.
pub fn failed(id: &str, at: i64, why: &str) {
    with(|m| {
        m.entry(id.to_string())
            .or_insert_with(|| SourceAge {
                id: id.to_string(),
                ok_at: None,
                failed: None,
            })
            .failed = Some((at, why.to_string()));
    });
}

/// All sources, by id.
pub fn snapshot() -> Vec<SourceAge> {
    with(|m| m.values().cloned().collect())
}

/// How the footer shows a source age.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Quiet,
    /// Older than [`STALE_SECS`].
    Stale,
    /// The newest read failed (back-off).
    Failed,
}

/// A source age turns yellow after this long (round 3 WP8).
pub const STALE_SECS: i64 = 300;

/// The footer text and tone of one source at `now`: "cloud now", "cloud 7m",
/// "cloud: rate limit reached".
pub fn label(s: &SourceAge, now: i64) -> (String, Tone) {
    if let Some((_, why)) = &s.failed {
        let why: String = why.chars().take(48).collect();
        return (format!("{}: {why}", s.id), Tone::Failed);
    }
    match s.ok_at {
        None => (format!("{} …", s.id), Tone::Quiet),
        Some(at) => {
            let age = (now - at).max(0);
            let text = if age < 60 {
                "now".to_string()
            } else if age < 3600 {
                format!("{}m", age / 60)
            } else {
                format!("{}h", age / 3600)
            };
            let tone = if age > STALE_SECS {
                Tone::Stale
            } else {
                Tone::Quiet
            };
            (format!("{} {text}", s.id), tone)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ok_clears_failure_and_labels_by_age() {
        ok("t-src", 1000);
        failed("t-src", 1100, "rate limit reached");
        let s = snapshot().into_iter().find(|s| s.id == "t-src").unwrap();
        assert_eq!(label(&s, 1100).1, Tone::Failed);
        ok("t-src", 1200);
        let s = snapshot().into_iter().find(|s| s.id == "t-src").unwrap();
        assert_eq!(label(&s, 1230), ("t-src now".into(), Tone::Quiet));
        assert_eq!(label(&s, 1200 + 420), ("t-src 7m".into(), Tone::Stale));
    }
}
