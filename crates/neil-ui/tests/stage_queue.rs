//! The queue (stage-spec.md §3, §3.1; PLAN.md task 4.5) on fixtures F and F2.
#[path = "support/stage_fixture.rs"]
mod stage_fixture;
use neil_board::{PrView, SessionView};
use neil_core::{Light, SessionId};
use neil_ui::{
    rail,
    stage::{
        queue::{
            AskKind, Counts, ExtItem, ItemKey, ItemKind, OPENED_SECS, Queue, QueueInput,
            STUCK_AFTER_SECS, build, counts, of, prefetch_next, refresh,
        },
        reach::reach_all,
    },
};
use stage_fixture::*;
use std::collections::{BTreeMap, BTreeSet};

// Positions in F and F2 (see `stage_fixture`): asks 0..40 by age, opened 40..42, stuck
// 42..65, moving 65..273 (272 is watched in F2), review 273..573, quiet 573..
const ASK_AWAY: usize = 0;
const ASK_HERE: usize = 2;
const OPENED: usize = 40;
const STUCK: usize = 42;
const MOVING: usize = 65;
const MOVING_LAST: usize = 272;

/// Everything the queue is built from, to change one thing and build again.
struct World {
    views: Vec<SessionView>,
    waits: BTreeMap<SessionId, i64>,
    perms: BTreeSet<SessionId>,
    extra: Vec<ExtItem>,
    opened: BTreeMap<SessionId, i64>,
    skipped: Vec<ItemKey>,
    profile: Option<String>,
    here_only: bool,
    now: i64,
}

impl World {
    fn of(fx: &Fixture) -> World {
        World {
            views: fx.views.clone(),
            waits: fx.state.inbox_waits.clone(),
            perms: BTreeSet::new(),
            extra: fx.extras(),
            opened: fx.state.stage.opened.clone(),
            skipped: vec![],
            profile: None,
            here_only: false,
            now: fx.now,
        }
    }

    fn empty() -> World {
        World {
            views: vec![],
            waits: BTreeMap::new(),
            perms: BTreeSet::new(),
            extra: vec![],
            opened: BTreeMap::new(),
            skipped: vec![],
            profile: None,
            here_only: false,
            now: NOW,
        }
    }

    fn with<T>(&self, f: impl FnOnce(&QueueInput) -> T) -> T {
        let mut facts = rail::facts(&self.views, &self.waits, &BTreeMap::new(), self.now);
        rail::mark_permissions(&mut facts, &self.perms);
        let reach = reach_all(&self.views, &[]);
        f(&QueueInput {
            views: &self.views,
            rail: &facts,
            reach: &reach,
            extra: &self.extra,
            opened: &self.opened,
            skipped: &self.skipped,
            profile: self.profile.as_deref(),
            here_only: self.here_only,
            stuck_after: STUCK_AFTER_SECS,
            now: self.now,
        })
    }

    fn queue(&self) -> Queue {
        let q = self.with(build);
        assert_eq!(self.with(counts), q.counts, "one count function");
        relations(&q);
        q
    }

    fn id(&self, i: usize) -> SessionId {
        self.views[i].facts.id.clone()
    }

    fn ask(&self, i: usize) -> ItemKey {
        ItemKey::new(ItemKind::Ask, self.views[i].facts.id.as_str())
    }

    fn stuck(&self, i: usize) -> ItemKey {
        ItemKey::new(ItemKind::Stuck, self.views[i].facts.id.as_str())
    }
}

/// The relations of §3.1 that the queue itself can check.
fn relations(q: &Queue) {
    for c in [&q.counts, &q.all] {
        assert_eq!(
            c.total,
            c.neil + c.asks + c.stuck + c.prs + c.runs + c.config
        );
        assert_eq!(
            c.sessions,
            c.asks + c.stuck + c.moving + c.review + c.quiet + c.opened
        );
        assert!(c.asks_here <= c.asks);
    }
    assert_eq!(q.items.len(), q.counts.total, "total = queue length");
    assert_eq!(q.hidden, q.all.total - q.counts.total);
    let n = |k| q.items.iter().filter(|i| i.kind == k).count();
    assert_eq!(n(ItemKind::Neil), q.counts.neil);
    assert_eq!(n(ItemKind::Ask), q.counts.asks);
    assert_eq!(n(ItemKind::Stuck), q.counts.stuck);
    assert_eq!(n(ItemKind::Pr), q.counts.prs);
    assert_eq!(n(ItemKind::Run), q.counts.runs);
    assert_eq!(n(ItemKind::Config), q.counts.config);
    let here = (q.items.iter())
        .filter(|i| i.kind == ItemKind::Ask && i.here)
        .count();
    assert_eq!(here, q.counts.asks_here);
    let keys: BTreeSet<_> = q.items.iter().map(|i| &i.key).collect();
    assert_eq!(keys.len(), q.items.len(), "an item is in the queue once");
    assert!(q.items.iter().all(|i| i.kind == i.key.kind));
}

fn keys(q: &Queue) -> Vec<ItemKey> {
    q.items.iter().map(|i| i.key.clone()).collect()
}

fn pos(q: &Queue, k: &ItemKey) -> Option<usize> {
    q.items.iter().position(|i| &i.key == k)
}

fn as_fixture(c: &Counts) -> FixtureCounts {
    FixtureCounts {
        neil: c.neil,
        asks: c.asks,
        asks_here: c.asks_here,
        stuck: c.stuck,
        prs: c.prs,
        runs: c.runs,
        config: c.config,
        moving: c.moving,
        review: c.review,
        quiet: c.quiet,
        opened: c.opened,
        sessions: c.sessions,
        total: c.total,
    }
}

fn ext(kind: ItemKind, id: &str, wait: i64) -> ExtItem {
    ExtItem {
        kind,
        id: id.into(),
        since: NOW - wait,
        pinned: false,
        profile: "default".into(),
        title: id.into(),
        repo: String::new(),
        pr: None,
        why: None,
    }
}

#[test]
fn golden_order_and_counts_on_f_and_f2() {
    for (name, fx) in [("F", fixture_f()), ("F2", fixture_f2())] {
        let q = World::of(&fx).queue();
        let golden: Vec<ItemKey> = fx.queue().iter().map(|r| fx.key(r)).collect();
        assert_eq!(golden.len(), 75, "{name}");
        assert_eq!(keys(&q), golden, "{name}: the order");
        assert_eq!(as_fixture(&q.counts), fx.counts, "{name}: the counts");
        assert_eq!(q.all, q.counts, "{name}: no filter");
        assert_eq!(q.hidden, 0, "{name}");
        assert!(!q.only_skipped, "{name}");
        // The reducer path gave the fixture's state the same queue.
        assert_eq!(*fx.state.stage.queue, q, "{name}: refresh");
        // What an item says of itself agrees with the fixture.
        for (item, r) in q.items.iter().zip(fx.queue()) {
            assert_eq!(item.since, NOW - r.wait, "{name}: {:?}", item.key);
            assert_eq!(item.wait(NOW), r.wait);
            assert!(!item.pinned && !item.skipped && !item.derived);
            assert_eq!(item.profile, "default");
            match r.kind {
                QueueKind::Ask | QueueKind::Stuck => {
                    let (v, m) = (&fx.views[r.index], &fx.meta[r.index]);
                    assert_eq!(item.watched, m.watched, "{name}: {:?}", item.key);
                    assert_eq!(item.here, !m.watched);
                    assert_eq!(item.title, v.title);
                    assert_eq!(item.repo, v.facts.repo.clone().unwrap());
                    // A watched ask: the wait is a lower bound (`≥`).
                    let ask = r.kind == QueueKind::Ask;
                    assert_eq!(item.wait_at_least, ask && m.watched);
                    assert_eq!(item.ask, ask.then_some(AskKind::Question));
                }
                _ => {
                    assert!(item.here && !item.watched && !item.wait_at_least);
                    assert_eq!(item.ask, None);
                }
            }
        }
        // The oldest is a watched ask: the Line prints `oldest ≥ 2d`.
        assert!(fx.oldest_is_watched_ask());
        assert!(q.items[0].wait_at_least);
        assert_eq!(q.items[0].wait(NOW), 2 * 86_400);
    }
}

