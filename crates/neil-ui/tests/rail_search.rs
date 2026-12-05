//! Rail search: fuzzy match over title, branch, PR, group and last output line.
mod common;
use common::*;
use neil_board::{BoardFilter, BoardInput, SessionView, UserGroup, build};
use neil_core::{Light, LightRank};
use neil_ui::rail_search::{filter, index, last_line};

fn views() -> Vec<SessionView> {
    let mut v: Vec<SessionView> = ["a", "b", "c", "d"]
        .iter()
        .map(|i| view(i, Light::Green, "working", None))
        .collect();
    v[0].title = "Refactor login flow".into();
    v[0].branch = Some("feat/login".into());
    v[1].title = "Fix flaky billing test".into();
    v[1].prs[0].number = 4242;
    v[2].title = "Docs".into();
    // child of "d": the child matches, the parent must stay
    v[3].title = "Parent task".into();
    let mut kid = view("e", Light::Green, "working", Some("d"));
    kid.title = "zebra migration".into();
    v.push(kid);
    v
}

fn board(v: &[SessionView]) -> neil_board::Board {
    let rank = LightRank::default_rank();
    build(&BoardInput {
        cfg: &cfg(),
        user_groups: &[UserGroup {
            id: 1,
            title: "Auth epic".into(),
            members: vec![sid("c")],
            ..Default::default()
        }],
        rank: &rank,
        sessions: v,
        now: 0,
        filter: BoardFilter::default(),
    })
}

fn ids(b: &neil_board::Board) -> Vec<String> {
    fn walk(n: &neil_board::TreeNode, out: &mut Vec<String>) {
        out.push(n.id.to_string());
        n.children.iter().for_each(|c| walk(c, out));
    }
    let mut out = vec![];
    b.groups
        .iter()
        .flat_map(|g| &g.roots)
        .for_each(|r| walk(r, &mut out));
    out
}

fn idx(v: &[SessionView]) -> neil_ui::rail_search::Index {
    index(v, &board(v), |id| {
        (id.to_string() == "b").then(|| "error: connection refused".to_string())
    })
}

#[test]
fn fuzzy_subsequence_matches_title() {
    let v = views();
    let b = board(&v);
    assert_eq!(ids(&filter(&b, "rflg", &idx(&v))), ["a"]);
    assert!(ids(&filter(&b, "qqq", &idx(&v))).is_empty());
    assert_eq!(ids(&filter(&b, "  ", &idx(&v))).len(), 5);
}

#[test]
fn matches_branch_pr_group_and_last_line() {
    let v = views();
    let b = board(&v);
    let i = idx(&v);
    assert_eq!(ids(&filter(&b, "feat/login", &i)), ["a"]);
    assert!(ids(&filter(&b, "#4242", &i)).contains(&"b".to_string()));
    assert_eq!(ids(&filter(&b, "auth epic", &i)), ["c"]);
    assert!(ids(&filter(&b, "connection refused", &i)).contains(&"b".to_string()));
}

#[test]
fn better_match_ranks_first() {
    let v = views();
    let b = board(&v);
    let i = idx(&v);
    // "docs" is an exact word of c; a loose subsequence elsewhere ranks below it.
    let r = ids(&filter(&b, "do", &i));
    assert_eq!(r.first().map(String::as_str), Some("c"), "{r:?}");
}

#[test]
fn parent_stays_for_a_matching_child() {
    let v = views();
    let b = board(&v);
    let r = ids(&filter(&b, "zebra", &idx(&v)));
    assert!(
        r.contains(&"d".to_string()) && r.contains(&"e".to_string()),
        "{r:?}"
    );
    assert!(!r.contains(&"a".to_string()));
}

#[test]
fn last_line_is_the_last_non_empty_line() {
    assert_eq!(last_line("one\n  two  \n\n").as_deref(), Some("two"));
    assert_eq!(last_line("\n \n"), None);
}

#[test]
fn tokens_sum_per_session_and_per_group() {
    use neil_ui::view::{annotate_tokens, fleet_rows};
    let v = views();
    let b = board(&v);
    let now = 100 * 3600 + 5;
    let t: std::collections::HashMap<_, _> = [
        (sid("c"), vec![(99 * 3600, 1000u64), (100 * 3600, 500)]),
        (sid("a"), vec![(10 * 3600, 9)]), // older than 24 h: dropped
    ]
    .into();
    let mut rows = fleet_rows(&b, None);
    annotate_tokens(&mut rows, &b, &t, now);
    let c = rows.iter().find(|r| r.id == Some(sid("c"))).unwrap();
    assert_eq!(c.tokens, 1500);
    assert_eq!(c.spark.as_ref().unwrap().0.len(), 24);
    let g = rows
        .iter()
        .find(|r| r.id.is_none() && r.title == "Auth epic")
        .unwrap();
    assert_eq!(g.tokens, 1500);
    assert_eq!(
        rows.iter().find(|r| r.id == Some(sid("a"))).unwrap().tokens,
        0
    );
}
