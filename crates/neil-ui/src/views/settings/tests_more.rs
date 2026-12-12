//! Acceptance tests of the Settings sections after the split point (plan 3 §7.2 S5):
//! Notifications, Ledger, Web / Backup / Updates, Advanced, Subscriptions, Keys, Workflows.
use super::*;
use crate::actions::{ReduceCtx, reduce as run_reduce};
use neil_core::config::{GuardCeiling, Layer, ValidateCtx, validate};
use std::sync::Arc;

const CEILING: GuardCeiling = GuardCeiling {
    verbs: &[],
    shapes: &[],
    fields: &[],
    overlay: &["pin", "mute", "note", "snooze"],
};

fn ui(text: Option<&str>) -> UiState {
    let mut u = UiState {
        view: ViewId::Settings,
        ..Default::default()
    };
    u.hub.data.settings = Data {
        loaded: true,
        path: Some("/home/x/.config/neil/neil.toml".into()),
        text: text.map(String::from),
        hash: write::content_hash(text.map(str::as_bytes)),
        validator: Validator(Arc::new(|c| {
            validate(
                c,
                &ValidateCtx {
                    ceiling: &CEILING,
                    compile_expr: &neil_rules::compile_check,
                },
            )
        })),
        ..Data::default()
    };
    u
}

fn run(u: &mut UiState, a: Action) -> Vec<Cmd> {
    let c = Config::default();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    run_reduce(u, a, &ctx)
}

fn s(a: Act) -> Action {
    Action::Settings(a)
}

fn type_enter(u: &mut UiState, text: &str) -> bool {
    let e = u.hub.settings.editor.as_mut().expect("an editor is open");
    e.line = LineEdit::with_text(text, false);
    let done = super::edit_key(u, &KeyChord::plain("enter"), None);
    if done {
        u.mode = Mode::Normal;
    }
    done
}

fn cfg(u: &UiState) -> Config {
    rendered(u).expect("draft renders").cfg
}

/// Select the entry `id` of the open section and the field `name` of it.
fn at(u: &mut UiState, sec: Sec, id: &str, name: &str) {
    let es = entries(u, sec);
    u.hub.settings.entry = es
        .iter()
        .position(|e| e.id == id)
        .unwrap_or_else(|| panic!("no entry {id}: {es:?}"));
    u.hub.settings.focus = Focus::Fields;
    let fs = entry_fields(u, sec, id);
    u.hub.settings.field = fs
        .iter()
        .position(|f| f.name == name)
        .unwrap_or_else(|| panic!("no field {name} in {id}"));
}

#[test]
fn every_section_is_listed_in_the_order_of_the_mockup() {
    let u = ui(None);
    let keys: Vec<String> = rows(&u).into_iter().map(|r| r.key).collect();
    assert_eq!(
        keys,
        [
            "setup",
            "profiles",
            "environments",
            "repos",
            "subscriptions",
            "workflows",
            "notifications",
            "integrations",
            "plugins",
            "keys",
            "ledger",
            "web",
            "backup",
            "updates",
            "advanced",
            "config"
        ]
    );
}

#[test]
fn notifications_toggle_reset_and_apply_now() {
    let mut u = ui(None);
    run(&mut u, s(Act::Go(Sec::Notifications)));
    assert_eq!(u.hub.settings.focus, Focus::Entries);
    assert_eq!(entries(&u, Sec::Notifications)[0].id, "general");
    at(&mut u, Sec::Notifications, "general", "sound");
    run(&mut u, Action::AnswerEnter);
    assert!(!cfg(&u).notify.sound);
    assert_eq!(changes(&u), 1);
    assert!(
        rendered(&u).unwrap().text.contains("sound = false"),
        "{}",
        rendered(&u).unwrap().text
    );
    let ins = inspector(&u);
    assert!(
        ins.iter().any(|(k, v)| k == "applies" && v == "now"),
        "{ins:?}"
    );
    run(&mut u, s(Act::Reset));
    assert_eq!(changes(&u), 0);
    assert!(cfg(&u).notify.sound);
}

#[test]
fn a_notification_kind_takes_its_urgency_from_a_picker() {
    let mut u = ui(None);
    run(&mut u, s(Act::Go(Sec::Notifications)));
    at(&mut u, Sec::Notifications, "kind: ci_failed", "urgency");
    run(&mut u, Action::AnswerEnter);
    let p = u.hub.settings.picker.clone().expect("a picker");
    let i = p.options.iter().position(|o| o == "critical").unwrap();
    u.hub.settings.picker.as_mut().unwrap().sel = i;
    run(&mut u, Action::AnswerEnter);
    let c = cfg(&u);
    assert_eq!(
        c.notify.kinds["ci_failed"].urgency.as_deref(),
        Some("critical")
    );
    assert!(problems(&u).is_empty(), "{:?}", problems(&u));
}

