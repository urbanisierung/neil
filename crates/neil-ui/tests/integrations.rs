//! Integrations hub (design integrations-onboarding §4, §5): reducer, view model, palette,
//! keymap, top-bar pill.
mod common;
use common::*;
use neil_core::{
    config::Config,
    integrations::{Facts, Id, Shape, Status, TestOutcome, assess_all, spec},
    onboard::Step,
};
use neil_runner::PtyGuard;
use neil_ui::{
    Action, Cmd, Keymap, ReduceCtx, UiState,
    integrations::{
        CardData, Focus, HubCmd, HubEvent, HubInfo, HubUi, Masked, Screen, SecretSlot, card_view,
        hints, list_view, reduce,
    },
    keymap::KeyChord,
    palette, view,
};

const TOKEN: &str = "xoxp-1234567890-1234567890-abcdefabcdef";

fn hub() -> HubUi {
    HubUi::new(assess_all(&Facts::fixture_mixed()))
}

fn key(ui: &mut HubUi, k: &str) -> Vec<HubCmd> {
    let c = match k {
        "BackTab" => KeyChord {
            shift: true,
            ..KeyChord::plain("tab")
        },
        "T" => KeyChord {
            shift: true,
            ..KeyChord::plain("t")
        },
        k => KeyChord::plain(k),
    };
    reduce(ui, HubEvent::Key(c))
}

fn typ(ui: &mut HubUi, t: &str) {
    assert!(reduce(ui, HubEvent::Type(t.into())).is_empty());
}

fn slack_slot(stored: Option<&str>) -> SecretSlot {
    SecretSlot {
        name: "slack-user".into(),
        label: "Slack user token".into(),
        shape: Some(Shape::SlackUserToken),
        stored: stored.map(String::from),
        storable: true,
        env_var: Some("NEIL_SECRET_SLACK_USER".into()),
        keychain: true,
        create_link: spec(Id::SlackThreads).secrets[0].create_link(),
        create_command: String::new(),
        scopes: vec!["channels:history".into()],
    }
}

fn slack_card(stored: Option<&str>) -> CardData {
    CardData {
        values: vec![("credential".into(), "keychain:slack-user".into())],
        secrets: vec![slack_slot(stored)],
    }
}

/// The hub on the Slack threads card, its data in.
fn on_slack(stored: Option<&str>) -> HubUi {
    let mut ui = hub();
    assert_eq!(
        ui.open_card(Id::SlackThreads),
        [HubCmd::LoadCard(Id::SlackThreads)]
    );
    reduce(
        &mut ui,
        HubEvent::Card(Id::SlackThreads, slack_card(stored)),
    );
    ui
}

#[test]
fn list_is_worst_first_with_counts() {
    let ui = hub();
    let ranks: Vec<u8> = ui.reports.iter().map(|r| r.status.rank()).collect();
    assert!(ranks.windows(2).all(|w| w[0] <= w[1]), "{ranks:?}");
    assert_eq!(ui.reports[0].status, Status::Error);
    let v = list_view(&ui);
    assert_eq!(v.header, "3 need you · 7 connected · 3 off");
    assert_eq!(v.rows.len(), 13);
    assert!(v.rows[0].cursor && !v.rows[1].cursor);
    let narro = v.rows.iter().find(|r| r.id == Id::Narro).unwrap();
    assert_eq!(narro.tag.text, "error");
    assert_eq!(narro.purpose, spec(Id::Narro).purpose);
    let keys: Vec<&str> = v.hints.iter().map(|h| h.keys.as_str()).collect();
    assert_eq!(keys, ["j k", "Enter", "t", "T", "r", "Esc"]);
}

#[test]
fn list_keys_move_and_recheck() {
    let mut ui = hub();
    key(&mut ui, "j");
    key(&mut ui, "down");
    assert_eq!(ui.cursor, 2);
    key(&mut ui, "k");
    assert_eq!(ui.cursor, 1);
    for _ in 0..20 {
        key(&mut ui, "j");
    }
    assert_eq!(ui.cursor, 12);
    assert_eq!(key(&mut ui, "r"), [HubCmd::Reload]);
    assert!(ui.loading);
    // A second r while it runs does nothing; the answer keeps the highlight on its row.
    assert!(key(&mut ui, "r").is_empty());
    let id = ui.reports[12].id;
    let mut fresh = assess_all(&Facts::fixture_mixed());
    fresh.reverse();
    reduce(&mut ui, HubEvent::Reports(fresh));
    assert!(!ui.loading);
    assert_eq!(ui.reports[ui.cursor].id, id);
}

