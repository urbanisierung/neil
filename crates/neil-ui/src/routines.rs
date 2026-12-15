//! Cloud routines in the Updates drawer (docs/design/cloud-routines.md): the runs of the claude
//! login's scheduled tasks, as entries (one per run) and as a routine list (one per trigger).
//! Pure. Titles came from the service: redacted by the loader and again here, plain text.
use crate::model::{UiState, fmt_age};
use crate::updates::{Entry, Source, plain};
use crate::view::{Tone, clip};
use neil_core::cloud_routines::{self as cr, Run};
use neil_runner::Redactor;

/// `ui_kv` key of the routine read watermark (unix secs of the newest run read).
pub const READ_KEY: &str = "updates.rt_read_upto";
/// Runs the loader reads.
pub const MAX_RUNS: usize = 200;

/// One cached run and the Neil row that follows its session, when there is one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoutineRun {
    pub run: Run,
    /// Neil's session id of the run's cloud session (adopted by `cloud_api`).
    pub local: Option<String>,
}

/// What the loader read from the local cache.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Data {
    /// Newest first.
    pub runs: Vec<RoutineRun>,
    /// Newest fetch over all profiles; `None`: never asked.
    pub fetched_at: Option<i64>,
    /// Status of that fetch: `ok`, `unsupported`, `not_signed_in`, … (empty: never asked).
    pub status: String,
    /// Stored watermark (`updates.rt_read_upto`).
    pub read_upto: i64,
}

fn data(st: &UiState) -> &Data {
    &st.hub.data.feed.routines
}

pub fn watermark(st: &UiState) -> i64 {
    st.updates.rt_read.unwrap_or(0).max(data(st).read_upto)
}

/// A failed run newer than the watermark.
pub fn run_unread(st: &UiState, r: &Run) -> bool {
    r.verdict == "failed" && r.at() > watermark(st)
}

pub fn unread(st: &UiState) -> usize {
    data(st)
        .runs
        .iter()
        .filter(|r| run_unread(st, &r.run))
        .count()
}

/// Newest read time of the runs (for "mark all read").
pub fn newest(st: &UiState) -> Option<i64> {
    data(st).runs.iter().map(|r| r.run.at()).max()
}

pub fn tone(verdict: &str) -> Tone {
    match verdict {
        "ok" => Tone::Good,
        "failed" => Tone::Attention,
        "running" => Tone::You,
        "waiting" => Tone::Warn,
        _ => Tone::Neutral,
    }
}

fn name(red: &Redactor, r: &Run) -> String {
    let t = if r.title.is_empty() {
        &r.trigger_id
    } else {
        &r.title
    };
    clip(&plain(red, t).replace('\n', " "), 60)
}

/// One entry per run (the `all` / `unread` filters).
pub fn run_entries(st: &UiState, now: i64) -> Vec<Entry> {
    let red = Redactor::default();
    data(st)
        .runs
        .iter()
        .map(|rr| {
            let r = &rr.run;
            let ts = r.at();
            Entry {
                source: Source::Routine,
                key: format!("rt:{}:{}", r.profile, r.session_id),
                ts,
                ago: fmt_age((now - ts).max(0) as u64),
                origin: format!("routine · {}", clip(&r.profile, 20)),
                title: name(&red, r),
                verdict: clip(&r.verdict, 12),
                tone: tone(&r.verdict),
                detail: match r.verdict.as_str() {
                    "failed" => "Enter: open the run · o: routine on claude.ai".into(),
                    "waiting" => "the run waits for you · Enter: open it".into(),
                    _ => String::new(),
                },
                unread: run_unread(st, r),
                session: rr.local.clone(),
                cloud: Some(r.session_id.clone()),
                trigger: Some(r.trigger_id.clone()),
            }
        })
        .collect()
}

/// One entry per routine, the one with the newest run first (the `routines` filter).
pub fn routine_entries(st: &UiState, now: i64) -> Vec<Entry> {
    let red = Redactor::default();
    let d = data(st);
    let runs: Vec<Run> = d.runs.iter().map(|r| r.run.clone()).collect();
    cr::group(&runs)
        .into_iter()
        .map(|g| {
            let last = d.runs.iter().find(|r| r.run.session_id == g.last_session);
            let failed = if g.failed > 0 {
                format!(" · {} failed", g.failed)
            } else {
                String::new()
            };
            Entry {
                source: Source::Routine,
                key: format!("rtg:{}", g.trigger_id),
                ts: g.last_at,
                ago: fmt_age((now - g.last_at).max(0) as u64),
                origin: format!(
                    "routine · {} run{}{failed} · {}",
                    g.runs,
                    if g.runs == 1 { "" } else { "s" },
                    g.trigger_id
                ),
                title: clip(&plain(&red, &g.name).replace('\n', " "), 60),
                verdict: clip(&g.last_verdict, 12),
                tone: tone(&g.last_verdict),
                detail: "schedule and on/off: o (claude.ai) · Enter: last run".into(),
                unread: last.is_some_and(|r| run_unread(st, &r.run)),
                session: last.and_then(|r| r.local.clone()),
                cloud: Some(g.last_session),
                trigger: Some(g.trigger_id),
            }
        })
        .collect()
}

