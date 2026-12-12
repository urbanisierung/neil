//! Plan 4.5: the Settings lens on demo data, through a fake hub loader that carries out the
//! save and undo requests in memory (no file). Snapshots: `tests/snapshots/settings/`.

use neil_core::ConfigError;
use neil_core::config::docs::{FIELDS, OPAQUE};
use neil_core::config::{Config, Layer, Origins, load_str};
use neil_core::onboard::write::content_hash;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::input::Proto;
use neil_tui::rt::test::TestLoop;
use neil_tui::ui::form::Control;
use neil_tui::views::lens::settings::{self, DEFS, def_of};
use neil_ui::views::settings::draft::{self, Validator};
use neil_ui::views::settings::{Data, io};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

const DEMO: &str = r#"[global]
max_concurrent_sessions = 4

[notify]
sound = true

[profiles.work]
label = "Work (demo)"
work_dirs = ["~/src/demo"]

[[environments]]
id = "default"
cloud_env_id = "env_demo"

[[repos]]
slug = "acme/demo"
"#;

fn validator() -> Validator {
    Validator(Arc::new(|c: &Config| {
        if c.global.max_concurrent_sessions > 64 {
            Err(vec![ConfigError::invalid(
                "global.max_concurrent_sessions",
                "more than this demo allows (64)",
            )])
        } else {
            Ok(())
        }
    }))
}

#[derive(Default)]
struct Disk {
    text: String,
    undo: Vec<String>,
    saves: usize,
}

/// A hub loader over an in-memory user file; `env` adds a stronger layer.
fn loader(disk: Arc<Mutex<Disk>>, env: Option<&str>) -> Rc<settings::LoadFn> {
    let env: Option<toml::Table> = env.map(|t| t.parse().unwrap());
    Rc::new(move |seq| {
        let mut d = disk.lock().unwrap();
        let done = seq.and_then(io::take_seq).map(|r| {
            let outcome = match r {
                io::Request::Save { edits, repair, .. } => {
                    match draft::save_text(Some(&d.text), &edits, &validator(), repair) {
                        Ok(t) => {
                            let old = std::mem::replace(&mut d.text, t);
                            d.undo.push(old);
                            d.saves += 1;
                            io::Outcome::Saved { restart: vec![] }
                        }
                        Err(m) => io::Outcome::Failed(m),
                    }
                }
                io::Request::Undo { .. } => match d.undo.pop() {
                    Some(t) => {
                        d.text = t;
                        io::Outcome::Undone
                    }
                    None => io::Outcome::Failed("nothing to undo".into()),
                },
                _ => io::Outcome::Opened,
            };
            Box::new(io::Done {
                seq: seq.unwrap(),
                outcome,
            })
        });
        let mut origins = Origins::default();
        let user: toml::Table = d.text.parse().unwrap();
        origins.push(Layer::User, PathBuf::from("/demo/neil.toml"), user);
        if let Some(e) = &env {
            origins.push(Layer::Env, PathBuf::from("/demo/env.toml"), e.clone());
        }
        Some(Data {
            loaded: true,
            path: Some("/demo/neil.toml".into()),
            text: Some(d.text.clone()),
            hash: content_hash(Some(d.text.as_bytes())),
            layered: load_str(&d.text).ok().map(Box::new),
            origins: Box::new(origins),
            validator: validator(),
            done,
            can_undo: !d.undo.is_empty(),
            ..Default::default()
        })
    })
}

fn open(cols: u16, rows: u16, env: Option<&str>) -> (TestLoop<App>, Arc<Mutex<Disk>>) {
    let disk = Arc::new(Mutex::new(Disk {
        text: DEMO.into(),
        ..Default::default()
    }));
    let mut app = App::with_fleet(Fleet::demo(5));
    app.settings.loader = Some(loader(disk.clone(), env));
    let mut t = TestLoop::new(app, cols, rows);
    t.proto = Proto::Legacy;
    t.press("ctrl+6");
    assert!(t.core.app.settings.open);
    (t, disk)
}

/// `/`, the query, `Enter`: the selection is on the first match.
fn find(t: &mut TestLoop<App>, q: &str) {
    t.press("/").type_text(q).press("enter");
}

fn text(d: &Arc<Mutex<Disk>>) -> String {
    d.lock().unwrap().text.clone()
}