#[test]
fn enter_on_a_problem_row_focuses_the_first_missing_field() {
    let mut ui = hub();
    ui.cursor = ui
        .reports
        .iter()
        .position(|r| r.id == Id::SlackThreads)
        .unwrap();
    assert_eq!(key(&mut ui, "enter"), [HubCmd::LoadCard(Id::SlackThreads)]);
    assert_eq!(ui.screen, Screen::Card(Id::SlackThreads));
    assert!(card_view(&ui).unwrap().loading);
    reduce(&mut ui, HubEvent::Card(Id::SlackThreads, slack_card(None)));
    assert_eq!(ui.card.as_ref().unwrap().focus, Some(Focus::Secret(0)));
    // With the token stored, the first empty required field.
    let ui = on_slack(Some("keychain"));
    assert_eq!(
        ui.card.as_ref().unwrap().focus,
        Some(Focus::Field("claude_user_id"))
    );
    // A connected card opens without a focus.
    let mut ui = hub();
    ui.open_card(Id::Github);
    reduce(&mut ui, HubEvent::Card(Id::Github, CardData::default()));
    assert_eq!(ui.card.as_ref().unwrap().focus, None);
}

#[test]
fn typing_a_secret_is_masked_and_checked() {
    let mut ui = on_slack(None);
    // Half of the right prefix is not a mistake yet.
    typ(&mut ui, "xox");
    let s = &card_view(&ui).unwrap().secrets[0];
    assert_eq!(s.problem, None);
    assert_eq!(s.masked, "•••");
    reduce(&mut ui, HubEvent::Backspace);
    reduce(&mut ui, HubEvent::Backspace);
    reduce(&mut ui, HubEvent::Backspace);
    // A bot token is refused while typing, with the reason, and never shown.
    typ(&mut ui, "xoxb-1234567890-1234567890-abcdef");
    let v = card_view(&ui).unwrap();
    let s = &v.secrets[0];
    let p = s.problem.as_deref().unwrap();
    assert!(p.contains("bot token") && p.contains("xoxp-"), "{p}");
    assert!(!s.masked.contains('x') && s.typed == 33 && !s.ok);
    assert!(!format!("{v:?}").contains("xoxb-1234"));
    assert!(!format!("{ui:?}").contains("xoxb-1234"));
    // Enter refuses it and keeps the focus there.
    assert!(key(&mut ui, "enter").is_empty());
    assert_eq!(ui.card.as_ref().unwrap().focus, Some(Focus::Secret(0)));
    // The steps, the page, the scopes in words.
    assert_eq!(s.steps.len(), 4);
    assert!(s.link.as_deref().unwrap().contains("manifest_json="));
    assert!(s.link_text.as_deref().unwrap().chars().count() <= 44);
    assert!(s.scopes[0].contains("public channels"));
    assert_eq!(s.placeholder, "starts with xoxp-");
}

