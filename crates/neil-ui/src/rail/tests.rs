use super::*;
use crate::view::{FleetRow, RowKind};
use neil_board::{PrView, SessionView};
use neil_rules::SessionFacts;

const NOW: i64 = 1_000_000;

fn sv(id: &str, light: Light, state: &str) -> SessionView {
    SessionView {
        facts: SessionFacts {
            id: id.parse().unwrap(),
            repo: Some("acme/api".into()),
            status: "running".into(),
            state: state.into(),
            light,
            age_secs: 0,
            unread: 0,
            context: None,
            blocked_children: 0,
        },
        parent: None,
        title: format!("Session {id}"),
        overlay: Default::default(),
        prs: vec![],
        archived: false,
        attention: vec![],
        profile: "default".into(),
        cloud_session_id: None,
        location: Location::Cloud,
        work_dir: None,
        agent: Default::default(),
        discovered: false,
        branch: None,
        subagents: vec![],
        status_child: false,
        last_change: NOW - 3600,
        last_seen: None,
    }
}

fn id(s: &str) -> SessionId {
    s.parse().unwrap()
}

/// Tree rows as `fleet_rows_with` gives them: one group "acme/api" holding every view.
fn tree(views: &[SessionView]) -> Vec<FleetRow> {
    let mut out = vec![FleetRow {
        title: "acme/api".into(),
        key: "acme/api".into(),
        ..FleetRow::blank()
    }];
    for v in views {
        out.push(FleetRow {
            id: Some(v.facts.id.clone()),
            title: v.title.clone(),
            ..FleetRow::blank()
        });
    }
    out
}

struct World {
    views: Vec<SessionView>,
    facts: Facts,
    open: BTreeSet<String>,
    marked: BTreeSet<SessionId>,
    kept: BTreeSet<u64>,
    rel: Option<Relevance>,
}

impl World {
    fn new(views: Vec<SessionView>) -> Self {
        let facts = facts(&views, &BTreeMap::new(), &BTreeMap::new(), NOW);
        World {
            views,
            facts,
            open: BTreeSet::new(),
            marked: BTreeSet::new(),
            kept: BTreeSet::new(),
            rel: None,
        }
    }
    fn rows(&self, sel: Option<&SessionId>, avail: f32) -> Vec<FleetRow> {
        self.rows_at(sel, None, avail, NOW)
    }
    fn rows_at(
        &self,
        sel: Option<&SessionId>,
        stop: Option<&Stop>,
        avail: f32,
        now: i64,
    ) -> Vec<FleetRow> {
        shape(
            tree(&self.views),
            &Cx {
                facts: &self.facts,
                now,
                selected: sel,
                stop,
                open: &self.open,
                marked: &self.marked,
                avail,
                rel: self.rel,
                kept: &self.kept,
                stable: false,
            },
        )
    }
}

fn kinds(rows: &[FleetRow]) -> Vec<RowKind> {
    rows.iter().map(|r| r.kind).collect()
}

