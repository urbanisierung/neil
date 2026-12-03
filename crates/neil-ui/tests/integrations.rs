//! Integrations hub (design integrations-onboarding §4, §5): reducer, view model, palette,
//! keymap, top-bar pill.
mod common;
use common::*;
use neil_core::{
    config::Config,
    integrations::{Facts, Fix, Id, Problem, Shape, Status, TestOutcome, assess_all, spec},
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

const TOKEN: &str = "anu_key_1234567890abcdef";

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

fn key_slot(stored: Option<&str>) -> SecretSlot {
    SecretSlot {
        name: "anu-me".into(),
        label: "anu API key".into(),
        shape: Some(Shape::Opaque),
        stored: stored.map(String::from),
        storable: true,
        env_var: Some("NEIL_SECRET_ANU_ME".into()),
        keychain: true,
        create_link: String::new(),
        create_command: "anu join --github".into(),
        scopes: vec![],
    }
}

fn anu_card(stored: Option<&str>) -> CardData {
    CardData {
        values: vec![],
        secrets: vec![key_slot(stored)],
    }
}

/// The hub with anu missing its key (the fixture has it connected).
fn anu_needs_setup() -> HubUi {
    let mut ui = hub();
    let r = ui.reports.iter_mut().find(|r| r.id == Id::Anu).unwrap();
    r.status = Status::NeedsSetup;
    r.problems = vec![Problem::new(
        "Identity me has no API key",
        Fix::Connect(Id::Anu),
    )];
    ui
}

/// The hub on the anu card (an API key and a required identity name), its data in.
fn on_anu(stored: Option<&str>) -> HubUi {
    let mut ui = hub();
    assert_eq!(ui.open_card(Id::Anu), [HubCmd::LoadCard(Id::Anu)]);
    reduce(&mut ui, HubEvent::Card(Id::Anu, anu_card(stored)));
    ui.card.as_mut().unwrap().focus = Some(Focus::Secret(0));
    ui
}

#[test]
fn list_is_worst_first_with_counts() {
    let ui = hub();
    let ranks: Vec<u8> = ui.reports.iter().map(|r| r.status.rank()).collect();
    assert!(ranks.windows(2).all(|w| w[0] <= w[1]), "{ranks:?}");
    assert_eq!(ui.reports[0].status, Status::Error);
    let v = list_view(&ui);
    assert_eq!(v.header, "3 need you · 7 connected · 2 off");
    assert_eq!(v.rows.len(), 12);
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
    assert_eq!(ui.cursor, 11);
    assert_eq!(key(&mut ui, "r"), [HubCmd::Reload]);
    assert!(ui.loading);
    // A second r while it runs does nothing; the answer keeps the highlight on its row.
    assert!(key(&mut ui, "r").is_empty());
    let id = ui.reports[11].id;
    let mut fresh = assess_all(&Facts::fixture_mixed());
    fresh.reverse();
    reduce(&mut ui, HubEvent::Reports(fresh));
    assert!(!ui.loading);
    assert_eq!(ui.reports[ui.cursor].id, id);
}

#[test]
fn enter_on_a_problem_row_focuses_the_first_missing_field() {
    let mut ui = anu_needs_setup();
    ui.cursor = ui.reports.iter().position(|r| r.id == Id::Anu).unwrap();
    assert_eq!(key(&mut ui, "enter"), [HubCmd::LoadCard(Id::Anu)]);
    assert_eq!(ui.screen, Screen::Card(Id::Anu));
    assert!(card_view(&ui).unwrap().loading);
    reduce(&mut ui, HubEvent::Card(Id::Anu, anu_card(None)));
    assert_eq!(ui.card.as_ref().unwrap().focus, Some(Focus::Secret(0)));
    // With the token stored, the first empty required field.
    let mut ui = anu_needs_setup();
    ui.open_card(Id::Anu);
    reduce(&mut ui, HubEvent::Card(Id::Anu, anu_card(Some("keychain"))));
    assert_eq!(
        ui.card.as_ref().unwrap().focus,
        Some(Focus::Field("identity"))
    );
    // A connected card opens without a focus.
    let mut ui = hub();
    ui.open_card(Id::Github);
    reduce(&mut ui, HubEvent::Card(Id::Github, CardData::default()));
    assert_eq!(ui.card.as_ref().unwrap().focus, None);
}

#[test]
fn typing_a_secret_is_masked_and_never_shown() {
    let mut ui = on_anu(None);
    typ(&mut ui, "anu_");
    let s = &card_view(&ui).unwrap().secrets[0];
    assert_eq!(s.problem, None);
    assert_eq!(s.masked, "••••");
    reduce(&mut ui, HubEvent::Backspace);
    reduce(&mut ui, HubEvent::Backspace);
    reduce(&mut ui, HubEvent::Backspace);
    reduce(&mut ui, HubEvent::Backspace);
    // Two words are refused while typing, with the reason, and never shown.
    typ(&mut ui, "two words secret1");
    let v = card_view(&ui).unwrap();
    let s = &v.secrets[0];
    assert!(s.problem.is_some() && !s.ok && s.typed == 17);
    assert!(!s.masked.contains('s'));
    assert!(!format!("{v:?}").contains("secret1"));
    assert!(!format!("{ui:?}").contains("secret1"));
    // Enter refuses it and keeps the focus there.
    assert!(key(&mut ui, "enter").is_empty());
    assert_eq!(ui.card.as_ref().unwrap().focus, Some(Focus::Secret(0)));
    // The steps (a command that prints the key).
    assert_eq!(s.steps.len(), 2);
}

#[test]
fn submit_stores_then_saves_then_tests_and_forgets_the_value() {
    let mut ui = on_anu(None);
    reduce(&mut ui, HubEvent::Paste(Masked::new(format!("{TOKEN}\n"))));
    assert!(card_view(&ui).unwrap().secrets[0].ok);
    key(&mut ui, "tab");
    assert_eq!(
        ui.card.as_ref().unwrap().focus,
        Some(Focus::Field("identity"))
    );
    typ(&mut ui, "me");
    assert_eq!(hints(&ui)[1].label, "save and test");
    let cmds = key(&mut ui, "enter");
    assert_eq!(
        cmds,
        [
            HubCmd::SetSecret {
                id: Id::Anu,
                name: "anu-me".into(),
                value: Masked::new(TOKEN),
            },
            HubCmd::Save {
                id: Id::Anu,
                sets: vec![("identity".into(), "me".into()),],
            },
            HubCmd::Test(Id::Anu),
        ]
    );
    // The state holds no trace of the value; `Debug` of a command does not print it either.
    let c = ui.card.as_ref().unwrap();
    assert!(c.typed[0].is_empty());
    assert!(!format!("{ui:?}").contains("anu_key_1234"));
    assert!(!format!("{cmds:?}").contains("anu_key_1234"));
    assert_eq!(c.busy.as_deref(), Some("Saving…"));
    assert!(ui.testing.contains(&Id::Anu));
    // Keys wait while it runs (Esc still leaves).
    assert!(key(&mut ui, "t").is_empty());
    reduce(
        &mut ui,
        HubEvent::SecretStored(Id::Anu, Ok("stored in keychain".into())),
    );
    reduce(&mut ui, HubEvent::Saved(Id::Anu, Ok("wrote".into())));
    let after = reduce(
        &mut ui,
        HubEvent::Tested(
            Id::Anu,
            TestOutcome::ok(vec!["connected as you".into()]).with_ms(340),
        ),
    );
    assert_eq!(after, [HubCmd::Reload, HubCmd::LoadCard(Id::Anu)]);
    let v = card_view(&ui).unwrap();
    assert_eq!(v.busy, None);
    let t = v.test.unwrap();
    assert_eq!((t.ok, t.ms), (Some(true), 340));
    assert_eq!(t.lines, ["connected as you"]);
}

#[test]
fn a_refused_secret_stops_the_chain() {
    let mut ui = on_anu(None);
    typ(&mut ui, TOKEN);
    let cmds = key(&mut ui, "enter");
    // Only the secret was typed: no save.
    assert!(matches!(
        cmds.as_slice(),
        [HubCmd::SetSecret { .. }, HubCmd::Test(Id::Anu)]
    ));
    let out = reduce(
        &mut ui,
        HubEvent::SecretStored(Id::Anu, Err("this build has no keychain".into())),
    );
    assert!(out.is_empty());
    assert!(!ui.testing.contains(&Id::Anu));
    let v = card_view(&ui).unwrap();
    assert_eq!(v.busy, None);
    assert_eq!(v.note.unwrap().0, "this build has no keychain");
}

#[test]
fn required_fields_are_checked_before_saving() {
    let mut ui = on_anu(Some("keychain"));
    key(&mut ui, "m");
    ui.card.as_mut().unwrap().focus = Some(Focus::Field("handle"));
    typ(&mut ui, "@me");
    // The identity name is required and empty: nothing is saved, the focus goes there.
    assert!(key(&mut ui, "enter").is_empty());
    let c = ui.card.as_ref().unwrap();
    assert_eq!(c.focus, Some(Focus::Field("identity")));
    let v = card_view(&ui).unwrap();
    assert_eq!(
        v.required[0].problem.as_deref(),
        Some("Identity name is required")
    );
}

#[test]
fn number_fields_refuse_text() {
    // A number field refuses text while typing (Backups: copies kept, under "More").
    let mut ui = hub();
    ui.open_card(Id::Backup);
    reduce(&mut ui, HubEvent::Card(Id::Backup, CardData::default()));
    key(&mut ui, "m");
    ui.card.as_mut().unwrap().focus = Some(Focus::Field("keep"));
    typ(&mut ui, "soon");
    let v = card_view(&ui).unwrap();
    let f = v.optional.iter().find(|f| f.key == "keep").unwrap();
    assert_eq!(f.problem.as_deref(), Some("a whole number, e.g. 30"));
}

#[test]
fn more_folds_the_optional_fields() {
    let mut ui = on_anu(Some("keychain"));
    let v = card_view(&ui).unwrap();
    assert!(!v.more && v.optional.len() == 1 && v.required.len() == 1);
    let order = ui.card.as_ref().unwrap().focus_order();
    assert_eq!(order.len(), 2); // the key and the required identity
    assert!(key(&mut ui, "m").is_empty());
    assert!(card_view(&ui).unwrap().more);
    assert_eq!(ui.card.as_ref().unwrap().focus_order().len(), 3);
    // Tab walks them all and wraps; Shift+Tab goes back.
    for _ in 0..3 {
        key(&mut ui, "tab");
    }
    assert_eq!(ui.card.as_ref().unwrap().focus, Some(Focus::Secret(0)));
    key(&mut ui, "BackTab");
    assert_eq!(
        ui.card.as_ref().unwrap().focus,
        Some(Focus::Field("handle"))
    );
    // Folding while on an optional field drops the focus.
    ui.card.as_mut().unwrap().focus = Some(Focus::Field("handle"));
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
    // The web page is not in this build (fixture): d says so and writes nothing.
    let mut ui = hub();
    ui.open_card(Id::Web);
    assert!(
        matches!(key(&mut ui, "d").as_slice(), [HubCmd::Notice(m)] if m.contains("not available"))
    );
    // x forgets the secret stored in the keychain, and only that.
    let mut ui = hub();
    ui.open_card(Id::Anu);
    let mut slot = key_slot(Some("keychain"));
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
    let mut ui = on_anu(None);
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
    // The anu key is made by a command (y copies it), so o has no page to open.
    let mut an = on_anu(None);
    assert!(matches!(key(&mut an, "o").as_slice(), [HubCmd::Notice(_)]));
}

#[test]
fn esc_leaves_the_card_then_the_hub() {
    let mut ui = on_anu(None);
    typ(&mut ui, TOKEN);
    assert!(key(&mut ui, "esc").is_empty());
    assert_eq!(ui.screen, Screen::List);
    assert!(ui.card.is_none());
    assert!(!format!("{ui:?}").contains("anu_key_1234"));
    // The highlight is on the row the card was.
    assert_eq!(ui.reports[ui.cursor].id, Id::Anu);
    assert_eq!(key(&mut ui, "esc"), [HubCmd::Close]);
    assert_eq!(ui.screen, Screen::Closed);
    // A late result for a card no longer open changes nothing.
    assert!(reduce(&mut ui, HubEvent::Card(Id::Anu, anu_card(None))).is_empty());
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
            statuses: vec![(Id::Anu, Status::NeedsSetup)],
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
        Action::parse("open_integrations:anu"),
        Some(Action::OpenIntegrations(Some(Id::Anu)))
    );
    assert_eq!(Action::parse("open_integrations:nope"), None);
    let km = Keymap::defaults();
    // Ctrl+, is the Settings view now (plan 3 §3.1); the hub is reached from Settings →
    // Integrations, the palette, or a `[[bind]]`. It has no default key of its own.
    assert_eq!(km.key_for(&Action::OpenIntegrations(None)), None);
    let c = KeyChord {
        ctrl: true,
        ..KeyChord::plain(",")
    };
    // Shift+C is free again (it was the hub's first key).
    let old = KeyChord {
        shift: true,
        ..KeyChord::plain("c")
    };
    assert_eq!(km.resolve(&old, &neil_ui::Mode::Normal), None);
    assert_eq!(
        km.resolve(&c, &neil_ui::Mode::Normal),
        Some(Action::GoView(neil_ui::registry::ViewId::Settings))
    );
    let bound = Keymap::defaults()
        .with_config(
            &[neil_core::config::Bind {
                key: "ctrl+shift+i".into(),
                action: "open_integrations".into(),
                view: None,
            }],
            &[],
        )
        .unwrap();
    assert_eq!(
        bound.key_for(&Action::OpenIntegrations(None)).as_deref(),
        Some("Ctrl+Shift+I")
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
    // In the help overlay, Ctrl+, is the way to Settings.
    let help = neil_ui::help::sections(&km, &cfg());
    assert!(
        help.iter()
            .flat_map(|s| &s.hints)
            .any(|h| h.keys == "Ctrl+," && h.label.contains("Settings"))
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
    assert_eq!(hub.keys, None);
    assert_eq!(hub.detail, "connect · 2 need you");
    let connect: Vec<&palette::PaletteItem> = all
        .iter()
        .filter(|p| p.label.starts_with("Connect: "))
        .collect();
    assert_eq!(connect.len(), Id::ALL.len());
    let slack = connect
        .iter()
        .find(|p| p.label == "Connect: anu.network")
        .unwrap();
    assert_eq!(slack.detail, "connect · needs setup");
    // Running one opens that card.
    let cmds = neil_ui::reduce(&mut st, slack.action.clone(), &ctx(&c));
    assert!(matches!(
        cmds.as_slice(),
        [Cmd::OpenIntegrations(Some(Id::Anu))]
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
    let cmds = neil_ui::reduce(&mut plain, Action::OpenSetup(Some(Step::Repos)), &ctx(&c));
    assert!(matches!(
        cmds.as_slice(),
        [Cmd::OpenSetup(Some(Step::Repos))]
    ));
}

#[test]
fn top_bar_pill_only_when_something_needs_you() {
    // The pill became the Settings tab's `!` badge (plan 3 §3.1).
    let badge = |st: &UiState| {
        view::top_bar_for(st)
            .tabs
            .into_iter()
            .find(|t| t.view == neil_ui::registry::ViewId::Settings)
            .and_then(|t| t.badge)
    };
    assert!(
        view::top_bar_for(&with_hub(3, false))
            .filters
            .iter()
            .all(|p| !p.label.starts_with("Integrations"))
    );
    assert_eq!(badge(&with_hub(3, false)).as_deref(), Some("!"));
    assert!(badge(&with_hub(0, false)).is_none());
    assert!(badge(&with_hub(3, true)).is_none());
    assert!(badge(&UiState::default()).is_none());
    // Counts come from the reports.
    let info = HubInfo::from_reports(&assess_all(&Facts::fixture_mixed()), false);
    assert_eq!(info.need_you, 3);
    assert_eq!(info.status(Id::Narro), Some(Status::Error));
}

// ----- Add a tool (the steps of `neil tools add`) ---------------------------------------

fn fill(ui: &mut HubUi, key_: &'static str, text: &str) {
    ui.card.as_mut().unwrap().focus = Some(Focus::Field(key_));
    typ(ui, text);
}

#[test]
fn add_tool_form_registers_with_the_cli_steps() {
    let mut ui = hub();
    // `a` on the CLI tools row opens the form; on other rows it does nothing.
    assert!(key(&mut ui, "a").is_empty());
    assert_eq!(ui.screen, Screen::List);
    ui.cursor = ui.reports.iter().position(|r| r.id == Id::Tools).unwrap();
    assert!(key(&mut ui, "a").is_empty());
    assert_eq!(ui.screen, Screen::Card(Id::Tools));
    let v = card_view(&ui).unwrap();
    assert_eq!(v.name, "Add a tool");
    assert!(!v.loading && v.problems.is_empty());
    let req: Vec<&str> = v.required.iter().map(|f| f.key.as_str()).collect();
    assert_eq!(req, ["name", "bin", "purpose"]);
    let opt: Vec<&str> = v.optional.iter().map(|f| f.key.as_str()).collect();
    assert_eq!(opt[..3], ["allow", "deny", "env"]);
    assert_eq!(
        v.hints.iter().map(|h| h.keys.as_str()).collect::<Vec<_>>(),
        ["Tab", "Enter", "Esc"]
    );
    // Card letters do not act while the form is open; nothing is saved without the required.
    assert!(key(&mut ui, "t").is_empty() && key(&mut ui, "d").is_empty());
    assert!(ui.testing.is_empty());
    fill(&mut ui, "name", "kctl");
    assert!(key(&mut ui, "enter").is_empty());
    let v = card_view(&ui).unwrap();
    assert_eq!(
        v.required[1].problem.as_deref(),
        Some("Program is required")
    );
    assert_eq!(ui.card.as_ref().unwrap().focus, Some(Focus::Field("bin")));
    fill(&mut ui, "bin", "kubectl");
    fill(&mut ui, "purpose", "Inspect the staging cluster");
    fill(&mut ui, "allow", "get **, describe **");
    fill(&mut ui, "env", "KUBE_TOKEN=keychain:kube");
    let cmds = key(&mut ui, "enter");
    assert_eq!(
        cmds,
        [HubCmd::Save {
            id: Id::Tools,
            sets: vec![
                ("name".into(), "kctl".into()),
                ("bin".into(), "kubectl".into()),
                ("purpose".into(), "Inspect the staging cluster".into()),
                ("allow".into(), "get **, describe **".into()),
                ("env".into(), "KUBE_TOKEN=keychain:kube".into()),
            ]
        }]
    );
    assert_eq!(
        ui.card.as_ref().unwrap().busy.as_deref(),
        Some("Registering…")
    );
    // Registered: the CLI tools card opens (it shows any secret the tool still needs).
    let after = reduce(
        &mut ui,
        HubEvent::Saved(Id::Tools, Ok("registered kctl".into())),
    );
    assert_eq!(after, [HubCmd::LoadCard(Id::Tools), HubCmd::Reload]);
    let c = ui.card.as_ref().unwrap();
    assert!(!c.adding);
    assert_eq!(c.note.as_ref().unwrap().0, "registered kctl");
}

#[test]
fn add_tool_refusal_keeps_the_form() {
    let mut ui = hub();
    ui.open_add_tool();
    fill(&mut ui, "name", "Bad Name");
    fill(&mut ui, "bin", "x");
    fill(&mut ui, "purpose", "p");
    assert!(matches!(
        key(&mut ui, "enter").as_slice(),
        [HubCmd::Save { .. }]
    ));
    let out = reduce(
        &mut ui,
        HubEvent::Saved(Id::Tools, Err("name: use a-z 0-9 - _".into())),
    );
    assert!(out.is_empty());
    let c = ui.card.as_ref().unwrap();
    assert!(c.adding && c.busy.is_none());
    assert_eq!(c.note.as_ref().unwrap().0, "name: use a-z 0-9 - _");
    // Esc leaves without registering anything.
    assert!(key(&mut ui, "esc").is_empty());
    assert_eq!(ui.screen, Screen::List);
}

#[test]
fn add_tool_has_a_palette_entry_and_an_action() {
    assert_eq!(Action::parse("add_tool"), Some(Action::AddTool));
    let c = cfg();
    let km = Keymap::defaults();
    let mut st = with_hub(0, false);
    let all = palette::snapshot(&st, &c, None, Some(&km), 0);
    let e = all.iter().find(|p| p.label == "Tools: add a tool").unwrap();
    let cmds = neil_ui::reduce(&mut st, e.action.clone(), &ctx(&c));
    assert!(matches!(cmds.as_slice(), [Cmd::OpenAddTool]));
    // Without a hub (kiosk, tests) it says so instead of doing nothing.
    let mut plain = UiState::default();
    let cmds = neil_ui::reduce(&mut plain, Action::AddTool, &ctx(&c));
    assert!(cmds.is_empty() && plain.toast.is_some());
}
