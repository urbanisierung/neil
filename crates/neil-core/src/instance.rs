//! Instance awareness (docs/PROFILES.md, "Instances that know each other"): what one Neil
//! knows of the other Neils that run on this machine, and the leader rule.
//!
//! Pure model plus one process-wide gate. The registry file itself lives in
//! `neil-storage` (`instances`); the desktop app installs a [`Gate`] that reads it on a job.
//! Every check here is in memory: nothing in this module touches a file or waits.

use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, OnceLock};

/// How often an instance writes its heartbeat.
pub const BEAT_MS: i64 = 5_000;
/// A row whose heartbeat is older than this is dead (and a snapshot this old is unknown).
pub const DEAD_MS: i64 = 20_000;
/// The longest any registry read or write waits for a lock (H16).
pub const BUSY_MS: u64 = 50;
/// How long a follower keeps an unclaimed slot due. Longer than a takeover (dead time,
/// one heartbeat, one tick), so a dead leader's slot is still run; once past, the live
/// leader has decided it (run, or skipped by its policy) and the follower moves on.
pub const FOLLOW_MS: i64 = 60_000;
/// The name shown for an instance started without `--instance`.
pub const MAIN: &str = "main";

/// One running Neil, as its row in the registry says. No secret is ever stored here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peer {
    /// Random per start: a reused pid never passes for the old process.
    pub nonce: String,
    /// `--instance` name, or [`MAIN`].
    pub name: String,
    /// The profile new sessions of that instance run under.
    pub profile: String,
    pub pid: u32,
    /// Unix ms of the start: the oldest live instance leads.
    pub started_ms: i64,
    /// Unix ms of the last heartbeat.
    pub beat_ms: i64,
    /// Session ids whose terminal this instance hosts now.
    pub sessions: Vec<String>,
}

impl Peer {
    /// Its heartbeat is recent enough at `now_ms`.
    pub fn alive(&self, now_ms: i64) -> bool {
        now_ms - self.beat_ms <= DEAD_MS
    }

    fn seniority(&self) -> (i64, &str) {
        (self.started_ms, self.nonce.as_str())
    }
}

/// The leader of `profile` at `now_ms`: the oldest live instance that runs `profile`; when
/// none does, the oldest live instance at all (so a schedule of a profile no instance runs
/// still fires exactly once). `None` only when no row is alive.
pub fn leader<'a>(peers: &'a [Peer], profile: &str, now_ms: i64) -> Option<&'a Peer> {
    let live = || peers.iter().filter(move |p| p.alive(now_ms));
    live()
        .filter(|p| p.profile == profile)
        .min_by(|a, b| a.seniority().cmp(&b.seniority()))
        .or_else(|| live().min_by(|a, b| a.seniority().cmp(&b.seniority())))
}

/// What one instance read from the registry at its last heartbeat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// The nonce of this instance.
    pub me: String,
    /// The live rows read, this instance included.
    pub peers: Vec<Peer>,
    /// Unix ms of the last good read (0: never).
    pub at_ms: i64,
    /// The last heartbeat read and wrote the registry. A failed one keeps the rows of the
    /// last good read (for [`DEAD_MS`]) but shows `instances: unknown`.
    pub ok: bool,
}

impl Snapshot {
    /// The registry was read lately (within [`DEAD_MS`]): the leader rule holds. A single
    /// failed heartbeat does not change who leads.
    pub fn known(&self, now_ms: i64) -> bool {
        self.at_ms > 0 && now_ms - self.at_ms <= DEAD_MS
    }

    /// What the status line says: `instances: unknown` when the last heartbeat failed or
    /// the last good one is too old; `None` when all is well.
    pub fn trouble(&self, now_ms: i64) -> Option<&'static str> {
        (!self.ok || !self.known(now_ms)).then_some("instances: unknown")
    }

    /// This instance's own row.
    pub fn mine(&self) -> Option<&Peer> {
        self.peers.iter().find(|p| p.nonce == self.me)
    }

    /// The live rows of the other instances.
    pub fn others(&self, now_ms: i64) -> impl Iterator<Item = &Peer> {
        self.peers
            .iter()
            .filter(move |p| p.nonce != self.me && p.alive(now_ms))
    }

    /// The leader of `profile` (this instance counts as alive whatever its row says).
    pub fn leader(&self, profile: &str, now_ms: i64) -> Option<&Peer> {
        let mut v: Vec<Peer> = self.peers.clone();
        for p in &mut v {
            if p.nonce == self.me {
                p.beat_ms = p.beat_ms.max(now_ms);
            }
        }
        let n = leader(&v, profile, now_ms)?.nonce.clone();
        self.peers.iter().find(|p| p.nonce == n)
    }

    /// Whether this instance runs the schedules of `profile`. An unknown registry leaves
    /// every instance its own leader: Neil then behaves as it did before instances met.
    pub fn is_leader(&self, profile: &str, now_ms: i64) -> bool {
        !self.known(now_ms)
            || self
                .leader(profile, now_ms)
                .is_none_or(|p| p.nonce == self.me)
    }

    /// The name of the other instance that runs `profile`'s schedules, if not this one.
    pub fn run_by(&self, profile: &str, now_ms: i64) -> Option<&str> {
        if !self.known(now_ms) {
            return None;
        }
        self.leader(profile, now_ms)
            .filter(|p| p.nonce != self.me)
            .map(|p| p.name.as_str())
    }

    /// The other live instance that hosts session `id`, by name.
    pub fn live_in(&self, id: &str, now_ms: i64) -> Option<&str> {
        if !self.known(now_ms) {
            return None;
        }
        self.others(now_ms)
            .find(|p| p.sessions.iter().any(|s| s == id))
            .map(|p| p.name.as_str())
    }

    /// The profiles `p` leads among those any live instance runs.
    pub fn leads(&self, p: &Peer, now_ms: i64) -> Vec<String> {
        let mut profiles: Vec<String> = self
            .peers
            .iter()
            .filter(|x| x.nonce == self.me || x.alive(now_ms))
            .map(|x| x.profile.clone())
            .collect();
        profiles.sort();
        profiles.dedup();
        profiles.retain(|pr| self.leader(pr, now_ms).is_some_and(|l| l.nonce == p.nonce));
        profiles
    }
}