#[test]
fn submit_stores_then_saves_then_tests_and_forgets_the_value() {
    let mut ui = on_slack(None);
    reduce(&mut ui, HubEvent::Paste(Masked::new(format!("{TOKEN}\n"))));
    assert!(card_view(&ui).unwrap().secrets[0].ok);
    key(&mut ui, "tab");
    assert_eq!(
        ui.card.as_ref().unwrap().focus,
        Some(Focus::Field("claude_user_id"))
    );
    typ(&mut ui, "U0CLAUDE");
    key(&mut ui, "tab");
    typ(&mut ui, "C01, C02");
    assert_eq!(hints(&ui)[1].label, "save and test");
    let cmds = key(&mut ui, "enter");
    assert_eq!(
        cmds,
        [
            HubCmd::SetSecret {
                id: Id::SlackThreads,
                name: "slack-user".into(),
                value: Masked::new(TOKEN),
            },
            HubCmd::Save {
                id: Id::SlackThreads,
                sets: vec![
                    ("claude_user_id".into(), "U0CLAUDE".into()),
                    ("channels".into(), "C01, C02".into()),
                ],
            },
            HubCmd::Test(Id::SlackThreads),
        ]
    );
    // The state holds no trace of the value; `Debug` of a command does not print it either.
    let c = ui.card.as_ref().unwrap();
    assert!(c.typed[0].is_empty());
    assert!(!format!("{ui:?}").contains("xoxp-1234"));
    assert!(!format!("{cmds:?}").contains("xoxp-1234"));
    assert_eq!(c.busy.as_deref(), Some("Saving…"));
    assert!(ui.testing.contains(&Id::SlackThreads));
    // Keys wait while it runs (Esc still leaves).
    assert!(key(&mut ui, "t").is_empty());
    reduce(
        &mut ui,
        HubEvent::SecretStored(Id::SlackThreads, Ok("stored in keychain".into())),
    );
    reduce(
        &mut ui,
        HubEvent::Saved(Id::SlackThreads, Ok("wrote".into())),
    );
    let after = reduce(
        &mut ui,
        HubEvent::Tested(
            Id::SlackThreads,
            TestOutcome::ok(vec!["connected as you".into()]).with_ms(340),
        ),
    );
    assert_eq!(after, [HubCmd::Reload, HubCmd::LoadCard(Id::SlackThreads)]);
    let v = card_view(&ui).unwrap();
    assert_eq!(v.busy, None);
    let t = v.test.unwrap();
    assert_eq!((t.ok, t.ms), (Some(true), 340));
    assert_eq!(t.lines, ["connected as you"]);
}

#[test]
fn a_refused_secret_stops_the_chain() {
    let mut ui = on_slack(None);
    typ(&mut ui, TOKEN);
    let cmds = key(&mut ui, "enter");
    // Only the secret was typed: no save.
    assert!(matches!(
        cmds.as_slice(),
        [HubCmd::SetSecret { .. }, HubCmd::Test(Id::SlackThreads)]
    ));
    let out = reduce(
        &mut ui,
        HubEvent::SecretStored(Id::SlackThreads, Err("this build has no keychain".into())),
    );
    assert!(out.is_empty());
    assert!(!ui.testing.contains(&Id::SlackThreads));
    let v = card_view(&ui).unwrap();
    assert_eq!(v.busy, None);
    assert_eq!(v.note.unwrap().0, "this build has no keychain");
}

#[test]
fn required_fields_and_kinds_are_checked_before_saving() {
    let mut ui = on_slack(Some("keychain"));
    typ(&mut ui, "U0CLAUDE");
    // Channels is required and empty: nothing is saved, the focus goes there.
    assert!(key(&mut ui, "enter").is_empty());
    let c = ui.card.as_ref().unwrap();
    assert_eq!(c.focus, Some(Focus::Field("channels")));
    let v = card_view(&ui).unwrap();
    assert_eq!(
        v.required[1].problem.as_deref(),
        Some("Channels is required")
    );
    // A number field refuses text while typing and on save (it is under "More").
    key(&mut ui, "m");
    ui.card.as_mut().unwrap().focus = Some(Focus::Field("poll_secs"));
    typ(&mut ui, "soon");
    let v = card_view(&ui).unwrap();
    let f = v.optional.iter().find(|f| f.key == "poll_secs").unwrap();
    assert_eq!(f.problem.as_deref(), Some("a whole number, e.g. 30"));
}

