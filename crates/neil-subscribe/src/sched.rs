//! Scheduler of command watchers. `Sched` is pure (the caller passes the clock); `run` is
//! the tokio loop that feeds it from storage and runs the due watches off any UI thread.
use crate::Emitted;
use crate::watch_cmd::{Chunk, CommandWatch, RunResult, Watcher, run_live};
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Semaphore, mpsc};

/// How often the runner re-reads the specs and looks for due watches.
pub const TICK: Duration = Duration::from_secs(5);
/// Watches running at the same time.
pub const MAX_CONCURRENT: usize = 4;

struct Entry {
    watcher: Watcher,
    next: Instant,
    running: bool,
}

/// Watchers keyed by activity id, each with its next due time.
#[derive(Default)]
pub struct Sched {
    map: HashMap<String, Entry>,
}

impl Sched {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Whether `id` is scheduled now.
    pub fn has(&self, id: &str) -> bool {
        self.map.contains_key(id)
    }

    /// Makes the set equal to `specs`: new ones are due at `now`, removed ones are dropped,
    /// an unchanged spec keeps its edge state and timing, a changed one restarts.
    /// Invalid specs are never scheduled; they come back as `(id, error)`.
    pub fn sync(
        &mut self,
        specs: Vec<(String, CommandWatch)>,
        now: Instant,
    ) -> Vec<(String, String)> {
        let mut errors = Vec::new();
        let mut keep = HashMap::new();
        for (id, spec) in specs {
            match self.map.remove(&id) {
                Some(e) if e.watcher.spec == spec => {
                    keep.insert(id, e);
                }
                _ => match Watcher::new(id.clone(), spec) {
                    Ok(watcher) => {
                        keep.insert(
                            id,
                            Entry {
                                watcher,
                                next: now,
                                running: false,
                            },
                        );
                    }
                    Err(e) => errors.push((id, e)),
                },
            }
        }
        self.map = keep;
        errors
    }