#[test]
fn rank_is_wait_times_weight() {
    let fx = fixture_f();
    let q = World::of(&fx).queue();
    assert_eq!(ItemKind::Neil.weight(), 0);
    assert_eq!(ItemKind::Ask.weight(), 4);
    assert_eq!(ItemKind::Stuck.weight(), 2);
    for k in [ItemKind::Pr, ItemKind::Run, ItemKind::Config] {
        assert_eq!(k.weight(), 1);
    }
    for w in q.items.windows(2) {
        assert!(w[0].rank(NOW) >= w[1].rank(NOW), "{:?} {:?}", w[0], w[1]);
        assert_eq!(w[0].rank(NOW), w[0].wait(NOW) * w[0].kind.weight());
    }
}

#[test]
fn neil_items_are_first_by_age() {
    let fx = fixture_f();
    let mut w = World::of(&fx);
    w.extra.push(ext(ItemKind::Neil, "restart", 60));
    w.extra.push(ext(ItemKind::Neil, "safe-mode", 600));
    // A pinned ask stays behind them.
    w.views[ASK_HERE].overlay.pinned = true;
    let q = w.queue();
    assert_eq!(q.counts.neil, 2);
    assert_eq!(q.counts.total, 77);
    assert_eq!(q.items[0].key, ItemKey::new(ItemKind::Neil, "safe-mode"));
    assert_eq!(q.items[1].key, ItemKey::new(ItemKind::Neil, "restart"));
    assert_eq!(q.items[2].key, w.ask(ASK_HERE));
    assert!(q.items[0].here, "a Neil item acts in Neil");
}

#[test]
fn pinned_rank_before_unpinned() {
    let fx = fixture_f();
    let mut w = World::of(&fx);
    let base = keys(&w.queue());
    // The youngest stuck session and a young ask, pinned.
    let (young_stuck, young_ask) = (STUCK + 22, 39);
    w.views[young_stuck].overlay.pinned = true;
    w.views[young_ask].overlay.pinned = true;
    // A pinned pull request too (phase 14 pins outside items).
    w.extra[8].pinned = true;
    let q = w.queue();
    // Among the pinned: by rank. Stuck 3 min x 2 = 6 min; ask 1 min x 4 = 4 min; PR 30 min.
    let pr = ItemKey::new(ItemKind::Pr, w.extra[8].id.as_str());
    let want = [pr, w.stuck(young_stuck), w.ask(young_ask)];
    assert_eq!(keys(&q)[..3], want);
    assert!(q.items[..3].iter().all(|i| i.pinned));
    // The others keep their order.
    let rest: Vec<_> = base.iter().filter(|k| !want.contains(k)).cloned().collect();
    assert_eq!(keys(&q)[3..], rest);
    assert_eq!(as_fixture(&q.counts), fx.counts, "a pin changes no count");
}

#[test]
fn ties_older_first_then_id() {
    let fx = fixture_f();
    let mut w = World::empty();
    let mut put = |from: usize, id: &str, wait: i64| {
        let mut v = fx.views[from].clone();
        v.facts.id = id.parse().unwrap();
        v.last_change = NOW - wait;
        w.waits.insert(v.facts.id.clone(), NOW - wait);
        w.views.push(v);
    };
    // Rank 4 h each: an ask of 1 h, a stuck session of 2 h, a pull request of 4 h.
    put(ASK_HERE, "b-ask", 3600);
    put(STUCK, "a-stuck", 7200);
    // Equal rank and equal wait: by id.
    put(ASK_HERE, "a-ask", 3600);
    put(ASK_AWAY, "c-ask", 3600);
    w.extra.push(ext(ItemKind::Pr, "pr", 4 * 3600));
    w.extra.push(ext(ItemKind::Run, "a-run", 4 * 3600));
    let q = w.queue();
    let want = [
        ItemKey::new(ItemKind::Run, "a-run"),
        ItemKey::new(ItemKind::Pr, "pr"),
        ItemKey::new(ItemKind::Stuck, "a-stuck"),
        ItemKey::new(ItemKind::Ask, "a-ask"),
        ItemKey::new(ItemKind::Ask, "b-ask"),
        ItemKey::new(ItemKind::Ask, "c-ask"),
    ];
    assert_eq!(keys(&q), want);
    // The order does not depend on the order of the input.
    w.views.reverse();
    w.extra.reverse();
    assert_eq!(keys(&w.queue()), want);
}

#[test]
fn down_moves_an_item_to_the_end() {
    let fx = fixture_f();
    let mut w = World::of(&fx);
    let base = w.queue();
    let (first, second, sixth) = (
        base.items[0].key.clone(),
        base.items[1].key.clone(),
        base.items[5].key.clone(),
    );
    w.skipped = vec![first.clone()];
    let q = w.queue();
    assert_eq!(q.items[0].key, second);
    assert_eq!(q.items[74].key, first, "after every item not skipped");
    assert!(q.items[74].skipped);
    assert_eq!(q.items.iter().filter(|i| i.skipped).count(), 1);
    assert_eq!(q.counts, base.counts, "it still waits and still counts");
    assert!(!q.only_skipped);

    // Several skipped: in rank order among them, whatever the order of the skips.
    w.skipped = vec![sixth.clone(), first.clone()];
    let q = w.queue();
    assert_eq!(keys(&q)[73..], [first.clone(), sixth.clone()]);
    let rest: Vec<_> = keys(&base)
        .into_iter()
        .filter(|k| *k != first && *k != sixth)
        .collect();
    assert_eq!(keys(&q)[..73], rest);

    // A pinned skipped item is still after every item not skipped.
    w.views[ASK_AWAY].overlay.pinned = true;
    assert_eq!(base.items[0].key, w.ask(ASK_AWAY));
    assert_eq!(keys(&w.queue())[73..], [first.clone(), sixth]);

    // A key that is not in the queue (the item left) changes nothing.
    w.skipped = vec![ItemKey::new(ItemKind::Ask, "gone")];
    w.views[ASK_AWAY].overlay.pinned = false;
    assert_eq!(w.queue(), base);
}

#[test]
fn the_only_item_skipped_is_back_at_once() {
    let fx = fixture_f();
    let mut w = World::empty();
    w.views.push(fx.views[ASK_HERE].clone());
    let q = w.queue();
    assert!(!q.only_skipped);
    w.skipped = vec![w.ask(0)];
    let q = w.queue();
    assert_eq!(keys(&q), [w.ask(0)]);
    assert!(q.only_skipped, "skipped once · nothing else waits");
    assert_eq!((q.counts.asks, q.counts.total), (1, 1));
    // With a second item it is a plain skip again.
    w.extra.push(ext(ItemKind::Pr, "pr", 60));
    let q = w.queue();
    assert!(!q.only_skipped);
    assert_eq!(q.items[1].key, w.ask(0));
}

