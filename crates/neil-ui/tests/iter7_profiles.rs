//! Iteration 7: profiles in the UI (chip, picker, filter, row tags, wizard) and the
//! claude.ai jump points (validated links only, honest when there is none yet).
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::{Light, claude_ai::is_claude_ai_url, config::Profile};
use neil_ui::{
    Action::*,
    model::is_github_pull_url,
    profiles::{self, ProfileTag},
    *,
};

const CSID: &str = "session_01DemoAuthRotate7Kq";

/// Two profiles: "Work" (everything) and "Personal" (only acme/web).
fn cfg2() -> neil_core::config::Config {
    let mut c = cfg();
    let mut web = c.repos[0].clone();
    web.slug = "acme/web".parse().unwrap();
    c.repos.push(web);
    c.profiles.insert(
        "work".into(),
        Profile {
            label: "Work".into(),
            ..Default::default()
        },
    );
    c.profiles.insert(
        "personal".into(),
        Profile {
            label: "Personal".into(),
            repos: Some(vec!["acme/web".parse().unwrap()]),
            ..Default::default()
        },
    );
    c.global.default_profile = "work".into();
    c
}

fn views() -> Vec<SessionView> {
    let mut a = view("a", Light::Red, "needs_me", None);
    a.profile = "work".into();
    a.cloud_session_id = Some(CSID.into());
    let mut b = view("b", Light::Green, "working", None);
    b.profile = "personal".into();
    vec![a, b]
}

fn state(c: &neil_core::config::Config, v: &[SessionView]) -> UiState {
    let mut st = UiState {
        profiles: profiles::tags(c),
        profile: "work".into(),
        ..Default::default()
    };
    set_board(&mut st, board(c, v, BoardFilter::default()));
    st
}

macro_rules! ctx {
    ($c:expr, $v:expr) => {
        ReduceCtx {
            cfg: &$c,
            guard: &|_| None,
            has_decision: &|_| false,
            view: &|id| $v.iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|_| None,
            now: 0,
        }
    };
}

// ---- links ----

#[test]
fn claude_links_come_only_from_neil_core() {
    for bad in [
        "",
        "session_",
        "session_short",
        "session_abc/../../x",
        "session_abcdefgh?x=1",
        "x_abcdefghij",
        "session_abcdefgh@evil.com",
        "https://claude.ai/code/session_abcdefgh",
    ] {
        assert!(ClaudeLink::session(bad).is_none(), "{bad}");
    }
    let s = ClaudeLink::session(CSID).unwrap();
    assert_eq!(s.url(), format!("https://claude.ai/code/{CSID}"));
    assert!(s.is_session());
    let h = ClaudeLink::home();
    assert_eq!(h.url(), "https://claude.ai/code");
    assert!(!h.is_session());
    for l in [s, h] {
        assert!(is_claude_ai_url(&l.url()));
        assert_eq!(BrowserLink::Claude(l.clone()).checked_url(), Some(l.url()));
    }
}

#[test]
fn browser_links_pass_their_own_check() {
    let pr = PrLink::new("acme/api", 7).unwrap();
    assert_eq!(
        BrowserLink::Pr(pr).checked_url().as_deref(),
        Some("https://github.com/acme/api/pull/7")
    );
    for bad in [
        "https://github.com/acme/api/pull/0",
        "https://github.com/acme/api/pull/7/files",
        "https://github.com/acme/api/issues/7",
        "https://github.com.evil/acme/api/pull/7",
        "http://github.com/acme/api/pull/7",
        "https://github.com/acme/api/pull/7?x",
        "https://claude.ai/code",
    ] {
        assert!(!is_github_pull_url(bad), "{bad}");
    }
}

// ---- claude.ai jump points ----

#[test]
fn shift_o_opens_the_selected_sessions_page_or_says_why_not() {
    let km = Keymap::defaults();
    let shift_o = KeyChord::from_key_name("O", false, true, false);
    assert_eq!(km.resolve(&shift_o, &Mode::Normal), Some(OpenClaude));
    let plain_o = KeyChord::from_key_name("o", false, false, false);
    assert_eq!(km.resolve(&plain_o, &Mode::Normal), Some(OpenPr));

    let (c, v) = (cfg2(), views());
    let mut st = state(&c, &v);
    st.selected = Some(sid("a"));
    match &reduce(&mut st, OpenClaude, &ctx!(c, v))[..] {
        [Cmd::OpenClaude { link, profile, .. }] => {
            assert_eq!(link.url(), format!("https://claude.ai/code/{CSID}"));
            assert_eq!(profile, "Work", "the session's own profile");
        }
        o => panic!("{o:?}"),
    }
    // no link yet: nothing is opened, the toast says so
    st.selected = Some(sid("b"));
    assert!(reduce(&mut st, OpenClaude, &ctx!(c, v)).is_empty());
    let t = st.toast.clone().unwrap();
    assert_eq!(t.kind, ToastKind::Warn);
    assert_eq!(t.text, profiles::NO_LINK);
    // a malformed id stored somewhere is no link either
    let mut bad = views();
    bad[0].cloud_session_id = Some("session_abc/../x".into());
    st.selected = Some(sid("a"));
    assert!(reduce(&mut st, OpenClaude, &ctx!(c, bad)).is_empty());
}

