//! `[schedule]`: compiled spec, DST-correct next run, and the pure per-tick decision.
//!
//! Times are Unix seconds. Cron fields are matched against the wall clock in an explicit
//! IANA zone (bundled tz database, identical on every OS). Each matching wall-clock time
//! fires once: a time skipped by a DST jump fires at the instant of the jump; a time that
//! occurs twice fires at its first occurrence only. `every` is absolute (DST-free).
use crate::{
    cron::Cron,
    def::{Missed, Overlap, Schedule},
    dur,
};
use jiff::{
    Timestamp,
    civil::{Date, DateTime},
    tz::{AmbiguousOffset, TimeZone},
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, time::Duration};

/// A slot is "on time" up to this long after its fire time; later ⇒ `missed` applies.
pub const GRACE_SECS: i64 = 120;
/// Jitter above this is refused (it would blur the schedule itself).
pub const MAX_JITTER_SECS: u64 = 3600;
/// A cron with no match in this many days never fires (e.g. `0 0 30 2 *`).
/// Per-host start delay is below this.
pub const HOST_DELAY_SECS: u64 = 90;
const SCAN_DAYS: u32 = 366 * 8;

#[derive(Clone, Debug)]
enum When {
    Cron(Cron, TimeZone),
    Every { secs: i64, anchor: i64 },
}

#[derive(Clone, Debug)]
pub struct Spec {
    when: When,
    pub profile: String,
    start: Option<i64>,
    end: Option<i64>,
    pub enabled: bool,
    jitter: u64,
    /// Fixed delay (0..HOST_DELAY_SECS) from the `host` name; 0 without one.
    host_delay: i64,
    pub missed: Missed,
    pub overlap: Overlap,
    pub max_runtime: Option<Duration>,
    pub inputs: BTreeMap<String, String>,
    /// Changes whenever the definition does; a stored next run is then recomputed.
    pub fingerprint: String,
}

fn zone(name: &str) -> Result<TimeZone, String> {
    if name.trim() != name || name.is_empty() {
        return Err(format!("timezone {name:?} is not an IANA name"));
    }
    jiff::tz::db()
        .get(name)
        .map_err(|_| format!("unknown timezone {name:?} (IANA name, e.g. \"Europe/Berlin\")"))
}

/// The instant a wall-clock time means in `tz` (see module docs for gaps and folds).
pub fn resolve(tz: &TimeZone, dt: DateTime) -> Option<i64> {
    let ts = match tz.to_ambiguous_timestamp(dt).offset() {
        AmbiguousOffset::Unambiguous { offset } => offset.to_timestamp(dt).ok()?,
        AmbiguousOffset::Fold { before, .. } => before.to_timestamp(dt).ok()?,
        AmbiguousOffset::Gap { after, .. } => {
            let early = after.to_timestamp(dt).ok()?;
            tz.following(early).next()?.timestamp()
        }
    };
    Some(ts.as_second())
}

fn civil(s: &str, tz: &TimeZone, what: &str) -> Result<i64, String> {
    let dt: DateTime = s
        .parse::<DateTime>()
        .or_else(|_| s.parse::<Date>().map(|d| d.at(0, 0, 0, 0)))
        .map_err(|_| format!("{what} {s:?}: want YYYY-MM-DD or YYYY-MM-DDTHH:MM"))?;
    resolve(tz, dt).ok_or(format!("{what} {s:?} is out of range"))
}

fn cron_next(c: &Cron, tz: &TimeZone, after: i64) -> Option<i64> {
    let dt0 = tz.to_datetime(Timestamp::from_second(after).ok()?);
    let mut day = dt0.date();
    // Scan civil minutes from the one after `after`'s wall-clock minute. Instants are
    // non-decreasing in civil order (gap ⇒ the jump, fold ⇒ the first pass), so the first
    // match later than `after` is the next run.
    let (mut h0, mut m0) = (dt0.hour(), dt0.minute() + 1);
    for _ in 0..SCAN_DAYS {
        let dow = day.weekday().to_sunday_zero_offset() as u8;
        if c.day_ok(day.day() as u8, day.month() as u8, dow) {
            for h in h0..24 {
                if !c.hour_ok(h as u8) {
                    continue;
                }
                let from = if h == h0 { m0 } else { 0 };
                for m in from..60 {
                    if !c.min_ok(m as u8) {
                        continue;
                    }
                    let t = resolve(tz, day.at(h, m, 0, 0))?;
                    if t > after {
                        return Some(t);
                    }
                }
            }
        }
        day = day.tomorrow().ok()?;
        (h0, m0) = (0, 0);
    }
    None
}

