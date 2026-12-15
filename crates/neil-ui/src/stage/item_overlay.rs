//! Pin, mute and snooze of the queue items that are no session: a pull request, a
//! workflow run, a config change, a Neil item (stage-spec §3 "Pinned items rank before
//! unpinned ones in the same class", "Snoozed (default 1 h): out until its time. Muted:
//! out until its state changes."; §12.3 "Any queue item or session: Shift+Down snooze ·
//! Shift+Up pin · Shift+Right mute"; §6.5 rule 4 `Ctrl+Z`; PLAN task 14.5).
//!
//! A session has its overlay on the board (`neil_board::Overlay`, kept by the
//! orchestrator). These kinds are no session, so Neil keeps their overlay itself:
//! [`ItemOverlays`], a small store by [`ItemKey`] in `StageData::items`.
//!
//! Pure and feature-free: no I/O, no clock. The reducer writes the store ([`press`], the
//! way back in `recover::undo`) and emits [`Cmd::ItemOverlay`]; the queue reads it when it
//! is made ([`shown`], called by `queue::of`); a board read tidies it ([`settled`]).
//!
//! Readings (the spec names the rules; these are the rules on today's data):
//! - **The state of an item** ("out until its state changes") is a fingerprint
//!   ([`state`]), a hash of a few facts its feed has: a pull request: why it waits and its
//!   head commit (`pr_items::state`: a push, and a change from "to review" to "ready to
//!   approve", end a mute); a run: why and the id of the run; a config change: the time
//!   the change was first seen; a Neil item: why, its id and its title (the title holds
//!   the count: "3 sessions to resume" after "2" is a new state) (`other_items::state`).
//!   A mute holds the fingerprint of the moment of the key. The item is out while its
//!   fingerprint is that one, and back when it differs.
//! - **Counts** (§3.1, I16): a snoozed or muted item of these kinds is out of the queue
//!   and out of the total, and in no other count. A session that is out is counted as
//!   quiet, because every session is counted once; these kinds are counted only as queue
//!   items (`prs`, `runs`, `config`, `neil`), so there is nothing else to count them as.
//! - **Pinned**: before the unpinned of its class (`queue::order`). A Neil item is class
//!   0: a pinned Neil item is before the other Neil items, whatever their age.
//! - **`Shift+Up` on a pinned item takes the pin off.** A session is unpinned in the
//!   classic layout; these items have no other place, so the key is a toggle. Taking a
//!   pin off writes no line in Handled and takes the line of the pin out of it (an act
//!   that was taken back is no act).
//! - **`overlay.allow`** of the config holds for these items as for sessions: an edit
//!   that is not allowed does nothing.
//! - **Stored** in the file of the stage state (`prefs::StagePrefs`, `ui-stage.toml`),
//!   next to `ui.handled`: Neil's own small state of the stage, written on a change by
//!   the shell's tick, off the UI thread. No table and no migration: the store is
//!   keys, flags, a number and times, and no other part of Neil reads it. At most
//!   [`MAX`] entries; beyond that the entry that was edited longest ago goes.
//! - **A snooze ends** at the first board read after its time (the shell reads the board
//!   on its own clock), as for a session ("snoozed at the board read", `queue`).
//! - **The stage** after snooze and mute takes the next item, as for a session (§6.5 rule
//!   1); a pin keeps the item. In a lens nothing advances (§12.4).
use super::{
    ActKind, StageAction,
    keys::act,
    other_items, pr_items,
    queue::{ExtItem, ItemKey, ItemKind},
    recover,
};
use crate::{Cmd, ReduceCtx, UiState};
use std::{borrow::Cow, collections::BTreeMap};

/// `Shift+Down` snoozes for this long (§3 "default 1 h").
pub const SNOOZE_SECS: i64 = 3600;
/// The most entries the store keeps.
pub const MAX: usize = 64;

/// What the person set on one item. An entry with nothing set is not kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ItemOverlay {
    pub pinned: bool,
    /// Muted in this state of the item ([`state`]).
    pub muted: Option<u64>,
    /// Out of the queue until this time (unix s).
    pub snooze_until: Option<i64>,
    /// Unix seconds of the last edit: the oldest entry goes at [`MAX`].
    pub at: i64,
}

