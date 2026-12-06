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
