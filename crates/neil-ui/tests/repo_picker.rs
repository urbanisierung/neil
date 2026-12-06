//! New-session repository picker (onboarding §12.3): recents, fuzzy filter, background
//! search, typed owner/name, per-profile recents.
mod common;
use common::*;
use neil_core::{
    config::{Config, builtin_spawn_wizard},
    onboard::pick::{Found, Source},
};
use neil_runner::PtyGuard;
use neil_ui::{
    recents,
    wizard::{self, RepoTag, WizardRun, search_done, search_started, wants_search},
    *,
};

fn guard(_: &neil_core::SessionId) -> Option<PtyGuard> {
    None
}

fn ctx(c: &Config) -> ReduceCtx<'_> {
    ReduceCtx {
        cfg: c,
        guard: &guard,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 1000,
    }
}

fn found(s: &str, src: Source) -> Found {
    Found {
        slug: s.parse().unwrap(),
        source: src,
        path: None,
    }
}

#[test]
fn a_local_session_on_a_found_checkout_starts_there() {
    let c = cfg();
    let mut st = UiState::default();
    open(&c, &mut st);
    typed(&mut st, "pay");
    let mut f = found("acme/payments", Source::Local);
    f.path = Some("/home/u/src/payments".into());
    search_done(&mut st, "pay", vec![f]);
    st.choice = 0;
    reduce(&mut st, Action::Submit, &ctx(&c));
    typed(&mut st, "local");
    reduce(&mut st, Action::Submit, &ctx(&c));
    typed(&mut st, "fix");
    let cmds = reduce(&mut st, Action::Submit, &ctx(&c));
    let dir = cmds.iter().find_map(|c| match c {
        Cmd::Spawn(r) => Some(r.dir.clone()),
        _ => None,
    });
    assert_eq!(dir, Some(Some("/home/u/src/payments".into())));
}

fn open(c: &Config, st: &mut UiState) {
    reduce(st, Action::OpenWizard("spawn".into()), &ctx(c));
    assert!(matches!(st.mode, Mode::Wizard));
}

fn typed(st: &mut UiState, t: &str) {
    st.input = t.into();
    st.choice = 0;
}

#[test]
fn recents_come_first_then_configured_without_duplicates() {
    let c = cfg();
    let mut st = UiState::default();
    recents::note(&mut st.recent_repos, "", "other/tool");
    recents::note(&mut st.recent_repos, "", "acme/api");
    open(&c, &mut st);
    let p = wizard::prompt(&st, &c).unwrap();
    assert!(p.list);
    assert_eq!(p.choices, ["acme/api", "other/tool"]);
    assert_eq!(p.tags, ["recent", "recent"]);
    assert_eq!(
        p.placeholder.as_deref(),
        Some("Repository — type to search")
    );
}

#[test]
fn typing_filters_and_search_results_append_under_found() {
    let c = cfg();
    let mut st = UiState::default();
    open(&c, &mut st);
    typed(&mut st, "a");
    // One letter: no background search yet.
    assert_eq!(wants_search(&st, &c), None);
    typed(&mut st, "api");
    assert_eq!(wizard::prompt(&st, &c).unwrap().choices, ["acme/api"]);
    let q = wants_search(&st, &c).unwrap();
    assert_eq!(q, "api");
    search_started(&mut st, &q);
    // Asked once: no second search for the same text while it runs.
    assert_eq!(wants_search(&st, &c), None);
    assert_eq!(
        wizard::prompt(&st, &c).unwrap().note.as_deref(),
        Some("Searching…")
    );
    st.choice = 0;
    search_done(
        &mut st,
        "api",
        vec![
            found("acme/api", Source::Local),
            found("acme/api-kit", Source::GitHub),
        ],
    );
    let p = wizard::prompt(&st, &c).unwrap();
    assert_eq!(p.choices, ["acme/api", "acme/api-kit"]);
    assert_eq!(p.tags, ["", "GitHub"]);
    assert_eq!(p.found_at, Some(1));
    assert_eq!(p.note, None);
    // The highlight did not move.
    assert_eq!(p.picked, Some(0));
    assert_eq!(wants_search(&st, &c), None);
}

#[test]
fn late_results_are_dropped() {
    let c = cfg();
    let mut st = UiState::default();
    open(&c, &mut st);
    typed(&mut st, "pay");
    search_started(&mut st, "pay");
    typed(&mut st, "payments");
    search_done(&mut st, "pay", vec![found("acme/pay", Source::Local)]);
    let p = wizard::prompt(&st, &c).unwrap();
    assert!(!p.choices.contains(&"acme/pay".to_string()));
    // The newer text is searched next.
    assert_eq!(wants_search(&st, &c).as_deref(), Some("payments"));
}

