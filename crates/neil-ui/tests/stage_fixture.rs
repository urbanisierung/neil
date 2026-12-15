//! Fixtures F and F2 (rubric §3, §5): the counts agree and the order is as specified.
#[path = "support/stage_fixture.rs"]
mod stage_fixture;
use neil_ui::stage::line::{FleetKind, line_vm};
use neil_ui::stage::queue::ItemKind;
use stage_fixture::*;

fn agree(f: &Fixture, want: FixtureCounts, watched: usize) {
    want.check();
    assert_eq!(f.counted(), want, "generated data reproduces the constants");
    assert_eq!(f.counts, want);
    assert_eq!(f.queue().len(), want.total);
    assert_eq!(f.watched(), watched);
    assert_eq!(f.views.len(), 2000);
    assert_eq!(f.meta.len(), 2000);
    let repos: std::collections::BTreeSet<_> = f
        .views
        .iter()
        .filter_map(|v| v.facts.repo.clone())
        .collect();
    assert_eq!(repos.len(), 3);
    assert_eq!(f.counts.total, 75);
    // Opened sessions are not in the queue.
    assert!(f.queue().iter().all(|r| match r.kind {
        QueueKind::Ask | QueueKind::Stuck => !matches!(f.meta[r.index].kind, SessionKind::Opened),
        _ => true,
    }));
    // Oldest >= 2 d, queue sorted oldest first by rank.
    let q = f.queue();
    assert!(q[0].wait >= 2 * 86_400);
    let rank = |r: &QueueRef| r.wait * r.kind.weight();
    assert!(q.windows(2).all(|w| rank(&w[0]) >= rank(&w[1])));
}

#[test]
fn fixture_f_counts_agree() {
    let f = fixture_f();
    agree(&f, F_COUNTS, F_WATCHED);
    assert!(f.oldest_is_watched_ask());
}

#[test]
fn fixture_f2_counts_agree() {
    let f = fixture_f2();
    agree(&f, F2_COUNTS, F2_WATCHED);
    assert!(f.oldest_is_watched_ask(), "the Line prints `oldest ≥ 2d`");
    let cloud_asks = f
        .meta
        .iter()
        .filter(|m| m.kind == SessionKind::Ask && m.watched)
        .count();
    assert_eq!(cloud_asks, 30);
}

#[test]
fn three_oldest_are_yes_no_asks() {
    for f in [fixture_f(), fixture_f2()] {
        for r in &f.queue()[..3] {
            let a = f.ask(r).expect("an ask");
            assert_eq!(a.options, AskOptions::YesNo);
        }
    }
}

#[test]
fn f2_oldest_two_are_cloud_third_hosted_yes_no() {
    let f = fixture_f2();
    let q = f.queue();
    for r in &q[..2] {
        let (a, m) = (f.ask(r).unwrap(), &f.meta[r.index]);
        assert!(m.watched && !a.here && !a.question.is_empty());
        assert!(f.views[r.index].cloud_session_id.is_some());
    }
    let (a, m) = (f.ask(&q[2]).unwrap(), &f.meta[q[2].index]);
    assert!(!m.watched && a.here && a.options == AskOptions::YesNo);
    assert!(f.views[q[2].index].cloud_session_id.is_none());
}

#[test]
fn line_vm_prints_the_queue_counts() {
    for f in [fixture_f(), fixture_f2()] {
        let vm = line_vm(&f.state, None, None);
        let n = |k| vm.kinds.iter().find(|s| s.kind == k).map(|s| s.n);
        let m = |k| vm.fleet.iter().find(|s| s.kind == k).map(|s| s.n);
        let c = f.counts;
        assert_eq!(n(ItemKind::Ask), Some(c.asks));
        assert_eq!(n(ItemKind::Stuck), Some(c.stuck));
        assert_eq!(n(ItemKind::Pr), Some(c.prs));
        assert_eq!(m(FleetKind::Moving), Some(c.moving));
        assert_eq!(m(FleetKind::Review), Some(c.review));
        assert_eq!(m(FleetKind::Quiet), Some(c.quiet));
        assert_eq!(vm.opened, c.opened);
        assert_eq!(vm.total, c.total);
    }
}