    /// Watches to run now. Each is handed out once until `observe` reports its run.
    pub fn due(&mut self, now: Instant) -> Vec<(String, CommandWatch)> {
        let mut out = Vec::new();
        for (id, e) in &mut self.map {
            if !e.running && e.next <= now {
                e.running = true;
                out.push((id.clone(), e.watcher.spec.clone()));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Feeds a finished run (`now` = when it ended); the next one is `every` later.
    pub fn observe(&mut self, id: &str, r: &RunResult, now: Instant) -> Option<Emitted> {
        let e = self.map.get_mut(id)?;
        e.running = false;
        e.next = now + e.watcher.spec.every;
        e.watcher.observe(r)
    }
}

/// What happens while a watch runs, for a live view of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trace {
    /// A run began.
    Start,
    /// A piece of its stdout or stderr.
    Out(Chunk),
    /// The run ended (exit code, timeout, capped output).
    Done(RunResult),
}

enum Ev {
    Start(String),
    Out(String, Chunk),
    Done(String, RunResult),
}

/// Runs forever (until `stop` completes): every [`TICK`] reads the specs with `loader`
/// (blocking, so on the blocking pool), runs the due watches (at most [`MAX_CONCURRENT`]
/// at once), reports each run's progress to `trace` (only for watches still scheduled, so a
/// removed or archived one goes quiet) and passes each `watch.fired` to `sink`.
pub async fn run<L, S, T, F>(loader: L, sink: S, trace: T, stop: F)
where
    L: Fn() -> Vec<(String, CommandWatch)> + Send + Sync + 'static,
    S: Fn(String, Emitted),
    T: Fn(&str, Trace),
    F: Future<Output = ()>,
{
    let loader = Arc::new(loader);
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENT));
    let (tx, mut rx) = mpsc::unbounded_channel::<Ev>();
    let mut sched = Sched::new();
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    tokio::pin!(stop);
    loop {
        tokio::select! {
            _ = &mut stop => return,
            Some(ev) = rx.recv() => match ev {
                Ev::Start(id) if sched.has(&id) => trace(&id, Trace::Start),
                Ev::Out(id, c) if sched.has(&id) => trace(&id, Trace::Out(c)),
                Ev::Done(id, r) => {
                    if sched.has(&id) {
                        trace(&id, Trace::Done(r.clone()));
                    }
                    if let Some(em) = sched.observe(&id, &r, Instant::now()) {
                        sink(id, em);
                    }
                }
                _ => {}
            },
            _ = tick.tick() => {
                let l = loader.clone();
                let Ok(specs) = tokio::task::spawn_blocking(neil_core::task::blocking(move || l())).await else { continue };
                let _ = sched.sync(specs, Instant::now());
                for (id, spec) in sched.due(Instant::now()) {
                    let (tx, sem) = (tx.clone(), sem.clone());
                    tokio::spawn(neil_core::task::boxed(async move {
                        let Ok(_p) = sem.acquire_owned().await else { return };
                        let _ = tx.send(Ev::Start(id.clone()));
                        let (ltx, mut lrx) = mpsc::unbounded_channel::<Chunk>();
                        let (otx, oid) = (tx.clone(), id.clone());
                        // Forwards the pieces in order; ends when the run drops `ltx`.
                        let fwd = tokio::spawn(neil_core::task::boxed(async move {
                            while let Some(c) = lrx.recv().await {
                                let _ = otx.send(Ev::Out(oid.clone(), c));
                            }
                        }));
                        let r = run_live(&spec, ltx).await;
                        let _ = fwd.await;
                        let _ = tx.send(Ev::Done(id, r));
                    }));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch_cmd::run_once;
    use crate::watch_cmd::{Condition, MAX_OUTPUT, MIN_EVERY};

    fn w(argv: &[&str], secs: u64) -> CommandWatch {
        CommandWatch {
            argv: argv.iter().map(|s| s.to_string()).collect(),
            every: Duration::from_secs(secs),
            cwd: None,
            when: Condition::ExitZero,
        }
    }

    fn r(code: i32) -> RunResult {
        RunResult {
            exit: Some(code),
            ..Default::default()
        }
    }

    #[test]
    fn floor_rejects_and_never_schedules() {
        let t0 = Instant::now();
        let mut s = Sched::new();
        let errs = s.sync(vec![("a".into(), w(&["true"], 14))], t0);
        assert_eq!(errs.len(), 1);
        assert!(s.is_empty());
        assert!(s.due(t0 + Duration::from_secs(3600)).is_empty());
    }

    #[test]
    fn first_run_at_once_then_every_after_it_ended_without_overlap() {
        let t0 = Instant::now();
        let mut s = Sched::new();
        s.sync(vec![("a".into(), w(&["true"], 15))], t0);
        assert_eq!(s.due(t0).len(), 1);
        // Still running: never handed out again, however late.
        assert!(s.due(t0 + Duration::from_secs(100)).is_empty());
        // Ended at +40 s: next is 15 s after the end.
        s.observe("a", &r(0), t0 + Duration::from_secs(40));
        assert!(s.due(t0 + Duration::from_secs(54)).is_empty());
        assert_eq!(s.due(t0 + Duration::from_secs(55)).len(), 1);
        assert_eq!(MIN_EVERY, Duration::from_secs(15));
    }

    #[test]
    fn rising_edge_only() {
        let t0 = Instant::now();
        let mut s = Sched::new();
        s.sync(vec![("a".into(), w(&["x"], 15))], t0);
        let mut fired = vec![];
        for (i, code) in [0, 0, 0, 1, 0].into_iter().enumerate() {
            let t = t0 + Duration::from_secs(15 * i as u64);
            s.due(t);
            fired.push(s.observe("a", &r(code), t).is_some());
        }
        // First is the baseline, 0,0,0 never fires; 1 -> 0 fires.
        assert_eq!(fired, [false, false, false, false, true]);
    }

    #[test]
    fn removed_stops_and_changed_resets() {
        let t0 = Instant::now();
        let mut s = Sched::new();
        s.sync(vec![("a".into(), w(&["x"], 15))], t0);
        s.due(t0);
        s.observe("a", &r(1), t0);
        // Unchanged: keeps its timing (not due at t0 again).
        s.sync(vec![("a".into(), w(&["x"], 15))], t0);
        assert!(s.due(t0).is_empty());
        // Changed: restarts, due at once, baseline again.
        s.sync(vec![("a".into(), w(&["y"], 15))], t0);
        assert_eq!(s.due(t0).len(), 1);
        assert!(s.observe("a", &r(0), t0).is_none());
        // Removed: gone.
        s.sync(vec![], t0);
        assert!(s.is_empty());
        assert!(s.due(t0 + Duration::from_secs(999)).is_empty());
        assert!(s.observe("a", &r(0), t0).is_none());
    }

    #[tokio::test]
    async fn run_once_caps_output() {
        let spec = w(&["head", "-c", "200000", "/dev/zero"], 15);
        let res = run_once(&spec).await;
        assert_eq!(res.output.len(), MAX_OUTPUT);
        assert!(res.truncated);
    }
}
