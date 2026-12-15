//! PRs view model and keys (hub plan 3 §3.3).
mod common;
use common::*;
use neil_core::Light;
use neil_ui::registry::ViewId;
use neil_ui::views::prs::{self, Act, Data, ExtPr, Gh, NeilPr, Role};
use neil_ui::{Action, Cmd, Mode, ReduceCtx, UiState, reduce};

fn neil(
    repo: &str,
    n: u64,
    title: &str,
    sess: &str,
    stage: &str,
    light: Light,
    upd: i64,
) -> NeilPr {
    NeilPr {
        repo: repo.into(),
        number: n,
        title: title.into(),
        session: sid(sess),
        stage: stage.into(),
        light,
        problems: if light == Light::Red {
            vec!["ci: test".into()]
        } else {
            vec![]
        },
        updated_at: upd,
        ..Default::default()
    }
}
fn ext(repo: &str, n: u64, title: &str, role: Role, draft: bool, upd: i64) -> ExtPr {
    ExtPr {
        repo: repo.into(),
        number: n,
        title: title.into(),
        author: "me".into(),
        role,
        draft,
        updated_at: upd,
    }
}

fn data() -> Data {
    Data {
        neil: vec![
            neil(
                "acme/api",
                482,
                "Retry webhook",
                "a",
                "review",
                Light::Red,
                100,
            ),
            neil("acme/api", 480, "Docs", "b", "open", Light::Green, 90),
            neil(
                "acme/web",
                12,
                "Archived one",
                "c",
                "draft",
                Light::Green,
                50,
            ),
        ],
        ext: vec![
            ext("acme/api", 482, "Retry webhook", Role::Author, false, 100),
            ext("acme/api", 500, "My fix", Role::Author, false, 200),
            ext("other/zzz", 3, "Elsewhere", Role::Author, false, 150),
            ext("acme/web", 40, "Please look", Role::Review, false, 300),
            ext("other/lib", 9, "Far away", Role::Review, false, 10),
        ],
        configured: vec!["acme/api".into(), "acme/web".into()],
        ..Default::default()
    }
}

fn ui(d: Data) -> UiState {
    let mut st = UiState::default();
    st.hub.data.prs = d;
    st.view = ViewId::Prs;
    st
}
fn keys(st: &UiState) -> Vec<String> {
    prs::rows(st).into_iter().map(|r| r.key).collect()
}
fn run(st: &mut UiState, a: Action) -> Vec<Cmd> {
    let c = cfg();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    reduce(st, a, &ctx)
}

#[test]
fn attention_groups_dedupe_and_scope() {
    let st = ui(data());
    assert_eq!(
        keys(&st),
        [
            "needs_me",
            "acme/api#482",
            "waiting",
            "acme/api#480",
            "acme/web#12",
            "mine",
            "acme/api#500",
            "review",
            "acme/web#40"
        ]
    );
    // the duplicate is listed once, under the Neil group, and carries its session
    let rows = prs::rows(&st);
    assert_eq!(rows[1].session, Some(sid("a")));
    assert_eq!(rows[1].group.as_deref(), Some("needs_me"));
    assert!(rows[0].text.starts_with("NEEDS ME"), "{}", rows[0].text);
}

#[test]
fn scope_off_shows_everything_gh_sees() {
    let mut d = data();
    d.external_all = true;
    let k = keys(&ui(d));
    assert!(k.contains(&"other/zzz#3".to_string()));
    assert!(k.contains(&"other/lib#9".to_string()));
}

#[test]
fn toggle_scope_persists_and_reloads() {
    let mut st = ui(data());
    let cmds = run(&mut st, Action::Prs(Act::ToggleScope));
    assert!(
        matches!(cmds.as_slice(), [Cmd::HubKv(k, v), Cmd::ReloadView(ViewId::Prs)]
            if k == "prs.external_all" && v == "1"),
        "{cmds:?}"
    );
    assert!(keys(&st).contains(&"other/zzz#3".to_string()));
    let cmds = run(&mut st, Action::Prs(Act::ToggleScope));
    assert!(matches!(cmds.first(), Some(Cmd::HubKv(_, v)) if v == "0"));
    assert!(!keys(&st).contains(&"other/zzz#3".to_string()));
}