impl ItemOverlay {
    fn empty(&self) -> bool {
        !self.pinned && self.muted.is_none() && self.snooze_until.is_none()
    }

    /// Snoozed at `now`.
    pub fn snoozed(&self, now: i64) -> bool {
        self.snooze_until.is_some_and(|t| t > now)
    }

    /// Out of the queue: snoozed at `now`, or muted in the state `state`.
    pub fn out(&self, state: u64, now: i64) -> bool {
        self.snoozed(now) || self.muted == Some(state)
    }
}

/// One edit of the store. A snooze holds its end, not a length: the same edit gives the
/// same store whenever it is applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemEdit {
    Pin(bool),
    /// `Some`: muted in this state. `None`: the mute is off.
    Mute(Option<u64>),
    /// `Some`: out until this time (unix s). `None`: the snooze is off.
    Snooze(Option<i64>),
}

impl ItemEdit {
    /// The word of the edit in `overlay.allow`.
    pub fn kind(self) -> &'static str {
        match self {
            ItemEdit::Pin(_) => "pin",
            ItemEdit::Mute(_) => "mute",
            ItemEdit::Snooze(_) => "snooze",
        }
    }
}

/// The overlay of the items that are no session, by item key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemOverlays {
    map: BTreeMap<ItemKey, ItemOverlay>,
}

impl ItemOverlays {
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn get(&self, key: &ItemKey) -> Option<&ItemOverlay> {
        self.map.get(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&ItemKey, &ItemOverlay)> {
        self.map.iter()
    }

    /// Puts a whole entry (the stored file). A session key, an empty entry and an entry
    /// beyond [`MAX`] are not taken. Returns whether it was taken.
    pub fn put(&mut self, key: ItemKey, o: ItemOverlay) -> bool {
        let ok = !key.kind.session() && !o.empty() && self.map.len() < MAX;
        if ok {
            self.map.insert(key, o);
        }
        ok
    }

    /// Applies `edit` to the item at `now`. A session key is not taken: a session has its
    /// overlay on the board. Returns whether the store changed.
    pub fn edit(&mut self, key: &ItemKey, edit: ItemEdit, now: i64) -> bool {
        if key.kind.session() {
            return false;
        }
        let was = self.map.get(key).copied();
        let mut o = was.unwrap_or_default();
        match edit {
            ItemEdit::Pin(on) => o.pinned = on,
            ItemEdit::Mute(m) => o.muted = m,
            ItemEdit::Snooze(t) => o.snooze_until = t,
        }
        if (ItemOverlay { at: 0, ..o })
            == was.map_or_else(Default::default, |w| ItemOverlay { at: 0, ..w })
        {
            return false;
        }
        o.at = now;
        if o.empty() {
            self.map.remove(key);
            return true;
        }
        self.map.insert(key.clone(), o);
        if self.map.len() > MAX {
            let oldest = (self.map.iter())
                .filter(|(k, _)| *k != key)
                .min_by_key(|(_, o)| o.at)
                .map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                self.map.remove(&k);
            }
        }
        true
    }

    /// The store without what has ended at `now`: a snooze whose time has come, and a mute
    /// of an item whose state is not the muted one any more (`state`: the fingerprint of
    /// an item the feeds list now; `None`: not listed, so nothing is known and the mute
    /// stays). `None`: nothing ended.
    pub fn settled(&self, now: i64, state: &dyn Fn(&ItemKey) -> Option<u64>) -> Option<Self> {
        let ended = |k: &ItemKey, o: &ItemOverlay| {
            let snooze = o.snooze_until.is_some_and(|t| t <= now);
            let mute = (o.muted).is_some_and(|m| state(k).is_some_and(|s| s != m));
            (snooze, mute)
        };
        if !self.map.iter().any(|(k, o)| ended(k, o) != (false, false)) {
            return None;
        }
        let mut map = BTreeMap::new();
        for (k, o) in &self.map {
            let (snooze, mute) = ended(k, o);
            let o = ItemOverlay {
                snooze_until: o.snooze_until.filter(|_| !snooze),
                muted: o.muted.filter(|_| !mute),
                ..*o
            };
            if !o.empty() {
                map.insert(k.clone(), o);
            }
        }
        Some(ItemOverlays { map })
    }
}

