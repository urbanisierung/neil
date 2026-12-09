//! The stage without an item (stage-spec §17 rows 1 to 7, I17; PLAN task 6.5): the
//! view-model and the mode words `Clear`, `Filtered`, `Stale`.
//!
//! The all-clear (`Clear`) needs all three: the queue is empty, no filter hides an item,
//! and at least one source was checked. Everything else that leaves the stage without an
//! item says what hides or what could not be checked.
//!
//! Pure and feature-free: no I/O, no clock; `now` is the age clock (`UiState::stage_clock`).
//! Task 6.1 wrote the types and the tests (`no_false_all_clear`); [`clear_vm`] is task 6.5.
use crate::{
    Cmd, KeyChord, ReduceCtx,
    model::UiState,
    stage::{
        act,
        age::age_text,
        handoff,
        keys::{Scope, StageAction},
        line::{FleetKind, STALE_SECS},
        pane::{self, Chip},
    },
};
use neil_core::sync_status::Tone as SourceTone;

fn group_digits(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The mode word of a stage without an item (§2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClearState {
    /// Nothing needs the person, and Neil could check that.
    Clear,
    /// A filter hides what waits.
    Filtered,
    /// What is shown is old: the sources could not be checked.
    Stale,
}

impl ClearState {
    pub fn word(self) -> &'static str {
        match self {
            ClearState::Clear => "Clear",
            ClearState::Filtered => "Filtered",
            ClearState::Stale => "Stale",
        }
    }
}

/// Why the stage has no item: the row of §17.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClearWhy {
    /// Row 1: the queue is empty. "Nothing needs you."
    Empty,
    /// Row 7: no sessions at all. "No sessions yet."
    NoSessions,
    /// Row 2: the profile filter hides the whole queue; `hidden` items wait outside it.
    ProfileFilter { profile: String, hidden: usize },
    /// Row 3: the `here` filter is on and only away items wait; `away` of them.
    HereFilter { away: usize },
    /// Row 4: no source could be checked (all are down or stale, or none was checked
    /// yet). Answer keys are off.
    SourcesDown,
    /// Row 5: the cloud list is down and nothing else waits; `watched` cloud sessions
    /// were not checked.
    CloudDown { watched: usize },
}

/// The stage without an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClearVm {
    pub state: ClearState,
    pub why: ClearWhy,
    /// The first line (§17 "Text"), with its counts. Never a reason text of a source: the
    /// warn card under it has that.
    pub text: String,
    /// The warn card under it (rows 2, 4, 5): the reason of a source, what the filter
    /// hides, the last-known counts.
    pub card: Option<String>,
    /// The keys it names (§17 "Key").
    pub keys: Vec<&'static str>,
    /// Row 4: the answer keys are off.
    pub answer_keys_off: bool,
    /// Sessions moving now (the chip of row 1).
    pub moving: usize,
    /// Row 1, "the digest": what changed since the person last saw the stage. Reading:
    /// Neil keeps no list of changes (`StageData::clear_seen` is a flag); the one line is
    /// the count of the OS notifications shown while the window was away ([`digest`]).
    /// Empty on every other row; an empty digest is not drawn.
    pub digest: Vec<String>,
    /// Row 1, "what is moving now": the fleet by state, from the counts of the queue
    /// (moving, review, quiet; no zero row). Reading: the queue keeps counts and no row a
    /// session, and nothing here scans the fleet, so a row is a state and its number.
    pub moving_rows: Vec<(FleetKind, usize)>,
    /// The start chips: the keys of [`Self::keys`] that act on the stage without an item
    /// (`Scope::Normal`), with the words of the registry. Filled by [`clear_screen`] only:
    /// the Line reads [`clear_vm`] for its word on every frame and needs no chips.
    pub start: Vec<Chip>,
    /// Row 7: the setup checklist under "No sessions yet." (the first-run screen, §9.7). The
    /// same items as the classic rail card (`setup::rail_checklist`); empty on every other
    /// row, and once the setup badge is gone (dismissed, hidden, nothing left). Filled by
    /// [`clear_screen`] only, like [`Self::start`].
    pub setup: Box<[crate::setup::RailItem]>,
}