#[test]
fn claude_home_names_the_active_profile() {
    let (c, v) = (cfg2(), views());
    let mut st = state(&c, &v);
    st.profile = "personal".into();
    match &reduce(&mut st, OpenClaudeHome, &ctx!(c, v))[..] {
        [Cmd::OpenClaude { link, profile, .. }] => {
            assert_eq!(link, &ClaudeLink::home());
            assert_eq!(profile, "Personal");
            let t = profiles::opened(link, profile, Ok(()));
            assert_eq!(
                t.text,
                "Opened claude.ai — your browser's signed-in account is used (profile Personal)"
            );
        }
        o => panic!("{o:?}"),
    }
    let t = profiles::opened(&ClaudeLink::home(), "Work", Err("no xdg-open".into()));
    assert_eq!(t.kind, ToastKind::Error);
}

#[test]
fn inspector_palette_help_and_footer_offer_claude_ai() {
    let (c, v) = (cfg2(), views());
    let km = Keymap::defaults();
    let mut st = state(&c, &v);
    st.selected = Some(sid("a"));
    let acts = view::session_actions(&v[0], &c, &km, 0, false);
    let ca = acts.iter().find(|a| a.action == OpenClaude).unwrap();
    assert_eq!(
        (ca.keys.as_str(), ca.label.as_str()),
        ("Shift+O", "claude.ai")
    );
    let p = palette::snapshot(&st, &c, Some(&v[0]), Some(&km), 0);
    let label = |a: &Action| p.iter().find(|i| &i.action == a).map(|i| i.label.clone());
    assert_eq!(
        label(&OpenClaude).as_deref(),
        Some("Open session on claude.ai")
    );
    assert_eq!(label(&OpenClaudeHome).as_deref(), Some("Open claude.ai"));
    // without a selection only the global entry
    let p = palette::snapshot(&st, &c, None, Some(&km), 0);
    assert!(p.iter().all(|i| i.action != OpenClaude));
    assert!(p.iter().any(|i| i.action == OpenClaudeHome));
    // help lists the key
    let all = help::sections(&km, &c);
    assert!(
        all.iter()
            .flat_map(|s| &s.hints)
            .any(|h| h.keys == "Shift+O")
    );
    // footer: only when the selected session has a link
    let foot = |s: &SessionView| view::footer_hints(&st, &km, &c, Some(s), true);
    assert!(foot(&v[0]).iter().any(|h| h.label == "claude.ai"));
    assert!(!foot(&v[1]).iter().any(|h| h.label == "claude.ai"));
}

// ---- profiles ----

#[test]
fn tags_use_labels_and_the_implicit_default() {
    assert_eq!(
        profiles::tags(&cfg()),
        vec![ProfileTag {
            name: "default".into(),
            label: "default".into()
        }]
    );
    let t = profiles::tags(&cfg2());
    let labels: Vec<_> = t.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(labels, ["Personal", "Work"]);
}

#[test]
fn chips_only_with_several_profiles() {
    let (c, v) = (cfg(), views());
    let mut one = state(&c, &v);
    one.profiles = profiles::tags(&c);
    one.profile = "default".into();
    let bar = view::top_bar_for(&one);
    assert!(bar.filters.iter().all(|p| !p.label.starts_with("profile")));
    assert!(bar.filters.iter().all(|p| p.label != "this profile only"));

    let (c, v) = (cfg2(), views());
    let mut st = state(&c, &v);
    let bar = view::top_bar_for(&st);
    assert_eq!(bar.filters[0].label, "profile: Work");
    assert_eq!(bar.filters[0].action, Some(ProfilePicker));
    assert!(!bar.filters[0].active, "quiet: red is the only loud thing");
    let only = bar
        .filters
        .iter()
        .position(|p| p.label == "this profile only")
        .unwrap();
    let arch = bar
        .filters
        .iter()
        .position(|p| p.action == Some(ToggleArchived))
        .unwrap();
    assert_eq!(only, arch + 1, "next to the other fleet filters");
    reduce(&mut st, ToggleProfileFilter, &ctx!(c, v));
    let bar = view::top_bar_for(&st);
    assert!(
        bar.filters
            .iter()
            .any(|p| p.label == "this profile only" && p.active)
    );
}