#[test]
fn list_modes_order_a_fixed_fixture() {
    let mut st = ui(data());
    run(&mut st, Action::ListMode);
    assert_eq!(
        keys(&st),
        [
            "repo:acme/api",
            "acme/api#500",
            "acme/api#482",
            "acme/api#480",
            "repo:acme/web",
            "acme/web#40",
            "acme/web#12"
        ]
    );
    run(&mut st, Action::ListMode);
    assert_eq!(
        keys(&st),
        [
            "stage:draft",
            "acme/web#12",
            "stage:open",
            "acme/api#500",
            "acme/api#480",
            "stage:review",
            "acme/web#40",
            "acme/api#482"
        ]
    );
    run(&mut st, Action::ListMode);
    assert_eq!(
        keys(&st),
        [
            "acme/web#40",
            "acme/api#500",
            "acme/api#482",
            "acme/api#480",
            "acme/web#12"
        ]
    );
    run(&mut st, Action::ListMode);
    assert_eq!(keys(&st)[0], "needs_me");
}

#[test]
fn enter_on_a_neil_pr_selects_its_session_and_goes_to_sessions() {
    let mut st = ui(data());
    run(&mut st, Action::SelectDown);
    let cmds = run(&mut st, Action::AnswerEnter);
    assert!(cmds.is_empty(), "{cmds:?}");
    assert_eq!(st.selected, Some(sid("a")));
    assert_eq!(st.view, ViewId::Sessions);
}

#[test]
fn enter_and_o_on_an_external_pr_open_the_url() {
    for a in [Action::AnswerEnter, Action::OpenPr] {
        let mut st = ui(data());
        st.hub.prs.list.sel = 6;
        let cmds = run(&mut st, a);
        match cmds.as_slice() {
            [Cmd::OpenPr(l)] => assert_eq!(l.url(), "https://github.com/acme/api/pull/500"),
            o => panic!("{o:?}"),
        }
        assert_eq!(st.view, ViewId::Prs);
    }
}

#[test]
fn s_opens_the_wizard_with_repo_and_reference_only() {
    let mut st = ui(data());
    st.hub.prs.list.sel = 6;
    let cmds = run(&mut st, Action::Prs(Act::Spawn));
    assert!(cmds.is_empty(), "{cmds:?}");
    assert!(matches!(st.mode, Mode::Wizard));
    let w = st.wizard.as_ref().unwrap();
    assert_eq!(w.answers.get("repo").map(String::as_str), Some("acme/api"));
    for _ in 0..6 {
        let at_task = {
            let c = cfg();
            let r = st.wizard.as_ref().unwrap();
            let w = c.wizard.iter().find(|w| w.id == r.id);
            w.and_then(|w| w.steps.get(r.step))
                .is_some_and(|s| s.ask == "task")
        };
        if at_task {
            break;
        }
        run(&mut st, Action::Submit);
    }
    assert_eq!(st.input, "PR #500: My fix");
}

#[test]
fn s_on_a_header_or_unconfigured_repo_only_toasts() {
    let mut st = ui(data());
    run(&mut st, Action::Prs(Act::Spawn));
    assert!(st.wizard.is_none() && st.toast.is_some());
    let mut d = data();
    d.external_all = true;
    let mut st = ui(d);
    let i = keys(&st).iter().position(|k| k == "other/zzz#3").unwrap();
    st.hub.prs.list.sel = i;
    run(&mut st, Action::Prs(Act::Spawn));
    assert!(st.wizard.is_none() && st.toast.is_some());
}