#[test]
fn opened_is_out_for_ten_minutes_then_back() {
    assert_eq!(OPENED_SECS, 600);
    for fx in [fixture_f(), fixture_f2()] {
        let mut w = World::of(&fx);
        let (a, b) = (w.ask(OPENED), w.ask(OPENED + 1));
        let q = w.queue();
        assert_eq!(q.counts.opened, 2);
        assert!(pos(&q, &a).is_none() && pos(&q, &b).is_none());

        // One second before the ten minutes: still out.
        w.now = NOW + OPENED_SECS - 1;
        let q = w.queue();
        assert_eq!((q.counts.opened, q.counts.total), (2, 75));

        // Still waiting 10 min after the open: back at its rank; `[opened]` falls.
        w.now = NOW + OPENED_SECS;
        let q = w.queue();
        assert_eq!(
            (q.counts.opened, q.counts.asks, q.counts.total),
            (0, 42, 77)
        );
        let at = pos(&q, &a).expect("back in the queue");
        assert!(q.items[at].wait_at_least);
        assert_eq!(q.items[at].wait(w.now), 3600 + OPENED_SECS);
        for p in q.items.windows(2) {
            assert!(p[0].rank(w.now) >= p[1].rank(w.now));
        }

        // Opened later: one is back, one is out.
        w.opened.insert(w.id(OPENED + 1), NOW + 1);
        let q = w.queue();
        assert_eq!((q.counts.opened, q.counts.total), (1, 76));
        assert!(pos(&q, &a).is_some() && pos(&q, &b).is_none());

        // Opening an ask of the queue takes it out of the total.
        w.now = NOW;
        w.opened = BTreeMap::from([(w.id(ASK_AWAY), NOW)]);
        let q = w.queue();
        assert_eq!(
            (q.counts.opened, q.counts.asks, q.counts.total),
            (1, 41, 76)
        );
        assert!(pos(&q, &w.ask(ASK_AWAY)).is_none());

        // The check saw it moving: it is done, not opened.
        w.views[ASK_AWAY].facts.light = Light::Green;
        w.views[ASK_AWAY].facts.state = "cloud_running".into();
        w.views[ASK_AWAY].last_change = NOW - 40;
        let q = w.queue();
        assert_eq!(q.counts.opened, 0);
        assert_eq!(q.counts.moving, fx.counts.moving + 1);
    }
}

#[test]
fn snoozed_and_muted_are_out() {
    let fx = fixture_f();
    let mut w = World::of(&fx);
    w.views[ASK_AWAY].overlay.muted = true;
    w.views[ASK_HERE].overlay.snooze_until = Some(NOW + 3600);
    w.views[STUCK].overlay.snooze_until = Some(NOW + 1);
    let q = w.queue();
    for k in [w.ask(ASK_AWAY), w.ask(ASK_HERE), w.stuck(STUCK)] {
        assert!(pos(&q, &k).is_none(), "{k:?}");
    }
    assert_eq!((q.counts.asks, q.counts.asks_here), (38, 9));
    assert_eq!((q.counts.stuck, q.counts.total), (22, 72));
    // Out of the queue they are listed with the quiet sessions.
    assert_eq!(q.counts.quiet, fx.counts.quiet + 3);
    assert_eq!(q.counts.sessions, 2000);

    // A snooze ends at its time; a mute holds.
    w.now = NOW + 3600;
    let q = w.queue();
    assert!(pos(&q, &w.ask(ASK_HERE)).is_some() && pos(&q, &w.stuck(STUCK)).is_some());
    assert!(pos(&q, &w.ask(ASK_AWAY)).is_none());

    // Snoozed wins over opened: it is not counted as opened.
    w.now = NOW;
    w.views[OPENED].overlay.muted = true;
    assert_eq!(w.queue().counts.opened, 1);
}

#[test]
fn profile_filter_narrows_and_reports_the_hidden() {
    let fx = fixture_f2();
    let mut w = World::of(&fx);
    let work = [ASK_AWAY, ASK_HERE, 7, OPENED, STUCK, MOVING, 300, 600, 601];
    for i in work {
        w.views[i].profile = "work".into();
    }
    w.extra[0].profile = "work".into();
    let all = w.queue();
    assert_eq!(as_fixture(&all.counts), fx.counts);

    w.profile = Some("work".into());
    let q = w.queue();
    assert_eq!(q.all, all.counts, "the unfiltered counts stay known");
    assert!(q.items.iter().all(|i| i.profile == "work"));
    assert_eq!((q.counts.asks, q.counts.asks_here), (3, 1));
    assert_eq!((q.counts.stuck, q.counts.prs, q.counts.total), (1, 1, 5));
    assert_eq!((q.counts.opened, q.counts.moving), (1, 1));
    assert_eq!((q.counts.review, q.counts.quiet), (1, 2));
    assert_eq!(q.counts.sessions, work.len());
    assert_eq!(q.hidden, 70);
    // The filtered items keep the order they have in the whole queue.
    let sub: Vec<_> = (all.items.iter())
        .filter(|i| i.profile == "work")
        .map(|i| i.key.clone())
        .collect();
    assert_eq!(keys(&q), sub);

    // A filter that hides the whole queue (§17 row 2).
    w.profile = Some("nobody".into());
    let q = w.queue();
    assert!(q.items.is_empty());
    assert_eq!((q.counts.total, q.counts.sessions, q.hidden), (0, 0, 75));
}

#[test]
fn here_filter_keeps_what_acts_in_neil() {
    for fx in [fixture_f(), fixture_f2()] {
        let mut w = World::of(&fx);
        let all = w.queue();
        w.here_only = true;
        let q = w.queue();
        assert!(q.items.iter().all(|i| i.here));
        // The 10 hosted asks, the 23 hosted stuck sessions and every non-session item.
        assert_eq!((q.counts.asks, q.counts.asks_here), (10, 10));
        assert_eq!((q.counts.stuck, q.counts.prs), (23, 9));
        assert_eq!((q.counts.runs, q.counts.config), (2, 1));
        assert_eq!((q.counts.total, q.hidden), (45, 30));
        assert_eq!(q.counts.opened, 0, "an opened ask is away");
        assert_eq!(q.all, all.counts);
        let sub: Vec<_> = (all.items.iter().filter(|i| i.here))
            .map(|i| i.key.clone())
            .collect();
        assert_eq!(keys(&q), sub);

        // Both filters.
        w.views[ASK_HERE].profile = "work".into();
        w.views[ASK_AWAY].profile = "work".into();
        w.profile = Some("work".into());
        let q = w.queue();
        assert_eq!(keys(&q), [w.ask(ASK_HERE)]);
        assert_eq!(q.hidden, 74);

        // Only away items wait (§17 row 3).
        let mut w = World::empty();
        w.views = fx.views[..2].to_vec();
        w.waits = fx.state.inbox_waits.clone();
        w.here_only = true;
        let q = w.queue();
        assert_eq!((q.items.len(), q.hidden, q.all.asks), (0, 2, 2));
    }
}