#[test]
fn the_filter_narrows_the_fleet_to_the_active_profile() {
    let (c, v) = (cfg2(), views());
    let mut st = state(&c, &v);
    assert_eq!(profiles::narrow(&v, &st).len(), 2);
    assert_eq!(reduce(&mut st, ToggleProfileFilter, &ctx!(c, v)).len(), 1);
    assert!(st.profile_only);
    let n = profiles::narrow(&v, &st);
    assert_eq!(n.len(), 1);
    assert_eq!(n[0].facts.id, sid("a"));
    st.profile = "personal".into();
    assert_eq!(profiles::narrow(&v, &st)[0].facts.id, sid("b"));
    // one profile: nothing to filter, said in words
    let c1 = cfg();
    let mut one = state(&c1, &v);
    one.profiles = profiles::tags(&c1);
    assert!(reduce(&mut one, ToggleProfileFilter, &ctx!(c1, v)).is_empty());
    assert!(!one.profile_only);
    assert!(one.toast.is_some());
    one.profile_only = true;
    assert_eq!(profiles::narrow(&v, &one).len(), 2);
}

#[test]
fn rows_carry_a_quiet_profile_tag_only_with_several_profiles() {
    let (c, v) = (cfg2(), views());
    let st = state(&c, &v);
    let mut rows = view::fleet_rows_for(&st);
    view::annotate_rows(&mut rows, &v, 0, &[]);
    profiles::tag_rows(&mut rows, &v, &st);
    let sub = |id: &str| {
        rows.iter()
            .find(|r| r.id == Some(sid(id)))
            .unwrap()
            .sub
            .clone()
    };
    assert!(sub("a").ends_with(" · Work"), "{}", sub("a"));
    assert!(sub("b").ends_with(" · Personal"), "{}", sub("b"));
    // one profile: no tag
    let c1 = cfg();
    let mut one = state(&c1, &v);
    one.profiles = profiles::tags(&c1);
    let mut rows = view::fleet_rows_for(&one);
    view::annotate_rows(&mut rows, &v, 0, &[]);
    let before = rows.clone();
    profiles::tag_rows(&mut rows, &v, &one);
    assert_eq!(rows, before);
    // the inspector names the profile (label only), after the repository
    let mut d = view::session_details(&v[1], true);
    profiles::detail_rows(&mut d, &v[1], &st);
    let i = d.iter().position(|(k, _)| k == "Profile").unwrap();
    assert_eq!(d[i - 1].0, "Repo");
    assert_eq!(d[i].1, "Personal");
}

#[test]
fn switching_goes_through_the_orchestrator_and_only_to_configured_profiles() {
    let (c, v) = (cfg2(), views());
    let mut st = state(&c, &v);
    match &reduce(&mut st, SwitchProfile("personal".into()), &ctx!(c, v))[..] {
        [Cmd::SwitchProfile(n)] => assert_eq!(n, "personal"),
        o => panic!("{o:?}"),
    }
    assert_eq!(
        st.profile, "work",
        "the shell sets it once the switch succeeded"
    );
    assert!(reduce(&mut st, SwitchProfile("nope".into()), &ctx!(c, v)).is_empty());
    assert_eq!(st.toast.as_ref().unwrap().kind, ToastKind::Warn);
    assert!(reduce(&mut st, SwitchProfile("work".into()), &ctx!(c, v)).is_empty());
    assert_eq!(
        profiles::switched("Personal", Ok(())).text,
        "New sessions run as Personal — running sessions keep theirs"
    );
    assert_eq!(
        profiles::switched("Personal", Err("x".into())).kind,
        ToastKind::Error
    );
}