#[test]
fn states_empty_signed_out_and_paused() {
    let km = neil_ui::Keymap::defaults();
    let st = ui(Data::default());
    assert!(prs::rows(&st).is_empty());
    assert_eq!(
        prs::empty(&st, &km).body,
        "No open pull requests. Sessions that open a PR appear here."
    );
    let mut d = data();
    d.gh = Gh::SignedOut;
    assert_eq!(
        prs::error(&ui(d)).as_deref(),
        Some("GitHub CLI is not signed in. `ctrl+,` → Integrations.")
    );
    let mut d = data();
    d.ext.clear();
    d.gh = Gh::Paused {
        until: 14 * 3600 + 5 * 60,
    };
    let st = ui(d);
    let r = prs::rows(&st);
    assert!(
        r.iter().any(|r| r.text == "paused until 14:05 UTC"),
        "{r:?}"
    );
}

fn select(st: &mut UiState, key: &str) {
    st.hub.prs.list.sel = keys(st).iter().position(|k| k == key).unwrap();
}

#[test]
fn f_and_a_ask_the_app_to_read_the_pr_of_my_own() {
    for (act, kind) in [
        (Act::FixCi, prs::TaskKind::FixCi),
        (Act::AddressReview, prs::TaskKind::AddressReview),
    ] {
        // an authored PR that is not a Neil PR, and a Neil PR
        for key in ["acme/api#500", "acme/api#482"] {
            let mut st = ui(data());
            select(&mut st, key);
            let cmds = run(&mut st, Action::Prs(act));
            let n: u64 = key.rsplit('#').next().unwrap().parse().unwrap();
            match cmds.as_slice() {
                [
                    Cmd::PrTask {
                        kind: k,
                        repo,
                        number,
                    },
                ] => {
                    assert_eq!((*k, repo.as_str(), *number), (kind, "acme/api", n));
                }
                o => panic!("{o:?}"),
            }
            // it reads first: nothing starts, the wizard waits for the text
            assert!(st.wizard.is_none());
            assert!(st.toast.is_some());
        }
    }
}

#[test]
fn f_and_a_refuse_a_pr_to_review_a_header_and_an_unconfigured_repo() {
    for act in [Act::FixCi, Act::AddressReview] {
        // someone else's PR: never an action that could push to their branch
        let mut st = ui(data());
        select(&mut st, "acme/web#40");
        assert!(run(&mut st, Action::Prs(act)).is_empty());
        assert!(st.toast.is_some() && st.wizard.is_none());
        // a header
        let mut st = ui(data());
        assert!(run(&mut st, Action::Prs(act)).is_empty() && st.toast.is_some());
        // my PR, repository not in the config
        let mut d = data();
        d.external_all = true;
        let mut st = ui(d);
        select(&mut st, "other/zzz#3");
        assert!(run(&mut st, Action::Prs(act)).is_empty() && st.toast.is_some());
    }
}

#[test]
fn the_text_read_lands_in_the_task_step_for_the_user_to_see_and_edit() {
    let c = cfg();
    let mut st = ui(data());
    let text = "Fix the failing CI of pull request #500\nFailing checks: build".to_string();
    neil_ui::pr_task_ready(&mut st, &c, "acme/api", text.clone());
    assert!(matches!(st.mode, Mode::Wizard));
    assert_eq!(
        st.wizard
            .as_ref()
            .unwrap()
            .answers
            .get("repo")
            .map(String::as_str),
        Some("acme/api")
    );
    for _ in 0..6 {
        let at_task = {
            let r = st.wizard.as_ref().unwrap();
            let w = c.wizard.iter().find(|w| w.id == r.id);
            w.and_then(|w| w.steps.get(r.step))
                .is_some_and(|s| s.ask == "task")
        };
        if at_task {
            break;
        }
        run(&mut st, Action::Submit);
    }
    assert_eq!(st.input, text.as_str());
    // a repository that left the config starts nothing
    let mut st = ui(data());
    neil_ui::pr_task_ready(&mut st, &c, "gone/repo", "x".into());
    assert!(st.wizard.is_none() && st.toast.is_some());
}

