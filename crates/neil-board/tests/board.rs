use neil_board::*;
use neil_core::{
    Light, LightRank, SessionId,
    config::{Config, load_str},
};
use neil_rules::{AttentionHit, SessionFacts};
use proptest::prelude::*;

fn cfg() -> Config {
    load_str(include_str!("../../../examples/neil.toml")).unwrap()
}
fn id(s: &str) -> SessionId {
    s.parse().unwrap()
}
fn sv(i: &str, parent: Option<&str>, repo: &str, light: Light) -> SessionView {
    SessionView {
        facts: SessionFacts {
            id: id(i),
            repo: Some(repo.into()),
            status: "running".into(),
            state: "working".into(),
            light,
            age_secs: 10,
            unread: 1,
            context: None,
            blocked_children: 0,
        },
        parent: parent.map(id),
        title: i.into(),
        overlay: Overlay::default(),
        prs: vec![],
        archived: false,
        attention: vec![],
        profile: "default".into(),
        cloud_session_id: None,
        location: Default::default(),
        agent: Default::default(),
        discovered: false,
        subagents: vec![],
        branch: None,
        status_child: false,
        last_change: 0,
        last_seen: None,
        work_dir: None,
        checkout: None,
        clone_plan: None,
    }
}
fn run(c: &Config, rank: &LightRank, s: &[SessionView], now: i64, f: BoardFilter) -> Board {
    build(&BoardInput {
        cfg: c,
        user_groups: &[],
        rank,
        sessions: s,
        now,
        filter: f,
    })
}
fn def(c: &Config, s: &[SessionView]) -> Board {
    run(c, &LightRank::default_rank(), s, 0, BoardFilter::default())
}

#[test]
fn groups_by_repo_children_follow_parent() {
    let s = [
        sv("a", None, "x/1", Light::Green),
        sv("b", Some("a"), "y/2", Light::Green),
        sv("c", None, "y/2", Light::Grey),
        sv("o", Some("missing"), "z/3", Light::Grey),
    ];
    let b = def(&cfg(), &s);
    let keys: Vec<_> = b.groups.iter().map(|g| g.key.as_str()).collect();
    assert_eq!(keys, ["x/1", "y/2", "z/3"]);
    assert_eq!(b.groups[0].roots[0].children[0].id, id("b"));
    assert_eq!(b.groups[0].title, "x/1");
}

#[test]
fn rollup_three_levels_custom_rank() {
    let s = [
        sv("a", None, "r", Light::Grey),
        sv("b", Some("a"), "r", Light::Grey),
        sv("c", Some("b"), "r", Light::Yellow),
    ];
    let b = def(&cfg(), &s);
    assert_eq!(b.groups[0].light, Light::Yellow);
    assert_eq!(b.find(&id("b")).unwrap().light, Light::Yellow);
    assert_eq!(b.find(&id("b")).unwrap().own_light, Light::Grey);
    let rank = LightRank::from_config(&[
        Light::Grey,
        Light::Yellow,
        Light::Red,
        Light::Blue,
        Light::Unknown,
        Light::Pending,
        Light::Green,
    ])
    .unwrap();
    let b = run(&cfg(), &rank, &s, 0, BoardFilter::default());
    assert_eq!(b.groups[0].light, Light::Grey);
}

#[test]
fn muted_child_excluded_and_overlay_allow() {
    let mut s = [
        sv("a", None, "r", Light::Green),
        sv("b", Some("a"), "r", Light::Red),
    ];
    s[1].attention = vec![AttentionHit {
        name: "d".into(),
        priority: 1,
        notify: vec![],
    }];
    assert_eq!(def(&cfg(), &s).needs_me, [id("b")]);
    s[1].overlay.muted = true;
    let b = def(&cfg(), &s);
    assert_eq!(b.groups[0].light, Light::Green);
    assert!(b.needs_me.is_empty());
    let mut c = cfg();
    c.overlay.allow.retain(|x| x != "mute");
    assert_eq!(def(&c, &s).groups[0].light, Light::Red);
}

