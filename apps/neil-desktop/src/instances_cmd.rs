//! Instances that know each other (docs/PROFILES.md): the heartbeat job that keeps this
//! instance's row in `<data root>/instances.db`, the gate the schedulers ask, and
//! `neil instances [--json]`.
//!
//! The registry is only ever touched on the blocking pool or a scheduler task, each
//! statement gives up after 50 ms, and a failure shows `instances: unknown`: nothing here
//! can delay a frame (H1, H16).

use crate::wire::Wire;
use neil_core::instance::{self, BEAT_MS, Peer, Slot, Snapshot};
use neil_storage::instances::{Registry, data_root, registry_path};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn now_ms() -> i64 {
    (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}

/// The registry file for the data dir of this config.
pub fn path_for(data_dir: &Path) -> PathBuf {
    registry_path(&data_root(data_dir, neil_core::config::instance()))
}

fn nonce() -> String {
    let mut b = [0u8; 12];
    if getrandom::fill(&mut b).is_err() {
        // No OS random source: pid and time still tell two starts apart.
        let t = now_ms().to_le_bytes();
        b[..8].copy_from_slice(&t);
        b[8..].copy_from_slice(&std::process::id().to_le_bytes());
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The live registry of this process: the schedulers' [`instance::Gate`].
struct Live {
    path: PathBuf,
    reg: Mutex<Option<Registry>>,
    me: Mutex<Peer>,
    w: Arc<Wire>,
}

impl Live {
    fn profile(&self) -> String {
        self.w.orchestrator.active_profile()
    }

    /// One heartbeat (BLOCKS up to 50 ms per statement: the blocking pool only). Publishes
    /// the snapshot; a failure keeps the last good rows and marks it not ok.
    fn beat(&self) {
        let now = now_ms();
        let sessions: Vec<String> = (self.w.db.list_sessions(Default::default()))
            .map(|v| {
                v.into_iter()
                    .filter(|r| self.w.orchestrator.is_live(&r.id))
                    .map(|r| r.id.to_string())
                    .collect()
            })
            .unwrap_or_default();
        // Services running here, so other instances show them as `⧉`.
        let mut sessions = sessions;
        sessions.extend(crate::services::keys());
        let me = {
            let Ok(mut m) = self.me.lock() else { return };
            m.beat_ms = now;
            m.profile = self.profile();
            m.sessions = sessions;
            m.clone()
        };
        let read = {
            let mut g = self.reg.lock().unwrap_or_else(|p| p.into_inner());
            // Deleted, or moved aside and made again by another instance: follow the file
            // all instances now share.
            if g.as_ref().is_some_and(|r| !r.same_file()) {
                *g = None;
            }
            if g.is_none() {
                *g = Registry::open(&self.path).ok();
            }
            match g.as_mut().map(|r| r.beat(&me)) {
                Some(Ok(peers)) => Some(peers),
                Some(Err(e)) => {
                    tracing::debug!("instances: {e}");
                    // Reopen on the next beat (a broken file is repaired by the open).
                    *g = None;
                    None
                }
                None => None,
            }
        };
        let last = instance::current();
        instance::publish(match read {
            Some(peers) => Snapshot {
                me: me.nonce,
                peers,
                at_ms: now,
                ok: true,
            },
            None => Snapshot {
                me: me.nonce,
                ok: false,
                ..last.map(|s| (*s).clone()).unwrap_or_default()
            },
        });
    }

    fn leave(&self) {
        let n = self.me.lock().map(|m| m.nonce.clone()).unwrap_or_default();
        let g = self.reg.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(r) = g.as_ref() {
            let _ = r.leave(&n);
        }
    }
}

impl instance::Gate for Live {
    fn is_leader(&self, profile: Option<&str>) -> bool {
        let p = profile.map_or_else(|| self.profile(), str::to_string);
        instance::current().is_none_or(|s| s.is_leader(&p, now_ms()))
    }

    fn slot(&self, profile: &str, key: &str, due_ms: i64) -> Slot {
        let now = now_ms();
        let snap = instance::current()
            .map(|s| (*s).clone())
            .unwrap_or_default();
        // Never wait for a heartbeat that holds the registry (a slow disk): ask again on the
        // next tick, or run alone when the registry has not been read for a while.
        let g = match self.reg.try_lock() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                return if snap.known(now) {
                    Slot::Wait
                } else {
                    Slot::Run
                };
            }
        };
        match g.as_ref() {
            Some(r) => neil_storage::instances::slot(r, &snap, profile, key, due_ms, now),
            // Never opened: Neil runs alone, as before instances knew each other.
            None if !snap.known(now) => Slot::Run,
            None => Slot::Wait,
        }
    }
}

/// Joins the registry: the first heartbeat (off the loop), the gate for the schedulers,
/// then a heartbeat every [`BEAT_MS`] until `stop`, when the row is removed. Call before
/// the schedulers start so they ask a registry that has been read once.
pub async fn start(w: &Arc<Wire>, stop: CancellationToken) {
    let started = now_ms();
    let live = Arc::new(Live {
        path: path_for(&crate::wire::data_dir(&w.cfg)),
        reg: Mutex::new(None),
        me: Mutex::new(Peer {
            nonce: nonce(),
            name: instance::display_name(neil_core::config::instance()),
            profile: w.orchestrator.active_profile(),
            pid: std::process::id(),
            started_ms: started,
            beat_ms: started,
            sessions: vec![],
        }),
        w: w.clone(),
    });
    let first = live.clone();
    // A hung disk never holds back the rest of start-up: after 1 s the schedulers start
    // without a snapshot (they run alone until the first good read).
    let beat = tokio::task::spawn_blocking(neil_core::task::blocking(move || first.beat()));
    let _ = tokio::time::timeout(Duration::from_secs(1), beat).await;
    instance::install(live.clone());
    tokio::spawn(neil_core::task::boxed(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(BEAT_MS as u64));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        tick.tick().await;
        loop {
            tokio::select! {
                _ = stop.cancelled() => {
                    let l = live.clone();
                    let _ = tokio::task::spawn_blocking(neil_core::task::blocking(move || l.leave())).await;
                    return;
                }
                _ = tick.tick() => {}
            }
            let l = live.clone();
            let _ = tokio::task::spawn_blocking(neil_core::task::blocking(move || l.beat())).await;
        }
    }));
}

