//! Status at a glance: one [`Badge`] per activity (or PR row of any list), a few glyph cells
//! for the row and the same facts in words for Details. Pure: no I/O, no `App`.
//!
//! Every state has its own glyph, so `NO_COLOR` and 16-colour terminals lose nothing; the
//! colour only repeats it. Cell 0 is the "needs you" column: `!` when something waits for
//! the user, blank otherwise. PR cells are fixed columns: state, CI, review, merge, unread.

use crate::ui::Role;
use crate::ui::theme::Tone;
use neil_core::Light;
use neil_core::pr_status::{Ci, Merge, PrState, PrStatus, Review};
use neil_storage::ActivityEventRow;

/// One glyph and its colour.
pub type Cell = (&'static str, Tone);

const fn ro(x: Role) -> Tone {
    Tone::Role(x)
}

/// How an activity stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Badge {
    /// The row's status column, left to right (empty: this kind has no status).
    pub cells: Vec<Cell>,
    /// Something is waiting for the user.
    pub needs: bool,
    /// `label, value` lines for Details.
    pub facts: Vec<(&'static str, String)>,
    /// The first line of a pull request's Details: "Blocked by: …" or "Ready to merge".
    pub headline: Option<(String, bool)>,
    /// The row's label instead of the stored title (a watch: `pods · 3 pods · 1 Error`).
    pub row: Option<String>,
}

/// Why a live PR cannot merge yet, in words (`None`: nothing blocks it or it is not live):
/// "Blocked by: CI failing, changes requested" or "Ready to merge". The flag is `true` for
/// a blocker.
pub fn headline(s: &PrStatus) -> Option<(String, bool)> {
    if !s.live() {
        return None;
    }
    let mut why: Vec<&str> = vec![];
    if s.state == PrState::Draft {
        why.push("draft");
    }
    match s.ci {
        Ci::Fail => why.push("CI failing"),
        Ci::Running => why.push("CI running"),
        _ => {}
    }
    match s.review {
        Review::Changes => why.push("changes requested"),
        Review::Required => why.push("review required"),
        _ => {}
    }
    if s.merge == Merge::Conflicts {
        why.push("conflicts");
    }
    if !why.is_empty() {
        return Some((format!("Blocked by: {}", why.join(", ")), true));
    }
    (s.ci == Ci::Pass && s.review == Review::Approved && s.merge == Merge::Clean)
        .then(|| ("Ready to merge".to_string(), false))
}

impl Badge {
    /// The cells as plain text (what a `NO_COLOR` screen shows).
    pub fn glyphs(&self) -> String {
        self.cells.iter().map(|c| c.0).collect()
    }
}

const NEEDS: Cell = ("!", ro(Role::Warning));
const NONE: Cell = (" ", ro(Role::Muted));
const DOT: Cell = ("·", ro(Role::Muted));

fn attn(needs: bool) -> Cell {
    if needs { NEEDS } else { NONE }
}

/// A pull request. `unread`: it changed since the user last looked.
pub fn pr(s: &PrStatus, unread: bool) -> Badge {
    let live = s.live();
    let (state, state_w) = match s.state {
        PrState::Open => (("○", ro(Role::Success)), "open"),
        PrState::Draft => (("◌", ro(Role::Muted)), "draft"),
        PrState::Merged => (("●", Tone::Merged), "merged"),
        PrState::Closed => (("⊘", ro(Role::Danger)), "closed"),
    };
    let (ci, ci_w) = match s.ci {
        Ci::Pass => (("✓", ro(Role::Success)), "CI passing"),
        Ci::Fail => (("✗", ro(Role::Danger)), "CI failing"),
        Ci::Running => (("◔", ro(Role::Warning)), "CI running"),
        Ci::None => (DOT, "no CI"),
    };
    let (review, review_w) = match s.review {
        Review::Approved => (("✔", ro(Role::Success)), "approved"),
        Review::Changes => (("↺", ro(Role::Danger)), "changes requested"),
        Review::Required => (("?", ro(Role::Warning)), "review required"),
        Review::None => (DOT, "no review rule"),
    };
    let (merge, merge_w) = match s.merge {
        Merge::Clean => (("=", ro(Role::Success)), "mergeable"),
        Merge::Conflicts => (("≠", ro(Role::Danger)), "conflicts"),
        Merge::Unknown => (DOT, "merge state unknown"),
    };
    // Merged and closed PRs show their state only: nothing is left to do.
    let ready = s.state == PrState::Open
        && s.ci == Ci::Pass
        && s.review == Review::Approved
        && s.merge == Merge::Clean;
    let why = (s.state == PrState::Open || s.state == PrState::Draft)
        .then(|| {
            if s.ci == Ci::Fail {
                Some("CI is failing")
            } else if s.review == Review::Changes {
                Some("changes were requested")
            } else if s.merge == Merge::Conflicts {
                Some("it has conflicts")
            } else if ready {
                Some("ready to merge")
            } else {
                None
            }
        })
        .flatten()
        .or(unread.then_some("new activity"));
    let needs = why.is_some();
    let mut facts = vec![
        ("State", state_w.to_string()),
        ("CI", ci_w.to_string()),
        ("Review", review_w.to_string()),
        ("Merge", merge_w.to_string()),
    ];
    if unread {
        facts.push(("Activity", "new since you looked".into()));
    }
    facts.push((
        "Needs you",
        why.map_or("no".to_string(), |w| format!("yes: {w}")),
    ));
    let dim = |c: Cell| if live { c } else { (c.0, ro(Role::Muted)) };
    Badge {
        cells: vec![
            attn(needs),
            state,
            if live { ci } else { DOT },
            if live { review } else { DOT },
            if live { merge } else { DOT },
            if unread {
                ("•", ro(Role::Info))
            } else {
                NONE
            },
        ]
        .into_iter()
        .enumerate()
        .map(|(i, c)| if (2..=4).contains(&i) { dim(c) } else { c })
        .collect(),
        needs,
        facts,
        headline: headline(s),
        row: None,
    }
}

/// A PR whose state is not known yet (not fetched, or `gh` could not say).
pub fn pr_unknown() -> Badge {
    Badge {
        cells: vec![NONE, ("…", ro(Role::Muted)), DOT, DOT, DOT, NONE],
        needs: false,
        facts: vec![("State", "not read yet (needs gh)".into())],
        headline: None,
        row: None,
    }
}

/// A Claude session by the board's state name (`needs_me`, `working`, `cloud_waiting`, …).
/// `unread`: events the user has not seen.
pub fn session(state: &str, light: Light, unread: u32) -> Badge {
    let (glyph, word, needs) = match state {
        "needs_me" => (("‼", ro(Role::Danger)), "needs your decision", true),
        "maybe_waiting" | "cloud_waiting" => (
            ("?", ro(Role::Warning)),
            "waiting for your input or permission",
            true,
        ),
        "stalled" => (("‖", ro(Role::Warning)), "stalled", true),
        "failed" => (("✗", ro(Role::Danger)), "failed", true),
        "unknown_screen" => (("?", ro(Role::Warning)), "unclear screen", true),
        "working" | "cloud_busy" | "cloud_active" | "in_cloud" => {
            (("▶", ro(Role::Success)), "working", false)
        }
        "idle" | "cloud_idle" => (("◦", ro(Role::Muted)), "idle", false),
        "pending" => (("…", ro(Role::Muted)), "starting", false),
        "done" | "cloud_done" | "terminated" => (("✓", ro(Role::Muted)), "done", false),
        "discovered" => (("·", ro(Role::Muted)), "discovered", false),
        _ => match light {
            Light::Red => (("✗", ro(Role::Danger)), "needs attention", true),
            Light::Blue | Light::Yellow => (("?", ro(Role::Warning)), "needs attention", true),
            Light::Green => (("▶", ro(Role::Success)), "working", false),
            _ => (DOT, "unknown", false),
        },
    };
    let mut facts = vec![("State", word.to_string())];
    if unread > 0 {
        facts.push(("Unread", format!("{unread} new")));
    }
    facts.push(("Needs you", if needs { "yes" } else { "no" }.into()));
    Badge {
        cells: vec![
            attn(needs),
            glyph,
            if unread > 0 {
                ("•", ro(Role::Info))
            } else {
                NONE
            },
        ],
        needs,
        facts,
        headline: None,
        row: None,
    }
}

/// A command watch by its newest `start` / `exit` log rows (oldest first).
pub fn command(rows: &[ActivityEventRow], now: i64) -> Badge {
    let last = rows
        .iter()
        .rev()
        .find(|r| matches!(r.kind.as_str(), "start" | "exit"));
    let (glyph, word, needs) = match last {
        None => (DOT, "no run yet".to_string(), false),
        Some(r) if r.kind == "start" => (("◔", ro(Role::Warning)), "running".to_string(), false),
        Some(r) if r.text.starts_with("exit 0") => (
            ("✓", ro(Role::Success)),
            "last run ok (exit 0)".to_string(),
            false,
        ),
        Some(r) => (
            ("✗", ro(Role::Danger)),
            format!("last run failed ({})", r.text),
            true,
        ),
    };
    let mut facts = vec![("State", word)];
    if let Some(r) = last {
        let s = super::lanes::watchlog::ago(now - r.ts);
        facts.push((
            if r.kind == "start" {
                "Since"
            } else {
                "Last run"
            },
            format!("{s} ago"),
        ));
    }
    facts.push((
        "Needs you",
        if needs { "yes: it failed" } else { "no" }.into(),
    ));
    Badge {
        cells: vec![attn(needs), glyph],
        needs,
        facts,
        headline: None,
        row: None,
    }
}

/// The stage marks of a session (`rail::Mark`): glyph and colour, as the Stage heads and the
/// triage list draw them.
pub fn mark(m: neil_ui::rail::Mark) -> (&'static str, Role) {
    use neil_ui::rail::Mark;
    match m {
        Mark::Blocked => ("■", Role::Danger),
        Mark::Stuck => ("▲", Role::Warning),
        Mark::Ready => ("◆", Role::Info),
        Mark::Flowing => ("●", Role::Success),
        Mark::Rest => ("○", Role::Muted),
    }
}

/// A subscription: `ready` PRs waiting, none, paused, or in error.
pub fn subscription(ready: usize, paused: bool, error: bool) -> (String, Role) {
    if error {
        ("!".into(), Role::Danger)
    } else if paused {
        ("‖".into(), Role::Muted)
    } else if ready > 0 {
        (format!("●{ready}"), Role::Success)
    } else {
        ("○".into(), Role::Muted)
    }
}

/// An active session grant (`tui8-grants`): `⚿`, or `g` where the glyph may not draw
/// (16 colours, no UTF-8).
pub fn grant(utf8: bool) -> (&'static str, Role) {
    (if utf8 { "⚿" } else { "g" }, Role::Warning)
}

/// Files a local session changed and the user has not seen in review (`tui9-review`): two
/// cells, `Δ` and the count (`1`…`9`, `+` past nine); none when all are seen.
pub fn review(unseen: usize) -> Vec<(&'static str, Role)> {
    const N: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    match unseen {
        0 => vec![],
        n => vec![
            ("Δ", Role::Info),
            (N.get(n).copied().unwrap_or("+"), Role::Info),
        ],
    }
}
/// Handoff links (S4, `views/lanes/handoff.rs`): a local row whose work continued in the
/// cloud, and a cloud row that came from a local session.
pub const HANDOFF_OUT: Cell = ("→", ro(Role::Info));
pub const HANDOFF_IN: Cell = ("←", ro(Role::Info));
/// A session that waits in Neil's queue (`word`: `queued`, `queued: limit forecast`, …). The
/// hourglass is the lane's own glyph: it never shows `!`, because waiting for a slot is not
/// waiting for you.
pub fn queued(word: &str) -> Badge {
    Badge {
        cells: vec![NONE, ("◷", ro(Role::Muted)), NONE],
        needs: false,
        facts: vec![("State", word.to_string()), ("Needs you", "no".into())],
        headline: None,
        row: None,
    }
}
/// A session open in another Neil instance (`tui9-instances`, docs/PROFILES.md).
pub const ELSEWHERE: Cell = ("⧉", ro(Role::Info));

/// A PR whose review is requested from the user: it needs them (`!`), and Details say why.
pub fn wants_review(b: &mut Badge) {
    b.needs = true;
    match b.cells.first_mut() {
        Some(c) => *c = NEEDS,
        None => b.cells.push(NEEDS),
    }
    b.facts.push(("Review", "requested from you".into()));
}

/// An item row not read yet: `…`, and Details say what to run when it never reads.
pub fn item_unknown(why: &str) -> Badge {
    Badge {
        cells: vec![NONE, ("…", ro(Role::Muted))],
        needs: false,
        facts: vec![("State", why.into())],
        headline: None,
        row: None,
    }
}

/// The unread mark of an item row (a new comment since the user last looked).
pub const UNREAD: Cell = ("•", ro(Role::Info));

/// A row of an item kind (`neil_core::kind::State`): the "needs you" cell and the state's
/// glyph, the same eight glyphs for every kind. `needs` is already gated by the kind's
/// `can_need`.
pub fn item(st: &neil_core::kind::ItemState, needs: bool) -> Badge {
    use neil_core::kind::State as S;
    let tone = match st.state {
        S::Open | S::Waiting => ro(Role::Info),
        S::Running => ro(Role::Warning),
        S::Ok | S::Done => ro(Role::Success),
        S::Failed => ro(Role::Danger),
        S::Closed | S::Unknown => ro(Role::Muted),
    };
    let mut word = st.state.word().to_string();
    if !st.text.is_empty() {
        word = format!("{word} · {}", st.text);
    }
    Badge {
        cells: vec![attn(needs), (st.state.glyph(), tone)],
        needs,
        facts: vec![("State", word)],
        headline: None,
        row: None,
    }
}

/// A service (`kinds::service`): `◦` stopped, `◔` starting, `▶` up, `✓` exited 0, `✗`
/// exited non-zero or did not start (needs you), `↻` when it runs after a restart, `⧉` when
/// it runs in another instance (`elsewhere`, its name) and not here.
pub fn service(v: Option<&neil_orchestrator::service::View>, elsewhere: Option<&str>) -> Badge {
    use neil_orchestrator::service::Phase as P;
    if let (Some(n), false) = (elsewhere, v.is_some_and(|v| v.running())) {
        return Badge {
            cells: vec![NONE, ("⧉", ro(Role::Info))],
            needs: false,
            facts: vec![("State", format!("runs in instance {n}"))],
            headline: None,
            row: None,
        };
    }
    let Some(v) = v else {
        return Badge {
            cells: vec![NONE, ("◦", ro(Role::Muted))],
            needs: false,
            facts: vec![("State", "stopped".into())],
            headline: None,
            row: None,
        };
    };
    let glyph = match &v.phase {
        P::Stopped => ("◦", ro(Role::Muted)),
        P::Starting => ("◔", ro(Role::Warning)),
        P::Up => ("▶", ro(Role::Success)),
        P::Exited(0) => ("✓", ro(Role::Success)),
        P::Exited(_) | P::Failed(_) => ("✗", ro(Role::Danger)),
    };
    // A running service that restarted shows `↻` instead of `▶` (the status column has one
    // cell for the state at 80 columns); State says how often.
    let glyph = if v.restarts > 0 && v.running() {
        ("↻", ro(Role::Warning))
    } else {
        glyph
    };
    // A watch (docs/WATCHES.md): its parser's reading speaks over "up" while it runs or
    // after it ended.
    let glyph = match (&v.watch, &v.phase) {
        (Some(_), P::Stopped | P::Failed(_)) | (None, _) => glyph,
        (Some(w), _) => {
            use neil_core::kind::State as S;
            match w.state {
                S::Failed => ("✗", ro(Role::Danger)),
                S::Ok | S::Done if v.running() => glyph,
                S::Ok | S::Done => ("✓", ro(Role::Success)),
                S::Closed => ("⊘", ro(Role::Muted)),
                S::Open | S::Running | S::Waiting | S::Unknown => ("◔", ro(Role::Warning)),
            }
        }
    };
    let needs = v.needs();
    let cells = vec![attn(needs), glyph];
    let mut word = v.word();
    if v.restarts > 0 {
        let s = if v.restarts == 1 { "" } else { "s" };
        word = format!("{word} · restarted {} time{s}", v.restarts);
    }
    let mut facts = vec![("State", word)];
    if let Some(w) = &v.watch {
        let last = if v.running() { "" } else { "last: " };
        facts.push(("Watch", format!("{last}{}", w.text)));
    }
    Badge {
        cells,
        needs,
        facts,
        headline: None,
        row: None,
    }
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    fn st(f: impl FnOnce(&mut PrStatus)) -> PrStatus {
        let mut s = PrStatus::default();
        f(&mut s);
        s
    }

    #[test]
    fn every_pr_state_has_its_own_glyph_and_failures_need_you() {
        let b = pr(&PrStatus::default(), false);
        assert_eq!(b.glyphs(), " ○···".to_string() + " ");
        assert!(!b.needs);
        let b = pr(&st(|s| s.ci = Ci::Fail), false);
        assert_eq!(b.glyphs(), "!○✗·· ");
        assert!(b.needs);
        let b = pr(
            &st(|s| {
                s.ci = Ci::Pass;
                s.review = Review::Approved;
                s.merge = Merge::Clean;
            }),
            false,
        );
        assert_eq!(b.glyphs(), "!○✓✔= ", "ready to merge needs you");
        let b = pr(&st(|s| s.review = Review::Changes), true);
        assert_eq!(b.glyphs(), "!○·↺·•");
        let b = pr(&st(|s| s.merge = Merge::Conflicts), false);
        assert_eq!(b.glyphs(), "!○··≠ ");
    }

    #[test]
    fn merged_is_the_purple_tone_and_the_only_one() {
        let b = pr(&st(|s| s.state = PrState::Merged), false);
        assert_eq!(b.cells[1], ("●", Tone::Merged));
        let others = [PrState::Open, PrState::Draft, PrState::Closed];
        for o in others {
            assert_ne!(pr(&st(|s| s.state = o), false).cells[1].1, Tone::Merged);
        }
    }

    fn column(cells: impl IntoIterator<Item = &'static str>, what: &str) {
        let v: Vec<_> = cells.into_iter().collect();
        let mut u = v.clone();
        u.sort_unstable();
        u.dedup();
        assert_eq!(u.len(), v.len(), "{what}: two states share a glyph: {v:?}");
    }

    #[test]
    fn no_two_states_of_one_column_share_a_glyph() {
        let live = |f: fn(&mut PrStatus, usize)| {
            (0..4)
                .map(|i| {
                    let mut s = PrStatus::default();
                    s.ci = Ci::Pass;
                    f(&mut s, i);
                    s
                })
                .collect::<Vec<_>>()
        };
        let state = live(|s, i| {
            s.state = [
                PrState::Open,
                PrState::Draft,
                PrState::Merged,
                PrState::Closed,
            ][i];
        });
        column(state.iter().map(|s| pr(s, false).cells[1].0), "PR state");
        let ci = [Ci::Pass, Ci::Fail, Ci::Running, Ci::None];
        column(
            ci.iter().map(|c| {
                let mut s = PrStatus::default();
                s.ci = *c;
                pr(&s, false).cells[2].0
            }),
            "CI",
        );
        let rv = [
            Review::Approved,
            Review::Changes,
            Review::Required,
            Review::None,
        ];
        column(
            rv.iter().map(|c| {
                let mut s = PrStatus::default();
                s.ci = Ci::Pass;
                s.review = *c;
                pr(&s, false).cells[3].0
            }),
            "review",
        );
        let mg = [Merge::Clean, Merge::Conflicts, Merge::Unknown];
        column(
            mg.iter().map(|c| {
                let mut s = PrStatus::default();
                s.ci = Ci::Pass;
                s.merge = *c;
                pr(&s, false).cells[4].0
            }),
            "merge",
        );
        let sess = [
            "needs_me",
            "maybe_waiting",
            "stalled",
            "failed",
            "working",
            "idle",
            "pending",
            "done",
            "discovered",
        ];
        column(
            sess.iter().map(|k| session(k, Light::Grey, 0).cells[1].0),
            "session",
        );
        use neil_ui::rail::Mark;
        column(
            [
                Mark::Blocked,
                Mark::Stuck,
                Mark::Ready,
                Mark::Flowing,
                Mark::Rest,
            ]
            .into_iter()
            .map(|m| mark(m).0),
            "stage mark",
        );
        let subs = [
            subscription(2, false, false).0,
            subscription(0, false, false).0,
            subscription(0, true, false).0,
            subscription(0, false, true).0,
        ];
        let g: Vec<&str> = subs.iter().map(String::as_str).collect();
        let mut u = g.clone();
        u.sort_unstable();
        u.dedup();
        assert_eq!(u.len(), g.len(), "subscription: {g:?}");
    }

    #[test]
    fn idle_is_muted_and_a_decision_is_not_a_question() {
        assert_eq!(session("idle", Light::Grey, 0).cells[1].1, ro(Role::Muted));
        assert_eq!(
            session("working", Light::Green, 0).cells[1].1,
            ro(Role::Success)
        );
        assert_eq!(session("needs_me", Light::Red, 0).glyphs(), "!‼ ");
        assert_eq!(session("maybe_waiting", Light::Blue, 0).glyphs(), "!? ");
    }

    #[test]
    fn a_pr_says_what_blocks_it_or_that_it_is_ready() {
        let h = |f: fn(&mut PrStatus)| headline(&st(f)).map(|h| h.0);
        assert_eq!(
            h(|s| {
                s.ci = Ci::Fail;
                s.review = Review::Changes;
            }),
            Some("Blocked by: CI failing, changes requested".into())
        );
        assert_eq!(
            h(|s| {
                s.ci = Ci::Pass;
                s.review = Review::Approved;
                s.merge = Merge::Clean;
            }),
            Some("Ready to merge".into())
        );
        assert_eq!(h(|s| s.state = PrState::Merged), None);
        assert_eq!(h(|_| {}), None, "nothing known, nothing said");
    }

    #[test]
    fn a_merged_pr_is_quiet() {
        let b = pr(
            &st(|s| {
                s.state = PrState::Merged;
                s.ci = Ci::Fail;
            }),
            false,
        );
        assert_eq!(b.glyphs(), " ●··· ");
        assert!(!b.needs);
        assert!(
            pr(&st(|s| s.state = PrState::Closed), false)
                .glyphs()
                .contains('⊘')
        );
        assert!(
            pr(&st(|s| s.state = PrState::Draft), false)
                .glyphs()
                .contains('◌')
        );
    }

    #[test]
    fn sessions_waiting_or_failed_need_you_working_does_not() {
        assert!(session("needs_me", Light::Red, 0).needs);
        assert!(session("cloud_waiting", Light::Blue, 0).needs);
        assert!(session("failed", Light::Red, 0).needs);
        let w = session("working", Light::Green, 2);
        assert!(!w.needs);
        assert_eq!(w.glyphs(), " ▶•");
        assert_eq!(session("done", Light::Grey, 0).glyphs(), " ✓ ");
        assert_eq!(session("cloud_idle", Light::Blue, 0).glyphs(), " ◦ ");
    }

    fn ev(ts: i64, kind: &str, text: &str) -> ActivityEventRow {
        ActivityEventRow {
            id: ts,
            activity_id: 1,
            ts,
            kind: kind.into(),
            text: text.into(),
        }
    }

    #[test]
    fn a_command_is_running_ok_or_failed() {
        assert_eq!(command(&[], 0).glyphs(), " ·");
        assert_eq!(command(&[ev(1, "start", "")], 5).glyphs(), " ◔");
        let ok = command(&[ev(1, "start", ""), ev(2, "exit", "exit 0")], 9);
        assert_eq!((ok.glyphs().as_str(), ok.needs), (" ✓", false));
        let bad = command(&[ev(1, "exit", "exit 3")], 9);
        assert_eq!((bad.glyphs().as_str(), bad.needs), ("!✗", true));
        assert!(command(&[ev(1, "exit", "timed out")], 9).needs);
    }
}