#[test]
fn snooze_expiry() {
    let mut s = [sv("a", None, "r", Light::Red)];
    s[0].overlay.snooze_until = Some(100);
    let r = LightRank::default_rank();
    let f = BoardFilter::default();
    assert_eq!(run(&cfg(), &r, &s, 50, f).groups[0].light, Light::Grey);
    assert_eq!(run(&cfg(), &r, &s, 100, f).groups[0].light, Light::Red);
}

#[test]
fn filters_and_pinned_first() {
    let mut s = [
        sv("a", None, "r", Light::Red),
        sv("b", None, "r", Light::Grey),
        sv("c", None, "r", Light::Green),
    ];
    s[1].archived = true;
    s[2].facts.unread = 0;
    s[2].overlay.pinned = true;
    let r = LightRank::default_rank();
    assert!(def(&cfg(), &s).find(&id("b")).is_none());
    let b = run(
        &cfg(),
        &r,
        &s,
        0,
        BoardFilter {
            show_archived: true,
            unread_only: false,
        },
    );
    assert!(b.find(&id("b")).is_some());
    assert_eq!(b.groups[0].roots[0].id, id("c")); // pinned first
    let b = run(
        &cfg(),
        &r,
        &s,
        0,
        BoardFilter {
            show_archived: false,
            unread_only: true,
        },
    );
    assert!(b.find(&id("c")).is_none());
    assert!(b.find(&id("a")).is_some());
}

#[test]
fn needs_me_order_and_next() {
    let mut s = [
        sv("a", None, "r", Light::Red),
        sv("b", None, "r", Light::Red),
        sv("c", None, "r", Light::Red),
    ];
    for (i, p, age) in [(0, 10, 5), (1, 10, 50), (2, 99, 1)] {
        s[i].attention = vec![AttentionHit {
            name: "d".into(),
            priority: p,
            notify: vec![],
        }];
        s[i].facts.age_secs = age;
    }
    let b = def(&cfg(), &s);
    assert_eq!(b.needs_me, [id("c"), id("b"), id("a")]);
    assert_eq!(b.next_needs_me(None), Some(&id("c")));
    assert_eq!(b.next_needs_me(Some(&id("a"))), Some(&id("c")));
    assert_eq!(b.next_needs_me(Some(&id("c"))), Some(&id("b")));
}

#[test]
fn parent_cycle_does_not_vanish() {
    let s = [
        sv("a", Some("b"), "r", Light::Green),
        sv("b", Some("a"), "r", Light::Green),
    ];
    let b = def(&cfg(), &s);
    assert!(b.find(&id("a")).is_some() && b.find(&id("b")).is_some());
}

fn flat(b: &Board) -> String {
    fn go(n: &TreeNode, o: &mut String) {
        o.push_str(&format!("{}:{}:{}(", n.id, n.light, n.pinned));
        n.children.iter().for_each(|c| go(c, o));
        o.push(')');
    }
    let mut o = String::new();
    for g in &b.groups {
        o.push_str(&format!("[{}{}]", g.key, g.light));
        g.roots.iter().for_each(|r| go(r, &mut o));
    }
    format!("{o}{:?}", b.needs_me)
}

proptest! {
    #[test]
    fn deterministic_under_shuffle(perm in Just((0..6usize).collect::<Vec<_>>()).prop_shuffle()) {
        let mut base = vec![sv("a", None, "x", Light::Green), sv("b", Some("a"), "x", Light::Red), sv("c", Some("a"), "x", Light::Yellow),
            sv("d", None, "y", Light::Grey), sv("e", Some("d"), "y", Light::Blue), sv("f", None, "x", Light::Pending)];
        base[1].attention = vec![AttentionHit { name: "d".into(), priority: 1, notify: vec![] }];
        base[4].attention = base[1].attention.clone();
        let shuffled: Vec<_> = perm.iter().map(|i| base[*i].clone()).collect();
        prop_assert_eq!(flat(&def(&cfg(), &base)), flat(&def(&cfg(), &shuffled)));
    }
}