#[test]
fn the_footer_names_the_two_actions() {
    let km = neil_ui::Keymap::defaults();
    let st = ui(data());
    let labels: Vec<String> = prs::footer(&st, &km).into_iter().map(|h| h.label).collect();
    assert!(labels.iter().any(|l| l == "fix CI"), "{labels:?}");
    assert!(labels.iter().any(|l| l == "address review"), "{labels:?}");
}

// --- PR watch and the deliberate approve -------------------------------------------------

fn w(repo: &str, n: u64, mine: bool, ready: bool, reasons: &[&str]) -> prs::Watched {
    prs::Watched {
        repo: repo.into(),
        number: n,
        title: format!("Title {n}"),
        author: if mine { "me" } else { "alice" }.into(),
        mine,
        ready,
        reasons: reasons.iter().map(|s| s.to_string()).collect(),
        head_sha: format!("{n:040x}"),
        url: format!("https://github.com/{repo}/pull/{n}"),
        label: "team".into(),
    }
}

fn watch_data() -> Data {
    Data {
        watched: vec![
            w("acme/api", 301, false, true, &[]),
            w("acme/api", 302, true, true, &[]),
            w("acme/api", 303, false, false, &["changes requested"]),
            w(
                "acme/web",
                88,
                false,
                false,
                &["behind base", "1 required check(s) pending"],
            ),
            w("acme/api", 304, false, true, &[]),
        ],
        policies: vec![
            prs::RepoPolicy {
                repo: "acme/api".into(),
                approve_allowed: true,
                auto_merge_allowed: true,
            },
            prs::RepoPolicy {
                repo: "acme/web".into(),
                approve_allowed: false,
                auto_merge_allowed: false,
            },
        ],
        configured: vec!["acme/api".into(), "acme/web".into()],
        ..Default::default()
    }
}

#[test]
fn watched_group_shows_mine_and_readiness_and_the_filter_cycles() {
    let mut st = ui(watch_data());
    let rows = prs::rows(&st);
    assert_eq!(rows[0].text, "WATCHED (team) (5)");
    let mine = rows.iter().find(|r| r.key == "acme/api#302").unwrap();
    assert!(mine.text.contains("mine"), "{}", mine.text);
    let web = rows.iter().find(|r| r.key == "acme/web#88").unwrap();
    assert!(
        web.detail
            .contains("not ready: behind base, 1 required check(s) pending"),
        "{}",
        web.detail
    );
    let cmds = run(&mut st, Action::Prs(Act::ToggleWatchFilter));
    assert!(
        matches!(cmds.as_slice(), [Cmd::HubKv(k, v), Cmd::ReloadView(ViewId::Prs)]
            if k == "prs.watch_filter" && v == "mine"),
        "{cmds:?}"
    );
    assert_eq!(keys(&st), ["watched", "acme/api#302"]);
    run(&mut st, Action::Prs(Act::ToggleWatchFilter));
    let k = keys(&st);
    assert!(
        !k.contains(&"acme/api#302".to_string()) && k.len() == 5,
        "{k:?}"
    );
    run(&mut st, Action::Prs(Act::ToggleWatchFilter));
    assert_eq!(keys(&st).len(), 6);
}

fn is_write(c: &Cmd) -> bool {
    matches!(c, Cmd::ApprovePrs(..) | Cmd::AutoMergePr(_))
}

#[test]
fn approve_on_my_own_pr_never_approves() {
    let mut st = ui(watch_data());
    select(&mut st, "acme/api#302");
    let cmds = run(&mut st, Action::Prs(Act::Approve));
    assert!(cmds.is_empty());
    assert!(!matches!(st.mode, Mode::Confirm(_)));
    let t = st.toast.as_ref().expect("a toast").text.clone();
    assert!(t.contains("auto-merge"), "{t}");
    // even a stray yes does nothing
    assert!(!run(&mut st, Action::Submit).iter().any(is_write));
}