#[test]
fn nothing_found_and_typed_slug_is_offered() {
    let c = cfg();
    let mut st = UiState::default();
    open(&c, &mut st);
    typed(&mut st, "zzz");
    search_done(&mut st, "zzz", vec![]);
    let p = wizard::prompt(&st, &c).unwrap();
    assert!(p.choices.is_empty());
    assert_eq!(p.note.as_deref(), Some("No match. Type owner/name."));
    typed(&mut st, "new/thing");
    let p = wizard::prompt(&st, &c).unwrap();
    assert_eq!(p.choices, ["new/thing"]);
    assert_eq!(p.tags, ["new"]);
}

#[test]
fn picking_a_found_repo_advances_and_is_remembered_per_profile() {
    let c = cfg();
    let mut st = UiState::default();
    open(&c, &mut st);
    typed(&mut st, "axum");
    search_done(
        &mut st,
        "axum",
        vec![found("tokio-rs/axum", Source::GitHub)],
    );
    reduce(&mut st, Action::Submit, &ctx(&c));
    let run = st.wizard.as_ref().unwrap();
    assert_eq!(
        run.answers.get("repo").map(String::as_str),
        Some("tokio-rs/axum")
    );
    // where → task → spawn.
    reduce(&mut st, Action::Submit, &ctx(&c));
    st.input = "fix it".into();
    let cmds = reduce(&mut st, Action::Submit, &ctx(&c));
    assert!(cmds.iter().any(|c| matches!(c, Cmd::Spawn(r) if r.repo.as_ref().map(|s| s.as_str()) == Some("tokio-rs/axum"))));
    assert_eq!(
        recents::for_profile(&st.recent_repos, ""),
        ["tokio-rs/axum"]
    );
    assert!(recents::for_profile(&st.recent_repos, "personal").is_empty());
}

#[test]
fn builtin_wizard_with_no_repos_still_picks_and_searches() {
    let mut c = Config::default();
    let w = builtin_spawn_wizard(&c);
    c.wizard.push(w);
    let mut st = UiState::default();
    open(&c, &mut st);
    let p = wizard::prompt(&st, &c).unwrap();
    assert!(p.choices.is_empty());
    assert_eq!(
        p.note.as_deref(),
        Some("No repositories listed. Type owner/name, or let Neil find them.")
    );
    typed(&mut st, "acme/web");
    assert!(neil_ui::wizard::check_state(&st, &c).is_ok());
    reduce(&mut st, Action::Submit, &ctx(&c));
    assert_eq!(st.wizard.as_ref().unwrap().step, 1);
}

#[test]
fn repo_rows_tag_every_source() {
    let c = cfg();
    let w = &c.wizard[0];
    let mut run = WizardRun::start(w);
    run.recent = vec!["x/recent".into()];
    run.found_for = "e".into();
    run.found = vec![("x/local".into(), RepoTag::Local)];
    let rows = run.repo_rows(w, &c, "e");
    let tags: Vec<RepoTag> = rows.iter().map(|(_, t)| *t).collect();
    assert_eq!(tags, [RepoTag::Recent, RepoTag::Configured, RepoTag::Local]);
}

#[test]
fn recents_file_round_trips_and_keeps_five_per_profile() {
    let mut l = recents::Recents::new();
    for i in 0..8 {
        recents::note(&mut l, "a", &format!("o/r{i}"));
    }
    recents::note(&mut l, "b", "o/x");
    recents::note(&mut l, "a", "o/r5");
    assert_eq!(
        recents::for_profile(&l, "a"),
        ["o/r5", "o/r7", "o/r6", "o/r4", "o/r3"]
    );
    let back = recents::parse(&recents::to_text(&l));
    assert_eq!(back, l);
    assert!(recents::parse("junk\nnot\ta slug\n").is_empty());
    let dir = std::env::temp_dir().join(format!("neil-recents-{}", std::process::id()));
    recents::save(&dir, &l).unwrap();
    assert_eq!(recents::load(&dir), l);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_configured_checkout_is_where_a_local_session_starts() {
    let mut c = cfg();
    c.repos[0].path = Some("~/src/api".into());
    let mut st = UiState::default();
    open(&c, &mut st);
    reduce(&mut st, Action::Submit, &ctx(&c));
    typed(&mut st, "local");
    reduce(&mut st, Action::Submit, &ctx(&c));
    typed(&mut st, "fix");
    let cmds = reduce(&mut st, Action::Submit, &ctx(&c));
    let dir = cmds.iter().find_map(|c| match c {
        Cmd::Spawn(r) => Some(r.dir.clone()),
        _ => None,
    });
    assert_eq!(dir, Some(Some("~/src/api".into())));
}
