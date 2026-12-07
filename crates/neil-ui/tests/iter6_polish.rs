//! Iteration 6 polish: persisted view preferences, paged / searchable help, wizard inline
//! validation, follow-up note. Safety focus: the prefs file holds three fixed words and
//! nothing else; behind the help overlay no key reaches an action; the follow-up note is
//! plain task text on the one spawn path.
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::{Light, SessionId};
use neil_runner::PtyGuard;
use neil_ui::{
    Action::*,
    help::{self, HelpLine},
    keymap::{INSP_PAGE, KeyChord, TERM_PAGE},
    next_steps,
    prefs::{self, Prefs},
    wizard::{self, InputCheck},
    *,
};
use std::time::Instant;

fn guard(id: &SessionId) -> Option<PtyGuard> {
    Some(PtyGuard {
        session_id: id.clone(),
        pid: 9,
        state: "needs_me".into(),
        generation: 1,
        fingerprint: None,
        issued_at: Instant::now(),
    })
}

fn views() -> Vec<SessionView> {
    let mut v = vec![
        view("a", Light::Red, "needs_me", None),
        view("e", Light::Grey, "done", None),
    ];
    v[1].facts.status = "exited".into();
    v[1].prs[0].stage = "merged".into();
    v
}

fn state(v: &[SessionView]) -> UiState {
    let c = cfg();
    let mut st = UiState::default();
    set_board(&mut st, board(&c, v, BoardFilter::default()));
    st
}