#[test]
fn approve_asks_first_and_only_yes_writes() {
    let mut st = ui(watch_data());
    select(&mut st, "acme/api#301");
    assert!(run(&mut st, Action::Prs(Act::Approve)).is_empty());
    let q = neil_ui::view::confirm_view(&st).expect("confirm");
    assert!(
        q.title
            .starts_with("Approve acme/api#301 “Title 301” at 0000000?"),
        "{}",
        q.title
    );
    let cmds = run(&mut st, Action::Submit);
    assert!(
        matches!(cmds.as_slice(), [Cmd::ApprovePrs(v, s)] if s.is_empty() && v.len() == 1 && v[0].number == 301
            && v[0].head == format!("{:040x}", 301)),
        "{cmds:?}"
    );
    // cancel: nothing
    select(&mut st, "acme/api#301");
    run(&mut st, Action::Prs(Act::Approve));
    assert!(!run(&mut st, Action::Cancel).iter().any(is_write));
    assert!(!matches!(st.mode, Mode::Confirm(_)));
}

#[test]
fn approve_refuses_not_ready_and_policy_off() {
    let mut st = ui(watch_data());
    select(&mut st, "acme/api#303");
    run(&mut st, Action::Prs(Act::Approve));
    assert!(
        st.toast
            .as_ref()
            .unwrap()
            .text
            .contains("changes requested")
    );
    assert!(!matches!(st.mode, Mode::Confirm(_)));
    select(&mut st, "acme/web#88");
    run(&mut st, Action::Prs(Act::Approve));
    assert!(st.toast.as_ref().unwrap().text.contains("Policy"));
    assert!(!matches!(st.mode, Mode::Confirm(_)));
}

#[test]
fn approve_all_lists_only_ready_not_mine_rows() {
    let mut st = ui(watch_data());
    assert!(run(&mut st, Action::Prs(Act::ApproveAll)).is_empty());
    let q = neil_ui::view::confirm_view(&st).expect("confirm");
    assert_eq!(q.title, "Approve 2 pull requests?");
    assert!(q.body.contains("Title 301") && q.body.contains("Title 304"));
    assert!(!q.body.contains("Title 302"), "mine listed: {}", q.body);
    assert!(!q.body.contains("Title 303") && !q.body.contains("Title 88"));
    let cmds = run(&mut st, Action::Submit);
    match cmds.as_slice() {
        [Cmd::ApprovePrs(v, _)] => {
            let n: Vec<u64> = v.iter().map(|t| t.number).collect();
            assert_eq!(n, [301, 304]);
        }
        o => panic!("{o:?}"),
    }
}

#[test]
fn approve_all_with_nothing_to_approve_only_toasts() {
    let mut d = watch_data();
    d.watched.retain(|x| x.mine || !x.ready);
    let mut st = ui(d);
    assert!(run(&mut st, Action::Prs(Act::ApproveAll)).is_empty());
    assert!(!matches!(st.mode, Mode::Confirm(_)));
    assert!(
        st.toast
            .as_ref()
            .unwrap()
            .text
            .contains("Nothing to approve")
    );
}

#[test]
fn approve_all_cancel_yields_nothing() {
    let mut st = ui(watch_data());
    run(&mut st, Action::Prs(Act::ApproveAll));
    assert!(matches!(st.mode, Mode::Confirm(_)));
    assert!(run(&mut st, Action::Cancel).is_empty());
    assert!(!matches!(st.mode, Mode::Confirm(_)));
}

#[test]
fn auto_merge_is_for_my_pr_with_policy_and_a_confirm() {
    let mut st = ui(watch_data());
    select(&mut st, "acme/api#301");
    assert!(run(&mut st, Action::Prs(Act::AutoMerge)).is_empty());
    assert!(!matches!(st.mode, Mode::Confirm(_)));
    select(&mut st, "acme/api#302");
    assert!(run(&mut st, Action::Prs(Act::AutoMerge)).is_empty());
    let q = neil_ui::view::confirm_view(&st).expect("confirm");
    assert!(
        q.title.starts_with("Turn on auto-merge for acme/api#302"),
        "{}",
        q.title
    );
    let cmds = run(&mut st, Action::Submit);
    assert!(
        matches!(cmds.as_slice(), [Cmd::AutoMergePr(t)] if t.number == 302),
        "{cmds:?}"
    );
}