#[test]
fn quiet_hours_take_a_time_of_day_only() {
    let mut u = ui(None);
    run(&mut u, s(Act::Go(Sec::Notifications)));
    at(&mut u, Sec::Notifications, "general", "quiet.start");
    run(&mut u, Action::AnswerEnter);
    assert!(!type_enter(&mut u, "25:00"));
    assert!(u.hub.settings.editor.as_ref().unwrap().error.is_some());
    assert!(type_enter(&mut u, "22:00"));
    assert_eq!(cfg(&u).notify.quiet.start, "22:00");
}

#[test]
fn t_sends_the_test_notification_through_the_app() {
    let mut u = ui(None);
    run(&mut u, s(Act::Go(Sec::Notifications)));
    let c = run(&mut u, s(Act::Test));
    assert_eq!(
        format!("{c:?}"),
        format!("{:?}", vec![Cmd::ReloadView(VIEW)])
    );
    let seq = u.hub.settings.pending.expect("pending");
    assert_eq!(io::take_seq(seq), Some(io::Request::TestNotify { seq }));
    u.hub.data.settings.done = Some(Box::new(io::Done {
        seq,
        outcome: io::Outcome::Notified(Err("not shown: quiet".into())),
    }));
    run(&mut u, Action::SelectDown);
    assert!(error(&u).unwrap().contains("not shown: quiet"));
    // Elsewhere t does nothing.
    run(&mut u, s(Act::Go(Sec::Environments)));
    assert!(run(&mut u, s(Act::Test)).is_empty());
}

#[test]
fn ledger_price_overrides_are_added_edited_and_deleted() {
    let mut u = ui(None);
    run(&mut u, s(Act::Go(Sec::Ledger)));
    run(&mut u, s(Act::Add));
    assert!(type_enter(&mut u, "my-model"));
    assert!(cfg(&u).ledger.prices.contains_key("my-model"));
    at(&mut u, Sec::Ledger, "price: my-model", "input");
    run(&mut u, Action::AnswerEnter);
    assert!(type_enter(&mut u, "15"), "{:?}", u.hub.settings.editor);
    assert_eq!(cfg(&u).ledger.prices["my-model"].input, 15.0);
    at(&mut u, Sec::Ledger, "general", "daily_warn_usd");
    run(&mut u, Action::AnswerEnter);
    assert!(type_enter(&mut u, "20"));
    assert_eq!(cfg(&u).ledger.daily_warn_usd, Some(20.0));
    // Delete the override (asks once).
    let es = entries(&u, Sec::Ledger);
    u.hub.settings.entry = es.iter().position(|e| e.id == "price: my-model").unwrap();
    u.hub.settings.focus = Focus::Entries;
    run(&mut u, s(Act::Delete));
    assert!(cfg(&u).ledger.prices.contains_key("my-model"));
    run(&mut u, s(Act::Delete));
    assert!(!cfg(&u).ledger.prices.contains_key("my-model"));
    // The general group cannot be deleted.
    u.hub.settings.entry = 0;
    run(&mut u, s(Act::Delete));
    assert!(u.hub.settings.prompt.is_none());
}

#[test]
fn web_changes_say_restart() {
    let mut u = ui(None);
    run(&mut u, s(Act::Go(Sec::Web)));
    at(&mut u, Sec::Web, "web page", "enabled");
    run(&mut u, Action::AnswerEnter);
    assert!(cfg(&u).surface.web.enabled);
    let ins = inspector(&u);
    assert!(
        ins.iter()
            .any(|(k, v)| k == "applies" && v.starts_with("on restart")),
        "{ins:?}"
    );
}

#[test]
fn backup_and_updates_are_generic_forms() {
    let mut u = ui(None);
    run(&mut u, s(Act::Go(Sec::Backup)));
    at(&mut u, Sec::Backup, "backup", "keep");
    run(&mut u, Action::AnswerEnter);
    assert!(type_enter(&mut u, "3"));
    assert_eq!(cfg(&u).backup.unwrap().keep, 3);
    run(&mut u, s(Act::Go(Sec::Updates)));
    at(&mut u, Sec::Updates, "updates", "auto");
    run(&mut u, Action::AnswerEnter);
    assert!(!cfg(&u).update.auto);
}