#[test]
fn groups_by_profile() {
    let mut c = cfg();
    for g in c.group.values_mut() {
        g.by = "profile".into();
        g.title = "{profile}".into();
    }
    let mut s = [
        sv("a", None, "x/1", Light::Green),
        sv("b", Some("a"), "y/2", Light::Green),
        sv("c", None, "y/2", Light::Grey),
        sv("d", None, "y/2", Light::Grey),
    ];
    s[0].profile = "work".into();
    s[1].profile = "work".into();
    s[2].profile = "personal".into();
    s[3].profile = String::new();
    let b = def(&c, &s);
    let keys: Vec<_> = b.groups.iter().map(|g| g.key.as_str()).collect();
    assert_eq!(keys, ["(none)", "personal", "work"]);
    assert_eq!(b.groups[2].by, "profile");
    assert_eq!(b.groups[2].title, "work");
    // A child stays under its parent, whatever group it would have had.
    assert_eq!(b.groups[2].roots[0].children[0].id, id("b"));
}

#[test]
fn discovered_flag_reaches_tree_nodes() {
    let mut kid = sv("b", Some("a"), "x/1", Light::Green);
    kid.discovered = true;
    let b = def(&cfg(), &[sv("a", None, "x/1", Light::Grey), kid]);
    let r = &b.groups[0].roots[0];
    assert!(!r.discovered);
    assert!(r.children[0].discovered);
}

#[test]
fn user_groups_come_first_keep_order_and_aggregate() {
    let s = [
        sv("a", None, "x/1", Light::Green),
        sv("b", Some("a"), "x/1", Light::Red),
        sv("c", None, "y/2", Light::Grey),
        sv("d", None, "y/2", Light::Green),
    ];
    let ug = [
        UserGroup {
            id: 7,
            title: "Epic".into(),
            members: vec![id("c"), id("b")],
            ..Default::default()
        },
        UserGroup {
            id: 9,
            title: "Empty".into(),
            ..Default::default()
        },
    ];
    let b = build(&BoardInput {
        cfg: &cfg(),
        user_groups: &ug,
        rank: &LightRank::default_rank(),
        sessions: &s,
        now: 0,
        filter: BoardFilter::default(),
    });
    let keys: Vec<_> = b.groups.iter().map(|g| g.key.as_str()).collect();
    assert_eq!(keys, ["u:7", "u:9", "x/1", "y/2"]);
    // Dragged order, not urgency; a grouped child leaves its parent.
    let e = &b.groups[0];
    assert_eq!(
        e.roots.iter().map(|r| r.id.clone()).collect::<Vec<_>>(),
        [id("c"), id("b")]
    );
    assert_eq!(e.user, Some(7));
    assert_eq!(e.light, Light::Red);
    assert_eq!(
        e.stats,
        GroupStats {
            sessions: 2,
            needs: 1,
            working: 0,
            done: 1
        }
    );
    assert!(b.groups[1].roots.is_empty());
    assert!(b.groups[2].roots[0].children.is_empty());
    assert_eq!(b.groups[3].stats.working, 1);
}

#[test]
fn a_project_tag_wins_over_the_repository_match_when_the_project_is_declared() {
    use neil_core::config::ProjectEntry;
    let entry = |name: &str, repo: &str| ProjectEntry {
        name: name.into(),
        url: "https://claude.ai/code/proj_acme_widgets".into(),
        repos: vec![repo.into()],
        dirs: vec![],
    };
    let mut c = cfg();
    c.project = vec![
        entry("Widgets", "acme/widgets"),
        entry("Gadgets", "acme/gadgets"),
    ];
    let mut tagged = sv("a", None, "acme/widgets", Light::Green);
    tagged.overlay.project = Some("gadgets".into());
    let mut gone = sv("b", None, "acme/widgets", Light::Green);
    gone.overlay.project = Some("Removed".into());
    let mut tagged_no_repo = sv("c", None, "acme/other", Light::Green);
    tagged_no_repo.overlay.project = Some("Widgets".into());
    let plain = sv("d", None, "acme/other", Light::Green);
    let b = def(&c, &[tagged, gone, tagged_no_repo, plain]);
    let of = |i: &str| {
        b.groups
            .iter()
            .flat_map(|g| &g.roots)
            .find(|n| n.id == id(i))
            .map(|n| n.project.clone())
    };
    assert_eq!(of("a"), Some(Some("Gadgets".into())));
    assert_eq!(
        of("b"),
        Some(Some("Widgets".into())),
        "an undeclared tag falls back"
    );
    assert_eq!(of("c"), Some(Some("Widgets".into())));
    assert_eq!(of("d"), Some(None));
}
