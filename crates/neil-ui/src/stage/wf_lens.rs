//! The Workflows lens (stage-spec §9.5, §12.4; PLAN task 15.1): the keys of the lens
//! mapped to the reducer of `views::workflows`. Like the hub lenses ([`super::hub_lens`])
//! the lens has no rows of the stage's own: the body is `views::workflows::screen`, drawn
//! by the one `ViewScreen`, and the selection is the list of the level in focus.
//!
//! Keys: row keys and `PgUp` `PgDn` `Home` `End` move; `Enter` or `l` opens the row (the
//! runs of a workflow, the steps of a run); `Esc` or `h` goes back one level; `[` `]` page
//! the output of a step; `/` is the filter field of the lens (its text filters the
//! workflows, [`filtered`]); `r` asks the app to read the workflows again. No key writes,
//! runs or answers anything. D1: the Scheduled group (Neil workflows and cloud routines);
//! `Alt+Enter` opens a routine on claude.ai, `Enter` its last run.
use super::{LensId, StageAction, act};
use crate::{
    Cmd, UiState,
    views::workflows::{Act, Out, reduce_with},
};

/// Whether the lens in focus is the Workflows lens.
pub fn in_focus(st: &UiState) -> bool {
    super::lens::lens_in_focus(st) == Some(LensId::Workflows)
}

/// The lens was opened (§9.1): the first workflow, the top level; the app reads the data.
pub(super) fn opened(st: &mut UiState, lens: LensId) {
    if lens == LensId::Workflows {
        st.hub.workflows.opened();
    }
}

/// The filter of the lens changed: it narrows the workflows, the selection starts again.
pub(super) fn filtered(st: &mut UiState, lens: LensId) {
    if lens != LensId::Workflows {
        return;
    }
    let text = super::lens::state(st, lens).map_or_else(String::new, |s| s.filter.text.clone());
    st.hub.workflows.set_filter(&text);
}

/// `Esc` in the lens: one level up. Returns whether there was a level to leave.
pub(super) fn peel(st: &mut UiState) -> bool {
    if !in_focus(st) {
        return false;
    }
    let now = st.stage_clock;
    let d = st.hub.data.workflows.clone();
    let sc = crate::routines::scheduled(&st.hub.data.feed.routines, now);
    reduce_with(&d, &sc, &mut st.hub.workflows, Act::Back, now) != Out::Bottom
}

/// A key of the Workflows lens (§12.4). `None`: not a key of the lens (a key of §12.1).
pub(super) fn key(st: &mut UiState, action: &'static StageAction) -> Option<Vec<Cmd>> {
    let is = |a: &StageAction| action == a;
    let a = if is(&act::ROW_DOWN) {
        Act::Down
    } else if is(&act::ROW_UP) {
        Act::Up
    } else if is(&act::ROW_HOME) {
        Act::Home
    } else if is(&act::ROW_END) {
        Act::End
    } else if is(&act::PAGE_DOWN) {
        Act::PageDown
    } else if is(&act::PAGE_UP) {
        Act::PageUp
    } else if is(&act::ROW_OPEN) || is(&act::UNFOLD) {
        Act::Open
    } else if is(&act::FOLD) {
        Act::Back
    } else if is(&act::GROUP_PREV) {
        Act::OutUp
    } else if is(&act::GROUP_NEXT) {
        Act::OutDown
    } else if is(&act::REFRESH) {
        Act::Reload
    } else if is(&act::GO_TYPE) {
        Act::OpenWeb
    } else if super::hub_lens::idle(action) || is(&act::LAYOUT) || is(&act::DISCARD) {
        return Some(vec![]);
    } else {
        return None;
    };
    let now = st.stage_clock;
    let d = st.hub.data.workflows.clone();
    let sc = crate::routines::scheduled(&st.hub.data.feed.routines, now);
    let out = reduce_with(&d, &sc, &mut st.hub.workflows, a, now);
    let link = |l: Option<crate::ClaudeLink>| {
        l.map(|link| Cmd::OpenClaude {
            link,
            profile: crate::profiles::active_label(st),
            by: st.profile.clone(),
        })
    };
    let cmd = match out {
        Out::Reload => {
            st.hub.workflows.want_load = true;
            None
        }
        // Links only: Neil never reads a routine's schedule (that needs a token).
        Out::OpenRun(id) => link(crate::ClaudeLink::session(&id)),
        Out::OpenRoutine(t) => link(crate::ClaudeLink::routine(&t)),
        Out::OpenHome => link(Some(crate::ClaudeLink::home())),
        _ => None,
    };
    Some(cmd.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use crate::UiState;
    use crate::routines::{Data, RoutineRun};
    use crate::views::workflows::rows;
    use neil_core::cloud_routines::Run;

    const NOW: i64 = 2_000_000;

    fn rr(n: u32, trigger: &str, title: &str, verdict: &str, ago: i64) -> RoutineRun {
        RoutineRun {
            run: Run {
                profile: "default".into(),
                session_id: format!("session_01RoutineRun{n:06}"),
                trigger_id: trigger.into(),
                title: title.into(),
                verdict: verdict.into(),
                started: NOW - ago - 60,
                ended: Some(NOW - ago),
            },
            local: None,
        }
    }

    fn st(runs: Vec<RoutineRun>) -> UiState {
        let mut st = UiState {
            stage_clock: NOW,
            ..UiState::default()
        };
        st.hub.data.feed.routines = Data {
            runs,
            fetched_at: Some(NOW),
            status: "ok".into(),
            read_upto: 0,
        };
        st
    }

    #[test]
    fn routines_group_by_name_and_count_in_words() {
        let st = st(vec![
            rr(1, "trig_01AAAAAAAA", "Nightly triage", "failed", 7200),
            rr(2, "trig_01AAAAAAAA", "Nightly triage", "ok", 90_000),
            rr(3, "trig_01BBBBBBBB", "nightly triage", "ok", 100_000),
            rr(4, "trig_01CCCCCCCC", "Weekly digest", "ok", 3 * 86_400),
            rr(5, "trig_01DDDDDDDD", "Old one", "ok", 20 * 86_400),
        ]);
        let r = rows(&st);
        let t: Vec<(&str, &str)> = r
            .iter()
            .map(|r| (r.text.as_str(), r.detail.as_str()))
            .collect();
        assert_eq!(t[0].0, "Scheduled");
        assert_eq!(
            t[1],
            ("Nightly triage", "3 runs this week · last failed 2h 0m ago")
        );
        assert_eq!(
            t[2],
            ("Weekly digest", "one run this week · last ok 3d ago")
        );
        assert_eq!(t[3], ("Old one", "no runs this week · last ok 20d ago"));
        assert_eq!(t[4].0, "Other routines are on claude.ai");
    }

    #[test]
    fn no_cron_says_schedule_on_claude_ai() {
        let mut st = st(vec![rr(1, "trig_01AAAAAAAA", "Nightly", "ok", 60)]);
        st.hub.workflows.wf.sel = 1;
        let km = crate::keymap::Keymap::defaults();
        let sc = crate::views::workflows::screen(&st, &km);
        assert!(
            sc.lines
                .iter()
                .any(|l| l.plain().contains("schedule on claude.ai"))
        );
    }
}