#[test]
fn a_flat_field_set_by_a_stronger_layer_is_read_only() {
    let mut u = ui(None);
    let t: toml::Table = toml::from_str("[notify]\nsound = false\n").unwrap();
    u.hub
        .data
        .settings
        .origins
        .push(Layer::Env, std::path::PathBuf::from("/etc/ci/neil.toml"), t);
    run(&mut u, s(Act::Go(Sec::Notifications)));
    at(&mut u, Sec::Notifications, "general", "sound");
    run(&mut u, Action::AnswerEnter);
    assert_eq!(changes(&u), 0);
    assert!(error(&u).unwrap().contains("Set in env"), "{:?}", error(&u));
    run(&mut u, s(Act::Reset));
    assert_eq!(changes(&u), 0);
}

#[test]
fn advanced_edits_global_and_shows_rule_tables_read_only() {
    let text = "[[state]]\nname = \"busy\"\nlight = \"green\"\nenter = \"true\"\n";
    let mut u = ui(Some(text));
    run(&mut u, s(Act::Go(Sec::Advanced)));
    at(&mut u, Sec::Advanced, "global", "max_concurrent_sessions");
    run(&mut u, Action::AnswerEnter);
    assert!(type_enter(&mut u, "2"));
    assert_eq!(cfg(&u).global.max_concurrent_sessions, 2);
    let es = entries(&u, Sec::Advanced);
    let i = es.iter().position(|e| e.id == "state").expect("state");
    u.hub.settings.entry = i;
    u.hub.settings.focus = Focus::Entries;
    let d = detail(&u).join("\n");
    assert!(d.contains("busy"), "{d}");
    run(&mut u, Action::AnswerEnter);
    assert_eq!(u.hub.settings.focus, Focus::Entries);
    assert!(error(&u).unwrap().contains("ctrl+e"), "{:?}", error(&u));
}

#[test]
fn ignored_project_keys_are_listed_in_advanced() {
    let mut u = ui(None);
    u.hub.data.settings.ignored = vec!["global.claude_bin".into()];
    run(&mut u, s(Act::Go(Sec::Advanced)));
    assert!(detail(&u).join("\n").contains("global.claude_bin"));
}

#[test]
fn subscriptions_add_by_kind_and_show_that_kinds_fields() {
    let mut u = ui(None);
    run(&mut u, s(Act::Go(Sec::Subscriptions)));
    run(&mut u, s(Act::Add));
    assert!(type_enter(&mut u, "gh"));
    let c = cfg(&u);
    assert_eq!(c.subscription[0].kind, "github");
    let names: Vec<&str> = entry_fields(&u, Sec::Subscriptions, "gh")
        .iter()
        .map(|f| f.name)
        .collect();
    assert!(names.contains(&"repos") && !names.contains(&"connector"));
    at(&mut u, Sec::Subscriptions, "gh", "repos");
    run(&mut u, Action::AnswerEnter);
    assert!(type_enter(&mut u, "acme/api, acme/web"));
    assert_eq!(cfg(&u).subscription[0].repos, ["acme/api", "acme/web"]);
    assert!(problems(&u).is_empty(), "{:?}", problems(&u));
    at(&mut u, Sec::Subscriptions, "gh", "kind");
    run(&mut u, Action::AnswerEnter);
    let p = u.hub.settings.picker.clone().expect("kind is a choice");
    u.hub.settings.picker.as_mut().unwrap().sel =
        p.options.iter().position(|o| o == "claude").unwrap();
    run(&mut u, Action::AnswerEnter);
    let names: Vec<&str> = entry_fields(&u, Sec::Subscriptions, "gh")
        .iter()
        .map(|f| f.name)
        .collect();
    assert!(names.contains(&"connector") && !names.contains(&"repos"));
    // A restart-only section.
    let ins = inspector(&u);
    assert!(
        ins.iter()
            .any(|(k, v)| k == "applies" && v.contains("subscription")),
        "{ins:?}"
    );
}