#[test]
fn more_folds_the_optional_fields() {
    let mut ui = on_slack(Some("keychain"));
    let v = card_view(&ui).unwrap();
    assert!(!v.more && v.optional.len() == 4 && v.required.len() == 2);
    let order = ui.card.as_ref().unwrap().focus_order();
    assert_eq!(order.len(), 3); // the token and the two required fields
    assert!(key(&mut ui, "m").is_empty());
    assert!(card_view(&ui).unwrap().more);
    assert_eq!(ui.card.as_ref().unwrap().focus_order().len(), 7);
    // Tab walks them all and wraps; Shift+Tab goes back.
    for _ in 0..7 {
        key(&mut ui, "tab");
    }
    assert_eq!(
        ui.card.as_ref().unwrap().focus,
        Some(Focus::Field("claude_user_id"))
    );
    key(&mut ui, "BackTab");
    assert_eq!(ui.card.as_ref().unwrap().focus, Some(Focus::Secret(0)));
    // Folding while on an optional field drops the focus.
    ui.card.as_mut().unwrap().focus = Some(Focus::Field("poll_secs"));
    key(&mut ui, "m");
    assert_eq!(ui.card.as_ref().unwrap().focus, None);
    // A card without optional fields has no fold.
    let mut gh = hub();
    gh.open_card(Id::Github);
    assert!(key(&mut gh, "m").is_empty());
    assert!(!card_view(&gh).unwrap().more);
}

#[test]
fn turn_off_and_forget() {
    // No switch: said so, nothing written.
    let mut ui = hub();
    ui.open_card(Id::Github);
    let cmds = key(&mut ui, "d");
    assert!(matches!(cmds.as_slice(), [HubCmd::Notice(m)] if m.contains("no on/off switch")));
    // Narro (on, broken): d turns it off, keeping its settings.
    let mut ui = hub();
    ui.open_card(Id::Narro);
    assert_eq!(
        key(&mut ui, "d"),
        [HubCmd::SetEnabled {
            id: Id::Narro,
            on: false
        }]
    );
    let out = reduce(
        &mut ui,
        HubEvent::Switched(Id::Narro, Ok("turned narro off".into())),
    );
    assert_eq!(out, [HubCmd::Reload, HubCmd::LoadCard(Id::Narro)]);
    // The web page is off: d turns it on.
    let mut ui = hub();
    ui.open_card(Id::Web);
    assert_eq!(
        key(&mut ui, "d"),
        [HubCmd::SetEnabled {
            id: Id::Web,
            on: true
        }]
    );
    // x forgets the secret stored in the keychain, and only that.
    let mut ui = hub();
    ui.open_card(Id::Anu);
    let mut slot = slack_slot(Some("keychain"));
    slot.name = "anu-octo".into();
    reduce(
        &mut ui,
        HubEvent::Card(
            Id::Anu,
            CardData {
                values: vec![],
                secrets: vec![slot],
            },
        ),
    );
    assert!(hints(&ui).iter().any(|h| h.keys == "x"));
    assert_eq!(
        key(&mut ui, "x"),
        [HubCmd::Forget {
            id: Id::Anu,
            name: Some("anu-octo".into())
        }]
    );
    let mut ui = on_slack(None);
    ui.card.as_mut().unwrap().focus = None;
    assert!(matches!(key(&mut ui, "x").as_slice(), [HubCmd::Notice(_)]));
}

#[test]
fn tests_show_on_the_row_and_the_card() {
    let mut ui = hub();
    let id = ui.reports[0].id;
    assert_eq!(key(&mut ui, "t"), [HubCmd::Test(id)]);
    // A second t while it runs starts nothing.
    assert!(key(&mut ui, "t").is_empty());
    assert_eq!(
        list_view(&ui).rows[0].test.as_ref().unwrap().text,
        "testing…"
    );
    reduce(
        &mut ui,
        HubEvent::Tested(id, TestOutcome::failed(vec!["narro was not found".into()])),
    );
    assert_eq!(
        list_view(&ui).rows[0].test.as_ref().unwrap().text,
        "test failed"
    );
    // T tests every connected integration.
    let cmds = key(&mut ui, "T");
    assert_eq!(cmds.len(), 7);
    assert!(cmds.iter().all(|c| matches!(c, HubCmd::Test(_))));
    // The card shows the last result.
    ui.open_card(id);
    let t = card_view(&ui).unwrap().test.unwrap();
    assert_eq!(t.ok, Some(false));
    assert_eq!(t.lines, ["narro was not found"]);
}