macro_rules! ctx {
    ($c:expr, $v:expr) => {
        ReduceCtx {
            cfg: &$c,
            guard: &guard,
            has_decision: &|id| {
                $v.iter()
                    .any(|v| &v.facts.id == id && v.facts.state == "needs_me")
            },
            view: &|id| $v.iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|_| None,
            now: 0,
        }
    };
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("neil-prefs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

// ---- prefs ----

#[test]
fn prefs_round_trip_and_hold_nothing_but_three_fixed_words() {
    let d = tmp("rt");
    assert_eq!(prefs::load(&d), Prefs::default(), "missing file = defaults");
    for bits in 0..8u8 {
        let p = Prefs {
            light_theme: bits & 1 != 0,
            stable: bits & 2 != 0,
            advance: bits & 4 != 0,
            ..Default::default()
        };
        prefs::save(&d, p).unwrap();
        assert_eq!(prefs::load(&d), p);
    }
    let text = std::fs::read_to_string(d.join(prefs::FILE)).unwrap();
    assert_eq!(
        text,
        "theme = \"light\"\norder = \"name\"\nauto_advance = true\n"
    );
    // atomic: no temp file left behind, only the one file in the dir
    let names: Vec<_> = std::fs::read_dir(&d)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, [prefs::FILE]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn prefs_load_is_fail_safe() {
    let d = tmp("bad");
    let f = d.join(prefs::FILE);
    for bad in [
        "theme = \"pink\"\n",
        "theme = light\n",
        "garbage",
        "zoom = 99999\n",
        "theme = \"light\"\ntheme = \"dark\"\n",
        "theme = \"light\"\npath = \"/etc/passwd\"\n",
        "\u{0}\u{1}\u{2}",
        "auto_advance = yes\n",
        "open_groups = [1, x]\n",
        "open_groups = [-1]\n",
        "open_groups = 1\n",
        "open_groups = []\nopen_groups = []\n",
    ] {
        std::fs::write(&f, bad).unwrap();
        assert_eq!(prefs::load(&d), Prefs::default(), "{bad:?}");
    }
    std::fs::write(&f, [0xff, 0xfe, 0x00]).unwrap();
    assert_eq!(prefs::load(&d), Prefs::default(), "not utf-8");
    std::fs::write(&f, format!("theme = \"light\"\n{}", "#".repeat(5000))).unwrap();
    assert_eq!(prefs::load(&d), Prefs::default(), "oversized");
    // a directory in the file's place, a missing dir
    std::fs::remove_file(&f).unwrap();
    std::fs::create_dir(&f).unwrap();
    assert_eq!(prefs::load(&d), Prefs::default());
    assert_eq!(prefs::load(&d.join("nope")), Prefs::default());
    assert!(prefs::save(&d.join("nope"), Prefs::default()).is_err());
    // partial files are fine: missing keys keep their defaults
    std::fs::remove_dir(&f).unwrap();
    std::fs::write(&f, "# mine\n\norder = \"name\"\n").unwrap();
    assert_eq!(
        prefs::load(&d),
        Prefs {
            stable: true,
            ..Default::default()
        }
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn prefs_follow_the_state_and_are_written_only_on_change() {
    let (c, v) = (cfg(), views());
    let d = tmp("chg");
    let mut st = state(&v);
    let mut last = Prefs::of(&st);
    assert!(prefs::save_if_changed(&d, &mut last, Prefs::of(&st)).is_none());
    assert!(!d.join(prefs::FILE).exists(), "no write without a change");
    reduce(&mut st, ToggleTheme, &ctx!(c, v));
    reduce(&mut st, ToggleStable, &ctx!(c, v));
    reduce(&mut st, ToggleAdvance, &ctx!(c, v));
    assert!(matches!(
        prefs::save_if_changed(&d, &mut last, Prefs::of(&st)),
        Some(Ok(()))
    ));
    assert!(prefs::save_if_changed(&d, &mut last, Prefs::of(&st)).is_none());
    // a restart: defaults + the file
    let mut fresh = UiState::default();
    prefs::load(&d).apply(&mut fresh);
    assert!(fresh.light_theme && fresh.stable && fresh.advance);
    // zoom is not restored: the renderer could not follow it
    assert_eq!(fresh.zoom, zoom::Zoom::default());
    // a failing disk is reported once, not every tick
    let gone = d.join("gone");
    let mut last = Prefs::default();
    assert!(matches!(
        prefs::save_if_changed(&gone, &mut last, Prefs::of(&st)),
        Some(Err(_))
    ));
    assert!(prefs::save_if_changed(&gone, &mut last, Prefs::of(&st)).is_none());
    let _ = std::fs::remove_dir_all(&d);
}

// ---- help ----

fn keys_of(v: &help::HelpView) -> Vec<String> {
    v.cols
        .iter()
        .flatten()
        .filter_map(|l| match l {
            HelpLine::Key(h) => Some(h.keys.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn help_is_grouped_and_lists_everything_the_old_reference_listed() {
    let (c, km) = (cfg(), Keymap::defaults());
    let secs = help::sections(&km, &c);
    let titles: Vec<_> = secs.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(
        &titles[..5],
        ["Triage", "Session", "Sessions", "View", "Terminal"]
    );
    let all: Vec<_> = secs.iter().flat_map(|s| &s.hints).collect();
    for old in view::help_sections(&km, &c).iter().flat_map(|s| &s.hints) {
        assert!(all.iter().any(|h| h.keys == old.keys), "{old:?} is missing");
    }
    // generated from the live keymap
    assert!(all.iter().any(|h| h.keys == "?" && h.label == "this help"));
}

#[test]
fn help_pages_fit_the_window_and_cover_every_entry_once() {
    let (c, km) = (cfg(), Keymap::defaults());
    for h in [320.0f32, 400.0, 520.0, 640.0, 800.0, 1080.0, 1600.0] {
        let rows = help::rows(h);
        // never taller than the window (above the minimum window height)
        if h >= 320.0 {
            assert!(rows as f32 * help::LINE_PX + 133.0 <= h.max(230.0), "{h}");
        }
        let first = help::view(&km, &c, "", 0, h);
        let mut seen = vec![];
        for p in 0..first.pages {
            let v = help::view(&km, &c, "", p, h);
            assert_eq!(v.page, p);
            assert_eq!(v.cols.len(), help::COLS);
            for col in &v.cols {
                assert!(col.len() <= rows, "{h}: {} > {rows}", col.len());
                assert!(
                    !matches!(col.last(), Some(HelpLine::Title(_))),
                    "a title is never the last line of a column"
                );
                if let Some(l) = col.first() {
                    assert!(matches!(l, HelpLine::Title(_)), "{h}: column starts titled");
                }
            }
            seen.extend(keys_of(&v));
        }
        assert_eq!(seen.len(), first.total, "{h}");
        // a page past the end is clamped
        assert_eq!(help::view(&km, &c, "", 99, h).page, first.pages - 1);
    }
    let v = help::view(&km, &c, "", 0, 520.0);
    assert!(v.pages >= 2, "700×520 needs paging");
    assert_eq!(
        v.marker.as_deref(),
        Some(format!("page 1/{}", v.pages).as_str())
    );
    assert!(help::view(&km, &c, "", 0, 1600.0).pages <= 2);
    // labels are cut in the view-model
    for l in v.cols.iter().flatten() {
        if let HelpLine::Key(h) = l {
            assert!(h.label.chars().count() <= 36, "{h:?}");
        }
    }
}

#[test]
fn help_search_filters_by_key_or_label() {
    let (c, km) = (cfg(), Keymap::defaults());
    let v = help::view(&km, &c, "zoom", 0, 520.0);
    assert_eq!(v.matches, 1);
    assert!(v.empty.is_none() && v.pages == 1 && v.marker.is_none());
    let v = help::view(&km, &c, "CTRL+", 0, 520.0);
    assert!(v.matches > 3 && keys_of(&v).iter().all(|k| k.contains("Ctrl+")));
    let v = help::view(&km, &c, "qqqq", 7, 520.0);
    assert_eq!((v.matches, v.page), (0, 0));
    assert_eq!(v.empty.as_deref(), Some("no shortcut matches 'qqqq'"));
}

fn press(km: &Keymap, st: &UiState, key: &str, repeat: bool) -> Option<Action> {
    km.resolve_in(
        &KeyChord::from_key_name(key, false, false, false),
        st,
        repeat,
    )
}

#[test]
fn behind_help_only_close_and_page_resolve_and_text_is_the_query() {
    let (c, v) = (cfg(), views());
    let km = Keymap::defaults().with_config(&c.bind, &c.wizard).unwrap();
    let mut st = state(&v);
    reduce(&mut st, ToggleHelp, &ctx!(c, v));
    assert!(st.help);
    // every plain key: nothing but close / page, with or without auto-repeat
    let names = [
        "Enter",
        "Tab",
        "Space",
        "Backspace",
        "ArrowUp",
        "ArrowDown",
        "Home",
        "End",
    ];
    let chars: Vec<String> = (b'!'..=b'~').map(|b| (b as char).to_string()).collect();
    for k in names
        .iter()
        .copied()
        .chain(chars.iter().map(String::as_str))
    {
        for repeat in [false, true] {
            for (ctrl, shift) in [(false, false), (true, false), (false, true), (true, true)] {
                let ch = KeyChord::from_key_name(k, ctrl, shift, false);
                match km.resolve_in(&ch, &st, repeat) {
                    None => {}
                    Some(Cancel | ToggleHelp) if !repeat => {}
                    Some(InspScroll(_) | ScrollTerm(_)) => {}
                    // Tab: the overlay's other tab.
                    Some(OpenCapabilities) if k == "Tab" && !ctrl && !shift && !repeat => {}
                    // Go to a view: everywhere, overlays included (plan 3 §3.1).
                    Some(GoView(_)) if ctrl && !repeat => {}
                    o => panic!("{k:?} ctrl={ctrl} shift={shift} repeat={repeat} → {o:?}"),
                }
            }
        }
    }
    assert_eq!(press(&km, &st, "y", false), None);
    assert_eq!(press(&km, &st, "?", true), None, "held ? does not toggle");
    assert_eq!(press(&km, &st, "]", true), Some(InspScroll(INSP_PAGE)));
    assert_eq!(
        press(&km, &st, "PageDown", false),
        Some(ScrollTerm(-TERM_PAGE))
    );

    // typed text only edits the query; nothing behind the overlay changes
    let sel = st.selected.clone();
    for ch in ["y", "n", "a", "x", "1"] {
        type_text(&mut st, ch);
    }
    assert_eq!(st.help_query, "ynax1");
    assert_eq!(st.selected, sel);
    assert!(matches!(st.mode, Mode::Normal) && st.help);
    type_text(&mut st, &"z".repeat(100));
    assert_eq!(
        st.help_query.chars().count(),
        neil_ui::help::MAX_QUERY,
        "over the limit: cut at the limit"
    );
    backspace(&mut st);
    assert_eq!(st.help_query.chars().count(), neil_ui::help::MAX_QUERY - 1);
    st.help_query = "ynax1".into();
    backspace(&mut st);
    assert_eq!(st.help_query, "ynax");

    // paging: ] / PgDn forward, [ / PgUp back; never the terminal or the inspector
    let (back, top) = (st.term_back, st.insp_top);
    assert!(reduce(&mut st, InspScroll(INSP_PAGE), &ctx!(c, v)).is_empty());
    assert!(reduce(&mut st, ScrollTerm(-TERM_PAGE), &ctx!(c, v)).is_empty());
    assert_eq!(st.help_page, 2);
    reduce(&mut st, ScrollTerm(TERM_PAGE), &ctx!(c, v));
    reduce(&mut st, InspScroll(-INSP_PAGE), &ctx!(c, v));
    reduce(&mut st, InspScroll(-INSP_PAGE), &ctx!(c, v));
    assert_eq!(st.help_page, 0);
    assert_eq!((st.term_back, st.insp_top), (back, top));
    st.help_page = 1;
    type_text(&mut st, "q");
    assert_eq!(st.help_page, 0, "a new query starts on page 1");

    // Esc clears the query first, then closes
    assert!(reduce(&mut st, Cancel, &ctx!(c, v)).is_empty());
    assert!(st.help && st.help_query.is_empty());
    reduce(&mut st, Cancel, &ctx!(c, v));
    assert!(!st.help);
    // reopening starts clean
    st.help_query = "old".into();
    reduce(&mut st, ToggleHelp, &ctx!(c, v));
    assert!(st.help && st.help_query.is_empty() && st.help_page == 0);
    // closed: typing in normal mode is still nothing
    reduce(&mut st, ToggleHelp, &ctx!(c, v));
    type_text(&mut st, "y");
    assert!(st.help_query.is_empty());
}

// ---- wizard validation ----

fn open_wizard(st: &mut UiState, c: &neil_core::config::Config, v: &[SessionView]) {
    reduce(st, OpenWizard("spawn".into()), &ctx!(c, v));
    assert!(matches!(st.mode, Mode::Wizard));
}

#[test]
fn wizard_says_inline_what_is_wrong_and_enter_refuses_in_words() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    assert_eq!(wizard::inline_problem(&st, &c), None, "not in the wizard");
    open_wizard(&mut st, &c, &v);
    // repo step: empty = the highlighted choice, nothing to say
    assert_eq!(wizard::inline_problem(&st, &c), None);
    type_text(&mut st, "zzz");
    assert_eq!(
        wizard::inline_problem(&st, &c).as_deref(),
        Some("no repo matches 'zzz'")
    );
    assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty());
    assert_eq!(st.toast.as_ref().unwrap().text, "no repo matches 'zzz'");
    assert_eq!(st.input, "zzz", "the input stays to be fixed");
    assert_eq!(st.wizard.as_ref().unwrap().step, 0);
    for _ in 0..3 {
        backspace(&mut st);
    }
    type_text(&mut st, "api");
    assert_eq!(wizard::inline_problem(&st, &c), None);
    reduce(&mut st, Submit, &ctx!(c, v));
    assert_eq!(st.wizard.as_ref().unwrap().step, 1);
    // where step: the highlighted location
    reduce(&mut st, Submit, &ctx!(c, v));
    assert_eq!(st.wizard.as_ref().unwrap().step, 2);

    // task step: untouched says nothing, Enter refuses in words
    assert_eq!(wizard::inline_problem(&st, &c), None);
    st.toast = None;
    assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty());
    assert_eq!(
        st.toast.as_ref().unwrap().text,
        "task is empty — type it, then Enter"
    );
    type_text(&mut st, "   ");
    assert_eq!(
        wizard::inline_problem(&st, &c).as_deref(),
        Some("task cannot be only spaces")
    );
    assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::Wizard));
    st.input = "x".repeat(wizard::MAX_TEXT + 1).into();
    assert!(matches!(
        wizard::check_state(&st, &c),
        InputCheck::TooLong { .. }
    ));
    assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty(), "no spawn");
    assert_eq!(st.input.len(), wizard::MAX_TEXT + 1);
    st.input = "fix the build".into();
    assert_eq!(wizard::inline_problem(&st, &c), None);
    match &reduce(&mut st, Submit, &ctx!(c, v))[..] {
        [Cmd::Spawn(r)] => assert_eq!(r.task, "fix the build"),
        o => panic!("{o:?}"),
    }
}

// ---- follow-up note ----

#[test]
fn follow_up_prefills_a_visible_editable_note_on_the_same_spawn_path() {
    let (c, mut v) = (cfg(), views());
    v[1].title = "Fix login <b> ghp_abcdefghijklmnopqrstuvwxyz0123456789\u{7}".into();
    let mut st = state(&v);
    st.selected = Some(sid("e"));
    assert!(reduce(&mut st, FollowUp, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::Wizard));
    let note = st.input.clone();
    assert!(note.starts_with("Follow-up to #7 “Fix login"), "{note}");
    assert!(note.ends_with("(merged): "), "{note}");
    assert!(
        !note.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"),
        "{note}"
    );
    assert!(!note.chars().any(char::is_control));
    assert!(note.chars().count() <= next_steps::NOTE_CHARS + 2);
    // what is shown is what is sent
    let shown = wizard::prompt(&st, &c).unwrap().buf;
    assert_eq!(shown, note);
    type_text(&mut st, "tidy up");
    match &reduce(&mut st, Submit, &ctx!(c, v))[..] {
        [Cmd::Spawn(r)] => {
            assert_eq!(r.task, format!("{note}tidy up"));
            assert!(r.parent.is_none() && r.title.is_none());
            assert_eq!(r.repo.as_ref().unwrap().to_string(), "acme/api");
        }
        o => panic!("{o:?}"),
    }
    // removable: delete it all and type something else
    st.selected = Some(sid("e"));
    reduce(&mut st, FollowUp, &ctx!(c, v));
    while !st.input.is_empty() {
        backspace(&mut st);
    }
    type_text(&mut st, "other");
    match &reduce(&mut st, Submit, &ctx!(c, v))[..] {
        [Cmd::Spawn(r)] => assert_eq!(r.task, "other"),
        o => panic!("{o:?}"),
    }
    // the note alone is not a task? It is text: the user sees it and may send it as is.
    // No PR: the note names the session only; long titles are clipped.
    v[1].prs.clear();
    v[1].title = "t".repeat(500);
    let n = next_steps::follow_up_note(&v[1]);
    assert!(
        n.starts_with("Follow-up to “ttt") && n.chars().count() <= 122,
        "{n}"
    );
    v[1].title = "  ".into();
    assert_eq!(next_steps::follow_up_note(&v[1]), "");
}

// ---- safety review fixes ----

#[cfg(unix)]
#[test]
fn prefs_save_never_writes_through_a_planted_temp_symlink() {
    use std::os::unix::fs::PermissionsExt;
    let d = tmp("link");
    let victim = d.join("victim");
    std::fs::write(&victim, "precious").unwrap();
    std::os::unix::fs::symlink(&victim, prefs::tmp_path(&d)).unwrap();
    let p = Prefs {
        light_theme: true,
        ..Default::default()
    };
    prefs::save(&d, p).unwrap();
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
    let meta = std::fs::symlink_metadata(d.join(prefs::FILE)).unwrap();
    assert!(meta.is_file(), "a regular file, not a link");
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    assert_eq!(prefs::load(&d), p);
    assert!(std::fs::symlink_metadata(prefs::tmp_path(&d)).is_err());
    // a symlink in the file's own place is replaced by the rename, never written through
    std::fs::remove_file(d.join(prefs::FILE)).unwrap();
    std::os::unix::fs::symlink(&victim, d.join(prefs::FILE)).unwrap();
    assert_eq!(prefs::load(&d), Prefs::default(), "a link is not read");
    prefs::save(&d, p).unwrap();
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
    assert!(
        std::fs::symlink_metadata(d.join(prefs::FILE))
            .unwrap()
            .is_file()
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn prefs_keep_open_rail_groups_as_numbers_only() {
    let d = tmp("open");
    let st = neil_ui::UiState {
        rail_kept: (1..=40u64).map(|i| i * 1_000_000_007).collect(),
        ..Default::default()
    };
    let p = Prefs::of(&st);
    assert_eq!(usize::from(p.open_n), prefs::MAX_OPEN, "capped");
    prefs::save(&d, p).unwrap();
    let text = std::fs::read_to_string(d.join(prefs::FILE)).unwrap();
    assert!(text.ends_with("]\n") && text.contains("open_groups = [1000000007, "));
    assert!((text.len() as u64) < prefs::MAX_BYTES);
    let back = prefs::load(&d);
    assert_eq!(back, p);
    let mut st2 = neil_ui::UiState::default();
    back.apply(&mut st2);
    assert_eq!(st2.rail_kept.len(), prefs::MAX_OPEN);
    assert!(st2.rail_kept.is_subset(&st.rail_kept));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn prefs_change_bookkeeping_fires_once_per_change() {
    let mut last = Prefs::default();
    assert!(!prefs::changed(&mut last, Prefs::default()));
    let p = Prefs {
        advance: true,
        ..Default::default()
    };
    assert!(prefs::changed(&mut last, p));
    assert!(!prefs::changed(&mut last, p));
}

#[test]
fn follow_up_note_redacts_a_token_split_by_a_control_character() {
    let mut v = views();
    v[1].title = "fix ghp_abcde\u{7}fghijklmnopqrstuvwxyz0123".into();
    v[1].prs[0].stage = "mer\u{1b}ged".into();
    let n = next_steps::follow_up_note(&v[1]);
    assert!(!n.contains("ghp_abcdefghij"), "{n}");
    assert!(!n.chars().any(char::is_control), "{n}");
    assert!(
        n.starts_with("Follow-up to #7 “fix ") && n.ends_with("(merged): "),
        "{n}"
    );
}

#[test]
fn the_untouched_follow_up_note_is_not_a_task() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("e"));
    reduce(&mut st, FollowUp, &ctx!(c, v));
    let note = st.input.clone();
    assert!(!note.is_empty());
    assert_eq!(wizard::inline_problem(&st, &c), None, "quiet until Enter");
    for extra in ["", "  "] {
        st.input = format!("{note}{extra}").into();
        assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty(), "no spawn");
        assert_eq!(
            st.toast.as_ref().unwrap().text,
            "task is empty — type it, then Enter"
        );
        assert!(matches!(st.mode, Mode::Wizard));
        assert_eq!(st.input, format!("{note}{extra}"), "the note stays");
    }
    st.input = note.clone();
    type_text(&mut st, "x");
    assert!(matches!(
        &reduce(&mut st, Submit, &ctx!(c, v))[..],
        [Cmd::Spawn(r)] if r.task == format!("{note}x")
    ));
    // an ordinary wizard afterwards is not affected by an old note
    let mut st = state(&v);
    st.selected = Some(sid("e"));
    reduce(&mut st, FollowUp, &ctx!(c, v));
    reduce(&mut st, Cancel, &ctx!(c, v));
    open_wizard(&mut st, &c, &v);
    reduce(&mut st, Submit, &ctx!(c, v));
    reduce(&mut st, Submit, &ctx!(c, v));
    st.input = note.trim().into();
    assert!(matches!(
        &reduce(&mut st, Submit, &ctx!(c, v))[..],
        [Cmd::Spawn(_)]
    ));
}

#[test]
fn notify_mute_toggles_the_process_flag_and_palette_label() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    neil_core::notify_rt::set_muted(false);
    reduce(&mut st, Action::ToggleNotifyMute, &ctx!(c, v));
    assert!(neil_core::notify_rt::muted());
    assert!(st.toast.is_some());
    reduce(&mut st, Action::ToggleNotifyMute, &ctx!(c, v));
    assert!(!neil_core::notify_rt::muted());
}