#[test]
fn the_picker_is_the_palette_narrowed_to_profiles() {
    let (c, v) = (cfg2(), views());
    let km = Keymap::defaults();
    let shift_p = KeyChord::from_key_name("P", false, true, false);
    assert_eq!(km.resolve(&shift_p, &Mode::Normal), Some(ProfilePicker));
    let ctrl_shift_p = KeyChord::from_key_name("P", true, true, false);
    assert_eq!(
        km.resolve(&ctrl_shift_p, &Mode::Normal),
        Some(ToggleProfileFilter)
    );
    let mut st = state(&c, &v);
    reduce(&mut st, ProfilePicker, &ctx!(c, v));
    assert!(matches!(st.mode, Mode::Palette));
    let p = view::palette_view(&st, &km).unwrap();
    let top: Vec<_> = p.items.iter().take(2).map(|i| i.label.as_str()).collect();
    assert_eq!(
        top,
        ["Switch profile: Personal", "Switch profile: Work (current)"],
        "{:?}",
        p.items
    );
    assert_eq!(p.items[1].detail, "profile");
    // Enter on the first hit asks the orchestrator to switch
    match &reduce(&mut st, Submit, &ctx!(c, v))[..] {
        [Cmd::SwitchProfile(n)] => assert_eq!(n, "personal"),
        o => panic!("{o:?}"),
    }
    // the filter entry is in the palette too
    let all = palette::snapshot(&st, &c, None, Some(&km), 0);
    assert!(
        all.iter()
            .any(|i| i.label == "Filter: this profile only" && i.action == ToggleProfileFilter)
    );
    // with one profile there is no picker
    let c1 = cfg();
    let mut one = state(&c1, &v);
    one.profiles = profiles::tags(&c1);
    reduce(&mut one, ProfilePicker, &ctx!(c1, v));
    assert!(matches!(one.mode, Mode::Normal));
    let all = palette::snapshot(&one, &c1, None, Some(&km), 0);
    assert!(all.iter().all(|i| !matches!(i.action, SwitchProfile(_))));
}

#[test]
fn bind_actions_parse() {
    assert_eq!(
        Action::parse("switch_profile:work"),
        Some(SwitchProfile("work".into()))
    );
    assert_eq!(Action::parse("switch_profile:"), None);
    assert_eq!(Action::parse("switch_profile:Bad Name"), None);
    assert_eq!(
        Action::parse("toggle_profile_filter"),
        Some(ToggleProfileFilter)
    );
    assert_eq!(Action::parse("profile_picker"), Some(ProfilePicker));
    assert_eq!(Action::parse("open_claude"), Some(OpenClaude));
    assert_eq!(Action::parse("open_claude_home"), Some(OpenClaudeHome));
    let binds = vec![neil_core::config::Bind {
        key: "alt+1".into(),
        action: "switch_profile:personal".into(),
        view: None,
    }];
    let km = Keymap::defaults().with_config(&binds, &[]).unwrap();
    assert_eq!(
        km.resolve(&"alt+1".parse().unwrap(), &Mode::Normal),
        Some(SwitchProfile("personal".into()))
    );
}

#[test]
fn the_wizard_offers_what_the_active_profile_allows_and_spawns_as_it() {
    let (c, v) = (cfg2(), views());
    let mut st = state(&c, &v);
    st.profile = "personal".into();
    reduce(&mut st, OpenWizard("spawn".into()), &ctx!(c, v));
    let p = wizard::prompt(&st, &c).unwrap();
    assert_eq!(p.choices, ["acme/web"], "only the profile's repositories");
    assert_eq!(p.step.as_deref(), Some("1/3 · as Personal"));
    reduce(&mut st, Submit, &ctx!(c, v));
    let p = wizard::prompt(&st, &c).unwrap();
    assert_eq!(p.choices, ["cloud", "local"], "the profile's default first");
    reduce(&mut st, Submit, &ctx!(c, v));
    st.input = "do it".into();
    match &reduce(&mut st, Submit, &ctx!(c, v))[..] {
        [Cmd::Spawn(r)] => {
            assert_eq!(r.profile.as_deref(), Some("personal"));
            assert_eq!(r.repo.as_ref().unwrap().as_str(), "acme/web");
        }
        o => panic!("{o:?}"),
    }
    // Work allows both
    let mut st = state(&c, &v);
    reduce(&mut st, OpenWizard("spawn".into()), &ctx!(c, v));
    assert_eq!(wizard::prompt(&st, &c).unwrap().choices.len(), 2);
    // one profile: the step tag stays as it was
    let c1 = cfg();
    let mut one = state(&c1, &v);
    one.profiles = profiles::tags(&c1);
    one.profile = "default".into();
    reduce(&mut one, OpenWizard("spawn".into()), &ctx!(c1, v));
    assert_eq!(
        wizard::prompt(&one, &c1).unwrap().step.as_deref(),
        Some("1/3")
    );
}