#[test]
fn an_error_card_names_its_fix_and_enter_does_it() {
    let mut ui = hub();
    ui.open_card(Id::Narro);
    let v = card_view(&ui).unwrap();
    assert_eq!(v.tag.text, "error");
    let p = &v.problems[0];
    assert_eq!(p.fix_label, "Run");
    assert_eq!(p.fix, "npm install -g @getnarro/cli");
    assert_eq!(p.key.as_deref(), Some("Enter"));
    assert!(p.why.contains("narro program"));
    assert_eq!(
        key(&mut ui, "enter"),
        [HubCmd::Copy("npm install -g @getnarro/cli".into())]
    );
    assert_eq!(
        key(&mut ui, "y"),
        [HubCmd::Copy("npm install -g @getnarro/cli".into())]
    );
    assert!(
        matches!(key(&mut ui, "?").as_slice(), [HubCmd::Notice(m)] if m.contains("docs/NARRO.md"))
    );
    // Found: what, and where it came from.
    let mut gh = hub();
    gh.open_card(Id::Github);
    let v = card_view(&gh).unwrap();
    let acc = v.facts.iter().find(|f| f.label == "account").unwrap();
    assert_eq!(
        (acc.value.as_str(), acc.source.as_deref()),
        ("octocat", Some("gh auth status"))
    );
    // Connected, no problem: Enter tests.
    assert_eq!(key(&mut gh, "enter"), [HubCmd::Test(Id::Github)]);
    // o opens the token page from the Slack card.
    let mut sl = on_slack(None);
    let cmds = key(&mut sl, "o");
    assert!(
        matches!(cmds.as_slice(), [HubCmd::OpenUrl(u)] if u.starts_with("https://api.slack.com/apps"))
    );
}

#[test]
fn esc_leaves_the_card_then_the_hub() {
    let mut ui = on_slack(None);
    typ(&mut ui, TOKEN);
    assert!(key(&mut ui, "esc").is_empty());
    assert_eq!(ui.screen, Screen::List);
    assert!(ui.card.is_none());
    assert!(!format!("{ui:?}").contains("xoxp-1234"));
    // The highlight is on the row the card was.
    assert_eq!(ui.reports[ui.cursor].id, Id::SlackThreads);
    assert_eq!(key(&mut ui, "esc"), [HubCmd::Close]);
    assert_eq!(ui.screen, Screen::Closed);
    // A late result for a card no longer open changes nothing.
    assert!(reduce(&mut ui, HubEvent::Card(Id::SlackThreads, slack_card(None))).is_empty());
}

// ----- palette, keymap, actions, top bar ------------------------------------------------

fn guard(_: &neil_core::SessionId) -> Option<PtyGuard> {
    None
}

fn ctx<'a>(c: &'a Config) -> ReduceCtx<'a> {
    ReduceCtx {
        cfg: c,
        guard: &guard,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    }
}

fn with_hub(need_you: usize, hidden: bool) -> UiState {
    UiState {
        integrations: Some(HubInfo {
            need_you,
            statuses: vec![(Id::SlackThreads, Status::NeedsSetup)],
            hidden,
        }),
        ..Default::default()
    }
}

#[test]
fn bindable_with_a_free_default_key() {
    assert_eq!(
        Action::parse("open_integrations"),
        Some(Action::OpenIntegrations(None))
    );
    assert_eq!(
        Action::parse("open_integrations:gh"),
        Some(Action::OpenIntegrations(Some(Id::Github)))
    );
    assert_eq!(
        Action::parse("open_integrations:slack-threads"),
        Some(Action::OpenIntegrations(Some(Id::SlackThreads)))
    );
    assert_eq!(Action::parse("open_integrations:nope"), None);
    let km = Keymap::defaults();
    assert_eq!(
        km.key_for(&Action::OpenIntegrations(None)).as_deref(),
        Some("Shift+C")
    );
    let c = KeyChord {
        shift: true,
        ..KeyChord::plain("c")
    };
    assert_eq!(
        km.resolve(&c, &neil_ui::Mode::Normal),
        Some(Action::OpenIntegrations(None))
    );
    // `I` stays the inbox.
    let i = KeyChord {
        shift: true,
        ..KeyChord::plain("i")
    };
    assert_eq!(
        km.resolve(&i, &neil_ui::Mode::Normal),
        Some(Action::ToggleInbox)
    );
    // In the help overlay.
    let help = neil_ui::help::sections(&km, &cfg());
    assert!(
        help.iter()
            .flat_map(|s| &s.hints)
            .any(|h| h.keys == "Shift+C" && h.label.contains("integrations"))
    );
}