/// FNV-1a, 64 bit: the same number in every run (the stored mute is compared with it).
fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The fingerprint of the state of an outside item (module doc, "The state of an item").
pub fn state(st: &UiState, e: &ExtItem) -> u64 {
    fnv(&match e.kind {
        ItemKind::Pr => pr_items::state(&st.hub.data.prs, e),
        _ => other_items::state(e),
    })
}

fn key(e: &ExtItem) -> ItemKey {
    ItemKey::new(e.kind, e.id.as_str())
}

fn listed<'a>(st: &'a UiState, key: &ItemKey) -> Option<&'a ExtItem> {
    (st.stage.extra.iter()).find(|e| e.kind == key.kind && e.id == key.id)
}

/// The outside items as the queue takes them at `now` (§3): without the snoozed and the
/// muted, and with the pin of the store. With an empty store it is `StageData::extra`
/// itself, and nothing is copied.
pub fn shown(st: &UiState, now: i64) -> Cow<'_, [ExtItem]> {
    let (store, extra, rows) = (&st.stage.items, &st.stage.extra, &st.stage.row_snoozed);
    if store.is_empty() && rows.is_empty() {
        return Cow::Borrowed(extra);
    }
    let row_out = |e: &ExtItem| {
        !rows.is_empty() && rows.contains(&ItemKey::new(e.kind, e.id.to_ascii_lowercase()))
    };
    let all = extra
        .iter()
        .filter(|e| !row_out(e))
        .filter_map(|e| match store.get(&key(e)) {
            None => Some(e.clone()),
            Some(o) if o.out(state(st, e), now) => None,
            Some(o) => Some(ExtItem {
                pinned: e.pinned || o.pinned,
                ..e.clone()
            }),
        });
    Cow::Owned(all.collect())
}

/// The store without the snoozes and mutes that have ended at `now`
/// ([`ItemOverlays::settled`]), when that changes it. A board read writes it
/// (`queue::refresh`, the shell's board read), so a mute that ended does not come back
/// when the item is in its old state again.
pub fn settled(st: &UiState, now: i64) -> Option<ItemOverlays> {
    if st.stage.items.is_empty() {
        return None;
    }
    (st.stage.items).settled(now, &|k| listed(st, k).map(|e| state(st, e)))
}

/// What a key of §12.3 did to an item ([`press`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Did {
    Snoozed,
    Muted,
    Pinned,
    Unpinned,
}

impl Did {
    /// §6.5 rule 1: snooze and mute are an advance; a pin keeps the item.
    pub(super) fn advances(self) -> bool {
        matches!(self, Did::Snoozed | Did::Muted)
    }
}

fn allowed(ctx: &ReduceCtx, edit: ItemEdit) -> bool {
    ctx.cfg.overlay.allow.iter().any(|a| a == edit.kind())
}