#[test]
fn group_by_profile_is_a_valid_config() {
    let mut c = cfg2();
    for g in c.group.values_mut() {
        g.by = "profile".into();
    }
    let ctx = neil_core::config::ValidateCtx {
        ceiling: &neil_core::config::GuardCeiling {
            verbs: &[
                "view",
                "answer",
                "send_line",
                "compact",
                "archive",
                "spawn",
                "terminate",
            ],
            shapes: &[],
            fields: &["id", "title", "light", "state", "repo", "unread", "pinned"],
            overlay: &["pin", "mute", "note", "snooze"],
        },
        compile_expr: &|_| Ok(()),
    };
    let errs = neil_core::config::validate(&c, &ctx)
        .err()
        .unwrap_or_default();
    assert!(
        errs.iter().all(|e| !e.to_string().contains("group.by")),
        "{errs:?}"
    );
}

#[test]
fn groups_by_profile_are_headed_by_the_label() {
    let mut c = cfg2();
    for g in c.group.values_mut() {
        g.by = "profile".into();
        g.title = "{profile}".into();
    }
    let v = views();
    let st = state(&c, &v);
    let mut rows = view::fleet_rows_for(&st);
    profiles::tag_rows(&mut rows, &v, &st);
    let heads: Vec<_> = rows
        .iter()
        .filter(|r| r.id.is_none())
        .map(|r| r.title.as_str())
        .collect();
    assert_eq!(heads, ["Personal", "Work"]);
    // repository groups keep their titles
    let c = cfg2();
    let st = state(&c, &v);
    let mut rows = view::fleet_rows_for(&st);
    profiles::tag_rows(&mut rows, &v, &st);
    assert_eq!(rows[0].title, "acme/api");
}

#[test]
fn the_top_bar_drops_quiet_chips_before_it_would_clip() {
    let (c, v) = (cfg2(), views());
    let mut st = state(&c, &v);
    let full = view::top_bar_for(&st);
    assert_eq!(hints::fit_top_bar(full.clone(), 1440.0), full);
    let narrow = hints::fit_top_bar(full.clone(), 760.0);
    assert!(hints::top_bar_px(&narrow) <= 760.0);
    assert!(
        narrow
            .filters
            .iter()
            .all(|p| p.label != "this profile only")
    );
    assert!(
        narrow
            .filters
            .iter()
            .any(|p| p.label.starts_with("notices"))
    );
    assert_eq!(narrow.pills.first(), full.pills.first(), "red stays");
    // an active filter is never dropped
    st.profile_only = true;
    let on = hints::fit_top_bar(view::top_bar_for(&st), 500.0);
    assert!(on.filters.iter().any(|p| p.label == "this profile only"));
}

#[test]
fn a_row_sub_line_drops_whole_parts_first() {
    let s = "working · 2m · #482 review · Work";
    assert_eq!(view::fit_sub(s, 1000.0), s);
    let cut = view::fit_sub(s, 120.0);
    assert!(!cut.contains("Work") && !cut.ends_with('·'), "{cut}");
    assert!(view::fit_sub("a-very-long-single-part-without-separators", 40.0).ends_with('…'));
}

#[test]
fn a_pinned_instance_cannot_switch_and_says_why() {
    let (c, v) = (cfg2(), views());
    let mut st = state(&c, &v);
    st.profile_pinned = true;
    // The chip stays (it names the profile) but does nothing and carries the reason.
    let bar = view::top_bar_for(&st);
    let chip = &bar.filters[0];
    assert_eq!(chip.label, "profile: Work (pinned)");
    assert_eq!(chip.action, None);
    assert_eq!(profiles::pill_tip(chip), Some(profiles::PINNED_TIP));
    // Other pills have no tooltip.
    assert!(bar.pills.iter().all(|p| profiles::pill_tip(p).is_none()));
    // No switch entries in the palette; the picker and a bound switch refuse with the reason.
    let mut cmds = reduce(&mut st, ProfilePicker, &ctx!(c, v));
    cmds.extend(reduce(
        &mut st,
        SwitchProfile("personal".into()),
        &ctx!(c, v),
    ));
    assert!(cmds.is_empty());
    assert_eq!(st.toast.as_ref().unwrap().text, profiles::PINNED_TIP);
    st.profile_pinned = true;
    st.mode = Mode::Palette;
    let km = Keymap::defaults();
    let p = view::palette_view(&st, &km).unwrap();
    assert!(
        p.items
            .iter()
            .all(|i| !i.label.starts_with("Switch profile"))
    );
}