#[test]
fn every_schema_key_has_a_control_or_an_opaque_view() {
    let m = settings::build(&Data::default(), None);
    let rows: Vec<_> = m.rows().collect();
    for f in FIELDS {
        assert!(def_of(f.path).is_some(), "{} has no section", f.path);
        let r = rows
            .iter()
            .find(|r| r.covers == f.path || f.path.starts_with(&format!("{}.", r.covers)))
            .unwrap_or_else(|| panic!("{} has no row", f.path));
        assert_eq!(
            r.ctl == Control::Toml,
            f.kind == neil_core::config::docs::FieldKind::Opaque || r.covers != f.path,
            "{}",
            f.path
        );
    }
    for (k, _) in OPAQUE {
        let r = rows
            .iter()
            .find(|r| r.covers == *k || k.starts_with(&format!("{}.", r.covers)))
            .unwrap_or_else(|| panic!("opaque {k} has no view"));
        assert_eq!(r.ctl, Control::Toml, "{k}");
    }
    // every section of the list is reachable and has rows
    assert_eq!(m.secs.len(), DEFS.len());
    assert!(m.secs.iter().all(|s| !s.items.is_empty()));
}

#[test]
fn a_bool_toggles_and_saves_and_undo_restores() {
    let (mut t, disk) = open(120, 40, None);
    find(&mut t, "notify.sound");
    t.press("space");
    assert!(text(&disk).contains("sound = false"), "{}", text(&disk));
    assert!(t.render().contains("Saved."));
    t.press("u");
    assert_eq!(text(&disk), DEMO);
    assert!(t.render().contains("Undone"));
    // ctrl+z works in a legacy terminal too
    t.press("space").press("ctrl+z");
    assert_eq!(text(&disk), DEMO);
}

#[test]
fn an_int_out_of_range_shows_inline_and_writes_nothing() {
    let (mut t, disk) = open(120, 40, None);
    find(&mut t, "max_concurrent");
    t.press("enter")
        .press("ctrl+u")
        .type_text("5000")
        .press("enter");
    let s = t.render();
    assert!(s.contains("between 1 and 1000"), "{s}");
    assert_eq!(disk.lock().unwrap().saves, 0);
    // the validator's problem: also inline, also nothing written
    t.press("ctrl+u").type_text("100").press("enter");
    assert!(t.render().contains("more than this demo allows"));
    assert_eq!(disk.lock().unwrap().saves, 0);
    t.snapshot("settings", "invalid_int_120x40");
    t.press("ctrl+u").type_text("8").press("enter");
    assert!(text(&disk).contains("max_concurrent_sessions = 8"));
    // + and - step within the range
    t.type_text("+");
    assert!(text(&disk).contains("max_concurrent_sessions = 9"));
}

#[test]
fn an_enum_cycles_and_picks() {
    let (mut t, disk) = open(120, 40, None);
    find(&mut t, "notify.urgency");
    t.press("space");
    assert!(
        text(&disk).contains("urgency = \"critical\""),
        "{}",
        text(&disk)
    );
    t.press("enter");
    assert!(t.render().contains("(default)"));
    t.press("g").press("j").press("enter");
    assert!(text(&disk).contains("urgency = \"low\""), "{}", text(&disk));
    // x resets to the default
    t.press("x");
    assert!(!text(&disk).contains("urgency"), "{}", text(&disk));
}