/// `Shift+Down`, `Shift+Up`, `Shift+Right` on the outside item `key` (§12.3): the store
/// is edited, the act is written in Handled and on the `Ctrl+Z` list (§6.5 rule 4, with
/// the stage as it is now), and [`Cmd::ItemOverlay`] asks the shell to store it and to
/// make the queue again. The advance is the caller's. `None`: `action` is none of the
/// three, the key is a session, the feeds do not list the item, or the edit is not allowed
/// (`overlay.allow`): nothing was done.
pub(super) fn press(
    st: &mut UiState,
    action: &StageAction,
    key: &ItemKey,
    ctx: &ReduceCtx,
) -> Option<(Did, Vec<Cmd>)> {
    if key.kind.session() {
        return None;
    }
    let e = listed(st, key)?;
    let was = st.stage.items.get(key).copied().unwrap_or_default();
    let (did, edit) = if *action == act::SNOOZE {
        let until = ctx.now.saturating_add(SNOOZE_SECS);
        (Did::Snoozed, ItemEdit::Snooze(Some(until)))
    } else if *action == act::MUTE {
        (Did::Muted, ItemEdit::Mute(Some(state(st, e))))
    } else if *action == act::PIN && was.pinned {
        (Did::Unpinned, ItemEdit::Pin(false))
    } else if *action == act::PIN {
        (Did::Pinned, ItemEdit::Pin(true))
    } else {
        return None;
    };
    if !allowed(ctx, edit) {
        return None;
    }
    let changed = st.stage.items.edit(key, edit, ctx.now);
    let done = match did {
        Did::Snoozed => ActKind::Snoozed,
        Did::Muted => ActKind::Muted,
        Did::Pinned => ActKind::Pinned,
        Did::Unpinned => {
            // The pin is taken back: it is no act any more (module doc).
            let vm = &mut st.stage_vm;
            let pin = |k: &ItemKey, a: ActKind| k == key && a == ActKind::Pinned;
            if let Some(at) = vm.handled.iter().position(|h| pin(&h.key, h.act)) {
                vm.handled.remove(at);
            }
            vm.undo
                .retain(|u| !(pin(&u.key, u.act) && u.more.is_empty()));
            let cmd = Cmd::ItemOverlay {
                key: key.clone(),
                edit,
            };
            return Some((did, vec![cmd]));
        }
    };
    // A mute on an item that is muted in this state changed nothing: there is nothing to
    // take back, as for a session. A snooze on a snoozed item goes back to the time it had.
    let before = (changed || did == Did::Snoozed).then(|| st.stage_vm.snapshot(false));
    recover::did_on(st, key.clone(), done, before, None, ctx);
    if did == Did::Snoozed
        && let Some(a) = st.stage_vm.undo.last_mut()
    {
        a.snoozed_until = was.snooze_until.filter(|t| *t > ctx.now);
    }
    let cmd = Cmd::ItemOverlay {
        key: key.clone(),
        edit,
    };
    Some((did, vec![cmd]))
}

/// The key on the item of the pane in focus ([`press`]); after snooze and mute the stage
/// takes the next item (§6.5 rule 1), but never in a visit (§8.3). A pane that shows a session or a lens: nothing.
pub(super) fn on_stage(st: &mut UiState, action: &StageAction, ctx: &ReduceCtx) -> Vec<Cmd> {
    let key = (st.stage_vm.pane()).and_then(|p| recover::key_of(st, &p.object));
    let Some((did, cmds)) = key.and_then(|k| press(st, action, &k, ctx)) else {
        return vec![];
    };
    if did.advances() {
        // Never in a visit (§8.3 "Nothing advances").
        super::visit::put_away(st);
    }
    cmds
}

/// The edit that takes the housekeeping act `act` back on the outside item `key`
/// (`recover::undo`). `snoozed_until`: the snooze the item had before the act.
/// `Ok(None)`: the act is none of these. `Err`: not allowed now (`overlay.allow`).
pub(super) fn opposite(
    act: ActKind,
    snoozed_until: Option<i64>,
    ctx: &ReduceCtx,
) -> Result<Option<ItemEdit>, ()> {
    let edit = match act {
        ActKind::Snoozed => ItemEdit::Snooze(snoozed_until.filter(|t| *t > ctx.now)),
        ActKind::Pinned => ItemEdit::Pin(false),
        ActKind::Muted => ItemEdit::Mute(None),
        _ => return Ok(None),
    };
    match allowed(ctx, edit) {
        true => Ok(Some(edit)),
        false => Err(()),
    }
}