/// [`clear_vm`] with its start chips, for the stage body.
pub fn clear_screen(st: &UiState, now: i64) -> Option<ClearVm> {
    let mut vm = clear_vm(st, now)?;
    vm.start = (vm.keys.iter())
        .filter_map(|k| {
            let chord: KeyChord = k.parse().ok()?;
            pane::chip_of(Scope::Normal, &chord)
                .or_else(|| Some(pane::chip_of_action(chord.clone(), own_action(k)?)))
        })
        .collect();
    if vm.why == ClearWhy::NoSessions {
        vm.setup = st
            .setup
            .as_ref()
            .and_then(crate::setup::rail_checklist)
            .unwrap_or_default()
            .into();
    }
    Some(vm)
}

/// The two keys that only a stage with no item has (§17 rows 4, 5): `r` check now and `o`
/// open the fix. No scope binds them (`Scope::Normal` is §12.1 alone, and a text key
/// there would lock a pane), so the stage with no item answers them here ([`press`]).
fn own_action(key: &str) -> Option<&'static StageAction> {
    match key {
        "r" => Some(&act::CHECK_NOW),
        "o" => Some(&act::OPEN_FIX),
        _ => None,
    }
}

/// The reason a source gave for its last failed check (`cloud: not signed in` is the text of
/// `source_ages` with the tone `Failed`): "not signed in". `None`: it did not fail, or gave
/// none.
pub fn failed_reason(st: &UiState, source: &str) -> Option<String> {
    st.source_ages
        .iter()
        .filter(|(_, tone)| *tone == SourceTone::Failed)
        .find_map(|(text, _)| {
            let (name, why) = text.split_once(':')?;
            (name.trim() == source).then(|| why.trim().to_string())
        })
        .filter(|r| !r.is_empty())
}

/// A key or a click on a chip, on the stage with no item: `r` asks the cloud source for
/// one check by the limiter of §11, and `o` opens the fix of the cloud list (the guide
/// of "Try cloud discovery", with its checks). Only a key the state names acts (§2.1: a
/// key that cannot act is not bound). `None`: not such a key; the caller goes on.
pub(super) fn press(
    st: &mut UiState,
    chord: &KeyChord,
    ctx: &ReduceCtx,
    now_ms: i64,
) -> Option<Vec<Cmd>> {
    let plain = !(chord.ctrl || chord.alt || chord.shift || chord.meta);
    if st.stage_vm.pane().is_some() || !plain {
        return None;
    }
    let vm = clear_vm(st, ctx.now)?;
    let action = own_action(&chord.key).filter(|_| vm.keys.contains(&chord.key.as_str()))?;
    Some(if *action == act::CHECK_NOW {
        handoff::check(st, true, now_ms)
    } else {
        vec![Cmd::OpenCloudGuide]
    })
}