#[test]
fn a_list_is_edited_item_by_item() {
    let (mut t, disk) = open(120, 40, None);
    find(&mut t, "work_dirs");
    t.press("enter");
    assert!(t.render().contains("~/src/demo"));
    t.press("a").type_text("~/src/other").press("enter");
    t.snapshot("settings", "list_editor_120x40");
    t.press("enter");
    assert!(
        text(&disk).contains(r#"work_dirs = ["~/src/demo", "~/src/other"]"#),
        "{}",
        text(&disk)
    );
}

#[test]
fn search_narrows_across_sections() {
    let (mut t, _) = open(120, 40, None);
    let all = t.core.app.settings.model.rows().count();
    t.press("/").type_text("quiet");
    let hits = t.core.app.settings.search.as_ref().unwrap().hits.len();
    assert!(hits > 0 && hits < all, "{hits} of {all}");
    let s = t.render();
    assert!(s.contains("notify.quiet.start"), "{s}");
    assert!(!s.contains("max_concurrent"), "{s}");
    t.snapshot("settings", "search_120x40");
    t.press("esc");
    assert!(t.core.app.settings.search.is_none());
}

#[test]
fn a_key_set_by_a_stronger_layer_shows_who_and_stays() {
    let (mut t, disk) = open(120, 40, Some("[notify]\nsound = false\n"));
    find(&mut t, "notify.sound");
    let s = t.render();
    assert!(s.contains("locked: set by env (/demo/env.toml)"), "{s}");
    t.press("space");
    assert!(t.render().contains("Set by env"));
    assert_eq!(disk.lock().unwrap().saves, 0);
}

#[test]
fn entries_add_rename_and_delete() {
    let (mut t, disk) = open(120, 40, None);
    find(&mut t, "environments.cloud_env_id");
    t.press("a").type_text("staging").press("enter");
    assert!(text(&disk).contains("id = \"staging\""), "{}", text(&disk));
    t.press("shift+r")
        .press("ctrl+u")
        .type_text("stage")
        .press("enter");
    assert!(text(&disk).contains("id = \"stage\""), "{}", text(&disk));
    t.press("d").press("y");
    assert!(!text(&disk).contains("stage"), "{}", text(&disk));
}

#[test]
fn opaque_values_show_structured_and_edit_as_toml() {
    let (mut t, disk) = open(120, 40, None);
    find(&mut t, "local_env");
    t.press("e")
        .press("ctrl+u")
        .type_text(r#"["DEMO_VAR"]"#)
        .press("enter");
    assert!(text(&disk).contains("DEMO_VAR"), "{}", t.render());
    t.press("enter");
    assert!(
        t.render().contains("local_env = [\"DEMO_VAR\"]"),
        "{}",
        t.render()
    );
    t.press("esc");
    assert!(t.core.app.settings.pop.is_none());
}

#[test]
fn mouse_selects_and_toggles_and_esc_closes() {
    let (mut t, disk) = open(120, 40, None);
    // section rail: two columns, header row 0, border row 1; "Notifications" is the 7th
    // section: row 3, left cell
    t.click(3, 5);
    assert_eq!(t.core.app.settings.sec, 6);
    t.press("l");
    let i = t.core.app.settings.sel;
    assert_eq!(i, 0);
    // fields pane: first item at y=2; two rows per item; `sound` is the 6th field
    t.click(60, 2 + 5 * 2).click(60, 2 + 5 * 2);
    assert!(text(&disk).contains("sound = false"), "{}", text(&disk));
    t.press("esc").press("esc");
    assert!(!t.core.app.settings.open);
}

#[test]
fn snapshots_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let (mut t, _) = open(c, r, None);
        t.snapshot("settings", &format!("sections_{c}x{r}"));
        for _ in 0..6 {
            t.press("j");
        }
        t.press("l");
        t.snapshot("settings", &format!("notify_{c}x{r}"));
    }
}

fn send(t: &mut TestLoop<App>, m: settings::Msg) {
    t.msg(neil_tui::Msg::Lens(neil_tui::views::lens::Msg::Settings(m)));
}