impl Spec {
    /// Every problem, for the workflow's error list (fail closed).
    pub fn compile(s: &Schedule) -> Result<Self, Vec<String>> {
        let mut errs = vec![];
        let tz = match &s.timezone {
            Some(n) => zone(n).map_err(|e| errs.push(e)).ok(),
            None => {
                if s.cron.is_some() || s.start.is_some() || s.end.is_some() {
                    errs.push(
                        "schedule needs an explicit `timezone` (IANA name, e.g. \"UTC\") with cron, start or end"
                            .into(),
                    );
                }
                None
            }
        };
        let profile = match &s.profile {
            Some(p) if neil_core::config::profile::valid_profile_name(p) => p.clone(),
            Some(p) => {
                errs.push(format!("schedule profile {p:?} is not a profile name"));
                String::new()
            }
            None => {
                errs.push("schedule needs an explicit `profile` (scheduled runs never fall back to a default)".into());
                String::new()
            }
        };
        let window = |v: &Option<String>, what: &str, errs: &mut Vec<String>| match (v, &tz) {
            (Some(v), Some(tz)) => civil(v, tz, what).map_err(|e| errs.push(e)).ok(),
            _ => None,
        };
        let start = window(&s.start, "start", &mut errs);
        let end = window(&s.end, "end", &mut errs);
        if let (Some(a), Some(b)) = (start, end)
            && a >= b
        {
            errs.push("schedule start must be before end".into());
        }
        let secs = |v: &Option<String>, what: &str, errs: &mut Vec<String>| {
            v.as_deref()
                .map(|d| dur::parse(d).map_err(|e| errs.push(format!("schedule {what}: {e}"))))
                .transpose()
                .ok()
                .flatten()
        };
        let every = secs(&s.every, "every", &mut errs);
        let jitter = secs(&s.jitter, "jitter", &mut errs).map_or(0, |d| d.as_secs());
        let max_runtime = secs(&s.max_runtime, "max_runtime", &mut errs);
        if jitter > MAX_JITTER_SECS {
            errs.push(format!("schedule jitter above {MAX_JITTER_SECS}s"));
        }
        if let Some(e) = every {
            if e.as_secs() < 60 {
                errs.push("schedule every must be at least 1m".into());
            }
            if jitter >= e.as_secs() {
                errs.push("schedule jitter must be smaller than every".into());
            }
        }
        let host_delay = match s.host.as_deref().map(str::trim) {
            None | Some("") => 0,
            Some(h) => {
                let d = Sha256::digest(format!("host\0{h}").as_bytes());
                (u64::from_le_bytes(d[..8].try_into().expect("8 bytes")) % HOST_DELAY_SECS) as i64
            }
        };
        for v in s.inputs.values() {
            if v.contains("${{") {
                errs.push("schedule inputs are literal values (no templates)".into());
            }
        }
        let when = match (&s.cron, every) {
            (Some(_), Some(_)) => {
                errs.push("schedule takes either cron or every, not both".into());
                None
            }
            (None, None) => {
                errs.push("schedule needs cron or every".into());
                None
            }
            (Some(c), None) => match (Cron::parse(c), tz.clone()) {
                (Ok(c), Some(tz)) => Some(When::Cron(c, tz)),
                (Err(e), _) => {
                    errs.push(format!("schedule cron: {e}"));
                    None
                }
                _ => None,
            },
            (None, Some(e)) => Some(When::Every {
                secs: e.as_secs() as i64,
                anchor: start.unwrap_or(0),
            }),
        };
        if !errs.is_empty() {
            return Err(errs);
        }
        let spec = Self {
            when: when.expect("checked above"),
            profile,
            start,
            end,
            enabled: s.enabled,
            jitter,
            host_delay,
            missed: s.missed,
            overlap: s.overlap,
            max_runtime,
            inputs: s.inputs.clone(),
            fingerprint: hex::encode(&Sha256::digest(format!("{s:?}").as_bytes())[..8]),
        };
        if let When::Cron(..) = spec.when
            && spec
                .next_after(start.unwrap_or(0).max(946_684_800))
                .is_none()
        {
            return Err(vec!["schedule cron never matches a real date".into()]);
        }
        Ok(spec)
    }

    /// The next slot strictly after `t` inside the window (no jitter).
    pub fn next_after(&self, t: i64) -> Option<i64> {
        if self.end.is_some_and(|e| t >= e) {
            return None;
        }
        let t = match self.start {
            Some(s) if t < s => s - 1,
            _ => t,
        };
        let n = match &self.when {
            When::Cron(c, tz) => cron_next(c, tz, t)?,
            When::Every { secs, anchor } => {
                if t < *anchor {
                    *anchor
                } else {
                    anchor + ((t - anchor) / secs + 1) * secs
                }
            }
        };
        match self.end {
            Some(e) if n >= e => None,
            _ => Some(n),
        }
    }

    /// When the slot actually fires: the slot plus the host delay plus a delay fixed by (workflow, slot).
    pub fn fire_at(&self, workflow: &str, slot: i64) -> i64 {
        let slot = slot + self.host_delay;
        if self.jitter == 0 {
            return slot;
        }
        let h = Sha256::digest(format!("{workflow}\0{slot}").as_bytes());
        let n = u64::from_le_bytes(h[..8].try_into().expect("8 bytes"));
        slot + (n % self.jitter) as i64
    }