/// The state of the stage when the queue has no item for it; `None` while the queue has
/// one (row 6 too: cloud items that waited when last checked stay in the queue).
///
/// `Stale` wins over `Filtered`, `Filtered` over `Clear`. Reads `st.stage.queue`,
/// `st.stage.profile`, `st.stage.here_only`, `st.source_as_of` and `st.source_ages`. It is
/// the one computation: the Line's mode word is its `state`.
///
/// Readings:
/// - A source is *checked* when its last good check is at most [`STALE_SECS`] old. The
///   sources are down (row 4) when none is checked, whether old or never read.
/// - The cloud is not checked and watched sessions exist (row 5): nothing else waits (the
///   queue is empty), but those sessions were not seen, so no all-clear. A cloud never
///   checked is the same.
/// - Row 5 needs no hidden items to be `Stale`; `Stale` wins over a filter.
/// - The first line never holds a reason (the source's text); the card has it. Without a
///   reason on record the card says so plainly.
pub fn clear_vm(st: &UiState, now: i64) -> Option<ClearVm> {
    let q = &*st.stage.queue;
    if !q.items.is_empty() {
        return None;
    }
    let a = &st.source_as_of;
    let fresh = |t: Option<i64>| t.is_some_and(|t| now - t <= STALE_SECS);
    let (cloud_ok, github_ok) = (fresh(a.cloud), fresh(a.github));
    let ago = |t: i64| age_text(t, now);
    let reason = |source: &str| failed_reason(st, source);
    let moving = q.all.moving;
    let mk = |state, why, text: String, card: Option<String>, keys: &[&'static str]| ClearVm {
        state,
        why,
        text,
        card,
        keys: keys.to_vec(),
        answer_keys_off: false,
        moving,
        digest: vec![],
        moving_rows: [
            (FleetKind::Moving, q.all.moving),
            (FleetKind::Review, q.all.review),
            (FleetKind::Quiet, q.all.quiet),
        ]
        .into_iter()
        .filter(|r| r.1 > 0)
        .collect(),
        start: vec![],
        setup: Box::default(),
    };
    // Row 4.
    if !cloud_ok && !github_ok {
        let old = [a.cloud, a.github].into_iter().flatten().min();
        let text = match old {
            Some(t) => format!(
                "Cannot check anything. Shown: the last known state, {} old.",
                ago(t)
            ),
            None => "Cannot check anything. Nothing was checked yet.".into(),
        };
        let card = reason("cloud").or_else(|| reason("github"));
        let mut vm = mk(ClearState::Stale, ClearWhy::SourcesDown, text, card, &["r"]);
        vm.answer_keys_off = true;
        return Some(vm);
    }
    // Row 5.
    if !cloud_ok && q.watched > 0 {
        let n = group_digits(q.watched);
        let text = match a.cloud {
            Some(t) => format!(
                "Nothing known needs you — but {n} cloud sessions were not checked for {}.",
                ago(t)
            ),
            None => format!("Nothing known needs you — but {n} cloud sessions were not checked."),
        };
        let why = reason("cloud").unwrap_or_else(|| "The cloud list could not be read.".into());
        let c = &q.all;
        let card = format!(
            "{why} Last known: {} moving, {} review, {} quiet.",
            group_digits(c.moving),
            group_digits(c.review),
            group_digits(c.quiet)
        );
        let why = ClearWhy::CloudDown { watched: q.watched };
        return Some(mk(ClearState::Stale, why, text, Some(card), &["o", "r"]));
    }
    // Rows 2 and 3.
    if q.hidden > 0 {
        if let (Some(name), true) = (st.stage.profile.as_deref(), q.hidden_profile > 0) {
            let label = st
                .profiles
                .iter()
                .find(|p| p.name == name)
                .map_or(name, |p| p.label.as_str());
            let others: Vec<String> = q
                .by_profile
                .iter()
                .filter(|(p, n)| p != name && *n > 0)
                .map(|(p, _)| {
                    let l = st.profiles.iter().find(|x| &x.name == p);
                    l.map_or(p.clone(), |x| x.label.clone())
                })
                .collect();
            let n = q.hidden_profile;
            let (items, waits) = if n == 1 {
                ("item", "waits")
            } else {
                ("items", "wait")
            };
            let mut card = format!(
                "{} {items} {waits} in {}. The profile filter hides them.",
                group_digits(n),
                others.join(" and ")
            );
            if let Some(t) = q.hidden_profile_since {
                card.push_str(&format!(" Oldest {}.", ago(t)));
            }
            let why = ClearWhy::ProfileFilter {
                profile: name.to_string(),
                hidden: n,
            };
            let text = format!("Nothing in {label} needs you.");
            let keys = &["Shift+P", "Ctrl+Shift+P"];
            return Some(mk(ClearState::Filtered, why, text, Some(card), keys));
        }
        let away = q.hidden_here;
        let text = format!(
            "Nothing here needs you. {} wait on claude.ai.",
            group_digits(away)
        );
        let why = ClearWhy::HereFilter { away };
        return Some(mk(ClearState::Filtered, why, text, None, &["Ctrl+Shift+P"]));
    }
    // Rows 7 and 1.
    if q.all.sessions == 0 {
        let text = "No sessions yet.".to_string();
        let keys = &["Ctrl+K", "Ctrl+,"];
        return Some(mk(
            ClearState::Clear,
            ClearWhy::NoSessions,
            text,
            None,
            keys,
        ));
    }
    let text = "Nothing needs you.".to_string();
    let mut vm = mk(ClearState::Clear, ClearWhy::Empty, text, None, &["Ctrl+K"]);
    vm.digest = digest(st.stage.missed);
    Some(vm)
}