/// The name of an outside item in a notice: its title as the feed made it, else its id.
pub(super) fn title(st: &UiState, key: &ItemKey) -> String {
    listed(st, key).map_or_else(|| key.id.clone(), |e| e.title.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 2_000_000_000;

    fn k(kind: ItemKind, id: &str) -> ItemKey {
        ItemKey::new(kind, id)
    }

    fn ext(kind: ItemKind, id: &str, since: i64) -> ExtItem {
        ExtItem {
            kind,
            id: id.into(),
            since,
            pinned: false,
            profile: "default".into(),
            title: format!("title of {id}"),
            repo: String::new(),
            pr: (kind == ItemKind::Pr).then_some(pr_items::PrWhy::Review),
            why: match kind {
                ItemKind::Run => Some(other_items::Why::Run(other_items::RunWhy::Failed)),
                ItemKind::Config => Some(other_items::Why::Config),
                ItemKind::Neil => Some(other_items::Why::Neil(other_items::NeilWhy::Resume)),
                _ => None,
            },
        }
    }

    #[test]
    fn an_edit_is_kept_until_it_is_taken_off() {
        let mut s = ItemOverlays::default();
        let pr = k(ItemKind::Pr, "acme/api#7");
        assert!(s.edit(&pr, ItemEdit::Pin(true), NOW));
        assert!(!s.edit(&pr, ItemEdit::Pin(true), NOW + 5), "no change");
        assert_eq!(s.get(&pr).map(|o| (o.pinned, o.at)), Some((true, NOW)));
        assert!(s.edit(&pr, ItemEdit::Snooze(Some(NOW + 60)), NOW + 1));
        assert!(s.edit(&pr, ItemEdit::Mute(Some(9)), NOW + 2));
        let o = *s.get(&pr).unwrap();
        assert!(o.pinned && o.out(9, NOW) && o.out(1, NOW) && o.out(9, NOW + 60));
        assert!(
            !o.out(1, NOW + 60),
            "the snooze is over, the state is another"
        );
        assert!(s.edit(&pr, ItemEdit::Pin(false), NOW + 3));
        assert!(s.edit(&pr, ItemEdit::Snooze(None), NOW + 3));
        assert_eq!(s.len(), 1);
        assert!(s.edit(&pr, ItemEdit::Mute(None), NOW + 3));
        assert!(s.is_empty(), "an entry with nothing set is not kept");
        assert!(!s.edit(&pr, ItemEdit::Mute(None), NOW + 4));
    }

    #[test]
    fn a_session_has_no_entry() {
        let mut s = ItemOverlays::default();
        for kind in [ItemKind::Ask, ItemKind::Stuck] {
            assert!(!s.edit(&k(kind, "s1"), ItemEdit::Pin(true), NOW));
            let o = ItemOverlay {
                pinned: true,
                ..Default::default()
            };
            assert!(!s.put(k(kind, "s1"), o));
        }
        assert!(s.is_empty());
        assert!(!s.put(k(ItemKind::Pr, "a/b#1"), ItemOverlay::default()));
    }

    #[test]
    fn beyond_the_most_the_oldest_edit_goes() {
        let mut s = ItemOverlays::default();
        for i in 0..MAX as i64 {
            let key = k(ItemKind::Run, &format!("run-{i}"));
            assert!(s.edit(&key, ItemEdit::Pin(true), NOW + i));
        }
        assert_eq!(s.len(), MAX);
        assert!(s.edit(&k(ItemKind::Run, "new"), ItemEdit::Pin(true), NOW - 9));
        assert_eq!(s.len(), MAX);
        assert!(s.get(&k(ItemKind::Run, "run-0")).is_none(), "the oldest");
        assert!(s.get(&k(ItemKind::Run, "new")).is_some(), "never the new");
        assert!(s.get(&k(ItemKind::Run, "run-1")).is_some());
    }

    #[test]
    fn what_ended_leaves_the_store() {
        let mut s = ItemOverlays::default();
        let (a, b, c) = (
            k(ItemKind::Pr, "a/b#1"),
            k(ItemKind::Run, "r1"),
            k(ItemKind::Neil, "resume"),
        );
        s.edit(&a, ItemEdit::Snooze(Some(NOW + 60)), NOW);
        s.edit(&a, ItemEdit::Pin(true), NOW);
        s.edit(&b, ItemEdit::Mute(Some(5)), NOW);
        s.edit(&c, ItemEdit::Mute(Some(6)), NOW);
        // `b` is listed in the muted state, `c` is not listed: both mutes stay.
        let state = |key: &ItemKey| (*key == b).then_some(5);
        assert_eq!(s.settled(NOW + 59, &state), None);
        let t = s.settled(NOW + 60, &state).expect("the snooze ended");
        assert_eq!(
            t.get(&a).map(|o| (o.pinned, o.snooze_until)),
            Some((true, None))
        );
        assert_eq!(t.len(), 3);
        // `b` changed its state: its mute is over and its entry goes.
        let state = |key: &ItemKey| (*key == b).then_some(7);
        let t = s.settled(NOW, &state).expect("the mute ended");
        assert!(t.get(&b).is_none() && t.get(&c).is_some() && t.len() == 2);
    }

    #[test]
    fn the_fingerprint_is_the_same_in_every_run() {
        // FNV-1a 64 of "a" (the published test vector).
        assert_eq!(fnv("a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv(""), 0xcbf2_9ce4_8422_2325);
    }

    #[test]
    fn the_queue_takes_the_items_without_the_snoozed_and_the_muted() {
        let mut st = UiState::default();
        st.stage.extra = vec![
            ext(ItemKind::Pr, "a/b#1", NOW - 10),
            ext(ItemKind::Run, "r1", NOW - 20),
            ext(ItemKind::Config, "config", NOW - 30),
            ext(ItemKind::Neil, "resume", NOW - 40),
        ];
        assert!(matches!(shown(&st, NOW), Cow::Borrowed(_)), "no copy");
        let key = |i: usize| key(&st.stage.extra[i]);
        let (pr, run, cfg, neil) = (key(0), key(1), key(2), key(3));
        let muted = state(&st, &st.stage.extra[1]);
        st.stage
            .items
            .edit(&pr, ItemEdit::Snooze(Some(NOW + 60)), NOW);
        st.stage.items.edit(&run, ItemEdit::Mute(Some(muted)), NOW);
        st.stage.items.edit(&cfg, ItemEdit::Pin(true), NOW);
        let ids = |st: &UiState, now| -> Vec<(String, bool)> {
            (shown(st, now).iter())
                .map(|e| (e.id.clone(), e.pinned))
                .collect()
        };
        let both = [("config".to_string(), true), ("resume".to_string(), false)];
        assert_eq!(ids(&st, NOW), both);
        assert_eq!(ids(&st, NOW + 60).len(), 3, "the snooze ended at its time");
        // The config change is another one (seen at another time): a mute of it ends.
        let was = state(&st, &st.stage.extra[2]);
        st.stage.items.edit(&cfg, ItemEdit::Mute(Some(was)), NOW);
        assert_eq!(ids(&st, NOW), [("resume".to_string(), false)]);
        st.stage.extra[2].since = NOW - 1;
        assert_eq!(ids(&st, NOW), both);
        // The board read tidies: the mute of the config change is gone, the pin stays.
        let t = settled(&st, NOW).expect("a mute ended");
        assert_eq!(t.get(&cfg).map(|o| (o.pinned, o.muted)), Some((true, None)));
        assert!(t.get(&run).is_some_and(|o| o.muted == Some(muted)));
        // A Neil item with another count is in another state.
        let two = state(&st, &st.stage.extra[3]);
        st.stage.extra[3].title = "3 sessions to resume".into();
        assert_ne!(state(&st, &st.stage.extra[3]), two);
        let _ = neil;
    }

    #[test]
    fn a_row_snoozed_in_the_store_is_out_of_the_queue() {
        let mut st = UiState::default();
        st.stage.extra = vec![
            ext(ItemKind::Pr, "Acme/Widgets#42", NOW - 10),
            ext(ItemKind::Run, "r1", NOW - 20),
        ];
        st.stage.row_snoozed = [k(ItemKind::Pr, "acme/widgets#42")].into();
        let ids: Vec<_> = shown(&st, NOW).iter().map(|e| e.id.clone()).collect();
        assert_eq!(ids, ["r1"]);
    }
}