    /// `t` on the schedule's wall clock (`2026-12-03 08:30 Europe/Berlin`); UTC for a
    /// plain `every`.
    pub fn display(&self, t: i64) -> String {
        let Ok(ts) = Timestamp::from_second(t) else {
            return String::new();
        };
        match &self.when {
            When::Cron(_, tz) => {
                let d = tz.to_datetime(ts);
                format!(
                    "{:04}-{:02}-{:02} {:02}:{:02} {}",
                    d.year(),
                    d.month(),
                    d.day(),
                    d.hour(),
                    d.minute(),
                    tz.iana_name().unwrap_or("")
                )
            }
            When::Every { .. } => fmt_ts(t),
        }
    }

    /// The rule in one phrase for a list: `cron 30 2 * * * Europe/Berlin` or `every 6h`
    /// (the file's own words, see `[schedule]`).
    pub fn rule(s: &Schedule) -> String {
        let tz = s.timezone.as_deref().unwrap_or("");
        match (&s.cron, &s.every) {
            (Some(c), _) => format!("cron {c} {tz}").trim().to_string(),
            (None, Some(e)) => format!("every {e}"),
            _ => "scheduled".into(),
        }
    }

    /// The next `n` fire times after `t`.
    pub fn upcoming(&self, workflow: &str, mut t: i64, n: usize) -> Vec<i64> {
        let mut v = vec![];
        while v.len() < n {
            let Some(s) = self.next_after(t) else { break };
            v.push(self.fire_at(workflow, s));
            t = s;
        }
        v
    }
}

/// Persisted per workflow (`wf_schedule`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub fingerprint: String,
    /// Slot of the next run; `None` ⇒ recompute from now (fresh, edited or re-enabled).
    pub next_due: Option<i64>,
    /// User toggle; overrides the file's `enabled`.
    pub enabled: Option<bool>,
    /// Slot of a run waiting for the current one to end (`overlap = "queue"`).
    pub queued: Option<i64>,
    pub last_run: Option<i64>,
}

impl State {
    pub fn enabled(&self, spec: &Spec) -> bool {
        self.enabled.unwrap_or(spec.enabled)
    }
    /// Shown in the UI / `schedule ls`.
    pub fn next_fire(&self, spec: &Spec, workflow: &str, now: i64) -> Option<i64> {
        if !self.enabled(spec) {
            return None;
        }
        let slot = match self.next_due {
            Some(s) if self.fingerprint == spec.fingerprint => Some(s),
            _ => spec.next_after(now),
        }?;
        Some(spec.fire_at(workflow, slot))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Due,
    /// Late beyond the grace period with `missed = "run-once"`.
    CatchUp,
    /// A queued slot whose blocking run ended.
    Queued,
}

#[derive(Debug, Default, PartialEq)]
pub struct Plan {
    /// Start a run for this slot (dedupe key) now.
    pub run: Option<(i64, Why)>,
    pub notes: Vec<String>,
}

/// One tick for one workflow. Mutates `st`; the caller persists it and acts on the plan.
/// `running`: a run of this workflow is live right now.
pub fn decide(spec: &Spec, workflow: &str, st: &mut State, now: i64, running: bool) -> Plan {
    let mut p = Plan::default();
    if st.fingerprint != spec.fingerprint {
        st.fingerprint = spec.fingerprint.clone();
        st.next_due = None;
        st.queued = None;
    }
    if !st.enabled(spec) {
        st.next_due = None;
        st.queued = None;
        return p;
    }
    let mut busy = running;
    if let Some(q) = st.queued
        && !running
    {
        st.queued = None;
        st.last_run = Some(now);
        p.run = Some((q, Why::Queued));
        busy = true;
    }
    let Some(slot) = st.next_due else {
        st.next_due = spec.next_after(now);
        return p;
    };
    let fire = spec.fire_at(workflow, slot);
    if now < fire {
        return p;
    }
    st.next_due = spec.next_after(now.max(slot));
    let late = now - fire > GRACE_SECS;
    if late && spec.missed == Missed::Skip {
        p.notes.push(format!(
            "missed the run due at {} (neil was not running or the machine slept); skipped",
            fmt_ts(fire)
        ));
        return p;
    }
    if busy {
        match spec.overlap {
            Overlap::Skip => p.notes.push(format!(
                "still running; the run due at {} is skipped",
                fmt_ts(fire)
            )),
            Overlap::Queue => {
                if st.queued.is_some() {
                    p.notes
                        .push("still running and one run is queued; skipped".into());
                } else {
                    st.queued = Some(slot);
                    p.notes
                        .push("still running; queued to start when it ends".into());
                }
            }
        }
        return p;
    }
    st.last_run = Some(now);
    p.run = Some((slot, if late { Why::CatchUp } else { Why::Due }));
    p
}

/// `2026-12-02 08:30Z`.
pub fn fmt_ts(t: i64) -> String {
    Timestamp::from_second(t)
        .map(|t| t.strftime("%Y-%m-%d %H:%MZ").to_string())
        .unwrap_or_default()
}