fn text(rows: &[FleetRow]) -> String {
    rows.iter()
        .map(|r| {
            format!(
                "{:?}|{}|{}|{}|{}|{:?}",
                r.kind, r.title, r.sub, r.age, r.dot, r.mark
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn age_rule() {
    assert_eq!(age(NOW, NOW - 59), "now");
    assert_eq!(age(NOW, NOW), "now");
    assert_eq!(age(NOW, NOW - 60), "1m");
    assert_eq!(age(NOW, NOW - 7200), "2h");
    assert_eq!(age(NOW, 0), "");
}

#[test]
fn watch_only_push_three_minutes_ago_is_a_green_dot() {
    let mut v = sv("w", Light::Grey, "cloud_quiet");
    v.discovered = true;
    v.last_change = NOW - 180;
    let f = &facts(&[v], &BTreeMap::new(), &BTreeMap::new(), NOW)[&id("w")];
    assert_eq!(f.mark, Mark::Flowing);
    assert_eq!(age(NOW, f.since), "3m");
    // no change for longer: a ring
    let mut v = sv("w", Light::Grey, "cloud_quiet");
    v.last_change = NOW - MOVING_SECS - 1;
    let f = &facts(&[v], &BTreeMap::new(), &BTreeMap::new(), NOW)[&id("w")];
    assert_eq!(f.mark, Mark::Rest);
}

#[test]
fn unread_dot_means_changed_since_seen() {
    let mut v = sv("a", Light::Grey, "cloud_quiet");
    v.last_seen = Some(NOW - 100);
    v.last_change = NOW - 50;
    let w = World::new(vec![v.clone()]);
    assert!(unread(&w.facts[&id("a")]));
    v.last_change = NOW - 200;
    let w = World::new(vec![v]);
    assert!(!unread(&w.facts[&id("a")]));
}

#[test]
fn clean_titles() {
    assert_eq!(clean_title("claude/fix-retry-backoff"), "Fix retry backoff");
    assert_eq!(clean_title("feature/split_router"), "Split router");
    assert_eq!(
        clean_title("feat(cloud): Split the router"),
        "Split the router"
    );
    assert_eq!(clean_title("docs: update the table"), "update the table");
    assert_eq!(clean_title("fix!: drop legacy"), "drop legacy");
    assert_eq!(clean_title("Rotate auth tokens"), "Rotate auth tokens");
    // a sentence with a colon is not a commit prefix
    assert_eq!(clean_title("Note: Ask Bob"), "Note: Ask Bob");
    assert_eq!(clean_title("src/main.rs"), "main.rs");
}

#[test]
fn no_location_or_discovery_badge_on_shaped_rows() {
    let mut v = sv("a", Light::Green, "working");
    v.discovered = true;
    let w = World::new(vec![v]);
    let rows = w.rows(None, 0.0);
    let r = rows.iter().find(|r| r.id.is_some()).unwrap();
    assert!(r.shaped);
    assert_eq!(r.sub, "", "a group row is one line");
}

#[test]
fn rail_text_is_stable_between_reads_30s_apart() {
    let mut views = vec![];
    for i in 0..6 {
        let mut v = sv(&format!("s{i}"), Light::Grey, "cloud_quiet");
        v.last_change = NOW - 120 - i * 600;
        views.push(v);
    }
    views.push(sv("n", Light::Red, "needs_me"));
    let w = World::new(views);
    let a = text(&w.rows_at(None, None, 0.0, NOW));
    let b = text(&w.rows_at(None, None, 0.0, NOW + 30));
    assert_eq!(a, b);
}

#[test]
fn waiting_and_stuck_are_listed_once_oldest_first() {
    let mut a = sv("a", Light::Red, "needs_me");
    a.last_change = NOW - 60;
    let mut b = sv("b", Light::Red, "needs_me");
    b.last_change = NOW - 720;
    let mut c = sv("c", Light::Grey, "cloud_quiet");
    c.prs = vec![PrView {
        repo: "acme/api".into(),
        number: 479,
        light: Light::Red,
        stage: "open".into(),
    }];
    c.location = Location::Local;
    let w = World::new(vec![a, b, c, sv("d", Light::Green, "working")]);
    let rows = w.rows(None, 0.0);
    let ids: Vec<_> = rows.iter().filter_map(|r| r.id.clone()).collect();
    assert_eq!(
        ids,
        vec![id("b"), id("a"), id("c"), id("d")],
        "each once, oldest wait first"
    );
    assert_eq!(
        kinds(&rows),
        vec![
            RowKind::Head,
            RowKind::Session,
            RowKind::Session,
            RowKind::Head,
            RowKind::Session,
            RowKind::Group,
            RowKind::Session,
            RowKind::Last
        ]
    );
    assert_eq!(rows[0].title, "NEEDS YOU");
    assert_eq!(rows[0].sub, "oldest 12m");
    assert_eq!(rows[1].sub, "api · waits for an answer");
    assert_eq!(rows[4].sub, "api · local · CI failed · #479");
    assert!(rows[1].att && !rows[6].att);
    // stable: a second read gives the same order
    assert_eq!(text(&rows), text(&w.rows(None, 0.0)));
}

#[test]
fn heads_not_drawn_at_zero() {
    let w = World::new(vec![sv("d", Light::Green, "working")]);
    let rows = w.rows(None, 0.0);
    assert!(!rows.iter().any(|r| r.kind == RowKind::Head));
}

fn waiting(n: usize) -> Vec<SessionView> {
    let mut v: Vec<_> = (0..n)
        .map(|i| {
            let mut s = sv(&format!("w{i:02}"), Light::Red, "needs_me");
            s.last_change = NOW - 60 * (i as i64 + 1);
            s
        })
        .collect();
    for i in 0..30 {
        v.push(sv(&format!("g{i:02}"), Light::Green, "working"));
    }
    v
}

#[test]
fn budget_by_height() {
    for (avail, n) in [
        (800.0, 0),
        (800.0, 3),
        (800.0, 20),
        (1080.0, 0),
        (1080.0, 3),
        (1080.0, 20),
    ] {
        let b = budget(avail, n, 0);
        let att = section_px(b.needs, n);
        assert!(att <= avail * ATTENTION_SHARE + 0.1, "{avail} {n}: {att}");
        if n <= 3 {
            assert_eq!(b.needs, n, "{avail} {n}: few waiting rows all show");
        } else {
            assert!(b.needs < n && b.needs >= 1);
        }
    }
    assert_eq!(budget(800.0, 20, 0).needs, 10);
    assert_eq!(budget(1080.0, 20, 0).needs, 15);
    // something stuck: NEEDS YOU gets up to two thirds, the rest goes to STUCK
    let b = budget(800.0, 20, 5);
    assert_eq!((b.needs, b.stuck), (6, 3));
    // unused rows go back
    let b = budget(800.0, 20, 1);
    assert_eq!((b.needs, b.stuck), (9, 1));
    // unknown height: everything
    assert_eq!(
        budget(0.0, 20, 4),
        Budget {
            needs: 20,
            stuck: 4
        }
    );
}

#[test]
fn over_budget_shows_a_more_line_and_closes_groups() {
    let w = World::new(waiting(20));
    let rows = w.rows(None, 800.0);
    let more = rows.iter().find(|r| r.kind == RowKind::More).unwrap();
    assert_eq!(more.title, "+10 more wait for you");
    assert_eq!(more.stop, Some(Stop::More(Section::Needs)));
    let px: f32 = rows
        .iter()
        .map(|r| match r.kind {
            RowKind::Last => LAST_PX,
            _ if r.att => ATT_PX,
            _ => ROW_PX,
        })
        .sum();
    assert!(px <= 800.0, "{px}");
    let g = rows.iter().find(|r| r.kind == RowKind::Group).unwrap();
    assert!(g.collapsed, "the group closes to its header");
    assert_eq!(g.sub, "30 folded");
}

#[test]
fn selected_waiting_row_stays_visible() {
    let w = World::new(waiting(20));
    let rows = w.rows(Some(&id("w00")), 800.0);
    assert!(rows.iter().any(|r| r.id == Some(id("w00")) && r.selected));
}

#[test]
fn g_goes_to_stuck_when_nothing_waits() {
    let mut s1 = sv("s1", Light::Yellow, "stalled");
    s1.last_change = NOW - 100;
    let mut s2 = sv("s2", Light::Yellow, "stalled");
    s2.last_change = NOW - 900;
    let w = World::new(vec![s1, s2, sv("x", Light::Green, "working")]);
    assert_eq!(next_attention(&[], &w.facts, None), Some(id("s2")));
    assert_eq!(
        next_attention(&[], &w.facts, Some(&id("s2"))),
        Some(id("s1"))
    );
    assert_eq!(next_attention(&[id("n")], &w.facts, None), Some(id("n")));
    assert_eq!(
        next_attention(&[id("n")], &w.facts, Some(&id("n"))),
        Some(id("s2"))
    );
    let calm = World::new(vec![sv("x", Light::Green, "working")]);
    assert_eq!(next_attention(&[], &calm.facts, None), None);
}

fn quiet(id: &str, seen: Option<i64>, change: i64) -> SessionView {
    let mut v = sv(id, Light::Grey, "cloud_quiet");
    v.last_seen = seen;
    v.last_change = change;
    v
}

#[test]
fn fold_rule() {
    let f = |v: SessionView| folds(&World::new(vec![v.clone()]).facts[&v.facts.id]);
    // seen and unchanged: folds
    assert!(f(quiet("a", Some(NOW - 100), NOW - 7200)));
    // push after seen: unfolds, with a dot
    let v = quiet("a", Some(NOW - 7200), NOW - 3600);
    assert!(!f(v.clone()));
    assert!(unread(&World::new(vec![v]).facts[&id("a")]));
    // pinned never folds
    let mut p = quiet("a", Some(NOW - 100), NOW - 7200);
    p.overlay.pinned = true;
    assert!(!f(p));
    // quiet at discovery, never seen: starts folded
    let mut d = quiet("a", None, NOW - 7200);
    d.discovered = true;
    assert!(f(d));
    // never seen, not discovered: listed
    assert!(!f(quiet("a", None, NOW - 7200)));
    // moving never folds
    let mut m = quiet("a", Some(NOW - 100), NOW - 7200);
    m.facts.light = Light::Green;
    assert!(!f(m));
}

#[test]
fn fold_line_counts_and_l_unfolds_for_the_run() {
    let mut views = vec![sv("m", Light::Green, "working")];
    for i in 0..9 {
        views.push(quiet(
            &format!("q{i}"),
            Some(NOW - 10),
            NOW - 86_400 * 2 - i,
        ));
    }
    let mut w = World::new(views);
    let rows = w.rows(None, 0.0);
    let fold = rows.iter().find(|r| r.kind == RowKind::Fold).unwrap();
    assert_eq!(fold.title, "9 quiet · newest 2d");
    assert_eq!(fold.stop, Some(Stop::Fold("acme/api".into())));
    let head = rows.iter().find(|r| r.kind == RowKind::Group).unwrap();
    assert_eq!(head.sub, "1 moving · 9 folded");
    let last = rows.last().unwrap();
    assert_eq!(last.kind, RowKind::Last);
    assert_eq!(last.title, "10 sessions as 3 rows · 9 folded");
    w.open.insert("acme/api".into());
    let rows = w.rows(None, 0.0);
    assert!(!rows.iter().any(|r| r.kind == RowKind::Fold));
    assert_eq!(rows.iter().filter(|r| r.id.is_some()).count(), 10);
}

#[test]
fn ready_sessions_are_under_the_ready_line_only() {
    let mut r = sv("r", Light::Blue, "cloud_pr");
    r.last_change = NOW - 3 * 86_400;
    let w = World::new(vec![r, sv("x", Light::Green, "working")]);
    let rows = w.rows(None, 0.0);
    assert!(!rows.iter().any(|x| x.id == Some(id("r"))));
    let line = rows.iter().find(|x| x.kind == RowKind::Ready).unwrap();
    assert_eq!(line.title, "1 ready for review · oldest 3d");
    assert_eq!(entries(&rows)[0], Entry::Stop(Stop::Ready));
}

#[test]
fn seen_after_1500ms_focused() {
    let mut c = SeenClock::default();
    let a = id("a");
    assert_eq!(c.tick(Some(&a), true, 0), None);
    assert_eq!(c.left_ms(0), 1500);
    assert_eq!(c.tick(Some(&a), true, 1499), None);
    assert_eq!(c.tick(Some(&a), true, 1500), Some(a.clone()));
    // once
    assert_eq!(c.tick(Some(&a), true, 4000), None);
    assert_eq!(c.left_ms(4000), 0);
    // unfocused: the clock restarts
    let mut c = SeenClock::default();
    c.tick(Some(&a), true, 0);
    c.tick(Some(&a), false, 1000);
    assert_eq!(c.tick(Some(&a), true, 1600), None);
    assert_eq!(c.tick(Some(&a), true, 3100), Some(a.clone()));
    // another selection restarts it
    let mut c = SeenClock::default();
    c.tick(Some(&a), true, 0);
    c.tick(Some(&id("b")), true, 1000);
    assert_eq!(c.tick(Some(&id("b")), true, 2000), None);
}

#[test]
fn members_of_stops() {
    let mut views = vec![sv("m", Light::Green, "working")];
    for i in 0..3 {
        views.push(quiet(&format!("q{i}"), Some(NOW), NOW - 7200));
    }
    views.push(sv("n", Light::Red, "needs_me"));
    let w = World::new(views);
    let cx = Cx {
        facts: &w.facts,
        now: NOW,
        selected: None,
        stop: None,
        open: &w.open,
        marked: &w.marked,
        avail: 0.0,
        rel: None,
        kept: &w.kept,
        stable: false,
    };
    let t = tree(&w.views);
    assert_eq!(members(&t, &cx, &Stop::Fold("acme/api".into())).len(), 3);
    assert_eq!(members(&t, &cx, &Stop::Group("acme/api".into())).len(), 4);
    assert_eq!(members(&t, &cx, &Stop::Head(Section::Needs)), vec![id("n")]);
}

#[test]
fn since_left_counts_seen_sessions_that_changed_after() {
    let f = |bucket: Bucket, last_change: i64, seen: Option<i64>| Fact {
        bucket,
        last_change,
        seen,
        ..Default::default()
    };
    let mut facts = Facts::new();
    facts.insert("a".parse().unwrap(), f(Bucket::Needs, 200, Some(100)));
    facts.insert("b".parse().unwrap(), f(Bucket::Moving, 300, Some(100)));
    facts.insert("c".parse().unwrap(), f(Bucket::Moving, 300, Some(100)));
    facts.insert("d".parse().unwrap(), f(Bucket::Quiet, 50, Some(100)));
    facts.insert("e".parse().unwrap(), f(Bucket::Stuck, 300, None));
    assert_eq!(
        since_left(&facts).as_deref(),
        Some("Since you left: 1 asks you · 2 changed")
    );
    facts.clear();
    facts.insert("d".parse().unwrap(), f(Bucket::Quiet, 50, Some(100)));
    assert_eq!(since_left(&facts), None);
}

#[test]
fn waiting_by_profile_counts_asking_sessions() {
    let mut a = sv("a", Light::Red, "needs_me");
    a.profile = "work".into();
    let mut b = sv("b", Light::Red, "cloud_waiting");
    b.profile = "personal".into();
    let mut c = sv("c", Light::Green, "working");
    c.profile = "personal".into();
    assert_eq!(
        crate::profiles::waiting_by_profile(&[a, b, c]),
        vec![("personal".to_string(), 1), ("work".to_string(), 1)]
    );
}

// --- relevance rail (docs/design/sidebar-relevance.md)

/// a: running (moving), b: changed 30 min ago, c: changed 5 h ago and seen, d: 3 days ago
/// and ended, e: changed 1 h ago but muted.
fn rel_world() -> World {
    let mut a = sv("a", Light::Green, "working");
    a.last_change = NOW - 60;
    let mut b = sv("b", Light::Grey, "idle");
    b.last_change = NOW - 1800;
    let mut c = sv("c", Light::Grey, "idle");
    c.last_change = NOW - 5 * 3600;
    c.last_seen = Some(NOW - 3600);
    let mut d = sv("d", Light::Grey, "done");
    d.last_change = NOW - 3 * 86_400;
    d.facts.status = "exited".into();
    let mut e = sv("e", Light::Grey, "idle");
    e.last_change = NOW - 3600;
    e.overlay.muted = true;
    let mut w = World::new(vec![a, b, c, d, e]);
    w.rel = Some(Relevance::default());
    w
}

#[test]
fn relevance_lists_active_on_top_and_closes_the_rest() {
    let w = rel_world();
    let rows = w.rows(None, 0.0);
    assert_eq!(
        kinds(&rows),
        vec![
            RowKind::Head,
            RowKind::Session,
            RowKind::Session,
            RowKind::Group,
            RowKind::Last
        ]
    );
    assert_eq!(rows[0].title, "ACTIVE");
    assert_eq!(rows[0].count, 2);
    assert_eq!(rows[0].stop, None, "ACTIVE is a label, not a j/k stop");
    // running first, then the newest change
    assert_eq!(rows[1].id, Some(id("a")));
    assert_eq!(rows[2].id, Some(id("b")));
    let g = &rows[3];
    assert!(g.collapsed, "groups start collapsed");
    assert_eq!(g.count, 3);
    assert_eq!(g.sub, "2 active · 2 idle · 1 done");
    assert_eq!(rows[4].title, "5 sessions · 2 active · 3 in groups");
}

#[test]
fn relevance_window_moves_with_the_board_read_time() {
    let w = rel_world();
    // three hours later the 30-minute-old change is outside the 2 h window
    let rows = w.rows_at(None, None, 0.0, NOW + 3 * 3600);
    let ids: Vec<_> = rows.iter().filter_map(|r| r.id.clone()).collect();
    assert_eq!(ids, vec![id("a")]);
}

#[test]
fn relevance_config_knobs() {
    let mut w = rel_world();
    w.rel = Some(Relevance {
        recent_secs: 0,
        ..Relevance::default()
    });
    let ids: Vec<_> = w.rows(None, 0.0).into_iter().filter_map(|r| r.id).collect();
    assert_eq!(ids, vec![id("a")], "0 = only running sessions");
    w.rel = Some(Relevance {
        muted: true,
        ..Relevance::default()
    });
    let ids: Vec<_> = w.rows(None, 0.0).into_iter().filter_map(|r| r.id).collect();
    assert_eq!(ids, vec![id("a"), id("b"), id("e")]);
}

#[test]
fn relevance_pinned_stays_active_and_sorts_first() {
    let mut views = rel_world().views;
    views[3].overlay.pinned = true;
    let mut w = World::new(views);
    w.rel = Some(Relevance::default());
    let ids: Vec<_> = w.rows(None, 0.0).into_iter().filter_map(|r| r.id).collect();
    assert_eq!(ids, vec![id("d"), id("a"), id("b")]);
}

#[test]
fn relevance_opened_group_lists_its_rest_newest_first_with_the_quiet_fold() {
    let mut w = rel_world();
    w.kept.insert(key_hash("acme/api"));
    let rows = w.rows(None, 0.0);
    let g = rows.iter().position(|r| r.kind == RowKind::Group).unwrap();
    assert!(!rows[g].collapsed);
    // c was seen after its change: it folds; e (muted, unseen) and d (ended) are listed
    assert_eq!(rows[g + 1].id, Some(id("e")));
    assert_eq!(rows[g + 2].id, Some(id("d")));
    assert_eq!(rows[g + 3].kind, RowKind::Fold);
    assert_eq!(rows[g + 3].stop, Some(Stop::Fold("acme/api".into())));
}

#[test]
fn relevance_closed_group_keeps_the_selected_row() {
    let w = rel_world();
    let rows = w.rows(Some(&id("d")), 0.0);
    let g = rows.iter().position(|r| r.kind == RowKind::Group).unwrap();
    assert!(rows[g].collapsed);
    assert_eq!(rows[g + 1].id, Some(id("d")));
    assert!(rows[g + 1].selected);
    let e = entries(&rows);
    assert!(e.contains(&Entry::Session(id("d"))), "j/k reaches it");
}

#[test]
fn relevance_keeps_attention_sections_and_archived_out_of_active() {
    let mut views = rel_world().views;
    views.push(sv("n", Light::Red, "needs_me"));
    let mut arch = sv("z", Light::Green, "working");
    arch.archived = true;
    views.push(arch);
    let mut w = World::new(views);
    w.rel = Some(Relevance::default());
    let rows = w.rows(None, 0.0);
    assert_eq!(rows[0].title, "NEEDS YOU");
    let act = rows.iter().position(|r| r.title == "ACTIVE").unwrap();
    assert_eq!(rows[act].count, 2);
    assert!(!rows.iter().any(|r| r.id == Some(id("z"))));
    assert_eq!(next_attention(&[id("n")], &w.facts, None), Some(id("n")));
}

#[test]
fn key_hash_is_stable() {
    // stored in ui-prefs.toml: must never change between builds
    assert_eq!(key_hash(""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(key_hash("a"), 0xaf63_dc4c_8601_ec8c);
}

#[test]
fn relevance_from_config_defaults() {
    let c = neil_core::config::RailCfg::default();
    assert_eq!(Relevance::of(&c), Some(Relevance::default()));
    let off = neil_core::config::RailCfg {
        relevance: false,
        ..c
    };
    assert_eq!(Relevance::of(&off), None);
}

// --- status groups (docs/design/sidebar-relevance.md, "Group by status")

fn status_world() -> World {
    let mut w = rel_world();
    w.rel = Some(Relevance {
        by_status: true,
        ..Relevance::default()
    });
    // f: idle for ten days (stale)
    let mut f = sv("f", Light::Grey, "idle");
    f.last_change = NOW - 10 * 86_400;
    w.views.push(f);
    w.facts = facts(&w.views, &BTreeMap::new(), &BTreeMap::new(), NOW);
    w
}

#[test]
fn status_mode_lists_flat_status_groups_collapsed_with_counts() {
    let w = status_world();
    let rows = w.rows(None, 0.0);
    let heads: Vec<_> = rows
        .iter()
        .filter(|r| r.kind == RowKind::Group)
        .map(|r| (r.title.as_str(), r.key.as_str(), r.count, r.collapsed))
        .collect();
    assert_eq!(
        heads,
        vec![
            ("Idle", "status:idle", 1, true),
            ("Done", "status:done", 1, true),
            ("Stale", "status:stale", 1, true),
            ("Muted", "status:muted", 1, true),
        ]
    );
    // ACTIVE unchanged; collapsed groups list no session
    assert_eq!(rows[0].title, "ACTIVE");
    assert_eq!(rows.iter().filter(|r| r.id.is_some()).count(), 2);
    assert_eq!(
        rows.last().unwrap().title,
        "6 sessions · 2 active · 4 in groups"
    );
}

#[test]
fn status_mode_open_group_lists_rows_newest_first_with_a_repo_tag() {
    let mut w = status_world();
    // two idle sessions: c (5 h) and g (6 h)
    let mut g = sv("g", Light::Grey, "idle");
    g.last_change = NOW - 6 * 3600;
    g.facts.repo = Some("acme/a-very-long-repository-name".into());
    w.views.push(g);
    w.facts = facts(&w.views, &BTreeMap::new(), &BTreeMap::new(), NOW);
    w.kept.insert(key_hash("status:idle"));
    let rows = w.rows(None, 0.0);
    let i = rows.iter().position(|r| r.key == "status:idle").unwrap();
    assert!(!rows[i].collapsed);
    assert_eq!(rows[i].count, 2);
    assert_eq!(rows[i + 1].id, Some(id("c")));
    assert_eq!(rows[i + 1].sub, "api");
    assert_eq!(rows[i + 2].id, Some(id("g")));
    assert_eq!(rows[i + 2].sub, "a-very-lo…");
    assert!(!rows.iter().any(|r| r.kind == RowKind::Fold));
}

#[test]
fn status_mode_keeps_the_selected_row_in_a_closed_group_and_members() {
    let w = status_world();
    let sel = id("d");
    let rows = w.rows(Some(&sel), 0.0);
    let i = rows.iter().position(|r| r.key == "status:done").unwrap();
    assert_eq!(rows[i + 1].id, Some(sel));
    let cx = Cx {
        facts: &w.facts,
        now: NOW,
        selected: None,
        stop: None,
        open: &w.open,
        marked: &w.marked,
        avail: 0.0,
        rel: w.rel,
        kept: &w.kept,
        stable: false,
    };
    let t = tree(&w.views);
    assert_eq!(
        members(&t, &cx, &Stop::Group("status:stale".into())),
        vec![id("f")]
    );
    assert_eq!(
        members(&t, &cx, &Stop::Group("status:idle".into())),
        vec![id("c")]
    );
}

#[test]
fn repo_mode_is_unchanged_by_the_status_field() {
    let w = rel_world();
    let rows = w.rows(None, 0.0);
    assert!(rows.iter().all(|r| r.key != "status:idle"));
    assert_eq!(rows[3].sub, "2 active · 2 idle · 1 done");
}