#[test]
fn space_marks_others_never_mine_and_toggles() {
    let mut st = ui(watch_data());
    select(&mut st, "acme/api#301");
    assert!(run(&mut st, Action::Prs(Act::ToggleMark)).is_empty());
    let r = prs::rows(&st)
        .into_iter()
        .find(|r| r.key == "acme/api#301")
        .unwrap();
    assert!(r.text.starts_with("[x] "), "{}", r.text);
    // mine: refused, with a toast; never marked
    select(&mut st, "acme/api#302");
    run(&mut st, Action::Prs(Act::ToggleMark));
    assert!(st.toast.as_ref().unwrap().text.contains("own pull request"));
    assert!(!st.hub.prs.marked.contains(&("acme/api".into(), 302)));
    // toggle off again
    select(&mut st, "acme/api#301");
    run(&mut st, Action::Prs(Act::ToggleMark));
    assert!(st.hub.prs.marked.is_empty());
}

#[test]
fn approve_selected_confirms_marked_lists_skipped_and_clears_marks() {
    let mut st = ui(watch_data());
    for k in [
        "acme/api#301",
        "acme/api#303",
        "acme/web#88",
        "acme/api#304",
    ] {
        select(&mut st, k);
        run(&mut st, Action::Prs(Act::ToggleMark));
    }
    assert!(run(&mut st, Action::Prs(Act::ApproveSelected)).is_empty());
    let q = neil_ui::view::confirm_view(&st).expect("confirm");
    assert_eq!(q.title, "Approve 2 pull requests?");
    assert!(q.body.contains("Title 301") && q.body.contains("Title 304"));
    assert!(q.body.contains("Skipped (2)"), "{}", q.body);
    assert!(
        q.body
            .contains("acme/api#303: not ready: changes requested"),
        "{}",
        q.body
    );
    assert!(
        q.body.contains("acme/web#88: policy: approve is off"),
        "{}",
        q.body
    );
    let cmds = run(&mut st, Action::Submit);
    match cmds.as_slice() {
        [Cmd::ApprovePrs(v, skipped)] => {
            let n: Vec<u64> = v.iter().map(|t| t.number).collect();
            assert_eq!(n, [301, 304]);
            assert_eq!(skipped.len(), 2);
        }
        o => panic!("{o:?}"),
    }
    assert!(st.hub.prs.marked.is_empty(), "marks cleared once sent");
}

#[test]
fn approve_selected_cancel_keeps_marks_and_nothing_marked_only_toasts() {
    let mut st = ui(watch_data());
    assert!(run(&mut st, Action::Prs(Act::ApproveSelected)).is_empty());
    assert!(!matches!(st.mode, Mode::Confirm(_)));
    assert!(st.toast.as_ref().unwrap().text.contains("Nothing marked"));
    select(&mut st, "acme/api#301");
    run(&mut st, Action::Prs(Act::ToggleMark));
    run(&mut st, Action::Prs(Act::ApproveSelected));
    assert!(matches!(st.mode, Mode::Confirm(_)));
    assert!(!run(&mut st, Action::Cancel).iter().any(is_write));
    assert_eq!(st.hub.prs.marked.len(), 1, "cancel keeps the marks");
    // only unapprovable marks: a toast with the reasons, no dialog
    let mut st = ui(watch_data());
    select(&mut st, "acme/api#303");
    run(&mut st, Action::Prs(Act::ToggleMark));
    assert!(run(&mut st, Action::Prs(Act::ApproveSelected)).is_empty());
    assert!(!matches!(st.mode, Mode::Confirm(_)));
    let t = st.toast.as_ref().unwrap().text.clone();
    assert!(
        t.contains("Nothing to approve") && t.contains("changes requested"),
        "{t}"
    );
}