#[test]
fn an_ended_session_is_an_item_only_with_a_pull_request() {
    let fx = fixture_f();
    let mut w = World::of(&fx);
    // A hosted ask whose process ended, no pull request: not an item.
    w.views[ASK_HERE].facts.status = "exited".into();
    // A hosted stuck session (stalled) that ended, no pull request: not an item.
    w.views[STUCK].facts.status = "exited".into();
    let q = w.queue();
    assert!(pos(&q, &w.ask(ASK_HERE)).is_none());
    assert!(pos(&q, &w.stuck(STUCK)).is_none());
    assert_eq!(
        (q.counts.asks, q.counts.stuck, q.counts.total),
        (39, 22, 73)
    );
    assert_eq!(q.counts.quiet, fx.counts.quiet + 2);

    // A pull request is open: it is an item.
    let pr = |light, stage: &str| PrView {
        repo: "acme/api".into(),
        number: 7,
        light,
        stage: stage.into(),
    };
    w.views[ASK_HERE].prs = vec![pr(Light::Pending, "open")];
    assert!(pos(&w.queue(), &w.ask(ASK_HERE)).is_some());
    // A merged one with no finished checks does not count.
    w.views[ASK_HERE].prs = vec![pr(Light::Grey, "merged")];
    assert!(pos(&w.queue(), &w.ask(ASK_HERE)).is_none());
    // Checks finished and failed: stuck (CI failed).
    w.views[STUCK].prs = vec![pr(Light::Red, "open")];
    assert!(pos(&w.queue(), &w.stuck(STUCK)).is_some());

    // A failed session is stuck, ended or not.
    w.views[STUCK + 1].facts.status = "failed".into();
    assert!(pos(&w.queue(), &w.stuck(STUCK + 1)).is_some());
    // A watched ask: the status is the one of Neil's launcher, not of the session.
    w.views[ASK_AWAY].facts.status = "exited".into();
    assert!(pos(&w.queue(), &w.ask(ASK_AWAY)).is_some());
    // A session that still starts has not ended.
    w.views[5].facts.status = "spawning".into();
    assert!(pos(&w.queue(), &w.ask(5)).is_some());
}

#[test]
fn a_watched_session_silent_beyond_the_limit_is_stuck() {
    assert_eq!(STUCK_AFTER_SECS, 2 * 3600);
    let fx = fixture_f2();
    let mut w = World::of(&fx);
    assert!(fx.meta[MOVING_LAST].watched && !fx.meta[MOVING].watched);
    let silent = NOW - STUCK_AFTER_SECS - 1;
    w.views[MOVING_LAST].last_change = silent;
    // A hosted session is not judged by this rule (its own stall rule does that).
    w.views[MOVING].last_change = silent;
    let q = w.queue();
    let at = pos(&q, &w.stuck(MOVING_LAST)).expect("derived stuck");
    let item = &q.items[at];
    assert!(item.derived && item.watched && !item.here && !item.wait_at_least);
    assert_eq!(item.since, silent);
    assert!(pos(&q, &w.stuck(MOVING)).is_none());
    assert_eq!(q.counts.stuck, fx.counts.stuck + 1);
    assert_eq!(q.counts.moving, fx.counts.moving - 1);
    assert_eq!(q.counts.total, 76);
    // At the limit, not beyond: still moving.
    w.views[MOVING_LAST].last_change = NOW - STUCK_AFTER_SECS;
    assert_eq!(w.queue().counts.stuck, fx.counts.stuck);
    // An unknown time of the last event derives nothing.
    w.views[MOVING_LAST].last_change = 0;
    assert_eq!(w.queue().counts.stuck, fx.counts.stuck);
}

#[test]
fn a_permission_ask_is_named() {
    let fx = fixture_f();
    let mut w = World::of(&fx);
    w.perms.insert(w.id(ASK_HERE));
    let q = w.queue();
    let at = pos(&q, &w.ask(ASK_HERE)).unwrap();
    assert_eq!(q.items[at].ask, Some(AskKind::Permission));
    assert_eq!(q.counts.asks, 40, "a permission is an ask");
}

#[test]
fn archived_sessions_are_in_no_count() {
    let fx = fixture_f();
    let mut w = World::of(&fx);
    for i in [ASK_AWAY, OPENED, STUCK, MOVING, 300, 600] {
        w.views[i].archived = true;
    }
    let q = w.queue();
    assert_eq!(q.counts.sessions, 1994);
    assert_eq!(
        (q.counts.asks, q.counts.stuck, q.counts.opened),
        (39, 22, 1)
    );
    assert_eq!(q.counts.total, 73);
}

#[test]
fn outside_items_of_a_session_kind_are_not_taken() {
    let mut w = World::empty();
    w.extra.push(ext(ItemKind::Ask, "not-a-session", 60));
    w.extra.push(ext(ItemKind::Stuck, "not-a-session", 60));
    w.extra.push(ext(ItemKind::Run, "run", 60));
    assert_eq!(keys(&w.queue()), [ItemKey::new(ItemKind::Run, "run")]);
}

#[test]
fn prefetch_names_the_item_after_the_one_on_stage() {
    let fx = fixture_f();
    let q = World::of(&fx).queue();
    let k = |i: usize| q.items[i].key.clone();
    assert_eq!(
        prefetch_next(&q, None),
        Some(k(0)),
        "nothing on stage: the head"
    );
    assert_eq!(prefetch_next(&q, Some(&k(0))), Some(k(1)));
    assert_eq!(prefetch_next(&q, Some(&k(40))), Some(k(41)));
    // The last item: the advance goes to the head.
    assert_eq!(prefetch_next(&q, Some(&k(74))), Some(k(0)));
    // The item on the stage is not in the queue (a lens, a moving session): the head.
    let gone = ItemKey::new(ItemKind::Ask, "gone");
    assert_eq!(prefetch_next(&q, Some(&gone)), Some(k(0)));
    // Nothing else waits: nothing to fetch.
    let mut w = World::empty();
    assert_eq!(prefetch_next(&w.queue(), None), None);
    w.views.push(fx.views[ASK_HERE].clone());
    let one = w.queue();
    assert_eq!(prefetch_next(&one, Some(&w.ask(0))), None);
    assert_eq!(prefetch_next(&one, None), Some(w.ask(0)));
}