/// The digest of row 1 (§17, §11): "3 notifications while you were away". A count only,
/// never what a notification said (I10).
pub fn digest(missed: usize) -> Vec<String> {
    match missed {
        0 => vec![],
        1 => vec!["1 notification while you were away".into()],
        n => vec![format!(
            "{} notifications while you were away",
            group_digits(n)
        )],
    }
}

/// §11: the digest is marked seen after this long in focus.
pub const DIGEST_SEEN_MS: u64 = 1500;

/// The window's side of the digest (PLAN 11.4): it brings `StageData::missed` up to the
/// notifier's count (`neil_core::notify_rt::missed`) and says when the count is marked
/// seen. In memory, no clock of its own: the loop passes its milliseconds.
///
/// Readings:
/// - Away (no focus), the digest follows the count.
/// - In focus the digest drawn does not change (no motion, §11): marked seen clears the
///   notifier's count, and the line goes with the next absence.
/// - In focus with an item in the queue the digest is dropped: the person reads the items
///   the notifications were about, and an all-clear later must not say they were away.
/// - Marked seen once per stretch in focus, whatever the stage shows.
#[derive(Clone, Copy, Debug, Default)]
pub struct DigestClock {
    since: Option<u64>,
    done: bool,
}

impl DigestClock {
    /// One step of the loop, read only. `missed`: the notifier's count now. Returns the
    /// count the digest says now and whether it is marked seen now with a count that was
    /// not zero (the caller then clears the notifier's count). The caller writes the count
    /// only when it changed: a write is a repaint.
    pub fn tick(
        &mut self,
        st: &UiState,
        focused: bool,
        missed: usize,
        now_ms: u64,
    ) -> (usize, bool) {
        if !focused {
            self.since = None;
            self.done = false;
            return (missed, false);
        }
        let t0 = *self.since.get_or_insert(now_ms);
        let shown = if st.stage.queue.items.is_empty() {
            st.stage.missed
        } else {
            0
        };
        if !self.done && now_ms.saturating_sub(t0) >= DIGEST_SEEN_MS {
            self.done = true;
            return (shown, missed > 0);
        }
        (shown, false)
    }

    /// [`Self::tick`] with its count written into `st`.
    pub fn apply(&mut self, st: &mut UiState, focused: bool, missed: usize, now_ms: u64) -> bool {
        let (n, seen) = self.tick(st, focused, missed, now_ms);
        if st.stage.missed != n {
            st.stage.missed = n;
        }
        seen
    }

    /// Milliseconds until the count is marked seen (0: nothing pending), for the loop's
    /// next wake-up.
    pub fn left_ms(&self, now_ms: u64) -> u32 {
        match self.since {
            Some(t0) if !self.done => DIGEST_SEEN_MS
                .saturating_sub(now_ms.saturating_sub(t0))
                .max(1) as u32,
            _ => 0,
        }
    }
}