#[test]
fn m_pauses_and_resumes_a_subscription_and_shows_its_state() {
    let text = "[[subscription]]\nid = \"gh\"\nkind = \"github\"\nrepos = [\"acme/api\"]\n";
    let mut u = ui(Some(text));
    u.subs = vec![crate::model::SubLine {
        id: "gh".into(),
        paused: false,
        detail: "github · acme/api".into(),
    }];
    run(&mut u, s(Act::Go(Sec::Subscriptions)));
    assert!(detail(&u).join("\n").contains("running"));
    let c = run(&mut u, s(Act::Pause));
    assert_eq!(
        format!("{c:?}"),
        format!("{:?}", vec![Cmd::SubPause("gh".into(), true)])
    );
    u.subs[0].paused = true;
    assert!(detail(&u).join("\n").contains("paused"));
    let c = run(&mut u, s(Act::Pause));
    assert_eq!(
        format!("{c:?}"),
        format!("{:?}", vec![Cmd::SubPause("gh".into(), false)])
    );
}

#[test]
fn keys_is_a_read_only_table_of_the_registry_with_a_filter() {
    let mut u = ui(None);
    run(&mut u, s(Act::Go(Sec::Keys)));
    let d = detail(&u).join("\n");
    assert!(d.contains("settings.save") && d.contains("ctrl+s"), "{d}");
    run(&mut u, Action::Filter);
    assert!(matches!(u.mode, Mode::ViewEdit));
    assert!(type_enter(&mut u, "settings.sav"));
    let es = entries(&u, Sec::Keys);
    assert!(!es.is_empty());
    assert!(es.iter().all(|e| e.id.contains("settings.sav")), "{es:?}");
    run(&mut u, Action::AnswerEnter);
    assert_eq!(u.hub.settings.focus, Focus::Entries, "no form");
    assert_eq!(changes(&u), 0);
}

#[test]
fn keys_show_your_own_binds() {
    let mut u = ui(Some(
        "[[bind]]\nkey = \"ctrl+w\"\naction = \"settings.save\"\n",
    ));
    run(&mut u, s(Act::Go(Sec::Keys)));
    let d = detail(&u).join("\n");
    assert!(
        d.lines()
            .any(|l| l.contains("settings.save") && l.contains("ctrl+w")),
        "{d}"
    );
}

#[test]
fn workflows_list_their_files_and_open_the_log_or_the_file() {
    let mut u = ui(None);
    u.hub.data.settings.workflows = vec![WorkflowRow {
        name: "nightly".into(),
        path: "/home/x/.config/neil/workflows/nightly.toml".into(),
        schedule: "cron 0 3 * * * UTC".into(),
        last_run: "done 2026-12-02 03:00".into(),
        trust: "user".into(),
        errors: vec![],
    }];
    run(&mut u, s(Act::Go(Sec::Workflows)));
    let d = detail(&u).join("\n");
    assert!(d.contains("nightly") && d.contains("cron 0 3"), "{d}");
    run(&mut u, Action::AnswerEnter);
    assert!(u.wf_log_open);
    let c = run(&mut u, s(Act::OpenFile));
    assert_eq!(
        format!("{c:?}"),
        format!("{:?}", vec![Cmd::ReloadView(VIEW)])
    );
    let seq = u.hub.settings.pending.unwrap();
    assert_eq!(
        io::take_seq(seq),
        Some(io::Request::OpenFile {
            seq,
            path: "/home/x/.config/neil/workflows/nightly.toml".into()
        })
    );
    assert_eq!(changes(&u), 0);
}

#[test]
fn plugins_list_installed_plugins_read_only() {
    let mut u = ui(None);
    run(&mut u, s(Act::Go(Sec::Plugins)));
    assert!(Sec::ALL.contains(&Sec::Plugins) && Sec::parse("plugins") == Some(Sec::Plugins));
    assert!(entries(&u, Sec::Plugins).is_empty());
    u.hub.data.settings.plugins = vec![PluginRow {
        name: "acme-feed".into(),
        version: "1.2.0".into(),
        description: "Acme widgets feed".into(),
        enabled: true,
        granted: "events".into(),
    }];
    let d = detail(&u).join("\n");
    assert!(d.contains("acme-feed") && d.contains("1.2.0"), "{d}");
    assert!(d.contains("granted") && d.contains("neil plugin"), "{d}");
    run(&mut u, Action::AnswerEnter);
    assert_eq!(changes(&u), 0);
}

#[test]
fn every_new_action_has_a_view_scoped_key() {
    for (a, k) in [(Act::Pause, "m"), (Act::Test, "t")] {
        let spec = crate::registry::spec_of(&Action::Settings(a)).expect("spec");
        assert_eq!(spec.default_chords, &[k]);
        assert_eq!(spec.scope, Scope::View(VIEW));
    }
}