#[test]
fn refresh_writes_the_queue_only_when_it_changed() {
    let mut fx = fixture_f();
    let before = fx.state.stage.queue.clone();
    assert_eq!(before.items.len(), 75);
    // The same data: no write. (Later the ranks differ: an ask gains 4 s a second.)
    assert!(!refresh(&mut fx.state, &fx.views, NOW));
    assert!(std::sync::Arc::ptr_eq(&before, &fx.state.stage.queue));

    // Put off changes no rank and no count.
    fx.state.stage.put_off.push(before.items[0].key.clone());
    assert!(!refresh(&mut fx.state, &fx.views, NOW));
    assert!(std::sync::Arc::ptr_eq(&before, &fx.state.stage.queue));

    // `Down` on the head: a write, the head is last.
    fx.state.stage.skipped.push(before.items[0].key.clone());
    assert!(refresh(&mut fx.state, &fx.views, NOW));
    let q = fx.state.stage.queue.clone();
    assert_eq!(q.items[74].key, before.items[0].key);
    assert_eq!(q.counts, before.counts);

    // The filters of the state.
    fx.state.stage.here_only = true;
    assert!(refresh(&mut fx.state, &fx.views, NOW));
    assert_eq!(fx.state.stage.queue.hidden, 30);
    fx.state.stage.here_only = false;
    fx.state.stage.profile = Some("nobody".into());
    assert!(refresh(&mut fx.state, &fx.views, NOW));
    assert_eq!(fx.state.stage.queue.hidden, 75);

    // The opened items return with time alone.
    fx.state.stage.profile = None;
    fx.state.stage.skipped.clear();
    assert!(refresh(&mut fx.state, &fx.views, NOW + OPENED_SECS));
    assert_eq!(fx.state.stage.queue.counts.total, 77);
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// No starvation, a property over seeded queues: rank grows with the wait, so an item
/// that keeps waiting reaches the head while the person answers the head, even when a new
/// item arrives with every answer and whatever the kinds and pins of the others.
#[test]
fn no_item_starves() {
    let fx = fixture_f2();
    let kinds = [
        ItemKind::Ask,
        ItemKind::Ask,
        ItemKind::Stuck,
        ItemKind::Pr,
        ItemKind::Run,
        ItemKind::Config,
    ];
    for seed in 1..=60u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut w = World::empty();
        let mut n = 0usize;
        let mut add = |w: &mut World, rng: &mut Rng, wait: i64, pinned: bool| -> ItemKey {
            n += 1;
            let kind = kinds[rng.below(kinds.len() as u64) as usize];
            let id = format!("s{seed}-{n:05}");
            match kind {
                ItemKind::Ask | ItemKind::Stuck => {
                    let from = match (kind, rng.below(2)) {
                        (ItemKind::Ask, 0) => ASK_AWAY,
                        (ItemKind::Ask, _) => ASK_HERE,
                        _ => STUCK,
                    };
                    let mut v = fx.views[from].clone();
                    v.facts.id = id.parse().unwrap();
                    v.last_change = w.now - wait;
                    v.overlay.pinned = pinned;
                    w.waits.insert(v.facts.id.clone(), w.now - wait);
                    w.views.push(v);
                }
                _ => {
                    let mut e = ext(kind, &id, 0);
                    e.since = w.now - wait;
                    e.pinned = pinned;
                    w.extra.push(e);
                }
            }
            ItemKey::new(kind, id)
        };
        // The one that keeps waiting: any kind, not pinned, the youngest of all.
        let target = add(&mut w, &mut rng, 0, false);
        for _ in 0..rng.below(30) {
            let (wait, pinned) = (rng.below(200_000) as i64 + 1, rng.below(4) == 0);
            add(&mut w, &mut rng, wait, pinned);
        }
        let mut steps = 0usize;
        loop {
            let q = w.queue();
            let at = pos(&q, &target).expect("it still waits");
            if at == 0 {
                break;
            }
            steps += 1;
            let len = q.items.len();
            assert!(steps < 5_000, "seed {seed}: starved at {at} of {len}");
            // The person answers the head: it leaves.
            let head = q.items[0].key.clone();
            w.views.retain(|v| v.facts.id.as_str() != head.id);
            w.extra.retain(|e| e.id != head.id);
            // Time passes; now and then a new item arrives (never more than one an answer).
            w.now += rng.below(900) as i64 + 1;
            if rng.below(10) < 9 {
                add(&mut w, &mut rng, 0, false);
            }
        }
        // Once at the head, later arrivals of the same pin class do not pass it at once.
        let q = w.queue();
        assert_eq!(q.items[0].key, target, "seed {seed}");
    }
}

// ---------------------------------------------------------------------------------------
// Pull requests from `pr_watch` (PLAN 14.2)
// ---------------------------------------------------------------------------------------

fn watched_pr(n: u64, mine: bool, ready: bool) -> neil_ui::views::prs::Watched {
    neil_ui::views::prs::Watched {
        repo: "acme/api".into(),
        number: n,
        title: format!("Demo pull request {n}"),
        author: if mine { "me" } else { "ada" }.into(),
        mine,
        ready,
        reasons: if ready {
            vec![]
        } else {
            vec!["checks failing".into()]
        },
        head_sha: format!("{n:040x}"),
        url: String::new(),
        label: "team".into(),
    }
}

/// Two to approve, one to review, one of mine ready, one of mine not ready (no item).
fn pr_watch_data() -> neil_ui::views::prs::Data {
    neil_ui::views::prs::Data {
        watched: vec![
            watched_pr(301, false, true),
            watched_pr(302, true, true),
            watched_pr(303, false, false),
            watched_pr(304, false, true),
            watched_pr(305, true, false),
        ],
        policies: vec![neil_ui::views::prs::RepoPolicy {
            repo: "acme/api".into(),
            approve_allowed: true,
            auto_merge_allowed: true,
        }],
        now: NOW - 3 * 3600,
        ..Default::default()
    }
}

/// §3, §3.1 (I16), §5, §9.2: the watched pull requests are queue items of the kind `PR`,
/// in every count, on the Line, with their words; the fixture's own items stay.
#[test]
fn pull_requests_of_pr_watch_are_queue_items_in_every_count() {
    use neil_ui::stage::{
        line::line_vm,
        pr_items::{self, PrWhy},
        queue::{ItemFilter, needs_words, why_here},
    };
    for (name, mut fx) in [("F", fixture_f()), ("F2", fixture_f2())] {
        let before = (*fx.state.stage.queue).clone();
        fx.state.layout = neil_ui::model::LayoutKind::Stage;
        fx.state.hub.data.prs = pr_watch_data();
        // The fixture's hand-made pull requests are replaced by the fed ones; its runs
        // and config changes stay.
        assert!(pr_items::feed(&mut fx.state), "{name}");
        assert!(refresh(&mut fx.state, &fx.views, fx.now), "{name}");
        assert!(!pr_items::feed(&mut fx.state), "{name}: fed once");
        assert!(!refresh(&mut fx.state, &fx.views, fx.now), "{name}");
        let q = (*fx.state.stage.queue).clone();
        relations(&q);
        assert_eq!(q.counts.prs, 4, "{name}");
        assert_eq!(
            (
                q.counts.runs,
                q.counts.config,
                q.counts.asks,
                q.counts.stuck
            ),
            (
                before.counts.runs,
                before.counts.config,
                before.counts.asks,
                before.counts.stuck
            ),
            "{name}: the other kinds stay"
        );
        assert_eq!(
            q.counts.total,
            before.counts.total - before.counts.prs + 4,
            "{name}"
        );
        assert_eq!(q.counts.sessions, before.counts.sessions, "{name}");
        // The one count function says the same (I16).
        let reach = reach_all(&fx.views, &fx.state.attach_unavailable);
        let one = counts(&QueueInput {
            views: &fx.views,
            rail: &fx.state.rail,
            reach: &reach,
            extra: &fx.state.stage.extra,
            opened: &fx.state.stage.opened,
            skipped: &fx.state.stage.skipped,
            profile: None,
            here_only: false,
            stuck_after: fx.state.stage.stuck_after_secs(),
            now: fx.now,
        });
        assert_eq!(one, q.counts, "{name}");

        let prs: Vec<_> = (q.items.iter())
            .filter(|i| i.kind == ItemKind::Pr)
            .collect();
        let why = |n: u64| {
            let id = format!("acme/api#{n}");
            prs.iter().find(|i| i.key.id == id).and_then(|i| i.pr)
        };
        assert_eq!(
            [why(301), why(302), why(303), why(304), why(305)],
            [
                Some(PrWhy::Approve),
                Some(PrWhy::MergeMine),
                Some(PrWhy::Review),
                Some(PrWhy::Approve),
                None
            ],
            "{name}"
        );
        for i in &prs {
            // Every kind that is no session can be acted on in Neil (§3 `here`).
            assert!(i.here && !i.watched && !i.wait_at_least && i.ask.is_none());
            assert_eq!(i.key, ItemKey::new(ItemKind::Pr, i.key.id.as_str()));
            assert_eq!(
                neil_ui::stage::ObjectRef::of_item(&i.key),
                Some(neil_ui::stage::ObjectRef::Pr(i.key.id.clone()))
            );
            assert_eq!(why_here(i, fx.now), "PR, waited 3h, weight 1×", "{name}");
            assert_eq!(
                needs_words(i, None, fx.now),
                i.pr.unwrap().words(),
                "{name}"
            );
        }
        let words: BTreeSet<String> = prs.iter().map(|i| needs_words(i, None, fx.now)).collect();
        let want = ["ready to approve", "to review", "yours, ready to merge"];
        assert_eq!(words, want.iter().map(|w| w.to_string()).collect());

        // The Line (§5): the boxed `PR` with the count of the one count function.
        let vm = line_vm(&fx.state, None, None);
        let seg = (vm.kinds.iter())
            .find(|k| k.kind == ItemKind::Pr)
            .expect("the Line has the PR segment");
        assert_eq!((seg.text(true), seg.boxed()), ("PR 4".to_string(), true));
        assert_eq!(vm.total, q.counts.total, "{name}");

        // The filter words `pr` and `prs` of the Queue lens keep exactly them (§9.2).
        for word in ["pr", "prs", "PRs"] {
            let f = ItemFilter::of(word);
            assert_eq!(q.items.iter().filter(|i| f.keeps(i)).count(), 4, "{word}");
            assert!(
                q.items
                    .iter()
                    .filter(|i| f.keeps(i))
                    .all(|i| i.kind == ItemKind::Pr)
            );
        }
        // `here` keeps them: they are acted on in Neil.
        let here = ItemFilter::of("prs here");
        assert_eq!(q.items.iter().filter(|i| here.keeps(i)).count(), 4);

        // The profile filter of another profile hides them and counts them hidden.
        fx.state.stage.profile = Some("nobody".into());
        refresh(&mut fx.state, &fx.views, fx.now);
        let q = &fx.state.stage.queue;
        relations(q);
        assert_eq!((q.counts.prs, q.all.prs), (0, 4), "{name}");
    }
}