/// The first-run card (§9.7, `ui.stage_intro`): what it shows. Words only; the GUI draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntroVm {
    /// The head: "This is the Stage layout".
    pub title: &'static str,
    /// The line under the head: what the stage holds.
    pub lead: &'static str,
    /// The old keys: (old key, what it was, what it is now) (§9.7 table).
    pub rows: Vec<[&'static str; 3]>,
    /// "Typed text never answers: ..." (§9.7).
    pub typed: &'static str,
    /// The queue order keys: (key, word).
    pub queue: Vec<(&'static str, &'static str)>,
    /// The key that closes the card.
    pub close: &'static str,
}

/// The card, when it is due: `None` once dismissed (the pref is false).
pub fn intro_vm(st: &UiState) -> Option<IntroVm> {
    st.stage_vm.intro.then(|| IntroVm {
        title: "This is the Stage layout",
        lead: "The oldest thing that waits for you is on the stage. The bar on top counts the rest.",
        rows: vec![
            ["Shift+I", "inbox", "the stage is the inbox; Alt+G is the list"],
            ["Ctrl+1 … Ctrl+6", "views", "Alt+S Alt+R Alt+F Alt+L Alt+D Ctrl+,"],
            ["Tab", "next view", "next pane"],
            ["/", "filter the rail", "find inside the pane; , finds anything"],
            ["Shift+U, Shift+N, Shift+W", "updates, notices, artifacts", ", and the name; updates are in the feed"],
            ["Enter on a run or a PR", "rerun, open", "Shift+R rerun… · o open"],
            ["y in a confirm", "confirm", "Ctrl+Enter"],
            ["Shift+A on a session", "auto-advance", "preference ui.advance; Shift+A is approve… on a PR"],
            ["Shift+O on a session", "open on claude.ai", "Alt+Enter; Shift+O is \"related beside\""],
        ],
        typed: "Typed text never answers: an answer key works only as the first key.",
        queue: vec![
            ("Down", "next"),
            ("Shift+Down", "snooze"),
            ("Shift+Up", "pin"),
            ("Shift+Right", "mute"),
        ],
        close: "Esc",
    })
}

/// Whether `c` closes the card: `Esc` alone, while the card is due.
pub fn intro_closes(st: &UiState, c: &KeyChord) -> bool {
    st.stage_vm.intro && c.key == "esc" && !(c.ctrl || c.shift || c.alt || c.meta)
}

/// `Esc` on the card: the card is not due again (`ui.stage_intro` false).
pub fn dismiss_intro(st: &mut UiState) {
    st.stage_vm.intro = false;
}

#[cfg(test)]
mod intro_tests {
    use super::*;

    fn chord(s: &str) -> KeyChord {
        s.parse().unwrap()
    }

    /// §9.7 "the first-run card": due until dismissed; `Esc` alone closes it; the card holds
    /// the old keys, the new ones, the typed-text rule and the arrow family.
    #[test]
    fn first_run_card_is_due_until_esc_closes_it() {
        let mut st = UiState::default();
        assert!(intro_vm(&st).is_none(), "not due: nothing drawn");
        st.stage_vm.intro = true;
        let vm = intro_vm(&st).expect("due: drawn");
        assert_eq!(vm.title, "This is the Stage layout");
        assert_eq!(vm.rows.len(), 9, "the nine old keys of §9.7");
        assert!(
            vm.rows
                .iter()
                .any(|r| r[0] == "Shift+I" && r[2].contains("the stage is the inbox"))
        );
        assert!(vm.typed.starts_with("Typed text never answers"));
        assert_eq!(vm.queue.len(), 4, "Down, Shift+Down, Shift+Up, Shift+Right");
        assert_eq!(vm.close, "Esc");

        assert!(intro_closes(&st, &chord("esc")));
        assert!(!intro_closes(&st, &chord("ctrl+esc")), "a chord is not Esc");
        assert!(!intro_closes(&st, &chord("enter")));
        assert!(!intro_closes(&st, &chord("y")));

        dismiss_intro(&mut st);
        assert!(!st.stage_vm.intro, "dismissing sets the pref false");
        assert!(intro_vm(&st).is_none());
        assert!(
            !intro_closes(&st, &chord("esc")),
            "nothing to close once dismissed"
        );
    }
}