/// What a scheduler does with one due slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// This instance leads and has claimed the slot: start the run.
    Run,
    /// Another instance claimed it already: count it as handled, start nothing.
    Done,
    /// Another instance leads and has not claimed it yet (or the registry is busy): leave
    /// the slot due and ask again on the next tick (for [`FOLLOW_MS`] after it was due).
    Wait,
}

/// The registry as the schedulers see it. Installed once by the app; tests and one-shot
/// commands run without one and behave as a single instance.
pub trait Gate: Send + Sync {
    /// Whether this instance runs work of `profile` (`None`: its own active profile).
    fn is_leader(&self, profile: Option<&str>) -> bool;
    /// One due schedule slot (`key` names workflow and slot, due at `due_ms`). May read
    /// the registry, with [`BUSY_MS`] at most: call it from a scheduler task, never the UI
    /// thread.
    fn slot(&self, profile: &str, key: &str, due_ms: i64) -> Slot;
}

static GATE: OnceLock<Arc<dyn Gate>> = OnceLock::new();
static SNAP: Mutex<Option<Arc<Snapshot>>> = Mutex::new(None);

/// Installs the gate for this process (the first call wins).
pub fn install(g: Arc<dyn Gate>) {
    let _ = GATE.set(g);
}

/// See [`Gate::is_leader`]; `true` without a gate.
pub fn is_leader(profile: Option<&str>) -> bool {
    GATE.get().is_none_or(|g| g.is_leader(profile))
}

/// See [`Gate::slot`]; [`Slot::Run`] without a gate.
pub fn slot(profile: &str, key: &str, due_ms: i64) -> Slot {
    GATE.get()
        .map_or(Slot::Run, |g| g.slot(profile, key, due_ms))
}

/// Publishes the snapshot of the last heartbeat (the heartbeat job calls this).
pub fn publish(s: Snapshot) {
    if let Ok(mut g) = SNAP.lock() {
        *g = Some(Arc::new(s));
    }
}

/// The snapshot of the last heartbeat; `None` before the first one, or without a registry.
/// In memory only, so a view may read it.
pub fn current() -> Option<Arc<Snapshot>> {
    SNAP.lock().ok().and_then(|g| g.clone())
}

/// The shown name of an instance: its `--instance` name, else [`MAIN`].
pub fn display_name(instance: Option<&str>) -> String {
    instance.unwrap_or(MAIN).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(nonce: &str, name: &str, profile: &str, started: i64, beat: i64) -> Peer {
        Peer {
            nonce: nonce.into(),
            name: name.into(),
            profile: profile.into(),
            pid: 1,
            started_ms: started,
            beat_ms: beat,
            sessions: vec![],
        }
    }

    #[test]
    fn oldest_live_of_the_profile_leads_then_oldest_at_all() {
        let v = vec![
            p("a", "a", "work", 10, 100),
            p("b", "b", "work", 5, 100),
            p("c", "c", "home", 1, 100),
        ];
        assert_eq!(leader(&v, "work", 100).unwrap().nonce, "b");
        assert_eq!(leader(&v, "home", 100).unwrap().nonce, "c");
        assert_eq!(leader(&v, "oss", 100).unwrap().nonce, "c");
        // b is dead after DEAD_MS: a takes over.
        let mut v = v;
        v[1].beat_ms = 100 - DEAD_MS - 1;
        assert_eq!(leader(&v, "work", 100).unwrap().nonce, "a");
        assert!(leader(&[], "work", 0).is_none());
    }

    #[test]
    fn unknown_registry_makes_everyone_leader_and_shows_nothing() {
        let mut s = Snapshot {
            me: "a".into(),
            peers: vec![p("a", "a", "work", 10, 100), p("b", "b", "work", 5, 100)],
            at_ms: 100,
            ok: true,
        };
        s.peers[1].sessions = vec!["s1".into()];
        assert!(!s.is_leader("work", 100));
        assert_eq!(s.run_by("work", 100), Some("b"));
        assert_eq!(s.live_in("s1", 100), Some("b"));
        assert_eq!(s.leads(&s.peers[1].clone(), 100), vec!["work".to_string()]);
        assert_eq!(s.trouble(100), None);
        // One failed beat: still the same leader, but the line says so.
        s.ok = false;
        assert!(!s.is_leader("work", 100));
        assert_eq!(s.trouble(100), Some("instances: unknown"));
        // No good read for DEAD_MS: every instance is its own leader again.
        let late = 100 + DEAD_MS + 1;
        assert!(s.is_leader("work", late));
        assert_eq!(s.run_by("work", late), None);
        assert_eq!(s.live_in("s1", late), None);
        assert!(Snapshot::default().is_leader("work", 1));
    }

    #[test]
    fn no_gate_is_a_single_instance() {
        assert!(is_leader(None));
        assert_eq!(slot("work", "wf:x:1", 0), Slot::Run);
        assert_eq!(display_name(None), "main");
        assert_eq!(display_name(Some("work")), "work");
    }
}