/// A pull request without its reason (fed by hand, as before 14.2) keeps the plain words.
#[test]
fn a_pull_request_without_a_reason_has_the_plain_words() {
    let mut w = World::empty();
    w.extra.push(ext(ItemKind::Pr, "acme/api#1", 3600));
    // A reason on another kind is not taken.
    let mut run = ext(ItemKind::Run, "nightly", 3600);
    run.pr = Some(neil_ui::stage::pr_items::PrWhy::Approve);
    w.extra.push(run);
    let q = w.queue();
    assert!(q.items.iter().all(|i| i.pr.is_none()));
    let pr = q.items.iter().find(|i| i.kind == ItemKind::Pr).unwrap();
    assert_eq!(
        neil_ui::stage::queue::needs_words(pr, None, NOW),
        "review and approve"
    );
}

// ---------------------------------------------------------------------------------------
// Workflow runs, config changes and Neil items (PLAN 14.4; `stage::other_items`)
// ---------------------------------------------------------------------------------------

/// The sources of the other kinds on a state: two finished runs that wait (one failed,
/// one dry run) and one that does not, a config change by Claude, and two Neil items
/// (a restart is needed, sessions can be resumed).
fn other_sources(st: &mut neil_ui::UiState, now: i64) {
    use neil_ui::updates::RunResult;
    let run = |id: &str, wf: &str, status: &str, ago: i64| RunResult {
        id: id.into(),
        workflow: wf.into(),
        status: status.into(),
        started: now - ago - 30,
        ended: Some(now - ago),
        ..Default::default()
    };
    st.layout = neil_ui::model::LayoutKind::Stage;
    st.hub.data.feed.runs = vec![
        run("run-3", "weekly-metrics", "ok", 600),
        run("run-2", "release-notes", "failed", 3 * 3600),
        run("run-1", "plan-migration", "dry-run", 4 * 3600),
    ];
    st.stage.told.config = Some(now - 1200);
    st.stage.told.restart = Some(now - 600);
    st.resumable = vec![("s-left".parse().unwrap(), "Left over".into())];
}

#[test]
fn runs_config_changes_and_neil_items_are_queue_items_in_every_count() {
    use neil_ui::stage::{
        ObjectRef,
        line::line_vm,
        other_items::{self, NeilWhy, RunWhy, Why},
        queue::{ItemFilter, needs_words, why_here},
    };
    for (name, mut fx) in [("F", fixture_f()), ("F2", fixture_f2())] {
        let before = (*fx.state.stage.queue).clone();
        let now = fx.now;
        other_sources(&mut fx.state, now);
        // The fixture's hand-made runs and config change are replaced by the fed ones;
        // its pull requests stay.
        assert!(other_items::feed(&mut fx.state, now), "{name}");
        assert!(refresh(&mut fx.state, &fx.views, now), "{name}");
        assert!(!other_items::feed(&mut fx.state, now + 60), "{name}: once");
        assert!(!refresh(&mut fx.state, &fx.views, now), "{name}");
        let q = (*fx.state.stage.queue).clone();
        relations(&q);
        let c = q.counts;
        assert_eq!((c.neil, c.runs, c.config), (2, 2, 1), "{name}");
        assert_eq!(
            (c.prs, c.asks, c.stuck, c.sessions),
            (
                before.counts.prs,
                before.counts.asks,
                before.counts.stuck,
                before.counts.sessions
            ),
            "{name}: the other kinds stay"
        );
        assert_eq!(
            c.total,
            c.neil + c.asks + c.stuck + c.prs + c.runs + c.config,
            "{name}: §3.1"
        );
        assert_eq!(c.total, q.items.len(), "{name}");
        assert_eq!(other_items::others_wait(&q), c.total - 2, "{name}");

        // Neil items are first, by age, whatever waits behind them (class 0, §3): the
        // resume item was found by this feed (now), the restart is 10 min old.
        let ids: Vec<&str> = q.items[..2].iter().map(|i| i.key.id.as_str()).collect();
        assert_eq!(ids, ["restart", "resume"], "{name}");
        assert!(q.items[2..].iter().all(|i| i.kind != ItemKind::Neil));
        assert!(
            q.items[2].rank(now) > q.items[0].rank(now),
            "{name}: not by weight"
        );
        // §17 row 9: the head of each of two Neil items.
        let heads: Vec<_> = (0..3)
            .map(|i| other_items::neil_position(&q.items, i))
            .collect();
        assert_eq!(
            heads,
            [
                Some("1 of 2 Neil items".to_string()),
                Some("2 of 2 Neil items".to_string()),
                None
            ],
            "{name}"
        );

        let of = |kind: ItemKind, id: &str| {
            let key = ItemKey::new(kind, id);
            (q.items.iter().find(|i| i.key == key)).unwrap_or_else(|| panic!("{name}: {id}"))
        };
        let rows = [
            (
                of(ItemKind::Neil, "restart"),
                Why::Neil(NeilWhy::Restart),
                "restart to apply the config",
                "Neil, waited 10m, first",
                ObjectRef::NeilItem("restart".into()),
            ),
            (
                of(ItemKind::Neil, "resume"),
                Why::Neil(NeilWhy::Resume),
                "sessions to resume",
                "Neil, waited 0s, first",
                ObjectRef::NeilItem("resume".into()),
            ),
            (
                of(ItemKind::Run, "run-2"),
                Why::Run(RunWhy::Failed),
                "failed",
                "run, waited 3h, weight 1×",
                ObjectRef::Run("run-2".into()),
            ),
            (
                of(ItemKind::Run, "run-1"),
                Why::Run(RunWhy::Review),
                "dry run to review",
                "run, waited 4h, weight 1×",
                ObjectRef::Run("run-1".into()),
            ),
            (
                of(ItemKind::Config, other_items::CONFIG_ID),
                Why::Config,
                "keep or discard",
                "config, waited 20m, weight 1×",
                ObjectRef::ConfigChange("config".into()),
            ),
        ];
        for (i, why, needs, here, object) in rows {
            assert_eq!(i.why, Some(why), "{name}");
            assert_eq!(needs_words(i, None, now), needs, "{name}");
            assert_eq!(why_here(i, now), here, "{name}");
            assert_eq!(ObjectRef::of_item(&i.key), Some(object), "{name}");
            // Every kind that is no session is acted on in Neil; none is an ask (no
            // answer key has anything to act on, §6 rule 3).
            assert!(i.here && !i.watched && !i.wait_at_least && i.ask.is_none());
            assert!(i.pr.is_none() && i.repo.is_empty());
        }

        // The Line (§5): `Neil 2` first, then asks and stuck, then boxed PR, run, config.
        let vm = line_vm(&fx.state, None, None);
        let segs: Vec<(ItemKind, String, bool, bool)> = (vm.kinds.iter())
            .map(|k| (k.kind, k.text(true), k.boxed(), k.dim))
            .collect();
        assert_eq!(segs[0], (ItemKind::Neil, "Neil 2".into(), false, false));
        let kinds: Vec<ItemKind> = segs.iter().map(|s| s.0).collect();
        use ItemKind::*;
        assert_eq!(kinds, [Neil, Ask, Stuck, Pr, Run, Config], "{name}");
        assert_eq!(segs[4], (Run, "run 2".into(), true, false), "{name}");
        assert_eq!(segs[5], (Config, "config 1".into(), true, false), "{name}");
        assert_eq!(vm.total, c.total, "{name}");
        let printed: usize = vm.kinds.iter().map(|k| k.n).sum();
        assert_eq!(printed, c.total, "{name}: the printed kinds add up (I16)");
        // `next` names a Neil item first, by its fixed title.
        assert_eq!(vm.next[0].title, "Restart to apply the config");

        // The filter words of the Queue lens (§9.2) keep exactly the kind.
        for (word, kind, n) in [
            ("run", Run, 2),
            ("runs", Run, 2),
            ("config", Config, 1),
            ("neil", Neil, 2),
            ("Neil", Neil, 2),
        ] {
            let f = ItemFilter::of(word);
            let kept: Vec<_> = q.items.iter().filter(|i| f.keeps(i)).collect();
            assert_eq!(kept.len(), n, "{name}: {word}");
            assert!(kept.iter().all(|i| i.kind == kind), "{name}: {word}");
            // `here` keeps every one of them.
            let f = ItemFilter::of(&format!("{word} here"));
            assert_eq!(q.items.iter().filter(|i| f.keeps(i)).count(), n, "{word}");
        }
        let f = ItemFilter::of("runs neil");
        assert_eq!(q.items.iter().filter(|i| f.keeps(i)).count(), 4, "{name}");

        // The `here` filter of the queue keeps every kind that is no session (§3).
        fx.state.stage.here_only = true;
        refresh(&mut fx.state, &fx.views, now);
        let h = fx.state.stage.queue.clone();
        relations(&h);
        assert_eq!(
            (h.counts.neil, h.counts.runs, h.counts.config, h.counts.prs),
            (2, 2, 1, c.prs),
            "{name}"
        );
        assert_eq!(h.items[0].key, ItemKey::new(Neil, "restart"), "{name}");
        fx.state.stage.here_only = false;

        // The sources empty again: the items are gone, a zero run and config stay on
        // the Line, dim; no Neil segment at all.
        fx.state.hub.data.feed.runs.clear();
        fx.state.stage.told = Default::default();
        fx.state.resumable.clear();
        assert!(other_items::feed(&mut fx.state, now), "{name}");
        refresh(&mut fx.state, &fx.views, now);
        let c = fx.state.stage.queue.counts;
        assert_eq!((c.neil, c.runs, c.config), (0, 0, 0), "{name}");
        let vm = line_vm(&fx.state, None, None);
        let segs: Vec<(ItemKind, String, bool, bool)> = (vm.kinds.iter())
            .map(|k| (k.kind, k.text(true), k.boxed(), k.dim))
            .collect();
        assert!(segs.iter().all(|s| s.0 != Neil), "{name}");
        assert!(segs.contains(&(Run, "run 0".into(), true, true)), "{name}");
        assert!(
            segs.contains(&(Config, "config 0".into(), true, true)),
            "{name}"
        );
    }
}