/// One row of the Scheduled group of the Workflows lens (D1): the routines of one name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sched {
    /// Trigger id of the newest run (`Alt+Enter` opens it on claude.ai).
    pub trigger: String,
    pub name: String,
    /// Runs and failed runs in the last seven days.
    pub week: usize,
    pub failed_week: usize,
    pub last_verdict: String,
    pub last_at: i64,
    /// Cloud session of the newest run (`Enter`).
    pub last_session: String,
}

/// Seven days.
pub const WEEK_SECS: i64 = 7 * 24 * 3600;

/// The routines of the cache, equal names grouped, the newest first. Pure; reads no token.
pub fn scheduled(d: &Data, now: i64) -> Vec<Sched> {
    let red = Redactor::default();
    let runs: Vec<Run> = d.runs.iter().map(|r| r.run.clone()).collect();
    let mut out: Vec<Sched> = vec![];
    for g in cr::group(&runs) {
        let name = clip(&plain(&red, &g.name).replace('\n', " "), 60);
        let (mut week, mut failed) = (0, 0);
        for r in runs.iter().filter(|r| r.trigger_id == g.trigger_id) {
            if now - r.at() <= WEEK_SECS {
                week += 1;
                failed += usize::from(r.verdict == "failed");
            }
        }
        if let Some(x) = out.iter_mut().find(|x| x.name.eq_ignore_ascii_case(&name)) {
            x.week += week;
            x.failed_week += failed;
            continue;
        }
        out.push(Sched {
            trigger: g.trigger_id,
            name,
            week,
            failed_week: failed,
            last_verdict: g.last_verdict,
            last_at: g.last_at,
            last_session: g.last_session,
        });
    }
    out
}

/// The drawer's routines line: freshness, or why routines are not available. Empty when the
/// login was never asked (no `cloud_api` source).
pub fn note(st: &UiState, now: i64) -> String {
    let d = data(st);
    match d.status.as_str() {
        "" => String::new(),
        "ok" => format!("routines · {}", cr::freshness(d.fetched_at, now)),
        s => format!("routines not available: {}", cr::status_hint(s)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::{Action, KeyChord};
    use crate::updates::{self as up, Filter, Outcome};

    fn rr(n: u32, trigger: &str, verdict: &str, at: i64) -> RoutineRun {
        RoutineRun {
            run: Run {
                profile: "default".into(),
                session_id: format!("session_01RoutineRun{n:06}"),
                trigger_id: trigger.into(),
                title: format!("{trigger} ghp_0123456789abcdefghijklmnopqrstuvwxyzAB"),
                verdict: verdict.into(),
                started: at - 60,
                ended: (verdict != "running").then_some(at),
            },
            local: None,
        }
    }

    fn st() -> UiState {
        let mut st = UiState::default();
        st.hub.data.feed.routines = Data {
            runs: vec![
                rr(3, "trig_01AAAAAAAA", "failed", 900),
                rr(2, "trig_01BBBBBBBB", "ok", 800),
                rr(1, "trig_01AAAAAAAA", "ok", 500),
            ],
            fetched_at: Some(760),
            status: "ok".into(),
            read_upto: 0,
        };
        st
    }

    #[test]
    fn routines_filter_lists_one_row_per_trigger_and_opens_links() {
        let mut st = st();
        up::toggle(&mut st);
        while st.updates.filter != Filter::Routines {
            up::key(&mut st, &KeyChord::plain("f"), 1_000);
        }
        let rows = up::entries(&st, 1_000);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].verdict, "failed");
        assert!(rows[0].origin.contains("2 runs · 1 failed"));
        let v = up::drawer(&st, 1_000).unwrap();
        assert_eq!(v.note, "routines · updated 4m ago");
        // o: the routine page; Enter: no Neil row, so the run's page on claude.ai
        let Outcome::Go(Action::OpenLink(l)) = up::key(&mut st, &KeyChord::plain("o"), 1_000)
        else {
            panic!()
        };
        assert_eq!(l.url(), "https://claude.ai/code/routines/trig_01AAAAAAAA");
        up::toggle(&mut st);
        let Outcome::Go(Action::OpenLink(l)) = up::key(&mut st, &KeyChord::plain("enter"), 1_000)
        else {
            panic!()
        };
        assert_eq!(l.url(), "https://claude.ai/code/session_01RoutineRun000003");
    }

    #[test]
    fn note_says_why_routines_are_missing_and_when_stale() {
        let mut st = st();
        assert_eq!(note(&st, 760 + 3_600), "routines · stale (1h ago)");
        st.hub.data.feed.routines.status = "unsupported".into();
        assert!(note(&st, 800).starts_with("routines not available: this `claude` version"));
        st.hub.data.feed.routines.status.clear();
        assert_eq!(note(&st, 800), "");
    }

    #[test]
    fn a_new_failed_run_toasts_once_never_on_first_load() {
        let mut st = UiState::default();
        let mut d = crate::views::feed::Data {
            now: 1,
            ..Default::default()
        };
        d.routines = st_data();
        up::on_feed_load(&mut st, &d);
        assert!(st.toast.is_none(), "first load is only counted");
        st.hub.data.feed = d.clone();
        let mut d2 = d.clone();
        d2.routines
            .runs
            .insert(0, rr(9, "trig_01CCCCCCCC", "failed", 950));
        up::on_feed_load(&mut st, &d2);
        assert!(st.toast.is_some());
    }

    fn st_data() -> Data {
        st().hub.data.feed.routines.clone()
    }
}