#[test]
fn cloud_scope_takes_commas_or_spaces_and_checks_each_pattern() {
    let mut u = ui(Some("[profiles.work]\n"));
    run(&mut u, s(Act::Go(Sec::Profiles)));
    at(&mut u, Sec::Profiles, "work", "cloud_scope");
    run(&mut u, Action::AnswerEnter);
    assert!(type_enter(&mut u, "camunda/*, acme/api  octo/*"));
    assert_eq!(
        cfg(&u).profiles["work"].cloud_scope,
        Some(vec![
            "camunda/*".to_string(),
            "acme/api".to_string(),
            "octo/*".to_string()
        ])
    );
    // a bad pattern keeps the editor open and says what to type
    run(&mut u, Action::AnswerEnter);
    assert!(!type_enter(&mut u, "camunda"));
    let e = u
        .hub
        .settings
        .editor
        .as_ref()
        .unwrap()
        .error
        .clone()
        .expect("a reason");
    assert!(
        e.contains("use owner/*, owner/name, or ! before either"),
        "{e}"
    );
    assert!(!type_enter(&mut u, "acme/api, a/b/c"));
    assert_eq!(
        cfg(&u).profiles["work"].cloud_scope.as_ref().unwrap().len(),
        3
    );
    // empty removes the key (of a saved file: clearing a key set in this very draft is a
    // separate, older quirk of the writer)
    let mut u = ui(Some("[profiles.work]\ncloud_scope = [\"acme/*\"]\n"));
    run(&mut u, s(Act::Go(Sec::Profiles)));
    at(&mut u, Sec::Profiles, "work", "cloud_scope");
    run(&mut u, Action::AnswerEnter);
    assert!(type_enter(&mut u, "  "), "{:?}", u.hub.settings.editor);
    assert_eq!(cfg(&u).profiles["work"].cloud_scope, None);
    assert!(!rendered(&u).unwrap().text.contains("cloud_scope"));
    // the form shows the help line
    let f = form::fields(Sec::Profiles)
        .into_iter()
        .find(|f| f.name == "cloud_scope")
        .unwrap();
    assert!(f.doc.summary.contains("whose cloud sessions it shows"));
    // the selected row says it in full
    at(&mut u, Sec::Profiles, "work", "cloud_scope");
    assert!(detail(&u).iter().any(|l| l.contains(
        "Organizations / repositories whose cloud sessions this profile shows. Empty: every repository. ! before one excludes it (an exclude wins)."
    )));
}

#[test]
fn t_checks_cloud_sync_through_the_app_and_shows_the_lines() {
    let mut u = ui(Some("[profiles.work]\n"));
    run(&mut u, s(Act::Go(Sec::Profiles)));
    let c = run(&mut u, s(Act::Test));
    assert_eq!(
        format!("{c:?}"),
        format!("{:?}", vec![Cmd::ReloadView(VIEW)])
    );
    let seq = u.hub.settings.pending.expect("pending");
    assert_eq!(io::take_seq(seq), Some(io::Request::CloudDoctor { seq }));
    assert!(detail(&u).iter().any(|l| l.contains("checking…")));
    // a second press while it runs does nothing
    assert!(run(&mut u, s(Act::Test)).is_empty());
    let line = |level, id: &str, detail: &str, fix: Option<&str>| io::CheckLine {
        level,
        id: id.into(),
        detail: detail.into(),
        fix: fix.map(String::from),
    };
    u.hub.data.settings.done = Some(Box::new(io::Done {
        seq,
        outcome: io::Outcome::CloudChecked(vec![
            line(io::Level::Ok, "cloud.gh", "signed in as octo", None),
            line(
                io::Level::Fail,
                "cloud.sso",
                "acme: HTTP 403\nsecond line",
                Some("authorize the token for acme"),
            ),
        ]),
    }));
    run(&mut u, Action::SelectDown);
    assert_eq!(u.hub.settings.pending, None);
    let d = detail(&u);
    let at = d
        .iter()
        .position(|l| l.contains("Cloud sync check"))
        .expect("heading");
    assert!(d[at + 1].starts_with("  ok   cloud.gh"), "{d:?}");
    assert!(d[at + 1].ends_with("signed in as octo"));
    assert!(d[at + 2].starts_with("  fail cloud.sso"), "{d:?}");
    assert!(d[at + 3].trim() == "second line");
    assert!(d[at + 4].trim() == "fix: authorize the token for acme");
    assert!(
        u.hub
            .settings
            .msg
            .as_deref()
            .is_some_and(|m| m.contains("1 ok, 0 warn, 1 fail"))
    );
}