/// §3: a Neil item is class 0. It is first however long anything else waited and
/// whatever is pinned; two of them are in the order of their age.
#[test]
fn fed_neil_items_rank_first_by_age_regardless_of_weight() {
    use neil_ui::stage::other_items;
    let mut fx = fixture_f();
    let now = fx.now;
    fx.state.layout = neil_ui::model::LayoutKind::Stage;
    fx.state.safe_mode = Some(Default::default());
    assert!(other_items::feed(&mut fx.state, now - 30));
    // A later feed finds sessions to resume; the safe-mode item keeps its wait.
    fx.state.resumable = vec![("s-left".parse().unwrap(), "Left over".into())];
    assert!(other_items::feed(&mut fx.state, now - 10));
    // An ask is pinned: it stays behind.
    let pinned = fx.views[ASK_HERE].facts.id.clone();
    fx.views[ASK_HERE].overlay.pinned = true;
    let waits = fx.state.inbox_waits.clone();
    fx.state.rail = std::sync::Arc::new(rail::facts(&fx.views, &waits, &BTreeMap::new(), now));
    refresh(&mut fx.state, &fx.views, now);
    let q = &fx.state.stage.queue;
    relations(q);
    let head: Vec<(ItemKind, &str, i64)> = (q.items[..3].iter())
        .map(|i| (i.kind, i.key.id.as_str(), i.wait(now)))
        .collect();
    assert_eq!(
        head,
        [
            (ItemKind::Neil, "safe-mode", 30),
            (ItemKind::Neil, "resume", 10),
            (ItemKind::Ask, pinned.as_str(), q.items[2].wait(now)),
        ]
    );
    assert_eq!(
        q.items[0].rank(now),
        0,
        "weight 0: the rank is not what puts it first"
    );
    assert!(q.items[3..].iter().all(|i| i.rank(now) > 0));
    assert_eq!(q.counts.neil, 2);
    // A Neil item the person moved on from (`Down`) goes to the end like every item.
    let key = q.items[0].key.clone();
    fx.state.stage.skipped.push(key.clone());
    refresh(&mut fx.state, &fx.views, now);
    let q = &fx.state.stage.queue;
    assert_eq!(q.items.last().map(|i| &i.key), Some(&key));
    assert_eq!(q.items[0].key.id, "resume");
}

/// An item fed by hand without its reason (as before 14.4) keeps the plain words, and a
/// reason of another kind is not taken.
#[test]
fn a_run_without_a_reason_has_the_plain_words() {
    use neil_ui::stage::{other_items::Why, queue::needs_words};
    let mut w = World::empty();
    w.extra.push(ext(ItemKind::Run, "nightly", 3600));
    w.extra.push(ext(ItemKind::Neil, "restart", 60));
    let mut config = ext(ItemKind::Config, "config-0", 60);
    config.why = Some(Why::Neil(neil_ui::stage::other_items::NeilWhy::Limit));
    w.extra.push(config);
    let q = w.queue();
    assert!(q.items.iter().all(|i| i.why.is_none()));
    let words: Vec<String> = q.items.iter().map(|i| needs_words(i, None, NOW)).collect();
    assert_eq!(
        words,
        [
            "needs you in Neil",
            "failed or wants review",
            "config change by Claude"
        ]
    );
}

// ---------------------------------------------------------------------------------------
// Pin, mute and snooze of the items that are no session (PLAN task 14.5)
// ---------------------------------------------------------------------------------------