/// One line per instance for `neil instances`.
fn rows(peers: &[Peer], now: i64) -> Vec<serde_json::Value> {
    let snap = Snapshot {
        me: String::new(),
        peers: peers.to_vec(),
        at_ms: now,
        ok: true,
    };
    peers
        .iter()
        .map(|p| {
            serde_json::json!({
                "name": p.name,
                "profile": p.profile,
                "pid": p.pid,
                "started_ms": p.started_ms,
                "beat_ms": p.beat_ms,
                "leads": snap.leads(p, now),
                "sessions": p.sessions,
            })
        })
        .collect()
}

/// The table `neil instances` prints.
pub fn render(peers: &[Peer], now: i64) -> String {
    if peers.is_empty() {
        return "no Neil instance is running\n".into();
    }
    let rows = rows(peers, now);
    let cell = |v: &serde_json::Value, k: &str| match &v[k] {
        serde_json::Value::Array(a) if k == "leads" => {
            let s: Vec<&str> = a.iter().filter_map(|x| x.as_str()).collect();
            if s.is_empty() {
                "-".into()
            } else {
                s.join(",")
            }
        }
        serde_json::Value::Array(a) => a.len().to_string(),
        serde_json::Value::String(s) => s.clone(),
        x => x.to_string(),
    };
    let head = ["name", "profile", "pid", "leads", "sessions"];
    let mut table: Vec<Vec<String>> = vec![head.iter().map(|h| h.to_uppercase()).collect()];
    table.extend(
        rows.iter()
            .map(|r| head.iter().map(|k| cell(r, k)).collect()),
    );
    let w: Vec<usize> = (0..head.len())
        .map(|i| {
            table
                .iter()
                .map(|r| r[i].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    table
        .iter()
        .map(|r| {
            let l: Vec<String> = r.iter().zip(&w).map(|(c, w)| format!("{c:<w$}")).collect();
            format!("{}\n", l.join("  ").trim_end())
        })
        .collect()
}

/// `neil instances [--json]`: read only. A missing registry is "none running" and is not
/// created; an unreadable one is `instances: unknown` and exit 1.
pub fn run(data_dir: &Path, json: bool) -> ExitCode {
    let p = path_for(data_dir);
    let now = now_ms();
    let peers = if p.exists() {
        match Registry::open_read_only(&p).and_then(|r| r.peers(now)) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("instances: unknown ({e})");
                return ExitCode::FAILURE;
            }
        }
    } else {
        vec![]
    };
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&rows(&peers, now)).unwrap_or_default()
        );
    } else {
        print!("{}", render(&peers, now));
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, profile: &str, started: i64) -> Peer {
        Peer {
            nonce: name.into(),
            name: name.into(),
            profile: profile.into(),
            pid: 7,
            started_ms: started,
            beat_ms: 100,
            sessions: vec!["s1".into()],
        }
    }

    #[test]
    fn table_names_leaders_and_counts_sessions() {
        let v = vec![
            p("work", "work", 1),
            p("b", "work", 2),
            p("home", "home", 3),
        ];
        let t = render(&v, 100);
        assert_eq!(
            t,
            "NAME  PROFILE  PID  LEADS  SESSIONS\n\
             work  work     7    work   1\n\
             b     work     7    -      1\n\
             home  home     7    home   1\n"
        );
        assert_eq!(render(&[], 0), "no Neil instance is running\n");
        let j = rows(&v, 100);
        assert_eq!(j[0]["leads"], serde_json::json!(["work"]));
        assert_eq!(j[1]["sessions"], serde_json::json!(["s1"]));
    }

    #[test]
    fn nonces_differ_per_start() {
        assert_ne!(nonce(), nonce());
        assert_eq!(nonce().len(), 24);
    }
}