#[test]
fn palette_lists_the_hub_and_every_integration() {
    let c = cfg();
    let km = Keymap::defaults();
    // Without the hub: no entries.
    let none = palette::snapshot(&UiState::default(), &c, None, Some(&km), 0);
    assert!(
        none.iter()
            .all(|p| !p.label.starts_with("Connect:") && p.label != "Integrations")
    );
    let mut st = with_hub(2, false);
    let all = palette::snapshot(&st, &c, None, Some(&km), 0);
    let hub = all.iter().find(|p| p.label == "Integrations").unwrap();
    assert_eq!(hub.keys.as_deref(), Some("Shift+C"));
    assert_eq!(hub.detail, "connect · 2 need you");
    let connect: Vec<&palette::PaletteItem> = all
        .iter()
        .filter(|p| p.label.starts_with("Connect: "))
        .collect();
    assert_eq!(connect.len(), Id::ALL.len());
    let slack = connect
        .iter()
        .find(|p| p.label == "Connect: Slack threads")
        .unwrap();
    assert_eq!(slack.detail, "connect · needs setup");
    // Running one opens that card.
    let cmds = neil_ui::reduce(&mut st, slack.action.clone(), &ctx(&c));
    assert!(matches!(
        cmds.as_slice(),
        [Cmd::OpenIntegrations(Some(Id::SlackThreads))]
    ));
    let cmds = neil_ui::reduce(&mut st, hub.action.clone(), &ctx(&c));
    assert!(matches!(cmds.as_slice(), [Cmd::OpenIntegrations(None)]));
}

#[test]
fn setup_steps_that_are_integrations_open_their_card() {
    let c = cfg();
    let mut st = with_hub(0, false);
    for (step, id) in [
        (Step::Gh, Id::Github),
        (Step::Slack, Id::SlackThreads),
        (Step::Narro, Id::Narro),
        (Step::Web, Id::Web),
        (Step::Backup, Id::Backup),
    ] {
        let cmds = neil_ui::reduce(&mut st, Action::OpenSetup(Some(step)), &ctx(&c));
        assert!(
            matches!(cmds.as_slice(), [Cmd::OpenIntegrations(Some(x))] if *x == id),
            "{step:?}"
        );
    }
    // The first-pass steps, and everything without a hub, stay setup.
    let cmds = neil_ui::reduce(&mut st, Action::OpenSetup(Some(Step::Repos)), &ctx(&c));
    assert!(matches!(
        cmds.as_slice(),
        [Cmd::OpenSetup(Some(Step::Repos))]
    ));
    let mut plain = UiState::default();
    let cmds = neil_ui::reduce(&mut plain, Action::OpenSetup(Some(Step::Slack)), &ctx(&c));
    assert!(matches!(
        cmds.as_slice(),
        [Cmd::OpenSetup(Some(Step::Slack))]
    ));
}

#[test]
fn top_bar_pill_only_when_something_needs_you() {
    let pill = |st: &UiState| {
        view::top_bar_for(st)
            .filters
            .into_iter()
            .find(|p| p.label.starts_with("Integrations"))
    };
    let p = pill(&with_hub(3, false)).unwrap();
    assert_eq!(p.label, "Integrations · 3 need you");
    assert_eq!(p.action, Some(Action::OpenIntegrations(None)));
    assert!(pill(&with_hub(0, false)).is_none());
    assert!(pill(&with_hub(3, true)).is_none());
    assert!(pill(&UiState::default()).is_none());
    // Counts come from the reports.
    let info = HubInfo::from_reports(&assess_all(&Facts::fixture_mixed()), false);
    assert_eq!(info.need_you, 3);
    assert_eq!(info.status(Id::Narro), Some(Status::Error));
}