/// §3 "Snoozed: out until its time. Muted: out until its state changes. Pinned items rank
/// before unpinned ones in the same class", §3.1 (I16), for a pull request, a run, a
/// config change and a Neil item. One that is out is in no item and in no count: these
/// kinds are counted only as queue items, and no session count moves.
#[test]
fn outside_items_are_snoozed_muted_and_pinned_by_their_own_overlay() {
    use neil_ui::stage::{
        item_overlay::{self, ItemEdit, SNOOZE_SECS},
        other_items, pr_items,
    };
    let mut fx = fixture_f();
    let now = fx.now;
    fx.state.hub.data.prs = pr_watch_data();
    other_sources(&mut fx.state, now);
    assert!(pr_items::feed(&mut fx.state));
    assert!(other_items::feed(&mut fx.state, now));
    assert!(refresh(&mut fx.state, &fx.views, now));
    let full = (*fx.state.stage.queue).clone();
    relations(&full);
    assert_eq!(
        (full.counts.prs, full.counts.runs, full.counts.config),
        (4, 2, 1)
    );
    assert_eq!(full.counts.neil, 2);

    let keys = [
        ItemKey::new(ItemKind::Pr, "acme/api#301"),
        ItemKey::new(ItemKind::Run, "run-2"),
        ItemKey::new(ItemKind::Config, other_items::CONFIG_ID),
        ItemKey::new(ItemKind::Neil, "resume"),
    ];
    let of_kind = |c: &Counts, k: ItemKind| match k {
        ItemKind::Pr => c.prs,
        ItemKind::Run => c.runs,
        ItemKind::Config => c.config,
        _ => c.neil,
    };
    let state = |st: &neil_ui::UiState, key: &ItemKey| {
        let e = (st.stage.extra.iter()).find(|e| e.kind == key.kind && e.id == key.id);
        item_overlay::state(st, e.expect("a fed item"))
    };
    // Out: one item less of its kind and in the total, with and without a filter; every
    // other count is as it was.
    let out = |q: &Queue, key: &ItemKey, what: &str| {
        relations(q);
        assert!(pos(q, key).is_none(), "{what}: {key:?}");
        for (c, was) in [(&q.counts, &full.counts), (&q.all, &full.all)] {
            assert_eq!(c.total, was.total - 1, "{what}: {key:?}");
            assert_eq!(
                of_kind(c, key.kind),
                of_kind(was, key.kind) - 1,
                "{what}: {key:?}"
            );
            assert_eq!(
                (c.sessions, c.asks, c.stuck, c.quiet, c.opened, c.moving),
                (
                    was.sessions,
                    was.asks,
                    was.stuck,
                    was.quiet,
                    was.opened,
                    was.moving
                ),
                "{what}: {key:?}: no session count moves"
            );
        }
        assert_eq!(q.hidden, full.hidden, "{what}: out is not hidden");
    };
    for key in &keys {
        assert!(pos(&full, key).is_some(), "{key:?} is fed");

        // Snoozed: out until its time, then back at its place.
        let until = now + SNOOZE_SECS;
        let st = &mut fx.state;
        assert!(st.stage.items.edit(key, ItemEdit::Snooze(Some(until)), now));
        assert!(refresh(st, &fx.views, now));
        out(&st.stage.queue.clone(), key, "snoozed");
        assert!(
            pos(&of(st, &fx.views, until - 1), key).is_none(),
            "still out"
        );
        assert!(pos(&of(st, &fx.views, until), key).is_some(), "back");
        // The board read at its time takes the snooze out of the store.
        assert_eq!(item_overlay::settled(st, until - 1), None);
        let left = item_overlay::settled(st, until).expect("the snooze ended");
        assert!(left.is_empty());
        st.stage.items = left;
        assert!(refresh(st, &fx.views, now));
        assert_eq!(*st.stage.queue, full);

        // Muted: out while its state is the muted one, whatever the time.
        let muted = state(st, key);
        assert!(st.stage.items.edit(key, ItemEdit::Mute(Some(muted)), now));
        assert!(refresh(st, &fx.views, now));
        out(&st.stage.queue.clone(), key, "muted");
        let later = of(st, &fx.views, now + 30 * 86_400);
        assert!(pos(&later, key).is_none(), "a mute has no time");
        // Its state changes: a push, another run of the workflow fails, Claude changes
        // the config again, one session more can be resumed.
        let was_extra = st.stage.extra.clone();
        let was_prs = st.hub.data.prs.clone();
        let was_runs = st.hub.data.feed.runs.clone();
        let (was_told, was_resumable) = (st.stage.told, st.resumable.clone());
        match key.kind {
            ItemKind::Pr => st.hub.data.prs.watched[0].head_sha = "f".repeat(40),
            ItemKind::Run => {
                let mut r = st.hub.data.feed.runs[1].clone();
                (r.id, r.ended) = ("run-9".into(), Some(now - 60));
                st.hub.data.feed.runs.insert(0, r);
            }
            ItemKind::Config => st.stage.told.config = Some(now - 5),
            _ => (st.resumable).push(("s-more".parse().unwrap(), "More".into())),
        }
        pr_items::feed(st);
        other_items::feed(st, now);
        assert!(refresh(st, &fx.views, now), "{key:?}: back");
        let q = (*st.stage.queue).clone();
        relations(&q);
        assert_eq!(
            (q.counts.total, of_kind(&q.counts, key.kind)),
            (full.counts.total, of_kind(&full.counts, key.kind)),
            "{key:?}: the mute ended with the state"
        );
        // A run that failed again is another item; the muted run gave way to it. Every
        // other kind is back under its own key.
        match key.kind {
            ItemKind::Run => assert!(pos(&q, &ItemKey::new(ItemKind::Run, "run-9")).is_some()),
            _ => {
                assert!(pos(&q, key).is_some(), "{key:?}");
                assert!(st.stage.items.is_empty(), "the mute that ended is gone");
            }
        }
        // Back to the first state: the mute does not come back with it.
        st.stage.items = Default::default();
        st.stage.extra = was_extra;
        st.hub.data.prs = was_prs;
        st.hub.data.feed.runs = was_runs;
        (st.stage.told, st.resumable) = (was_told, was_resumable);
        refresh(st, &fx.views, now);
        assert_eq!(*st.stage.queue, full, "{key:?}");

        // Pinned: before every unpinned item of its class; no count moves.
        assert!(st.stage.items.edit(key, ItemEdit::Pin(true), now));
        assert!(refresh(st, &fx.views, now), "{key:?}: the order changed");
        let q = (*st.stage.queue).clone();
        relations(&q);
        assert_eq!((q.counts, q.all), (full.counts, full.all), "{key:?}");
        let at = pos(&q, key).expect("a pinned item is an item");
        assert!(q.items[at].pinned);
        match key.kind {
            // Class 0: the first of the Neil items, though the other one is older.
            ItemKind::Neil => {
                assert_eq!(at, 0);
                assert_eq!(pos(&full, key), Some(1), "unpinned it was the second");
                assert_eq!(q.items[1].kind, ItemKind::Neil);
            }
            // The other class: after the Neil items, before every unpinned item.
            _ => assert_eq!(at, full.counts.neil, "{key:?}"),
        }
        assert!(st.stage.items.edit(key, ItemEdit::Pin(false), now));
        assert!(refresh(st, &fx.views, now));
        assert_eq!(*st.stage.queue, full, "{key:?}");
    }

    // A pin and a snooze together: out for the hour, pinned when it is back.
    let (st, key) = (&mut fx.state, &keys[0]);
    st.stage.items.edit(key, ItemEdit::Pin(true), now);
    (st.stage.items).edit(key, ItemEdit::Snooze(Some(now + 60)), now);
    refresh(st, &fx.views, now);
    out(&st.stage.queue.clone(), key, "pinned and snoozed");
    st.stage.items = item_overlay::settled(st, now + 60).expect("the snooze ended");
    assert!(
        st.stage.items.get(key).is_some_and(|o| o.pinned),
        "the pin stays"
    );
    refresh(st, &fx.views, now);
    let q = st.stage.queue.clone();
    assert_eq!(pos(&q, key), Some(full.counts.neil));
}