#[test]
fn a_new_array_entry_is_a_form_of_its_required_fields() {
    let (mut t, disk) = open(120, 40, None);
    find(&mut t, "queue.filter");
    t.press("a");
    let s = t.render();
    assert!(
        s.contains("New Queues") && s.contains("name") && s.contains("filter"),
        "{s}"
    );
    assert!(!s.contains("order"), "only required fields: {s}");
    // a required field left empty: the form stays, the problem shows, nothing is written
    t.type_text("demo-q").press("enter");
    assert!(t.render().contains("filter is required"), "{}", t.render());
    assert!(t.core.app.settings.pop.is_some());
    assert_eq!(disk.lock().unwrap().saves, 0);
    t.press("down").paste(r#"session.light == "red""#);
    t.snapshot("settings", "new_entry_120x40");
    t.press("enter");
    let d = text(&disk);
    assert!(
        d.contains("[[queue]]\nname = \"demo-q\"\nfilter = 'session.light == \"red\"'")
            || d.contains(
                "[[queue]]\nname = \"demo-q\"\nfilter = \"session.light == \\\"red\\\"\""
            ),
        "{d}"
    );
    assert!(t.core.app.settings.pop.is_none());
    // the new entry renames and deletes through the writer
    t.press("d").press("y");
    assert!(!text(&disk).contains("queue"), "{}", text(&disk));
}

#[test]
fn new_entry_snapshots() {
    for (c, r) in [(80, 24), (200, 60)] {
        let (mut t, _) = open(c, r, None);
        find(&mut t, "web.view.title");
        t.press("a").type_text("demo-tab");
        t.snapshot("settings", &format!("new_entry_{c}x{r}"));
    }
}

#[test]
fn paste_goes_into_the_inline_editor() {
    let (mut t, disk) = open(120, 40, None);
    find(&mut t, "max_concurrent");
    t.press("enter")
        .press("ctrl+u")
        .paste("12\n")
        .press("enter");
    assert!(
        text(&disk).contains("max_concurrent_sessions = 12"),
        "{}",
        text(&disk)
    );
}

#[test]
fn shift_e_opens_the_file_in_the_editor_and_reloads() {
    let (mut t, disk) = open(120, 40, None);
    let seen = Rc::new(std::cell::RefCell::new(None));
    let (d2, s2) = (disk.clone(), seen.clone());
    t.core.app.settings.editor = neil_tui::views::dialogs::memory::Editor(Rc::new(move |p| {
        *s2.borrow_mut() = Some(p.to_path_buf());
        d2.lock().unwrap().text = DEMO.replace("sound = true", "sound = false");
        Ok(())
    }));
    t.press("shift+e");
    assert_eq!(*seen.borrow(), Some(PathBuf::from("/demo/neil.toml")));
    find(&mut t, "notify.sound");
    let r = t
        .core
        .app
        .settings
        .model
        .rows()
        .find(|r| r.covers == "notify.sound")
        .unwrap()
        .value
        .clone();
    assert_eq!(r, Some(toml::Value::Boolean(false)));
}

#[test]
fn a_change_on_disk_reloads_unless_an_edit_is_open() {
    let (mut t, disk) = open(120, 40, None);
    let sound = |t: &TestLoop<App>| {
        t.core
            .app
            .settings
            .model
            .rows()
            .find(|r| r.covers == "notify.sound")
            .unwrap()
            .value
            .clone()
    };
    // the same bytes: nothing to do
    send(
        &mut t,
        settings::Msg::Disk(Some(content_hash(Some(DEMO.as_bytes())))),
    );
    assert!(!t.render().contains("changed on disk"));
    disk.lock().unwrap().text = DEMO.replace("sound = true", "sound = false");
    let h = content_hash(Some(text(&disk).as_bytes()));
    send(&mut t, settings::Msg::Disk(Some(h.clone())));
    assert_eq!(sound(&t), Some(toml::Value::Boolean(false)));
    // an edit in progress is kept; a note says how to reload
    find(&mut t, "max_concurrent");
    t.press("enter").press("ctrl+u").type_text("7");
    disk.lock().unwrap().text = DEMO.to_string();
    send(
        &mut t,
        settings::Msg::Disk(Some(content_hash(Some(DEMO.as_bytes())))),
    );
    let s = t.render();
    assert!(s.contains("changed on disk: r to reload"), "{s}");
    assert_eq!(t.core.app.settings.edit.as_ref().unwrap().text, "7");
    assert_eq!(sound(&t), Some(toml::Value::Boolean(false)));
    // the hub says the settings changed: same rule
    t.press("esc");
    send(&mut t, settings::Msg::Disk(None));
    assert_eq!(sound(&t), Some(toml::Value::Boolean(true)));
}

/// A fake `stat`: the mtime is a counter the test bumps, the hash that of the in-memory file.
fn fake_stat(disk: &Arc<Mutex<Disk>>, tick: &Arc<Mutex<u64>>) -> settings::Stat {
    let (d, k) = (disk.clone(), tick.clone());
    settings::Stat(Arc::new(move |_, last| {
        let m = std::time::UNIX_EPOCH + std::time::Duration::from_secs(*k.lock().unwrap());
        let hash = (Some(m) != last).then(|| content_hash(Some(d.lock().unwrap().text.as_bytes())));
        (Some(m), hash)
    }))
}

/// What the 2 s poll does with the file, with no clock and no sleeping.
fn poll(t: &mut TestLoop<App>) {
    if let Some(m) = settings::check_disk(&t.core.app.settings) {
        t.msg(m);
    }
}

#[test]
fn the_disk_poll_reloads_when_idle_keeps_an_open_edit_and_ignores_the_same_bytes() {
    let (mut t, disk) = open(120, 40, None);
    let tick = Arc::new(Mutex::new(1));
    t.core.app.settings.stat = fake_stat(&disk, &tick);
    let sound = |t: &TestLoop<App>| {
        t.core
            .app
            .settings
            .model
            .rows()
            .find(|r| r.covers == "notify.sound")
            .unwrap()
            .value
            .clone()
    };
    poll(&mut t); // the first look: the same bytes as loaded
    assert!(!t.render().contains("changed on disk"));
    // the mtime moves but the bytes are the same: nothing happens
    *tick.lock().unwrap() += 1;
    poll(&mut t);
    assert!(!t.render().contains("changed on disk"));
    // idle: the file changes, the lens reloads
    disk.lock().unwrap().text = DEMO.replace("sound = true", "sound = false");
    *tick.lock().unwrap() += 1;
    poll(&mut t);
    assert_eq!(sound(&t), Some(toml::Value::Boolean(false)));
    assert!(t.render().contains("changed on disk: reloaded"));
    // an edit is open: kept, with a note
    find(&mut t, "max_concurrent");
    t.press("enter").press("ctrl+u").type_text("7");
    disk.lock().unwrap().text = DEMO.to_string();
    *tick.lock().unwrap() += 1;
    poll(&mut t);
    assert!(
        t.render()
            .contains("The file changed on disk: r to reload.")
    );
    assert_eq!(t.core.app.settings.edit.as_ref().unwrap().text, "7");
    assert_eq!(sound(&t), Some(toml::Value::Boolean(false)));
    // no change of the mtime: no message at all
    t.press("esc");
    poll(&mut t);
    assert_eq!(sound(&t), Some(toml::Value::Boolean(false)));
}

#[test]
fn the_hint_bar_names_shift_e() {
    let (mut t, _) = open(200, 60, None);
    find(&mut t, "notify.sound");
    assert!(t.render().contains("Shift+E edit file"), "{}", t.render());
}

/// E2: whatever the load does, the sections and rows are there; only the values wait.
fn bare(cols: u16, rows: u16, load: Option<Rc<settings::LoadFn>>) -> TestLoop<App> {
    let mut app = App::with_fleet(Fleet::demo(5));
    app.settings.loader = load;
    let mut t = TestLoop::new(app, cols, rows);
    t.proto = Proto::Legacy;
    t.press("ctrl+6");
    assert!(t.core.app.settings.open);
    t
}

fn assert_full(t: &TestLoop<App>) {
    let m = &t.core.app.settings.model;
    assert_eq!(m.secs.len(), DEFS.len(), "every section exists");
    assert!(m.secs.iter().all(|s| !s.items.is_empty()));
    let names: Vec<_> = m.secs.iter().map(|s| DEFS[s.def].label).collect();
    for want in ["General", "Bridges", "This device"] {
        assert!(names.contains(&want), "{want} missing");
    }
    assert!(DEFS.len() >= 37, "{} sections", DEFS.len());
}

#[test]
fn settings_without_a_loader_are_never_empty() {
    let t = bare(120, 40, None);
    assert_full(&t);
    let r = t.render();
    assert!(r.contains("General"), "{r}");
    assert!(r.contains("Could not read settings"), "{r}");
    assert!(r.contains("Press r"), "{r}");
    assert!(r.contains("…"), "values wait: {r}");
}

#[test]
fn settings_with_a_failing_loader_are_never_empty_and_r_retries() {
    let mut t = bare(120, 40, Some(Rc::new(|_| None)));
    assert_full(&t);
    assert!(t.render().contains("Could not read settings"));
    t.core.app.settings.loader = Some(loader(
        Arc::new(Mutex::new(Disk {
            text: DEMO.into(),
            ..Default::default()
        })),
        None,
    ));
    t.press("r");
    let r = t.render();
    assert!(!r.contains("Could not read settings"), "{r}");
    assert!(r.contains("saved on each edit"), "{r}");
    assert_full(&t);
}

#[test]
fn settings_while_reading_say_so_and_keep_the_sections() {
    let mut t = bare(120, 40, None);
    t.core.app.settings.fail = None;
    t.press("down");
    assert_full(&t);
    let r = t.render();
    assert!(r.contains("Reading settings…"), "{r}");
    assert!(r.contains("General"), "{r}");
}

/// Every top-level key and every key one level down of `docs/neil.schema.json` has a row
/// or is in this list, with the reason. A new config key fails here until it is placed.
const EXEMPT: &[(&str, &str)] = &[
    ("$schema", "not a setting"),
    ("version", "file format number, not a setting"),
];

#[test]
fn every_schema_key_has_a_settings_row_or_an_exempt_reason() {
    let v: serde_json::Value =
        serde_json::from_str(include_str!("../../../docs/neil.schema.json")).unwrap();
    let defs = &v["$defs"];
    let resolve = |n: &serde_json::Value| -> serde_json::Value {
        match n.get("$ref").and_then(|r| r.as_str()) {
            Some(r) => defs[r.trim_start_matches("#/$defs/")].clone(),
            None => n.clone(),
        }
    };
    let m = settings::build(&Data::default(), None);
    let rows: Vec<String> = m.rows().map(|r| r.covers.clone()).collect();
    let covered = |p: &str| {
        rows.iter()
            .any(|r| r == p || r.starts_with(&format!("{p}.")) || p.starts_with(&format!("{r}.")))
            || FIELDS.iter().any(|f| {
                f.path == p
                    || f.path.starts_with(&format!("{p}."))
                    || p.starts_with(&format!("{}.", f.path))
            })
    };
    let mut missing = vec![];
    for (k, n) in v["properties"].as_object().unwrap() {
        if EXEMPT.iter().any(|(e, _)| e == k) {
            continue;
        }
        if !covered(k) {
            missing.push(k.clone());
        }
        let node = resolve(n);
        for (k2, _) in node
            .get("properties")
            .and_then(|p| p.as_object())
            .into_iter()
            .flatten()
        {
            let p = format!("{k}.{k2}");
            if !covered(&p) {
                missing.push(p);
            }
        }
    }
    assert!(missing.is_empty(), "no Settings row for: {missing:?}");
}

#[test]
fn this_device_rows_show_the_prefs() {
    let (mut t, _d) = open(120, 40, None);
    t.press("/").type_text("device.theme").press("enter");
    let r = t.render();
    assert!(r.contains("device.theme"), "{r}");
    assert!(r.contains("dark"), "{r}");
    assert!(r.contains("Not synced"), "{r}");
}

/// The Plugins group lists each installed plugin with its enabled state; every row is
/// read-only (`neil plugin` manages them) and `docs` is the way to the guide.
#[test]
fn plugins_group_lists_installed_plugins_read_only() {
    use neil_ui::views::settings::PluginRow;
    let d = Data {
        plugins: vec![
            PluginRow {
                name: "acme-tracker".into(),
                version: "0.1.0".into(),
                description: "Tickets of the acme tracker (demo).".into(),
                enabled: true,
                granted: "poll, emit-events".into(),
            },
            PluginRow {
                name: "acme-notes".into(),
                version: "0.2.0".into(),
                ..PluginRow::default()
            },
        ],
        ..Data::default()
    };
    let m = settings::build(&d, None);
    let di = DEFS.iter().position(|x| x.key == "plugins").expect("def");
    let sec = m.secs.iter().find(|s| s.def == di).expect("section");
    let ids: Vec<&str> = sec.entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["acme-tracker", "acme-notes"]);
    assert!(sec.entries.iter().all(|e| e.lock.is_some()));
    let rows: Vec<_> = m
        .rows()
        .filter(|r| r.covers.starts_with("plugins."))
        .collect();
    let val = |entry: usize, name: &str| {
        rows.iter()
            .find(|r| r.entry == entry && r.name == name)
            .and_then(|r| r.value.clone())
    };
    assert_eq!(val(0, "enabled"), Some(toml::Value::Boolean(true)));
    assert_eq!(val(1, "enabled"), Some(toml::Value::Boolean(false)));
    assert_eq!(val(0, "granted"), Some("poll, emit-events".into()));
    assert!(val(0, "docs").is_some_and(|v| v.to_string().contains("PLUGINS.md")));
    // No plugin: one placeholder entry, nothing to change.
    let none = settings::build(&Data::default(), None);
    let sec = none.secs.iter().find(|s| s.def == di).expect("section");
    assert!(sec.entries[0].template);
}

#[test]
fn the_rail_shows_every_section_when_wide_and_cues_the_rest_when_small() {
    let (t, _) = open(120, 40, None);
    let wide = t.render();
    assert!(!wide.contains('↓'), "{wide}");
    assert!(wide.contains("Light") && wide.contains("Overlay"), "{wide}");
    let (t, _) = open(80, 24, None);
    let small = t.render();
    assert!(small.contains('↓'), "{small}");
}
