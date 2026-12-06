mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::Light;
use neil_ui::registry::ViewId;
use neil_ui::search_all::{Doc, Kind};
use neil_ui::{Action, *};

fn views() -> Vec<SessionView> {
    vec![view("a", Light::Green, "working", None)]
}

fn guard(_: &neil_core::SessionId) -> Option<neil_runner::PtyGuard> {
    None
}

macro_rules! ctx {
    ($c:expr, $v:expr) => {
        ReduceCtx {
            cfg: &$c,
            guard: &guard,
            has_decision: &|_| false,
            view: &|id| $v.iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|_| None,
            now: 1000,
        }
    };
}

fn open_palette(
    st: &mut UiState,
    c: &neil_core::config::Config,
    v: &[SessionView],
    ctx: &ReduceCtx,
) {
    let _ = (c, v);
    reduce(st, Action::Palette, ctx);
}

#[test]
fn a_hit_shows_after_the_commands_and_enter_only_navigates() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = UiState::default();
    set_board(&mut st, board(&c, &v, BoardFilter::default()));
    open_palette(&mut st, &c, &v, &ctx);
    st.input = neil_ui::lineedit::LineEdit::with_text("zzflaky", false);
    // Nothing yet: the shell has not answered.
    assert!(neil_ui::palette::hits(&st).is_empty());
    let docs = [Doc::new(
        Kind::Pr,
        "Fix zzflaky test",
        "acme/api #12",
        "acme/api #12",
        5,
        "",
    )];
    st.search_hits = neil_ui::search_all::search(&docs, "zzflaky", &|| false);
    st.search_for = "zzflaky".into();
    let h = neil_ui::palette::hits(&st);
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].detail, "pr · acme/api #12");
    // Enter: the PRs view, its filter set; no command for the shell.
    let cmds = reduce(&mut st, Action::Submit, &ctx);
    assert!(cmds.is_empty(), "a hit never starts anything: {cmds:?}");
    assert_eq!(st.view, ViewId::Prs);
    assert_eq!(st.hub.prs.list.filter.as_str(), "acme/api #12");
    assert!(st.search_hits.is_empty() && matches!(st.mode, Mode::Normal));
}

mod links {
    use super::*;
    use neil_core::deeplink::Link;

    #[test]
    fn links_navigate_and_never_run_anything() {
        let c = cfg();
        let v = vec![view(
            "0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b",
            Light::Green,
            "working",
            None,
        )];
        let ctx = ctx!(c, v);
        let mut st = UiState::default();
        set_board(&mut st, board(&c, &v, BoardFilter::default()));
        let l = |s: &str| Link::parse(s).unwrap();
        st.view = ViewId::Feed;
        let id = v[0].facts.id.as_str().to_string();
        // A session link: unique prefix selects it and shows Sessions.
        neil_ui::open_link::open(
            &mut st,
            &l(&format!("neil://session/{}", &id[..13])),
            None,
            &ctx,
        )
        .unwrap();
        assert_eq!(st.view, ViewId::Sessions);
        assert_eq!(st.selected.as_ref().map(|s| s.as_str()), Some(id.as_str()));
        assert!(
            neil_ui::open_link::open(&mut st, &l("neil://session/deadbeef"), None, &ctx).is_err()
        );
        neil_ui::open_link::open(&mut st, &l("neil://pr/acme/api/12"), None, &ctx).unwrap();
        assert_eq!(
            (st.view, st.hub.prs.list.filter.as_str()),
            (ViewId::Prs, "api #12")
        );
        neil_ui::open_link::open(&mut st, &l("neil://view/ledger"), None, &ctx).unwrap();
        assert_eq!(st.view, ViewId::Ledger);
        // A link for another instance is refused.
        let other = l("neil://view/prs?instance=work");
        assert!(neil_ui::open_link::open(&mut st, &other, None, &ctx).is_err());
        assert!(neil_ui::open_link::open(&mut st, &other, Some("work"), &ctx).is_ok());
    }
}
