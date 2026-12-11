//! The lens reducer (stage-spec §9.1, §9.3, §9.4, §12.4; PLAN tasks 10.1, 10.2): marks and bulk
//! acts, the start of the selection, the column flow, and the lens side of I7, I8 and
//! I19. Every test drives the real reducer (`neil_ui::stage::event`) on fixtures F and F2.
//! The fuzz of I7 over the lens start states is in `stage_safety.rs`
//! (`fuzz_no_outside_effect_without_own_key_and_commit_lens`), with its allow-lists.
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_board::PrView;
use neil_core::{
    Light, SessionId,
    config::{Config, load_str},
};
use neil_orchestrator::OverlayEdit;
use neil_runner::PtyGuard;
use neil_ui::{
    Action, Cmd, KeyChord, Mode, ReduceCtx,
    bulk::Batch,
    stage::{
        self, ActKind, Click, Confirm, Input, Layer, LensId, ObjectRef, StageKind,
        keys::{LensKind, Scope},
        lens::{self, Layout, LensRow, LensRowVm, LensVm, Pointer, RowId, RowKind, Sort, TitleId},
        title_key::{title_key, without_counters},
    },
    view::{
        LENS_FREE, LENS_HEAD, LENS_LINE_PX, lens_page_back, lens_page_next, lens_page_start,
        lens_reveal, lens_window,
    },
};
use stage_fixture::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

// ---------------------------------------------------------------------------------------
// Harness: fixture and keys in, commands out
// ---------------------------------------------------------------------------------------

struct H {
    fx: Fixture,
    cfg: Config,
    now_ms: i64,
    index: BTreeMap<SessionId, usize>,
}

/// `"alt+s"`, `"shift+down"`, `"space"`, `"."`: the chord and the text the window makes
/// of the key.
fn chord(s: &str) -> (KeyChord, Option<String>) {
    let c: KeyChord = s.parse().unwrap_or_else(|_| panic!("bad key {s:?}"));
    let typed = match c.key.as_str() {
        "enter" => Some("\r".to_string()),
        "space" => Some(" ".to_string()),
        k if k.chars().count() == 1 && !c.ctrl && !c.alt => Some(if c.shift {
            k.to_uppercase()
        } else {
            k.to_string()
        }),
        _ => None,
    };
    (c, typed)
}

impl H {
    fn new(fx: Fixture) -> H {
        let index = (fx.views.iter().enumerate())
            .map(|(i, v)| (v.facts.id.clone(), i))
            .collect();
        H {
            cfg: load_str(include_str!("../../../examples/neil.toml")).unwrap(),
            now_ms: fx.now * 1000,
            index,
            fx,
        }
    }

    /// The keys of `s` (blank between), one after the other; the commands they gave.
    fn press(&mut self, s: &str) -> Vec<Cmd> {
        self.keys(s, false)
    }

    /// The same keys as the repeat events of a held key (F5).
    fn press_repeat(&mut self, s: &str) -> Vec<Cmd> {
        self.keys(s, true)
    }

    fn keys(&mut self, s: &str, repeat: bool) -> Vec<Cmd> {
        let mut out = vec![];
        for k in s.split_whitespace() {
            let (c, typed) = chord(k);
            let H {
                fx,
                cfg,
                now_ms,
                index,
            } = self;
            let Fixture {
                views, meta, state, ..
            } = &mut *fx;
            let hosted = |id: &SessionId| index.get(id).filter(|i| !meta[**i].watched).copied();
            let guard = |id: &SessionId| {
                hosted(id).map(|i| PtyGuard {
                    session_id: id.clone(),
                    pid: 9,
                    state: views[i].facts.state.clone(),
                    generation: 3,
                    fingerprint: None,
                    issued_at: Instant::now(),
                })
            };
            let has_decision = |id: &SessionId| {
                (index.get(id)).is_some_and(|i| views[*i].facts.state == "needs_me")
            };
            let view = |id: &SessionId| index.get(id).map(|i| views[*i].clone());
            let screen = |id: &SessionId| {
                hosted(id).map(|i| match &meta[i].ask {
                    Some(a) => format!("{} (y/n)\n", a.question),
                    None => "working\n".into(),
                })
            };
            let ctx = ReduceCtx {
                cfg,
                guard: &guard,
                has_decision: &has_decision,
                view: &view,
                screen: &screen,
                now: *now_ms / 1000,
            };
            let ev = Input::Key {
                chord: &c,
                typed: typed.as_deref(),
                repeat,
            };
            out.extend(stage::event(state, ev, &ctx, *now_ms));
        }
        out
    }

    /// A pointer click on a row of the lens in focus; the commands it gave.
    fn click(&mut self, row: &RowId, p: Pointer) -> Vec<Cmd> {
        let H {
            fx,
            cfg,
            now_ms,
            index,
        } = self;
        let Fixture { views, state, .. } = &mut *fx;
        let view = |id: &SessionId| index.get(id).map(|i| views[*i].clone());
        let ctx = ReduceCtx {
            cfg,
            guard: &|_| None,
            has_decision: &|_| false,
            view: &view,
            screen: &|_| None,
            now: *now_ms / 1000,
        };
        let c = Click::Lens(row.clone(), p);
        stage::event(state, Input::Click(&c), &ctx, *now_ms)
    }

    /// A click on a state count of the head of the lens in focus (`Click::FilterWord`).
    fn click_word(&mut self, word: &'static str) {
        let H {
            fx,
            cfg,
            now_ms,
            index,
        } = self;
        let Fixture { views, state, .. } = &mut *fx;
        let view = |id: &SessionId| index.get(id).map(|i| views[*i].clone());
        let ctx = ReduceCtx {
            cfg,
            guard: &|_| None,
            has_decision: &|_| false,
            view: &view,
            screen: &|_| None,
            now: *now_ms / 1000,
        };
        let c = Click::FilterWord(word);
        stage::event(state, Input::Click(&c), &ctx, *now_ms);
    }

    /// A reader's context: the views, no guard, no screen.
    fn read<R>(&self, f: impl FnOnce(&neil_ui::UiState, &ReduceCtx) -> R) -> R {
        let view = |id: &SessionId| self.index.get(id).map(|i| self.fx.views[*i].clone());
        let ctx = ReduceCtx {
            cfg: &self.cfg,
            guard: &|_| None,
            has_decision: &|_| false,
            view: &view,
            screen: &|_| None,
            now: self.fx.now,
        };
        f(&self.fx.state, &ctx)
    }

    /// The lens as drawn, with the screens of the hosted sessions; the clock is `now`.
    fn vm(&self, l: LensId, compact: bool) -> LensVm {
        self.vm_with(l, compact, &lens::PeekSrc::default())
    }

    /// [`H::vm`] with what the window loaded for the selected session.
    fn vm_with(&self, l: LensId, compact: bool, src: &lens::PeekSrc) -> LensVm {
        let (fx, index) = (&self.fx, &self.index);
        let hosted = |id: &SessionId| index.get(id).filter(|i| !fx.meta[**i].watched).copied();
        let view = |id: &SessionId| index.get(id).map(|i| fx.views[*i].clone());
        let has_decision = |id: &SessionId| {
            (index.get(id)).is_some_and(|i| fx.views[*i].facts.state == "needs_me")
        };
        let screen = |id: &SessionId| {
            hosted(id).map(|i| match &fx.meta[i].ask {
                Some(a) => format!("Compiling demo\ntests: ok\n{} (y/n)\n", a.question),
                None => "Compiling demo\nworking\n".into(),
            })
        };
        let ctx = ReduceCtx {
            cfg: &self.cfg,
            guard: &|_| None,
            has_decision: &has_decision,
            view: &view,
            screen: &screen,
            now: fx.now,
        };
        lens::lens_vm_with(&fx.state, l, &ctx, fx.now, compact, src)
    }

    /// The rows of the page, column after column.
    fn page(&self, l: LensId, compact: bool) -> Vec<LensRowVm> {
        self.vm(l, compact).columns.into_iter().flatten().collect()
    }

    /// A key of the classic layout on the same fixture (`neil_ui::reduce`).
    fn classic(&mut self, a: Action) -> Vec<Cmd> {
        let H {
            fx,
            cfg,
            index,
            now_ms,
        } = self;
        let Fixture { views, state, .. } = &mut *fx;
        let view = |id: &SessionId| index.get(id).map(|i| views[*i].clone());
        let ctx = ReduceCtx {
            cfg,
            guard: &|_| None,
            has_decision: &|_| false,
            view: &view,
            screen: &|_| None,
            now: *now_ms / 1000,
        };
        neil_ui::reduce(state, a, &ctx)
    }

    fn st(&self) -> &neil_ui::UiState {
        &self.fx.state
    }

    fn object(&self) -> Option<ObjectRef> {
        self.st().stage_vm.pane().map(|p| p.object.clone())
    }

    fn rows(&self, l: LensId) -> Vec<LensRow> {
        lens::rows(self.st(), l)
    }

    fn marks(&self, l: LensId) -> Vec<SessionId> {
        lens::marked(self.st(), l)
    }

    fn selected(&self, l: LensId) -> Option<RowId> {
        lens::selected(self.st(), l)
    }

    fn watched(&self, id: &SessionId) -> bool {
        self.fx.meta[self.index[id]].watched
    }

    /// The session rows of the lens, in the order drawn.
    fn sessions(&self, l: LensId) -> Vec<SessionId> {
        (self.rows(l).iter())
            .filter_map(|r| r.session().cloned())
            .collect()
    }

    /// The scope of the keys, by a context that reads nothing.
    fn marks_scope(&self) -> Option<bool> {
        match self.object()? {
            ObjectRef::Lens(l) => Some(!self.marks(l).is_empty()),
            _ => None,
        }
    }
}

const S: LensId = LensId::Sessions;

fn ids_of(cmds: &[Cmd]) -> BTreeSet<SessionId> {
    cmds.iter()
        .flat_map(|c| match c {
            Cmd::Overlay { id, .. } | Cmd::Archive(id) | Cmd::Unarchive(id) => vec![id.clone()],
            Cmd::Batch(
                Batch::Overlay { ids, .. } | Batch::Archive(ids) | Batch::Unarchive(ids),
            ) => ids.clone(),
            c => panic!("not a housekeeping command: {c:?}"),
        })
        .collect()
}

// ---------------------------------------------------------------------------------------
// §9.4, §6.5 rule 4: marks and bulk acts
// ---------------------------------------------------------------------------------------

/// §9.4: a check box that is marked says `marked` in its label; the row's label too.
#[test]
fn a_marked_row_says_marked_in_its_box_and_row_labels() {
    let mut h = H::new(fixture_f());
    assert!(h.press("alt+s").is_empty());
    assert!(h.press("space").is_empty());
    let rows = h.page(S, false);
    let marked: Vec<_> = rows.iter().filter(|r| r.marked).collect();
    assert_eq!(marked.len(), 1);
    for r in &rows {
        if r.kind != RowKind::Session {
            continue;
        }
        assert_eq!(r.box_label() == "marked", r.marked);
        assert_eq!(lens::row_aria(r).contains("marked"), r.marked);
        if !r.marked {
            assert_eq!(r.box_label(), "not marked");
        }
    }
}

/// §2: with a lens open the mode word is the lens name, not `Triage`.
#[test]
fn line_mode_word_is_the_lens_name_while_a_lens_is_open() {
    use neil_ui::stage::line::line_vm;
    let mut h = H::new(fixture_f());
    assert_eq!(line_vm(h.st(), None, None).mode, "Triage");
    assert!(h.press("alt+s").is_empty());
    assert_eq!(line_vm(h.st(), None, None).mode, "Sessions");
}

/// One bulk act on N marked rows is one `Ctrl+Z` entry: N rows are marked, snoozed from
/// the `.` list (and archived by `a`, `Ctrl+Enter`), and one `Ctrl+Z` takes the act back
/// for all N.
#[test]
fn bulk_act_is_one_undo_entry() {
    let mut h = H::new(fixture_f());
    assert!(h.press("alt+s").is_empty());
    assert_eq!(h.st().stage_vm.kind, StageKind::Lens);
    // `Space` marks the row; `Shift+J` extends; with marks set `Shift+Down` extends too.
    assert!(h.press("space shift+j shift+j shift+down").is_empty());
    let marked = h.marks(S);
    assert_eq!(marked.len(), 4);
    assert_eq!(marked, h.sessions(S)[..4], "the first four rows, in order");
    assert_eq!(h.marks_scope(), Some(true));
    let undo = h.st().stage_vm.undo.len();
    let handled = h.st().stage_vm.handled.len();

    // The `.` list of the marked rows: snooze, pin, mute.
    assert!(h.press(".").is_empty());
    assert_eq!(h.st().stage_vm.layer, Some(Layer::DotList));
    let list = h.read(stage::dot_rows);
    let words: Vec<String> = (list.iter())
        .map(|r| lens::marked_words(r.action, 4))
        .collect();
    assert_eq!(
        words,
        ["snooze 4 marked", "pin 4 marked", "mute 4 marked"],
        "{list:?}"
    );

    let out = h.press("down enter");
    assert!(
        matches!(&out[..], [Cmd::Batch(Batch::Overlay { ids, edit: OverlayEdit::Snooze(Some(_)) })]
            if *ids == marked),
        "{out:?}"
    );
    let vm = &h.st().stage_vm;
    assert_eq!(vm.undo.len(), undo + 1, "one entry for the bulk act");
    assert_eq!(vm.undo.last().unwrap().act, ActKind::Snoozed);
    assert_eq!(vm.undo.last().unwrap().more.len(), 3);
    assert_eq!(vm.handled.len(), handled + 4, "a line each in Handled");
    assert_eq!(vm.layer, None);
    assert!(h.marks(S).is_empty(), "the marks are used up");

    // One `Ctrl+Z`: the snooze is off for all four, and the stage is the lens still.
    let back = h.press("ctrl+z");
    assert_eq!(back.len(), 4, "{back:?}");
    assert!(back.iter().all(|c| matches!(
        c,
        Cmd::Overlay {
            edit: OverlayEdit::Snooze(None),
            ..
        }
    )));
    assert_eq!(ids_of(&back), marked.iter().cloned().collect());
    let vm = &h.st().stage_vm;
    assert_eq!(vm.undo.len(), undo);
    assert_eq!(vm.handled.len(), handled);
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    assert!(h.press("ctrl+z").is_empty(), "one step, not four");

    // Archive: `a` opens the confirm with the rows; only `Ctrl+Enter` archives.
    assert!(h.press("space shift+j shift+j").is_empty());
    let marked = h.marks(S);
    assert_eq!(marked.len(), 3);
    assert!(h.press("a").is_empty());
    let confirm = h.st().stage_vm.pane().unwrap().input.confirm.clone();
    assert_eq!(confirm, Some(Confirm::ArchiveRows(marked.clone())));
    let text = h.read(stage::confirm_text).unwrap();
    assert!(
        text.starts_with("Archive 3 sessions in Neil? They keep running"),
        "{text}"
    );
    assert!(text.ends_with("Neil stops showing them."), "{text}");
    // Any other key closes it and archives nothing (I8).
    assert!(h.press("enter").is_empty());
    assert_eq!(h.st().stage_vm.pane().unwrap().input.confirm, None);
    assert_eq!(h.marks(S), marked, "the marks stay");
    h.press("a");
    let out = h.press("ctrl+enter");
    assert!(
        matches!(&out[..], [Cmd::Batch(Batch::Archive(ids))] if *ids == marked),
        "{out:?}"
    );
    assert_eq!(h.st().stage_vm.undo.len(), undo + 1);
    let back = h.press("ctrl+z");
    assert_eq!(back.len(), 3);
    assert!(back.iter().all(|c| matches!(c, Cmd::Unarchive(_))));
    assert_eq!(ids_of(&back), marked.iter().cloned().collect());
    assert_eq!(h.st().stage_vm.undo.len(), undo);
}

/// §9.4: `Space` on a fold line marks every row of the fold; `Esc` clears the marks and
/// does not leave the lens; with no marks `Shift+Down` snoozes the row (§12.4), as one
/// entry.
#[test]
fn marks_on_a_fold_esc_clears_and_a_row_has_its_queue_order() {
    let mut h = H::new(fixture_f());
    h.press("alt+s");
    backdate_quiet(&mut h, 5);
    let rows = h.rows(S);
    let fold = (rows.iter())
        .find_map(|r| match r {
            LensRow::Fold { ids, open, .. } => Some((ids.clone(), *open)),
            _ => None,
        })
        .expect("the stale sessions are one fold line");
    assert!(!fold.1 && fold.0.len() == 5);
    select(&mut h, RowId::Fold(lens::STALE_FOLD.into()));
    assert!(matches!(h.selected(S), Some(RowId::Fold(_))));
    h.press("space");
    assert_eq!(
        h.marks(S).into_iter().collect::<BTreeSet<_>>(),
        fold.0.iter().cloned().collect()
    );
    // `l` unfolds: the rows of the fold follow it.
    let n = h.rows(S).len();
    h.press("l");
    assert_eq!(h.rows(S).len(), n + fold.0.len());
    h.press("h");
    assert_eq!(h.rows(S).len(), n);
    // `Esc` clears the marks; the lens stays. The next `Esc` leaves it.
    assert!(h.press("esc").is_empty());
    assert!(h.marks(S).is_empty());
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    assert_eq!(h.marks_scope(), Some(false));

    // No marks: `Shift+Down` snoozes the selected row.
    h.press("j");
    let Some(RowId::Object(ObjectRef::Session(id))) = h.selected(S) else {
        panic!("a session row");
    };
    let undo = h.st().stage_vm.undo.len();
    let out = h.press("shift+down");
    assert!(
        matches!(&out[..], [Cmd::Overlay { id: i, edit: OverlayEdit::Snooze(Some(_)) }] if *i == id),
        "{out:?}"
    );
    assert_eq!(h.st().stage_vm.undo.len(), undo + 1);
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)), "nothing advances");
    h.press("esc");
    assert_ne!(h.object(), Some(ObjectRef::Lens(S)));
}

// ---------------------------------------------------------------------------------------
// I7, I8: the `.` list of marked rows
// ---------------------------------------------------------------------------------------

/// `Space` `.` `Enter` snoozes nothing (§12.3, `dot_list_enter_needs_a_chosen_row`): the
/// list of the marked rows opens with no row chosen, and `Enter` after a text key is
/// dropped. Neither do the other words a line of text can make of it.
#[test]
fn space_dot_enter_snoozes_nothing() {
    for lens in ["alt+s", "alt+g"] {
        for word in [
            "space . enter",
            "space . enter enter",
            "space . . enter",
            "space . space enter",
            "space space . enter",
            "space . j enter",
            "space shift+j . enter enter",
            // `Down` chooses a row; a text key after it ends the choice.
            "space . down . enter",
            "space . down space enter",
        ] {
            let mut h = H::new(fixture_f());
            h.press(lens);
            let undo = h.st().stage_vm.undo.len();
            let out = h.press(word);
            assert!(out.is_empty(), "{lens} {word}: {out:?}");
            assert_eq!(h.st().stage_vm.undo.len(), undo, "{lens} {word}");
        }
    }
    // The list acts by `Down` (or `Up`, a click) and `Enter`, and only then.
    let mut h = H::new(fixture_f());
    h.press("alt+s");
    let out = h.press("space . down enter");
    assert!(
        matches!(
            &out[..],
            [Cmd::Overlay {
                edit: OverlayEdit::Snooze(Some(_)),
                ..
            }]
        ),
        "{out:?}"
    );
}

/// I1 and I7 in a lens: no key of a lens answers, sends or archives by itself. Every
/// plain key over the rows, and `Enter` after it, gives no command at all, and none gives
/// the keyboard to a terminal (I11).
#[test]
fn a_lens_sends_nothing() {
    const KEYS: &[&str] = &[
        "y", "n", "1", "2", "a", "t", "u", "c", "v", "s", "h", "l", "j", "k", "end", "space", ".",
        "/", "shift+j", "shift+k", "x",
    ];
    for f2 in [false, true] {
        for lens in ["alt+s", "alt+g"] {
            for marks in ["", "space shift+j"] {
                for k in KEYS {
                    let mut h = H::new(if f2 { fixture_f2() } else { fixture_f() });
                    h.press(lens);
                    h.press(marks);
                    let what = format!("{lens} {marks:?} {k} f2={f2}");
                    let out = h.press(k);
                    assert!(out.is_empty(), "{what}: {out:?}");
                    // TUI plan E4: a digit is a lens key in a lens (`1` the queue, `2` the
                    // sessions); it sends nothing either.
                    let now = match *k {
                        "1" => "alt+g",
                        "2" => "alt+s",
                        _ => lens,
                    };
                    assert_eq!(h.object(), Some(ObjectRef::Lens(lens_of(now))), "{what}");
                    let out = h.press("enter");
                    assert!(out.is_empty(), "{what} enter: {out:?}");
                    assert!(!matches!(h.st().mode, Mode::Terminal { .. }), "{what}");
                    assert!(h.st().stage_vm.undo.is_empty(), "{what}");
                }
            }
        }
    }
}

/// The first `n` quiet sessions of the fixture had no event for 20 days: the stale fold.
fn backdate_quiet(h: &mut H, n: usize) -> Vec<SessionId> {
    let old: Vec<SessionId> = (h.fx.views.iter().zip(&h.fx.meta))
        .filter(|(_, m)| m.kind == SessionKind::Quiet)
        .map(|(v, _)| v.facts.id.clone())
        .take(n)
        .collect();
    let now = h.fx.now;
    let rail = std::sync::Arc::make_mut(&mut h.fx.state.rail);
    for id in &old {
        rail.get_mut(id).unwrap().last_change = now - 20 * 86_400;
    }
    lens::refresh(&mut h.fx.state);
    old
}

fn lens_of(key: &str) -> LensId {
    match key {
        "alt+s" => LensId::Sessions,
        _ => LensId::Queue,
    }
}

// ---------------------------------------------------------------------------------------
// §9.1: the start of the selection
// ---------------------------------------------------------------------------------------

/// A lens opened by its `Alt` key, by the menu or by `Enter` on a lens name (all of them
/// `stage::open`) selects its first row that is not a group head or a fold line. The
/// remembered selection wins only when the lens comes back by `Esc` from a row it opened.
#[test]
fn a_lens_opens_on_its_first_row_that_is_no_head_or_fold() {
    let mut h = H::new(fixture_f());
    h.press("alt+s");
    let rows = h.rows(S);
    assert!(matches!(rows[0], LensRow::Head { .. }), "{:?}", rows[0]);
    assert!(
        matches!(rows[1], LensRow::NeedsYou(_)),
        "Needs you is first and open: {:?}",
        rows[1]
    );
    let first = (rows.iter())
        .find(|r| r.session().is_some())
        .and_then(LensRow::id)
        .unwrap();
    assert_eq!(lens::first(&rows), Some(first.clone()));
    assert_eq!(h.selected(S), Some(first.clone()));

    // Moved, then opened again by its key: the first row again.
    h.press("j j j");
    let third = h.selected(S).unwrap();
    assert_ne!(third, first);
    h.press("alt+s");
    assert_eq!(
        h.selected(S),
        Some(third.clone()),
        "already open: no change"
    );
    h.press("alt+g");
    assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::Queue)));
    h.press("alt+s");
    assert_eq!(h.selected(S), Some(first.clone()));

    // `Enter` opens the row on the stage; `Esc` comes back to the row.
    h.press("j j j enter");
    let RowId::Object(row) = third.clone() else {
        panic!("{third:?}");
    };
    assert_eq!(h.object(), Some(row.clone()));
    assert_eq!(h.st().stage_vm.kind, StageKind::Focus);
    h.press("esc");
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    assert_eq!(h.selected(S), Some(third.clone()), "remembered");

    // `Esc` from another lens is not `Esc` from a row it opened: the first row.
    h.press("alt+g esc");
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    assert_eq!(h.selected(S), Some(first.clone()));

    // The menu and `Enter` on a lens name open it by `stage::open`: the first row.
    h.press("j j");
    h.press("esc");
    assert_ne!(h.object(), Some(ObjectRef::Lens(S)));
    assert!(stage::open(&mut h.fx.state, ObjectRef::Lens(S)));
    assert_eq!(h.selected(S), Some(first));

    // The Queue lens has no head: its first row is the head of the queue.
    h.press("alt+g");
    let head = ObjectRef::of_item(&h.st().stage.queue.items[0].key).unwrap();
    assert_eq!(
        h.selected(LensId::Queue),
        Some(RowId::Object(head.clone())),
        "S4 by its form: the lens key selects the first row that can act"
    );
    h.press("enter");
    assert_eq!(h.object(), Some(head));
}

// ---------------------------------------------------------------------------------------
// I19: a watched row
// ---------------------------------------------------------------------------------------

/// A row of a session with `stream: none` offers no terminal: `t` and `Alt+Enter` do
/// nothing on it, and `Enter` opens it as the watched object it is. The scope of a lens
/// is the registry's ([`Scope::Lens`]).
#[test]
fn a_watched_row_offers_no_stream_or_send_action() {
    let mut h = H::new(fixture_f2());
    h.press("alt+s");
    let sessions = h.sessions(S);
    let at = (sessions.iter())
        .position(|id| h.watched(id))
        .expect("F2 is mostly cloud");
    for _ in 0..at {
        h.press("j");
    }
    let id = sessions[at].clone();
    assert_eq!(
        h.selected(S),
        Some(RowId::Object(ObjectRef::Session(id.clone())))
    );
    let scope = Scope::Lens {
        kind: LensKind::Sessions,
        marks: false,
    };
    assert_eq!(
        scope.resolve(&chord("t").0).map(|a| a.name),
        Some("terminal_view")
    );
    // B3 (enterprise PLAN): `Alt+Enter` on a cloud row opens its claude.ai page, if any.
    let linked = h
        .read(|_, ctx| (ctx.view)(&id))
        .is_some_and(|v| v.cloud_session_id.is_some());
    for k in ["t", "alt+enter"] {
        let out = h.press(k);
        match k {
            "alt+enter" if linked => {
                assert!(matches!(out[..], [Cmd::OpenClaude { .. }]), "{k}: {out:?}")
            }
            _ => assert!(out.is_empty(), "{k}: {out:?}"),
        }
        assert_eq!(h.object(), Some(ObjectRef::Lens(S)), "{k}");
        assert!(!matches!(h.st().mode, Mode::Terminal { .. }), "{k}");
    }
    assert!(h.press("enter").is_empty());
    assert_eq!(h.object(), Some(ObjectRef::Session(id)));
    assert!(!matches!(h.st().mode, Mode::Terminal { .. }));

    // A hosted row: `Alt+Enter` opens it (the keyboard goes to its terminal with the pane
    // frame, never by the lens).
    let mut h = H::new(fixture_f());
    h.press("alt+s");
    select_hosted(&mut h);
    let Some(RowId::Object(row)) = h.selected(S) else {
        panic!("a row");
    };
    assert!(matches!(&row, ObjectRef::Session(id) if !h.watched(id)));
    h.press("alt+enter");
    assert_eq!(h.object(), Some(row));
}

/// §7.3: `Enter` on a watched row of the Sessions lens opens the watch pane (a Focus stage:
/// the mode word is `Focus`, the pane has its strip and state block); `Esc` is the lens
/// again with the row selected; `Alt+Enter` on the pane is the hand-off to claude.ai, and
/// the pane has no key of a terminal or a send route.
#[test]
fn enter_on_a_watched_row_opens_the_watch_pane_and_esc_comes_back() {
    let mut h = H::new(fixture_f2());
    h.press("alt+s");
    // The rows of phase 10b are not one per session (title rows, folds) and Needs you is
    // first: `j` until the selected row is a watched session that is no queue item (the
    // hand-off of a watched ask goes on to the next item, §7.4).
    let on_watched = |h: &H| match h.selected(S) {
        Some(RowId::Object(ObjectRef::Session(id)))
            if h.watched(&id)
                && !(h.st().stage.queue.items.iter()).any(|i| i.key.id == id.as_str()) =>
        {
            Some(id)
        }
        _ => None,
    };
    let mut steps = 0;
    while on_watched(&h).is_none() {
        assert!(steps < 2000, "F2 is mostly cloud");
        h.press("j");
        steps += 1;
    }
    let id = on_watched(&h).expect("a watched row");
    h.press("enter");
    assert_eq!(h.object(), Some(ObjectRef::Session(id.clone())));
    assert_eq!(h.st().stage_vm.kind, StageKind::Focus);
    assert_eq!(neil_ui::stage::line::line_of(h.st()).mode, "Focus");
    let vm = h.read(|st, ctx| neil_ui::stage::pane::screen(st, ctx, 1440.0, h.fx.now));
    let Some(neil_ui::stage::pane::StageScreen::Pane(p)) = vm else {
        panic!("a pane");
    };
    assert!(p.strip.is_some() && p.state.is_some(), "the watch pane");
    assert_eq!(p.head.position, "1");
    let caps: Vec<&str> = p.actions.chips.iter().map(|c| c.cap.as_str()).collect();
    for no in ["t", "i", "f", "b", "o", "Shift+X", "Alt+T", "Shift+O"] {
        assert!(!caps.contains(&no), "{no} in {caps:?}");
    }
    // `Alt+Enter` opens the page (a command), and the pane stays.
    if caps.contains(&"Alt+Enter") {
        let out = h.press("alt+enter");
        assert!(!out.is_empty(), "the hand-off");
        assert_eq!(h.object(), Some(ObjectRef::Session(id.clone())));
    }
    h.press("esc");
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    assert_eq!(
        h.selected(S),
        Some(RowId::Object(ObjectRef::Session(id))),
        "remembered"
    );
}

// ---------------------------------------------------------------------------------------
// §9.1: the column flow
// ---------------------------------------------------------------------------------------

/// Selects the first session row of the lens that Neil hosts.
fn select_hosted(h: &mut H) {
    let id = (h.sessions(S).into_iter())
        .find(|id| !h.watched(id))
        .expect("a hosted row");
    select(h, RowId::Object(ObjectRef::Session(id)));
}

/// xorshift64*: seeded, the same on every machine.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) % n
    }
}

/// The flow of one list under paging, checked page by page from row 0 (§9.1): every row
/// once and in order; a row is one or two lines and never cut by a column end; a column
/// whose first row is inside a group starts with that group's head again (the continued
/// head, one line, no row); a head is not the last line of a column while a row follows;
/// a column takes rows while they fit; a page that is not the last one has all its
/// columns. `lines` as `lens::lines` makes them; a column has room for three lines at least.
fn flow_holds(lines: &[u8], height: u32, cols: usize, what: &str) {
    let n = lines.len();
    let cap = height / LENS_LINE_PX;
    assert!(cap >= 3 && cols >= 1, "{what}");
    let head = |i: usize| lines[i] & LENS_HEAD != 0;
    let size = |i: usize| u32::from((lines[i] & !(LENS_HEAD | LENS_FREE)).max(1));
    // The head of the group a row is in: none for a head, a row of no group and a row
    // with no head before it.
    let head_of = |i: usize| match lines[i] & (LENS_HEAD | LENS_FREE) {
        0 => (0..i).rev().find(|j| head(*j)),
        _ => None,
    };
    let (mut offset, mut seen, mut pages) = (0, vec![], 0);
    while offset < n {
        let w = lens_window(lines, offset, height, cols);
        assert!(!w.cols.is_empty() && w.cols.len() <= cols, "{what}");
        assert_eq!(w.continued.len(), w.cols.len(), "{what}");
        assert_eq!(w.cols[0].start, offset, "{what}: one offset");
        for (i, c) in w.cols.iter().enumerate() {
            let at = format!("{what}: column {i} {c:?} of the page at {offset}");
            assert!(c.start < c.end, "{at}: an empty column");
            assert_eq!(
                w.continued[i],
                head_of(c.start),
                "{at}: a column inside a group starts with its head, and only then"
            );
            let used = u32::from(w.continued[i].is_some()) + c.clone().map(size).sum::<u32>();
            assert!(used <= cap, "{at}: a row is cut ({used} lines of {cap})");
            assert!(
                !head(c.end - 1) || c.end == n,
                "{at}: a head is the last line of the column"
            );
            if let Some(next) = w.cols.get(i + 1) {
                assert_eq!(c.end, next.start, "{at}: columns are contiguous");
                // The next row did not fit, or it is a head that goes with its first row.
                let e = c.end;
                let need = match head(e) && e + 1 < n {
                    true => size(e) + size(e + 1),
                    false => size(e),
                };
                assert!(used + need > cap, "{at}: there was room for row {e}");
            }
            seen.extend(c.clone());
        }
        assert_eq!(w.cols.last().unwrap().end, w.end, "{what}");
        if w.end < n {
            assert_eq!(w.cols.len(), cols, "{what}: a page with columns left");
        }
        // The same call gives the same page (no state).
        assert_eq!(w, lens_window(lines, offset, height, cols), "{what}");
        offset = w.end;
        pages += 1;
        assert!(pages <= n, "{what}: paging does not end");
    }
    assert_eq!(seen, (0..n).collect::<Vec<_>>(), "{what}: lost or doubled");
}

/// A column starts with a head and cuts no row (property, PLAN task 10b.0; §9.1, §4.2):
/// over random lists, heights and one and two columns the flow of [`flow_holds`] holds;
/// the rows of the Sessions lens are one line, a needs-you row two, and its pages hold too.
/// In the place of "no line lost or doubled under paging", which is one of its checks.
#[test]
fn a_column_starts_with_a_head_and_cuts_no_row() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for case in 0..2000 {
        let n = match case % 4 {
            0 => rng.below(4) as usize,
            _ => rng.below(400) as usize,
        };
        // One line a row; a needs-you row has two. Heads now and then, each with a row
        // after it; a few rows of no group (the stale fold).
        let tall = rng.below(3) != 0;
        let mut lines: Vec<u8> = (0..n)
            .map(|_| match rng.below(10) {
                0..3 if tall => 2,
                9 => 1 | LENS_FREE,
                _ => 1,
            })
            .collect();
        for i in 0..n.saturating_sub(1) {
            if rng.below(9) == 0 && (i == 0 || lines[i - 1] & LENS_HEAD == 0) {
                lines[i] = 1 | LENS_HEAD;
            }
        }
        let height = (3 + rng.below(43) as u32) * LENS_LINE_PX + rng.below(24) as u32;
        let cols = 1 + rng.below(2) as usize;
        let what = format!("case {case}: n={n} height={height} cols={cols}");
        flow_holds(&lines, height, cols, &what);

        // No room at all, no column, an offset past the end: no panic, no row lost.
        let (small, mut offset, mut rows) = (rng.below(72) as u32, 0, 0);
        while offset < n {
            let w = lens_window(&lines, offset, small, cols);
            assert_eq!(w.cols.first().map(|c| c.start), Some(offset), "{what}");
            assert!(w.end > offset, "{what}: paging does not end");
            rows += w.cols.iter().map(|c| c.len()).sum::<usize>();
            offset = w.end;
        }
        assert_eq!(rows, n, "{what}: lost or doubled at {small} px");
        let end = lens_window(&lines, n + 3, height, cols);
        assert!(end.cols.is_empty() && end.end == n, "{what}");
        assert!(lens_window(&lines, 0, height, 0).cols.len() <= 1, "{what}");
    }

    // The numbers of §4.1: two columns of 40 lines hold 80 rows of one line.
    let lines = vec![1u8; 2000];
    let w = lens_window(&lines, 0, 40 * LENS_LINE_PX, 2);
    assert_eq!((w.cols, w.end), (vec![0..40, 40..80], 80));
    assert_eq!(w.continued, [None, None], "no head, no continued head");
    // One group of 100 rows, two columns of 10 lines: the second column gives one line to
    // the continued head.
    let mut lines = vec![1u8; 101];
    lines[0] |= LENS_HEAD;
    let w = lens_window(&lines, 0, 10 * LENS_LINE_PX, 2);
    assert_eq!((w.cols, w.end), (vec![0..10, 10..19], 19));
    assert_eq!(w.continued, [None, Some(0)]);
    // Rows of two lines in a column of six: head, two rows and a line that stays empty;
    // then the continued head and two rows.
    let lines = [1 | LENS_HEAD, 2, 2, 2, 2, 2];
    let w = lens_window(&lines, 0, 6 * LENS_LINE_PX, 1);
    assert_eq!((w.cols.len(), w.cols.first(), w.end), (1, Some(&(0..3)), 3));
    assert_eq!(w.continued, [None]);
    let w = lens_window(&lines, 3, 6 * LENS_LINE_PX, 1);
    assert_eq!((w.cols.len(), w.cols.first(), w.end), (1, Some(&(3..5)), 5));
    assert_eq!(w.continued, [Some(0)]);

    // The Sessions lens on F: a needs-you row is two lines, every other row one; a group
    // head is flagged; its pages hold at one and two columns.
    let mut h = H::new(fixture_f());
    h.press("alt+s");
    for (lines, cols) in [(10, 1), (10, 2), (33, 1), (33, 2), (40, 2)] {
        let what = format!("F, {cols} columns of {lines} lines");
        lens::set_page(&mut h.fx.state, S, lines * LENS_LINE_PX, cols);
        let b = lens::built(h.st(), S);
        assert_eq!(b.lines, lens::lines(&b.rows), "{what}");
        let mut tall = 0;
        for (r, l) in b.rows.iter().zip(&b.lines) {
            let want = match r {
                LensRow::NeedsYou(_) => 2,
                _ => 1,
            };
            tall += usize::from(want == 2);
            assert_eq!(l & !(LENS_HEAD | LENS_FREE), want, "{what}: {r:?}");
            let head = matches!(r, LensRow::Head { .. });
            assert_eq!(l & LENS_HEAD != 0, head, "{what}: {r:?}");
        }
        assert!(tall > 0, "{what}: F has needs-you rows of two lines");
        flow_holds(&b.lines, lines * LENS_LINE_PX, cols, &what);
        // The lens draws by the same window.
        let offset = lens::state(h.st(), S).map_or(0, |s| s.offset);
        let page = lens_window(&b.lines, offset, lines * LENS_LINE_PX, cols);
        assert_eq!(lens::window(h.st(), S), page, "{what}");
    }
}

/// Paging with group heads (property, task 10.2): no row is lost or doubled; a head is
/// never the last line of a column while a row follows it (but alone at the start of a
/// column that has no room for the next row); a page on and a page back undo each
/// other; `lens_reveal` keeps the offset while the row is on its page and else gives a
/// page that holds it.
#[test]
fn page_back_and_forward_round_trip_and_heads_keep_their_first_row() {
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    for case in 0..1500 {
        let n = rng.below(300) as usize;
        let tall = rng.below(4) == 0;
        let mut lines: Vec<u8> = (0..n)
            .map(|_| match rng.below(10) {
                9 if tall => 1 + rng.below(3) as u8,
                _ => 1,
            })
            .collect();
        // A head is followed by a row at least.
        for i in 0..n {
            if rng.below(7) == 0 && (i == 0 || lines[i - 1] & LENS_HEAD == 0) {
                lines[i] = 1 | LENS_HEAD;
            }
        }
        let height = rng.below(1100) as u32;
        let cols = 1 + rng.below(4) as usize;
        let what = format!("case {case}: n={n} height={height} cols={cols}");
        let page = |o| lens_window(&lines, o, height, cols);

        let (mut offset, mut starts, mut seen) = (0, vec![], vec![]);
        while offset < n {
            let w = page(offset);
            starts.push(offset);
            for c in &w.cols {
                assert!(c.start < c.end, "{what}: an empty column");
                let last = c.end - 1;
                assert!(
                    lines[last] & LENS_HEAD == 0 || c.end == n || c.len() == 1,
                    "{what}: head {last} ends column {c:?}"
                );
                seen.extend(c.clone());
            }
            offset = w.end;
        }
        assert_eq!(seen, (0..n).collect::<Vec<_>>(), "{what}: lost or doubled");

        for (i, o) in starts.iter().copied().enumerate() {
            let next = lens_page_next(&lines, o, height, cols);
            let back = lens_page_back(&lines, o, height, cols);
            assert_eq!(
                next,
                *starts.get(i + 1).unwrap_or(&o),
                "{what}: next of {o}"
            );
            assert_eq!(back, starts[i.saturating_sub(1)], "{what}: back of {o}");
            if next != o {
                let b = lens_page_back(&lines, next, height, cols);
                assert_eq!(b, o, "{what}: PgDn PgUp from {o}");
            }
            if back != o {
                let f = lens_page_next(&lines, back, height, cols);
                assert_eq!(f, o, "{what}: PgUp PgDn from {o}");
            }
        }
        // From any offset (the rows changed under it) one page gives a page start.
        for _ in 0..8.min(n) {
            let o = rng.below(n as u64) as usize;
            let row = rng.below(n as u64) as usize;
            for to in [
                lens_page_next(&lines, o, height, cols),
                lens_page_back(&lines, o, height, cols),
            ] {
                assert!(to == o || starts.contains(&to), "{what}: {o} -> {to}");
            }
            assert_eq!(
                starts[starts.partition_point(|s| *s <= row) - 1],
                lens_page_start(&lines, row, height, cols),
                "{what}: the page of row {row}"
            );
            let to = lens_reveal(&lines, o, row, height, cols);
            let held = |o: usize| (o..page(o).end).contains(&row);
            assert!(held(to), "{what}: row {row} not shown from {to}");
            assert_eq!(to == o, held(o), "{what}: reveal moved {o} -> {to}");
        }
        assert_eq!(lens_page_back(&lines, n + 9, height, cols), {
            *starts.last().unwrap_or(&0)
        });
    }
}

/// The selection drives the window (§9.1, §12.4): after every movement key the selected
/// row is on the page; `End` selects the last row; `PgDn` then `PgUp` gives the offset
/// back; the offset stays while the selection moves inside the page.
#[test]
fn the_selection_is_always_in_the_window() {
    let mut h = H::new(fixture_f());
    h.press("alt+s l");
    let at = |h: &H| {
        let sel = h.selected(S);
        let rows = h.rows(S);
        rows.iter()
            .position(|r| r.id() == sel)
            .expect("a selection")
    };
    let shown = |h: &H| {
        let (w, at) = (lens::window(h.st(), S), at(h));
        let offset = lens::state(h.st(), S).map_or(0, |s| s.offset);
        assert_eq!(w.cols.first().map(|c| c.start), Some(offset));
        assert!((offset..w.end).contains(&at), "row {at} not in {w:?}");
        offset
    };
    let n = h.rows(S).len();
    assert!(n > 400, "fixture F has rows to page: {n}");
    // Before the window said its room: the page of §9.3.
    assert_eq!(lens::window(h.st(), S).cols.len(), 2);
    // Head, 18 needs-you rows of two lines and the more line are 38 lines: 22 rows in the
    // first column. The second starts inside a group: its first line is the continued
    // head (§9.1), then 39 rows.
    let w = lens::window(h.st(), S);
    assert_eq!((w.cols[0].clone(), w.end), (0..22, 61));
    assert!(w.continued[0].is_none() && w.continued[1].is_some());
    shown(&h);
    // Two columns of 30 lines.
    lens::set_page(&mut h.fx.state, S, 30 * LENS_LINE_PX, 2);
    assert_eq!(shown(&h), 0);

    // `PgDn` to the end, `PgUp` back: the same offsets.
    let mut down = vec![0];
    loop {
        h.press("pagedown");
        let o = shown(&h);
        if Some(&o) == down.last() {
            break;
        }
        down.push(o);
    }
    assert!(down.len() > 2, "{down:?}");
    // (The budget of Needs you follows the room: the rows are counted again.)
    let rows = h.rows(S);
    let last = (0..rows.len()).rfind(|i| rows[*i].id().is_some()).unwrap();
    assert_eq!(at(&h), last, "PgDn on the last page: the last row");
    for o in down.iter().rev().skip(1) {
        h.press("pageup");
        assert_eq!(shown(&h), *o);
    }
    h.press("pageup");
    // `PgUp` on the first page: the first row that can be selected (a fold line here).
    let top = h.rows(S).iter().find_map(LensRow::id);
    assert_eq!((shown(&h), h.selected(S)), (0, top));

    // `End`: the last row, on the last page.
    h.press("end");
    assert_eq!((at(&h), shown(&h)), (last, *down.last().unwrap()));
    // A step inside the page keeps the offset; a step out of it moves the page.
    let o = shown(&h);
    let mut moved = false;
    for _ in 0..70 {
        h.press("k");
        let (to, a) = (shown(&h), at(&h));
        assert!(to == o || a < o, "the offset moved under row {a}");
        moved |= to != o;
    }
    assert!(moved);

    // Any movement key, in any order, with the room changing.
    let keys = [
        "j", "k", "down", "up", "end", "pagedown", "pageup", "shift+j", "shift+k", "l", "h",
        "space",
    ];
    let mut rng = Rng(0xA076_1D64_78BD_642F);
    for i in 0..200 {
        if i % 25 == 0 {
            let (lines, cols) = (1 + rng.below(6) as u32, 1 + rng.below(3) as usize);
            lens::set_page(&mut h.fx.state, S, lines * LENS_LINE_PX, cols);
            shown(&h);
        }
        let k = keys[rng.below(keys.len() as u64) as usize];
        let before = (shown(&h), at(&h));
        h.press(k);
        let after = (shown(&h), at(&h));
        assert!(h.object() == Some(ObjectRef::Lens(S)), "{k} left the lens");
        if before.1 == after.1 && !["pagedown", "pageup", "l", "h"].contains(&k) {
            assert_eq!(
                before.0, after.0,
                "{k}: the offset moved, the selection not"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------
// §9.1, §9.3, §9.4: the view-model (task 10.3)
// ---------------------------------------------------------------------------------------

/// The lens state of `S`, to set what a key would need many presses for.
fn lens_state(h: &mut H) -> &mut lens::LensState {
    let v = &mut h.fx.state.stage_vm.lenses;
    &mut v.iter_mut().find(|(l, _)| *l == S).expect("used").1
}

/// §9.3: `2,000 · 1,760 cloud (cl) · 240 local (lo) · …states…`; right
/// `cloud 12s ago · age = last event`. The counts are the rail's, the age is text of the
/// clock that is given (I22): the same clock, the same value.
#[test]
fn head_wording_at_f_and_f2() {
    for (fx, f2) in [(fixture_f(), false), (fixture_f2(), true)] {
        let mut h = H::new(fx);
        h.fx.state.source_as_of.cloud = Some(h.fx.now - 12);
        h.press("alt+s j k");
        let vm = h.vm(S, false);
        assert_eq!(vm.head.title, "Sessions");
        if f2 {
            assert_eq!(
                vm.head.summary,
                "2,000 · 1,760 cloud (cl) · 240 local (lo) · 42 asks · 23 stuck · 300 review \
                 · 208 moving · 1,427 quiet"
            );
        }
        let rail = h.st().rail.clone();
        let cloud = rail.values().filter(|f| !f.local).count();
        assert_eq!(cloud, if f2 { 1760 } else { 2000 - 1968 });
        let words: Vec<&str> = vm.head.summary.split(" · ").collect();
        assert_eq!(words.len(), 8, "{words:?}");
        assert_eq!(words[0], "2,000");
        assert!(words[1].ends_with(" cloud (cl)") && words[2].ends_with(" local (lo)"));
        // The five state counts with their marks, as the rail has them.
        let states: Vec<(neil_ui::rail::Mark, usize)> = (lens::STATES.iter())
            .map(|s| (s.1, rail.values().filter(|f| f.bucket == s.0).count()))
            .collect();
        assert_eq!(vm.head.states, states);
        assert_eq!(states.iter().map(|s| s.1).sum::<usize>(), 2000);
        assert_eq!(vm.head.right, "cloud 12s ago · age = last event");
        assert_eq!(vm, h.vm(S, false), "no clock but the one given");

        // A repository head carries its five counts; together they are the lens head's.
        lens_state(&mut h).page = lens::Page {
            height: 4000 * LENS_LINE_PX,
            cols: 1,
            ..lens::Page::default()
        };
        // (The head of Needs you has no state counts: its sessions are counted with
        // their groups.)
        let heads: Vec<LensRowVm> = (h.page(S, false).into_iter())
            .filter(|r| r.kind == RowKind::Head && r.counts.is_some())
            .collect();
        assert_eq!(heads.len(), 3);
        for (i, s) in states.iter().enumerate() {
            let n: usize = heads.iter().map(|r| r.counts.unwrap()[i]).sum();
            assert_eq!(n, s.1);
        }
        assert!(heads.iter().all(|r| r.id.is_none() && r.mark.is_none()));
    }
}

/// §9.3: the asks and stuck of a repository are one fold line with its words; the stale
/// sessions are one fold; `l` unfolds, `Space` on the fold marks all in it.
#[test]
fn folds_have_their_words_and_space_marks_the_fold() {
    let mut h = H::new(fixture_f());
    h.press("alt+s j k");
    // Five quiet sessions had no event for 20 days.
    let old = backdate_quiet(&mut h, 5);
    let rows = h.rows(S);
    let folds: Vec<(String, usize)> = (rows.iter())
        .filter_map(|r| match r {
            LensRow::Fold { key, ids, .. } => Some((key.clone(), ids.len())),
            _ => None,
        })
        .collect();
    assert_eq!(
        folds,
        [(lens::STALE_FOLD.to_string(), 5)],
        "one stale fold for every group"
    );
    assert!(h.sessions(S).iter().all(|id| !old.contains(id)));
    // The stale fold is directly under Needs you and its more line, before the groups.
    let at = |key: &str| {
        (rows.iter())
            .position(|r| r.id() == Some(RowId::Fold(key.into())))
            .unwrap()
    };
    let stale = at(lens::STALE_FOLD);
    assert!(matches!(rows[stale - 1], LensRow::More { .. }));
    assert!(matches!(&rows[stale + 1], LensRow::Head { name } if name == "acme/api"));
    let heads = rows[..stale].iter().filter(|r| r.id().is_none()).count();
    assert_eq!(heads, 1, "only the head of Needs you is above it");

    // The words.
    lens_state(&mut h).page = lens::Page {
        height: 4000 * LENS_LINE_PX,
        cols: 1,
        ..lens::Page::default()
    };
    let page = h.page(S, false);
    let fold = |key: &str| {
        (page.iter())
            .find(|r| r.id == Some(RowId::Fold(key.into())))
            .cloned()
            .unwrap()
    };
    let key = lens::STALE_FOLD;
    assert_eq!(fold(key).title, "5 stale · no event for 14d or more");
    assert_eq!(fold(key).kind, RowKind::Fold);

    // `l` unfolds the stale fold, `Space` on it marks all in it, `h` folds it.
    lens_state(&mut h).selected = Some(RowId::Fold(key.into()));
    let n = h.rows(S).len();
    h.press("l");
    assert_eq!(h.rows(S).len(), n + 5);
    assert!(fold_open(&h, key));
    h.press("space");
    assert_eq!(
        h.marks(S).into_iter().collect::<BTreeSet<_>>(),
        old.iter().cloned().collect()
    );
    let vm = h.vm(S, false);
    assert_eq!(vm.marked, 5);
    let page = h.page(S, false);
    let line = (page.iter())
        .find(|r| r.id == Some(RowId::Fold(key.into())))
        .unwrap();
    assert!(line.marked && line.open && line.selected);
    let under: Vec<&LensRowVm> = (page.iter())
        .filter(
            |r| matches!(&r.id, Some(RowId::Object(ObjectRef::Session(id))) if old.contains(id)),
        )
        .collect();
    assert_eq!(under.len(), 5);
    assert!(under.iter().all(|r| r.marked && r.age == "20d"));
    h.press("h");
    assert_eq!(h.rows(S).len(), n);
    assert_eq!(h.marks(S).len(), 5, "a mark of a folded row stays");

    // The seen fold ends its group: the quiet sessions the person has seen since their
    // last change. `l` unfolds it.
    use Is::*;
    let api = "acme/api";
    let mut h = H::new(fleet(&[
        (api, "One", Moving),
        (api, "Two", Seen),
        (api, "Three", Seen),
        (api, "Four", Quiet),
    ]));
    h.press("alt+s");
    lens::set_page(&mut h.fx.state, S, SMALL.0, SMALL.1);
    let rows = h.rows(S);
    let Some(LensRow::Fold { key, ids, open }) = rows.last() else {
        panic!("{rows:?}");
    };
    assert_eq!(
        (key.as_str(), ids.len(), *open),
        ("acme/api/seen", 2, false)
    );
    let line = h.page(S, false).pop().unwrap();
    assert_eq!(line.title, "2 quiet · seen · newest 2d");
    select(&mut h, RowId::Fold("acme/api/seen".into()));
    h.press("l");
    assert_eq!(h.rows(S).len(), rows.len() + 2);
    assert!(fold_open(&h, "acme/api/seen"));
}

fn fold_open(h: &H, key: &str) -> bool {
    h.rows(S)
        .iter()
        .any(|r| matches!(r, LensRow::Fold { key: k, open: true, .. } if k == key))
}

/// `/` in a lens (§12.4, §12.5): the field takes the text, the rows follow it. The words
/// `cloud`, `local`, `opened`, `here` narrow by a fact, any other word like the search of
/// the classic rail. `Enter` goes to the list, `Esc` there clears the filter, and only
/// the next `Esc` leaves the lens. No key of it sends anything.
#[test]
fn the_filter_and_its_words() {
    let mut h = H::new(fixture_f2());
    h.press("alt+s");
    let all = h.rows(S).len();
    assert!(h.press("/").is_empty());
    assert_eq!(h.st().stage_vm.layer, Some(Layer::Find));
    let vm = h.vm(S, false);
    assert!(vm.filter.open && vm.filter.text.is_empty());
    for w in ["cloud", "local", "opened", "here"] {
        assert!(vm.filter.words.contains(&w), "{w}");
    }

    let local = |h: &H, id: &SessionId| h.st().rail[id].local;
    let folded = |h: &H| -> Vec<SessionId> {
        (h.rows(S).iter())
            .flat_map(|r| r.session().into_iter().chain(r.counted()).cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    };
    assert!(h.press("c l o u d").is_empty());
    assert_eq!(h.vm(S, false).filter.text, "cloud");
    let ids = folded(&h);
    assert_eq!(ids.len(), 1760);
    assert!(ids.iter().all(|id| !local(&h, id)));
    assert!(h.vm(S, false).head.summary.starts_with("1,760 of 2,000 · "));
    assert!(h.page(S, false).iter().all(|r| r.place != "lo"));

    // `Down`: to the list. The filter stays, the first row is selected.
    assert!(h.press("down").is_empty());
    assert_eq!(h.st().stage_vm.layer, None);
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    assert_eq!(h.selected(S), lens::first(&h.rows(S)));
    assert!(!h.vm(S, false).filter.open);
    // `Esc` clears the filter; the lens stays.
    assert!(h.press("esc").is_empty());
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    assert_eq!(h.rows(S).len(), all);
    assert_eq!(h.vm(S, false).filter.text, "");

    for w in ["l o c a l", "h e r e"] {
        h.press("/");
        h.press(w);
        let ids = folded(&h);
        assert_eq!(ids.len(), 240, "{w}");
        assert!(ids.iter().all(|id| local(&h, id)));
        h.press("down esc");
    }
    h.press("/");
    h.press("o p e n e d");
    let opened: Vec<SessionId> = h.st().stage.opened.keys().cloned().collect();
    assert!(!opened.is_empty());
    assert_eq!(folded(&h), opened);
    h.press("down esc");

    // A word of the title: its matches are listed, no fold hides one. Two words: both.
    h.press("/");
    h.press("1 0 0 2");
    let rows = h.rows(S);
    assert!(!rows.is_empty() && rows.len() < 40, "{}", rows.len());
    assert!(rows.iter().all(|r| !matches!(r, LensRow::Fold { .. })));
    let titles: Vec<String> = (h.sessions(S).iter())
        .map(|id| h.st().rail[id].title.to_lowercase())
        .collect();
    assert!(titles.iter().any(|t| t == "task 1002"), "{titles:?}");
    h.press("space l o c a l");
    assert_eq!(h.vm(S, false).filter.text, "1002 local");
    assert!(h.sessions(S).iter().all(|id| local(&h, id)));
    h.press("backspace backspace backspace backspace backspace backspace");
    assert_eq!(h.vm(S, false).filter.text, "1002");
    assert_eq!(h.rows(S), rows);
    // `Esc` in the field clears the filter and closes the field; the next leaves.
    h.press("esc");
    assert_eq!(h.st().stage_vm.layer, None);
    assert_eq!(h.rows(S).len(), all);
    assert_eq!(h.vm(S, false).filter.text, "");
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    h.press("esc");
    assert_ne!(h.object(), Some(ObjectRef::Lens(S)));
}

/// `s` cycles the sort and has "last event"; `v` cycles the layout (columns, by state,
/// table). The selected row stays selected.
#[test]
fn sort_has_last_event_and_the_layout_cycles() {
    let mut h = H::new(fixture_f());
    h.press("alt+s j j");
    let by_name = h.rows(S);
    let sel = h.selected(S);
    assert_eq!(h.vm(S, false).sort, Sort::Name);
    assert!(h.press("s").is_empty());
    let vm = h.vm(S, false);
    assert_eq!((vm.sort, vm.sort.word()), (Sort::LastEvent, "last event"));
    assert_eq!(h.selected(S), sel);
    let rows = h.rows(S);
    assert_ne!(rows, by_name);
    assert_eq!(rows.len(), by_name.len());
    // In a repository: the newest event first. Needs you keeps the queue order.
    let mut groups = 0;
    for g in rows.split(|r| matches!(r, LensRow::Head { .. })) {
        let at: Vec<i64> = (g.iter())
            .filter_map(|r| match r {
                LensRow::Object(ObjectRef::Session(id)) => Some(id),
                _ => None,
            })
            .map(|id| h.st().rail[id].last_change)
            .collect();
        assert!(at.windows(2).all(|w| w[0] >= w[1]));
        groups += usize::from(!at.is_empty());
    }
    assert_eq!(groups, 3);
    // The selection is on its page.
    assert!(h.page(S, false).iter().any(|r| r.selected));
    h.press("s");
    assert_eq!(h.vm(S, false).sort, Sort::State);
    assert_eq!(h.vm(S, false).head.order, "by repository · state");
    h.press("s");
    assert_eq!(h.rows(S), by_name);
    assert_eq!(h.vm(S, false).head.order, "by repository · name");

    let mut seen = vec![h.vm(S, false).layout];
    for _ in 0..3 {
        h.press("v");
        seen.push(h.vm(S, false).layout);
    }
    assert_eq!(
        seen,
        [
            Layout::ByRepository,
            Layout::ByState,
            Layout::Table,
            Layout::ByRepository
        ]
    );
    assert_eq!(Layout::ByState.word(), "by state");
    assert_eq!(h.rows(S), by_name, "a full turn of `v` is where it began");
}

/// Marks and bulk acts are equal to the classic layout on the same fixture: the same
/// marked sessions give the same command, for snooze, pin and mute.
#[test]
fn marks_and_bulk_acts_equal_classic() {
    for (keys, classic) in [
        (". down enter", Action::Snooze),
        (". down down enter", Action::TogglePin),
        (". down down down enter", Action::ToggleMute),
    ] {
        let mut h = H::new(fixture_f());
        h.press("alt+s space shift+j shift+j shift+down");
        let marked = h.marks(S);
        assert_eq!(marked.len(), 4);
        let out = h.press(keys);
        let [Cmd::Batch(Batch::Overlay { ids, edit })] = &out[..] else {
            panic!("{keys}: {out:?}");
        };
        assert_eq!(*ids, marked);

        let mut c = H::new(fixture_f());
        c.fx.state.marked = marked.iter().cloned().collect();
        let old = c.classic(classic);
        let [Cmd::Batch(Batch::Overlay { ids: was, edit: e })] = &old[..] else {
            panic!("classic {keys}: {old:?}");
        };
        assert_eq!(e, edit, "{keys}");
        assert_eq!(
            was.iter().collect::<BTreeSet<_>>(),
            ids.iter().collect::<BTreeSet<_>>(),
            "{keys}"
        );
    }
}

/// §9.3, §9.4: the action row. No marks: the keys of the selected row by its `reach`; a
/// watched row has no chip that needs a stream or a send route and no word of one
/// (I19). Marks: `Shift+Down` `Shift+Up` `extend`, `.` with what works on all marked
/// rows, and no queue-order chip.
#[test]
fn the_action_row_follows_reach_and_marks() {
    let labels = |h: &H| -> Vec<String> {
        (h.vm(S, false).actions.iter())
            .map(|a| a.label.clone())
            .collect()
    };
    // F: a hosted row.
    let mut h = H::new(fixture_f());
    h.press("alt+s");
    select_hosted(&mut h);
    let l = labels(&h);
    for w in [
        "open on the stage",
        "go type in it",
        "terminal",
        "snooze",
        "filter",
    ] {
        assert!(l.iter().any(|x| x == w), "{w}: {l:?}");
    }
    // The end of the row, as mockup 12 draws it: `. all actions · , menu · Esc back`
    // (on a page with room for every chip; `the_action_row_fits_its_width` has the fit).
    lens_state(&mut h).page.col_w = 2000;
    let esc = stage::keys::chord_text(&"esc".parse().unwrap());
    let end: Vec<(String, String)> = (h.vm(S, false).actions.iter().rev().take(3))
        .map(|a| (a.keys.join(" "), a.label.clone()))
        .collect();
    let want = [
        (".".to_string(), "all actions".to_string()),
        (",".to_string(), "menu".to_string()),
        (esc, "back".to_string()),
    ];
    assert_eq!(end.into_iter().rev().collect::<Vec<_>>(), want);

    // F2: a watched row.
    let mut h = H::new(fixture_f2());
    h.press("alt+s");
    let Some(RowId::Object(ObjectRef::Session(id))) = h.selected(S) else {
        panic!("a row");
    };
    assert!(h.watched(&id));
    let l = labels(&h);
    assert!(l.iter().any(|x| x == "open on the stage"), "{l:?}");
    assert!(l.iter().any(|x| x == "snooze"), "{l:?}");
    for no in ["live", "tail", "terminal", "type", "send", "reply"] {
        assert!(l.iter().all(|x| !x.contains(no)), "{no}: {l:?}");
    }
    // The row itself: where `cl`, an age, no last line at any width (I19).
    let row = (h.page(S, true).into_iter()).find(|r| r.selected).unwrap();
    assert_eq!((row.place, row.last_line.clone()), ("cl", None));
    assert!(!row.age.is_empty() && row.mark.is_some());

    // Marks of both kinds: a watched and a hosted row.
    let sessions = h.sessions(S);
    let hosted = sessions.iter().position(|id| !h.watched(id)).unwrap();
    h.press("space");
    for _ in 0..hosted {
        h.press("j");
    }
    h.press("space");
    let marked = h.marks(S);
    assert_eq!(marked.len(), 2);
    assert!(h.watched(&marked[0]) != h.watched(&marked[1]));
    let acts = h.vm(S, false).actions;
    let got: Vec<(Vec<&str>, &str)> = (acts.iter())
        .map(|a| {
            (
                a.keys.iter().map(String::as_str).collect(),
                a.label.as_str(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (vec!["shift+down", "shift+up"], "extend"),
            (vec!["."], "snooze, pin, mute 2…"),
            (vec!["a"], "archive 2…"),
            (vec!["esc"], "clear the marks"),
        ]
    );
    // Every key of the row works on all marked rows: none needs a stream.
    let scope = Scope::Lens {
        kind: LensKind::Sessions,
        marks: true,
    };
    for a in &acts {
        for k in &a.keys {
            let act = scope.resolve(&chord(k).0).unwrap_or_else(|| panic!("{k}"));
            assert!(!act.needs.stream && !act.needs.send, "{k}");
        }
    }
}

/// I10 in a lens row: at compact a hosted row gains its last output line, and for a
/// session that asks it is the terminal line above the open question, never the
/// question. A watched row has no last line. Wider than compact no row has one.
#[test]
fn a_compact_row_shows_the_line_above_the_question() {
    for fx in [fixture_f(), fixture_f2()] {
        let mut h = H::new(fx);
        h.press("alt+s j k");
        let s = lens_state(&mut h);
        s.unfolded = ["api/queue", "infra/queue", "web/queue"]
            .map(String::from)
            .into();
        s.page = lens::Page {
            height: 4000 * LENS_LINE_PX,
            cols: 1,
            ..lens::Page::default()
        };
        assert!(h.page(S, false).iter().all(|r| r.last_line.is_none()));
        let (mut asks, mut watched) = (0, 0);
        for r in h.page(S, true) {
            let Some(RowId::Object(ObjectRef::Session(id))) = &r.id else {
                assert_eq!(r.last_line, None);
                continue;
            };
            let m = &h.fx.meta[h.index[id]];
            if m.watched {
                assert_eq!(r.last_line, None, "{id}");
                watched += 1;
            } else if let Some(a) = &m.ask {
                assert_eq!(r.last_line.as_deref(), Some("tests: ok"), "{id}");
                asks += 1;
                for cell in [&r.title, &r.age, r.last_line.as_ref().unwrap()] {
                    assert!(!cell.contains(&a.question), "{id}: {cell}");
                }
            } else {
                assert_eq!(r.last_line.as_deref(), Some("working"), "{id}");
            }
        }
        assert!(asks > 0 && watched > 0);
    }
}

/// 2,000 sessions: the rows are made once for a change and kept; a key and a draw read
/// them. Not a time: the same rows, not made again (`Arc::ptr_eq`).
#[test]
fn the_rows_are_kept_between_keys() {
    let mut h = H::new(fixture_f2());
    h.press("alt+s j");
    let a = lens::built(h.st(), S);
    let b = lens::built(h.st(), S);
    assert!(std::sync::Arc::ptr_eq(&a, &b), "a read makes no rows");
    h.press("j space shift+j");
    assert!(std::sync::Arc::ptr_eq(&a, &lens::built(h.st(), S)));
    // A change of what they are made from makes them again, once.
    select(&mut h, RowId::More);
    h.press("l");
    let c = lens::built(h.st(), S);
    assert!(!std::sync::Arc::ptr_eq(&a, &c));
    assert!(c.rows.len() > a.rows.len());
    let now = h.fx.now;
    std::sync::Arc::make_mut(&mut h.fx.state.rail)
        .values_mut()
        .for_each(|f| f.last_change = now);
    let d = lens::built(h.st(), S);
    assert!(!std::sync::Arc::ptr_eq(&c, &d), "a board read is a change");
    lens::refresh(&mut h.fx.state);
    let e = lens::built(h.st(), S);
    assert!(std::sync::Arc::ptr_eq(&e, &lens::built(h.st(), S)));
}

// ---------------------------------------------------------------------------------------
// Task 10.4: the peek, its 120 ms follow, the lock bar, the confirm, the labels
// ---------------------------------------------------------------------------------------

/// The peek of a hosted row has the lines above its question and no question; a watched
/// row has the facts of its state block and no terminal line (I10, I19); compact has no
/// peek at all.
#[test]
fn the_peek_shows_the_lines_above_the_question_hosted_and_facts_watched() {
    for fx in [fixture_f(), fixture_f2()] {
        let mut h = H::new(fx);
        h.press("alt+s j k");
        let s = lens_state(&mut h);
        s.unfolded = ["api/queue", "infra/queue", "web/queue"]
            .map(String::from)
            .into();
        s.page = lens::Page {
            height: 4000 * LENS_LINE_PX,
            cols: 1,
            ..lens::Page::default()
        };
        let (mut hosted, mut watched) = (0, 0);
        let (mut w, mut a) = (0, 0);
        let some: Vec<SessionId> = (h.sessions(S).into_iter())
            .filter(|id| {
                let m = &h.fx.meta[h.index[id]];
                let (n, take) = if m.watched { (&mut w, 6) } else { (&mut a, 6) };
                *n += 1;
                (m.watched || m.ask.is_some()) && *n <= take
            })
            .collect();
        for id in some {
            let want = RowId::Object(ObjectRef::Session(id.clone()));
            lens_state(&mut h).selected = Some(want.clone());
            let want = &want;
            let vm = h.vm(S, false);
            let peek = vm.peek.expect("a session row has a peek");
            assert_eq!(peek.id.as_ref(), Some(want));
            assert_eq!(vm.selected.as_ref(), Some(want));
            // No detail is loaded: a verdict says nothing it does not know; a row that
            // needs the person has its reason (from the fixed list) and `Enter`.
            assert!(!peek.state.is_empty() && !peek.facts.is_empty());
            let needs = needs_you(&h).contains(&id);
            assert_eq!(!peek.reason.is_empty(), needs, "{id}: {peek:?}");
            assert!(!needs || peek.reason.ends_with("`Enter` shows it on the stage."));
            assert!(peek.changed.is_none() && peek.checks.is_none());
            let m = &h.fx.meta[h.index[&id]];
            if m.watched {
                assert!(peek.lines.is_empty() && !peek.hosted, "{id}");
                let all = format!("{peek:?}").to_lowercase();
                for w in ["live", "tail", "terminal", "last message"] {
                    assert!(!all.contains(w), "{id}: {w}");
                }
                watched += 1;
            } else {
                assert!(peek.hosted);
                if let Some(a) = &m.ask {
                    assert_eq!(peek.lines, ["Compiling demo", "tests: ok"], "{id}");
                    assert!(!format!("{peek:?}").contains(&a.question), "{id}");
                    hosted += 1;
                }
            }
            assert!(h.vm(S, true).peek.is_none());
        }
        assert!(
            hosted > 0 && watched > 0,
            "hosted {hosted} watched {watched}"
        );
    }
}

/// The peek settles on the selection after 120 ms, once per change, and a selection that
/// moves on before that never settles.
#[test]
fn the_peek_follows_the_selection_after_120_ms() {
    let row = || RowId::Object(ObjectRef::Session(SessionId::new()));
    let (a, b, c) = (row(), row(), row());
    let mut f = lens::PeekFollow::default();
    assert_eq!(
        f.observe(Some(&a), 1_000),
        None,
        "the first row shows at once"
    );
    assert_eq!(f.settled(), Some(&a));
    assert_eq!(f.observe(Some(&b), 2_000), Some(120));
    assert_eq!(f.settled(), Some(&a), "skeleton meanwhile");
    assert_eq!(f.observe(Some(&b), 2_050), Some(70));
    assert_eq!(
        f.observe(Some(&c), 2_100),
        Some(120),
        "a new row restarts the wait"
    );
    assert_eq!(f.observe(Some(&c), 2_219), Some(1));
    assert_eq!(f.observe(Some(&c), 2_220), None);
    assert_eq!(f.settled(), Some(&c));
    assert_eq!(f.observe(Some(&c), 9_000), None);
    assert_eq!(f.observe(Some(&a), 9_100), Some(120));
    assert_eq!(
        f.observe(Some(&c), 9_150),
        None,
        "back on the settled row: nothing waits"
    );
}

/// §16: a marked row says `marked`; the archive confirm has the words of §9.3 and the lock
/// bar the three caps of §9.7.
#[test]
fn labels_say_marked_and_a_lens_has_a_lock_bar_and_an_archive_confirm() {
    let mut h = H::new(fixture_f2());
    h.press("alt+s");
    h.press("space");
    let page = h.page(S, false);
    let row = page.iter().find(|r| r.marked).expect("a marked row");
    assert!(lens::row_aria(row).contains("marked"));
    assert!(
        page.iter()
            .filter(|r| !r.marked)
            .all(|r| !lens::row_aria(r).contains("marked"))
    );
    h.press("a");
    let vm = h.vm(S, false);
    let c = vm.confirm.expect("archive asks first");
    assert!(c.text.starts_with("Archive "), "{}", c.text);
    assert_eq!(c.caps.len(), 2);
    assert!(!c.offer, "archive stays red");
    assert!(vm.lock.is_none());
    h.press("esc");
    h.press("x");
    let lock = h
        .vm(S, false)
        .lock
        .expect("a stray text key locks the lens");
    assert!(
        lock.text.starts_with("Keys are off. You typed `x`."),
        "{}",
        lock.text
    );
    assert_eq!(lock.caps, ["esc", "ctrl+z", "ctrl+k"]);
}

// ---------------------------------------------------------------------------------------
// §12.4 pointer (task 10.6) and the scenario replays S10, S16, S25 (§19.1, rubric §2)
// ---------------------------------------------------------------------------------------

const BOX: Pointer = Pointer {
    shift: false,
    double: false,
    on_box: true,
};
const CLICK: Pointer = Pointer {
    shift: false,
    double: false,
    on_box: false,
};
const SHIFT: Pointer = Pointer {
    shift: true,
    double: false,
    on_box: false,
};
const DOUBLE: Pointer = Pointer {
    shift: false,
    double: true,
    on_box: false,
};

/// The cost of keys by rubric §2: a chord with 0 or 1 modifier is 1, with 2 or more 1.5.
fn key_cost(keys: &str) -> f64 {
    keys.split_whitespace()
        .map(|k| match k.matches('+').count() {
            0 | 1 => 1.0,
            _ => 1.5,
        })
        .sum()
}

/// A click is 1, plus 1 when the hand leaves the keyboard for it (`aim`); `Shift`+click
/// follows a click, so the hand is on the pointer already (§19.1).
fn click_cost(aim: bool) -> f64 {
    1.0 + f64::from(u8::from(aim))
}

fn stale_ids(h: &mut H, n: usize) -> Vec<SessionId> {
    // Backdate rows one at a time until the stale fold holds `n` (the queue takes its
    // sessions first, and some quiet rows are not stale for other reasons).
    let fold = |h: &H| {
        (h.rows(S).into_iter())
            .find_map(|r| match r {
                LensRow::Fold { key, ids, .. } if key == lens::STALE_FOLD => Some(ids),
                _ => None,
            })
            .unwrap_or_default()
    };
    for id in h.sessions(S) {
        if fold(h).len() >= n {
            break;
        }
        let now = h.fx.now;
        std::sync::Arc::make_mut(&mut h.fx.state.rail)
            .get_mut(&id)
            .unwrap()
            .last_change = now - 20 * 86_400;
        stage::lens::refresh(&mut h.fx.state);
    }
    fold(h)
}

/// Confirm, then `Ctrl+Enter`: the archive command and one new undo entry.
fn archive_confirmed(h: &mut H, want: &BTreeSet<SessionId>, cost: &mut f64) {
    let undo = h.st().stage_vm.undo.len();
    assert!(h.press("a").is_empty(), "`a` only opens the confirm");
    *cost += key_cost("a");
    let vm = h.vm(S, false);
    let c = vm.confirm.expect("archive asks first");
    assert!(c.text.contains("keep running"), "{}", c.text);
    assert!(
        c.text
            .starts_with(&format!("Archive {} sessions in Neil?", want.len()))
    );
    let out = h.press("ctrl+enter");
    *cost += key_cost("ctrl+enter");
    let [Cmd::Batch(Batch::Archive(ids))] = &out[..] else {
        panic!("{out:?}");
    };
    assert_eq!(&ids.iter().cloned().collect::<BTreeSet<_>>(), want);
    assert_eq!(h.st().stage_vm.undo.len(), undo + 1, "one entry for all");
    assert_eq!(h.st().stage_vm.undo.last().unwrap().act, ActKind::Archived);
    assert!(h.marks(S).is_empty(), "the marks are used up");
}

/// S10 on F: `Alt+S`, click the box of the stale fold (2), `a`, `Ctrl+Enter` = 5.
#[test]
fn s10_replay_archive_the_stale_fold_costs_5() {
    let mut h = H::new(fixture_f());
    h.press("alt+s");
    let old = stale_ids(&mut h, 8);
    // The first board read after the change.
    stage::lens::refresh(&mut h.fx.state);
    let mut cost = key_cost("alt+s");
    let fold = (h.rows(S).into_iter())
        .find_map(|r| match r {
            LensRow::Fold { key, ids, .. } if key == lens::STALE_FOLD => Some((key, ids)),
            _ => None,
        })
        .expect("a stale fold");
    assert_eq!(fold.1.iter().collect::<BTreeSet<_>>(), old.iter().collect());
    let before = h.st().stage_vm.undo.len();
    assert!(h.click(&RowId::Fold(fold.0.clone()), BOX).is_empty());
    cost += click_cost(true);
    assert_eq!(h.marks(S).len(), 8);
    assert_eq!(h.selected(S), Some(RowId::Fold(fold.0)));
    assert_eq!(h.st().stage_vm.undo.len(), before, "a click is no act");
    archive_confirmed(&mut h, &old.into_iter().collect(), &mut cost);
    assert_eq!(cost, 5.0);
}

/// S16 on F: `Alt+S` = 1; the lens is on the stage with its head.
#[test]
fn s16_replay_the_state_mix_costs_1() {
    let mut h = H::new(fixture_f());
    let cost = key_cost("alt+s");
    assert!(h.press("alt+s").is_empty());
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    assert!(
        !h.vm(S, false).head.summary.is_empty(),
        "the state mix is shown"
    );
    assert_eq!(cost, 1.0);
}

/// The first 8 rows of the list are sessions, next to each other (S25 on F2).
fn eight_in_a_row(h: &H) -> (Vec<RowId>, BTreeSet<SessionId>) {
    let rows = h.rows(S);
    let at = rows.iter().position(|r| r.session().is_some()).unwrap();
    let run = &rows[at..at + 8];
    assert!(
        run.iter().all(|r| r.session().is_some()),
        "next to each other"
    );
    (
        run.iter().filter_map(LensRow::id).collect(),
        run.iter().filter_map(|r| r.session().cloned()).collect(),
    )
}

/// S25 on F2: click the first row (2), `Shift`+click the last (1), `a`, `Ctrl+Enter` = 5.
#[test]
fn s25_replay_pointer_range_costs_5() {
    let mut h = H::new(fixture_f2());
    h.press("alt+s");
    let (ids, want) = eight_in_a_row(&h);
    let mut cost = 0.0;
    assert!(h.click(&ids[0], CLICK).is_empty());
    cost += click_cost(true);
    assert!(h.marks(S).is_empty(), "a click only selects");
    assert_eq!(h.selected(S), Some(ids[0].clone()));
    assert!(h.click(&ids[7], SHIFT).is_empty());
    cost += click_cost(false);
    assert_eq!(h.marks(S).into_iter().collect::<BTreeSet<_>>(), want);
    archive_confirmed(&mut h, &want, &mut cost);
    assert_eq!(cost, 5.0);
}

/// S25 with the keyboard only: `Space`, `Shift+Down` × 7, `a`, `Ctrl+Enter` = 10; the
/// same end state as the pointer.
#[test]
fn s25_replay_keyboard_only_costs_10() {
    let mut h = H::new(fixture_f2());
    h.press("alt+s");
    let (_, want) = eight_in_a_row(&h);
    let keys = format!("space{}", " shift+down".repeat(7));
    let mut cost = key_cost(&keys);
    assert!(h.press(&keys).is_empty());
    assert_eq!(h.marks(S).into_iter().collect::<BTreeSet<_>>(), want);
    archive_confirmed(&mut h, &want, &mut cost);
    assert_eq!(cost, 10.0);
}

/// §12.4 pointer: click selects, the box marks and unmarks (a fold's box all in it),
/// `Shift`+click marks the range either way, a double click opens like `Enter`; nothing
/// leaves Neil and archive still wants its confirm.
#[test]
fn the_pointer_selects_marks_ranges_and_opens() {
    let mut h = H::new(fixture_f2());
    h.press("alt+s");
    let rows = h.rows(S);
    let ids: Vec<RowId> = rows
        .iter()
        .filter(|r| r.session().is_some())
        .filter_map(LensRow::id)
        .collect();
    // The box marks and unmarks; the row is selected.
    assert!(h.click(&ids[2], BOX).is_empty());
    assert_eq!(h.marks(S).len(), 1);
    assert_eq!(h.selected(S), Some(ids[2].clone()));
    let page = h.page(S, false);
    let r = page
        .iter()
        .find(|r| r.id.as_ref() == Some(&ids[2]))
        .unwrap();
    assert!(r.marked && lens::row_aria(r).contains("marked"));
    h.click(&ids[2], BOX);
    assert!(h.marks(S).is_empty());
    // A range up from the selection marks both ends and what lies between.
    h.click(&ids[5], CLICK);
    h.click(&ids[3], SHIFT);
    assert_eq!(h.marks(S).len(), 3);
    assert_eq!(h.selected(S), Some(ids[3].clone()));
    // Esc clears the marks (§9.4).
    h.press("esc");
    assert!(h.marks(S).is_empty());
    // A double click opens the row on the stage, as Enter does; Esc comes back to it.
    let out = h.click(&ids[4], DOUBLE);
    assert!(out.is_empty());
    let RowId::Object(o) = ids[4].clone() else {
        panic!()
    };
    assert_eq!(h.object(), Some(o));
    h.press("esc");
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    assert_eq!(h.selected(S), Some(ids[4].clone()));
    // Whatever the pointer did, nothing was sent.
    for p in [CLICK, BOX, SHIFT] {
        assert!(h.click(&ids[1], p).is_empty());
    }
    h.press("esc");
    assert!(h.marks(S).is_empty());
    // A click while the archive confirm is up changes nothing.
    h.click(&ids[0], BOX);
    h.press("a");
    h.click(&ids[1], BOX);
    assert_eq!(h.marks(S).len(), 1);
    assert!(h.vm(S, false).confirm.is_some());
}

/// `Ctrl+Shift+P` puts the lens filter off with the others, and the stale fold reads
/// `ui.stale_days` (§9.3).
#[test]
fn filters_off_clears_the_lens_filter_and_stale_reads_the_config() {
    let mut h = H::new(fixture_f2());
    h.press("alt+s");
    let all = h.rows(S).len();
    h.press("/");
    h.press("c l o u d");
    h.press("enter");
    assert_eq!(h.vm(S, false).filter.text, "cloud");
    assert_ne!(h.rows(S).len(), all);
    h.press("ctrl+shift+p");
    assert!(h.vm(S, false).filter.text.is_empty());
    assert_eq!(h.rows(S).len(), all);
    let days = h.st().stage.stale_days();
    let words = |h: &H| -> Vec<String> {
        (h.page(S, false).iter())
            .filter(|r| r.title.contains("stale — no event for"))
            .map(|r| r.title.clone())
            .collect()
    };
    assert!(
        words(&h)
            .iter()
            .all(|w| w.ends_with(&format!("for {days}d")))
    );
}

// ---------------------------------------------------------------------------------------
// PLAN task 10b.0: the Sessions lens for people (§9.1, §9.3, §12.4, §18, §21.1). Written
// before the code of tasks 10b.2 to 10b.7.
//
// Readings:
// - A title row is closed by default. §21.1 opens title rows by themselves when every
//   row of the list fits its page; the tests of closed rows use a page the list does not
//   fit (`SMALL`).
// - The sessions of Needs you are the queue's asks and stuck sessions, in queue order,
//   then the opened ones.
// ---------------------------------------------------------------------------------------

/// What a session of a made fleet is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Is {
    /// Asks, hosted here.
    AskHere,
    /// Asks on claude.ai.
    AskAway,
    /// A watched ask the person opened: out of the queue, last in Needs you.
    Opened,
    Stuck,
    Moving,
    Review,
    /// Quiet, changed two days ago, never seen.
    Quiet,
    /// Quiet, and seen since its last change: in the seen fold of its group.
    Seen,
    /// Quiet, no event for 20 days: in the stale fold.
    Stale,
    /// Quiet and archived: listed by the filter word `archived` only.
    Archived,
}

/// A page the lists of the made fleets do not fit: one column of 8 lines.
const SMALL: (u32, usize) = (8 * LENS_LINE_PX, 1);

/// A fleet of (repository, title, what it is), in this order; ids `f0000`, `f0001`, …
/// Every second session that can be either is watched.
fn fleet(of: &[(&str, &str, Is)]) -> Fixture {
    let (mut views, mut meta, mut seen) = (vec![], vec![], BTreeMap::new());
    for (n, (repo, title, is)) in of.iter().enumerate() {
        let t = n as i64;
        let (light, here, away, wait, kind) = match is {
            Is::AskHere | Is::AskAway => (
                Light::Red,
                "needs_me",
                "cloud_waiting",
                600 + 60 * t,
                SessionKind::Ask,
            ),
            Is::Opened => (
                Light::Red,
                "needs_me",
                "cloud_waiting",
                3600 + t,
                SessionKind::Opened,
            ),
            Is::Stuck => (
                Light::Yellow,
                "stalled",
                "cloud_failed",
                900 + 60 * t,
                SessionKind::Stuck,
            ),
            Is::Moving => (
                Light::Green,
                "working",
                "cloud_running",
                30 + t,
                SessionKind::Moving,
            ),
            Is::Review => (
                Light::Grey,
                "done",
                "cloud_pr",
                3 * 3600 + t,
                SessionKind::Review,
            ),
            Is::Quiet | Is::Seen | Is::Archived => (
                Light::Grey,
                "done",
                "cloud_done",
                2 * 86_400 + t,
                SessionKind::Quiet,
            ),
            Is::Stale => (
                Light::Grey,
                "done",
                "cloud_done",
                20 * 86_400 + t,
                SessionKind::Quiet,
            ),
        };
        let watched = match is {
            Is::AskHere => false,
            Is::AskAway | Is::Opened => true,
            _ => n % 2 == 1,
        };
        let state = if watched { away } else { here };
        let mut v = base(n, repo, light, state, watched, wait);
        v.title = (*title).into();
        v.archived = *is == Is::Archived;
        if *is == Is::Review {
            v.prs = vec![PrView {
                repo: (*repo).into(),
                number: 100 + n as u64,
                light: Light::Blue,
                stage: "open".into(),
            }];
        }
        if *is == Is::Seen {
            seen.insert(v.facts.id.clone(), NOW - 86_400);
        }
        let ask = matches!(is, Is::AskHere | Is::AskAway).then(|| AskInfo {
            question: format!("Demo question {n}: apply the change?"),
            options: AskOptions::YesNo,
            here: !watched,
            wait,
        });
        views.push(v);
        meta.push(SessionMeta { kind, watched, ask });
    }
    fixture_of(views, meta, &seen)
}

/// The id of session `n` of a made fleet.
fn nth(n: usize) -> SessionId {
    format!("f{n:04}").parse().unwrap()
}

const FLEET_REPOS: [&str; 3] = ["acme/api", "acme/web", "acme/infra"];
/// Titles that meet in a key, and titles that only look alike.
const FLEET_TITLES: [&str; 12] = [
    "Add the CSV import",
    "add the  CSV import.",
    "Fix #479",
    "Fix #480",
    "Fix 479",
    "Fix 480",
    "Deploy",
    "Deploy…",
    "Tidy up",
    "Release notes",
    "",
    "Bump the dependencies",
];
const FLEET_TAILS: [&str; 8] = ["", "", "", " (2)", " (12)", " [3]", " (7) (1)", " (12345)"];
const FLEET_KINDS: [Is; 20] = [
    Is::AskHere,
    Is::AskAway,
    Is::AskAway,
    Is::Opened,
    Is::Stuck,
    Is::Stuck,
    Is::Moving,
    Is::Moving,
    Is::Moving,
    Is::Moving,
    Is::Review,
    Is::Review,
    Is::Quiet,
    Is::Quiet,
    Is::Quiet,
    Is::Seen,
    Is::Seen,
    Is::Stale,
    Is::Stale,
    Is::Archived,
];

/// A seeded fleet of `n` sessions: few titles with and without counters, three
/// repositories, every kind.
fn random_fleet(rng: &mut Rng, n: usize) -> Fixture {
    let pick = |rng: &mut Rng, of: usize| rng.below(of as u64) as usize;
    let made: Vec<(&str, String, Is)> = (0..n)
        .map(|_| {
            let title = FLEET_TITLES[pick(rng, FLEET_TITLES.len())];
            let tail = FLEET_TAILS[pick(rng, FLEET_TAILS.len())];
            let repo = FLEET_REPOS[pick(rng, FLEET_REPOS.len())];
            let is = FLEET_KINDS[pick(rng, FLEET_KINDS.len())];
            (repo, format!("{title}{tail}"), is)
        })
        .collect();
    let of: Vec<(&str, &str, Is)> = made.iter().map(|m| (m.0, m.1.as_str(), m.2)).collect();
    fleet(&of)
}

/// The sessions of Needs you by the queue: its asks and stuck sessions in queue order,
/// then the opened ones.
fn needs_you(h: &H) -> Vec<SessionId> {
    let q = &h.st().stage.queue;
    let mut ids: Vec<SessionId> = (q.items.iter())
        .filter_map(|i| match ObjectRef::of_item(&i.key) {
            Some(ObjectRef::Session(id)) => Some(id),
            _ => None,
        })
        .collect();
    let opened = h.st().stage.opened.keys();
    let late: Vec<SessionId> = opened.filter(|id| !ids.contains(id)).cloned().collect();
    ids.extend(late);
    ids
}

/// The filter of the Sessions lens is `text`, the keyboard is on the list.
fn set_filter(h: &mut H, text: &str) {
    if !seen_state(h).filter.text.is_empty() {
        h.press("esc");
    }
    assert_eq!(seen_state(h).filter.text, "", "`Esc` clears the filter");
    if text.is_empty() {
        return;
    }
    h.press("/");
    for c in text.chars() {
        match c {
            ' ' => h.press("space"),
            c => h.press(&c.to_string()),
        };
    }
    h.press("down");
    assert_eq!(h.st().stage_vm.layer, None, "`Down` goes to the list");
    assert_eq!(seen_state(h).filter.text, text);
}

/// The state of the Sessions lens; the state of a lens that was never used before it has one.
fn seen_state(h: &H) -> lens::LensState {
    lens::state(h.st(), S).cloned().unwrap_or_default()
}

/// Selects row `id` of the Sessions lens, as a click on it would.
fn select(h: &mut H, id: RowId) {
    // A lens that was never used has no state yet: a step gives it one.
    if lens::state(h.st(), S).is_none() {
        h.press("j k");
    }
    lens_state(h).selected = Some(id);
    lens::refresh(&mut h.fx.state);
}

/// The rows of the group `name`: from the row after its head to the next head.
fn group_rows(rows: &[LensRow], name: &str) -> Vec<LensRow> {
    let head = |r: &LensRow| matches!(r, LensRow::Head { .. });
    let at = (rows.iter())
        .position(|r| matches!(r, LensRow::Head { name: n } if n == name))
        .unwrap_or_else(|| panic!("no group {name:?}"));
    let rest = &rows[at + 1..];
    rest[..rest.iter().position(head).unwrap_or(rest.len())].to_vec()
}

/// Equal keys, one row inside a group, and only then (§9.3), on the rows as they are:
/// no key is on two rows of a group (a title row, a session row); a title row has two
/// sessions or more, all of its group and its key, and its key is not empty; its `× n` is
/// the number of its sessions; an open one is followed by its sessions as member rows.
/// The rows of a fold are no rows of the group. Returns the title rows.
fn titles_hold(h: &H, filtered: bool, what: &str) -> Vec<TitleId> {
    let (rows, rail) = (h.rows(S), h.st().rail.clone());
    let key = |id: &SessionId| title_key(&rail[id].title);
    let (mut group, mut keys, mut titles) = (String::new(), BTreeSet::new(), vec![]);
    let mut i = 0;
    while i < rows.len() {
        let mut skip = 0;
        match &rows[i] {
            LensRow::Head { name } => {
                group = name.clone();
                keys.clear();
            }
            LensRow::Title {
                id, ids, of, open, ..
            } => {
                assert_eq!(id.group, group, "{what}: {id:?}");
                assert!(!id.key.is_empty(), "{what}: an empty key is no title row");
                assert!(ids.len() >= 2, "{what}: {id:?} stands for {ids:?}");
                assert!(*of >= ids.len(), "{what}: {id:?}");
                assert!(filtered || *of == ids.len(), "{what}: {id:?} × n");
                for s in ids {
                    assert_eq!(key(s), id.key, "{what}: {s} in {id:?}");
                    assert_eq!(rail[s].repo_full, group, "{what}: {s} of another group");
                }
                assert!(keys.insert(id.key.clone()), "{what}: {id:?} twice");
                if *open {
                    let members: Vec<LensRow> = (ids.iter())
                        .map(|s| LensRow::Member {
                            id: s.clone(),
                            of: RowId::Title(id.clone()),
                        })
                        .collect();
                    let next = &rows[i + 1..(i + 1 + ids.len()).min(rows.len())];
                    assert_eq!(next, members, "{what}: the members of {id:?}");
                    skip = ids.len();
                }
                titles.push(id.clone());
            }
            LensRow::Object(ObjectRef::Session(id)) => {
                let k = key(id);
                assert!(
                    k.is_empty() || keys.insert(k.clone()),
                    "{what}: {id} has the key {k:?} of a row above it in {group:?}"
                );
            }
            LensRow::Fold {
                ids, open: true, ..
            } => skip = ids.len(),
            LensRow::Parent {
                children,
                subagents,
                open: true,
                ..
            } => skip = children.len() + subagents,
            _ => {}
        }
        i += 1 + skip;
    }
    titles
}

/// `title_key_groups_equal_titles_only` (§9.3, §18): the key of a title, and the rows it
/// makes. Two titles are one row inside a group when their keys are equal, and only then.
#[test]
fn title_key_groups_equal_titles_only() {
    // The key: counters go, `#n` and a bare number stay; one "." or "…" goes; lower
    // case; white space runs are one blank.
    for (title, key) in [
        ("Add the CSV import (12)", "add the csv import"),
        ("Add the CSV import (7)", "add the csv import"),
        ("  add the\t CSV   import [3] (2) ", "add the csv import"),
        ("Add the CSV import.", "add the csv import"),
        ("Add the CSV import…", "add the csv import"),
        ("Add the CSV import (1234)", "add the csv import"),
        ("Add the CSV import (12345)", "add the csv import (12345)"),
        ("Add the CSV import ()", "add the csv import ()"),
        ("Add the CSV import (v2)", "add the csv import (v2)"),
        ("Add the CSV import (2", "add the csv import (2"),
        ("Add the CSV import 2)", "add the csv import 2)"),
        ("Add the CSV import (2]", "add the csv import (2]"),
        ("Fix #479", "fix #479"),
        ("Fix #480", "fix #480"),
        ("Fix 479", "fix 479"),
        ("Fix 480", "fix 480"),
        ("Fix #479 (3)", "fix #479"),
        ("479", "479"),
        ("v1.2", "v1.2"),
        ("(3)", ""),
        ("[12] (3)", ""),
        ("…", ""),
        ("   ", ""),
        ("", ""),
        // Reading (`stage::title_key`): the steps run until the text stays, so the key
        // of a key is the key.
        ("Tidy up (3).", "tidy up"),
        ("Wait...", "wait"),
    ] {
        assert_eq!(title_key(title), key, "{title:?}");
    }
    assert_ne!(title_key("Fix #479"), title_key("Fix #480"));
    assert_eq!(
        without_counters(" Add the CSV import (12) [3] "),
        "Add the CSV import"
    );
    assert_eq!(without_counters("Fix #479."), "Fix #479.");

    let parts = [
        "Add", "the", "CSV", "import", "Fix", "#479", "479", "É", "ß", " ", "  ", "\t", ".", "…",
        "(12)", "[7]", "(1234)", "(12345)", "()", "[x]", "(", ")", "]", "v2",
    ];
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for case in 0..4000 {
        let n = rng.below(9);
        let title: String = (0..n)
            .map(|_| parts[rng.below(parts.len() as u64) as usize])
            .collect::<Vec<_>>()
            .join(if case % 2 == 0 { " " } else { "" });
        let key = title_key(&title);
        let what = format!("case {case}: {title:?} -> {key:?}");
        assert_eq!(title_key(&key), key, "{what}: not idempotent");
        assert_eq!(key, key.to_lowercase(), "{what}");
        assert_eq!(
            key,
            key.split_whitespace().collect::<Vec<_>>().join(" "),
            "{what}"
        );
        // A counter at the end changes nothing, however many; `#n` and a number do.
        let n = rng.below(10_000);
        for tail in [
            format!(" ({n})"),
            format!("[{n}]"),
            format!(" ({n}) [{n}]  "),
        ] {
            assert_eq!(title_key(&format!("{title}{tail}")), key, "{what} {tail:?}");
        }
        for tail in [format!(" #{n}"), format!(" {n}"), format!(" ({n}0000)")] {
            assert_ne!(title_key(&format!("{title}{tail}")), key, "{what} {tail:?}");
        }
        // The title a title row shows keeps its case and loses its counters only.
        let shown = without_counters(&title);
        assert_eq!(title_key(shown), key, "{what}");
        assert!(title.trim().starts_with(shown), "{what}: {shown:?}");
    }

    // The rows. `api`: four sessions of one key (one more asks: it is in Needs you);
    // titles that only look alike; two empty keys; one alone; two stale and two seen ones
    // with one key each. `web`: the key of `api` once, and one pair.
    use Is::*;
    let (api, web) = ("acme/api", "acme/web");
    let mut h = H::new(fleet(&[
        (api, "Add the CSV import (12)", Moving),
        (api, "Add the CSV import (7)", Review),
        (api, "add the  CSV import.", Quiet),
        (api, "Add the CSV import [3] (2)", Moving),
        (api, "Add the CSV import (99)", AskHere),
        (api, "Fix #479", Moving),
        (api, "Fix #480", Moving),
        (api, "Fix 479", Moving),
        (api, "Fix 480", Moving),
        (api, "(3)", Moving),
        (api, "[12]", Moving),
        (api, "Solo task (2)", Moving),
        (api, "Old thing", Stale),
        (api, "Old thing (2)", Stale),
        (api, "Seen thing", Seen),
        (api, "Seen thing (2)", Seen),
        (web, "Add the CSV import", Moving),
        (web, "Deploy", Moving),
        (web, "Deploy (2)", Quiet),
    ]));
    h.press("alt+s");
    lens::set_page(&mut h.fx.state, S, SMALL.0, SMALL.1);
    let titles = titles_hold(&h, false, "the made fleet");
    let csv = TitleId {
        group: "acme/api".into(),
        key: "add the csv import".into(),
    };
    let deploy = TitleId {
        group: "acme/web".into(),
        key: "deploy".into(),
    };
    assert_eq!(titles, [csv.clone(), deploy.clone()]);
    let set = |v: &[usize]| v.iter().map(|n| nth(*n)).collect::<BTreeSet<_>>();
    let rows = group_rows(&h.rows(S), "acme/api");
    let mut alone = BTreeSet::new();
    for r in &rows {
        match r {
            LensRow::Title {
                id,
                ids,
                of,
                above,
                open,
            } => {
                assert_eq!(id, &csv);
                assert_eq!(
                    ids.iter().cloned().collect::<BTreeSet<_>>(),
                    set(&[0, 1, 2, 3])
                );
                assert_eq!(
                    (*of, *above, *open),
                    (4, 1, false),
                    "4 sessions · +1 in Needs you · closed"
                );
            }
            LensRow::Object(ObjectRef::Session(id)) => assert!(alone.insert(id.clone())),
            LensRow::Fold { .. } => {}
            r => panic!("in api: {r:?}"),
        }
    }
    assert_eq!(alone, set(&[5, 6, 7, 8, 9, 10, 11]), "one row each");
    // The seen fold ends the group; the stale sessions are in the one stale fold.
    let Some(LensRow::Fold { ids, open, .. }) = rows.last() else {
        panic!("api ends with {:?}", rows.last());
    };
    assert_eq!(
        (ids.iter().cloned().collect(), *open),
        (set(&[14, 15]), false)
    );
    let folds = rows.iter().filter(|r| matches!(r, LensRow::Fold { .. }));
    assert_eq!(folds.count(), 1, "the stale fold is no fold of a group");
    let stale = (h.rows(S).into_iter())
        .find_map(|r| match r {
            LensRow::Fold { key, ids, .. } if key == lens::STALE_FOLD => Some(ids),
            _ => None,
        })
        .expect("the stale fold");
    assert_eq!(stale.into_iter().collect::<BTreeSet<_>>(), set(&[12, 13]));
    // Never across two groups (§21.1): the same key in `web` is a session row.
    let rows = group_rows(&h.rows(S), "acme/web");
    assert!(rows.contains(&LensRow::Object(ObjectRef::Session(nth(16)))));
    assert!(
        rows.iter()
            .any(|r| matches!(r, LensRow::Title { id, ids, .. }
        if *id == deploy && ids.len() == 2))
    );
    assert_eq!(rows.len(), 2);

    // With a filter the row counts what matches: `× 3 of 4` (one is quiet); one match is
    // a session row.
    set_filter(&mut h, "import");
    let found = (h.rows(S).into_iter())
        .find_map(|r| match r {
            LensRow::Title { id, ids, of, .. } if id == csv => Some((ids.len(), of)),
            _ => None,
        })
        .expect("the title row under a filter");
    assert_eq!(found, (4, 4));
    titles_hold(&h, true, "filter import");
    set_filter(&mut h, "import moving");
    titles_hold(&h, true, "filter import moving");
    let rows = h.rows(S);
    assert!(
        rows.iter()
            .any(|r| matches!(r, LensRow::Title { id, ids, of, .. }
        if *id == csv && ids.len() == 2 && *of == 4))
    );
    assert!(rows.contains(&LensRow::Object(ObjectRef::Session(nth(16)))));
    set_filter(&mut h, "");

    // The property, over seeded fleets: with every sort and layout, and title rows open.
    let mut rng = Rng(0x0123_4567_89AB_CDEF);
    let mut seen_titles = 0;
    for case in 0..60 {
        let n = 20 + rng.below(140) as usize;
        let mut h = H::new(random_fleet(&mut rng, n));
        h.press("alt+s");
        lens::set_page(&mut h.fx.state, S, SMALL.0, SMALL.1);
        let closed = titles_hold(&h, false, &format!("fleet {case}"));
        seen_titles += closed.len();
        for (k, id) in closed.iter().enumerate() {
            // Open every second one, by `l`.
            if k % 2 == 0 {
                select(&mut h, RowId::Title(id.clone()));
                h.press("l");
            }
        }
        for keys in ["s", "v", "s v", "v"] {
            h.press(keys);
            let what = format!("fleet {case} after {keys:?}");
            let layout = seen_state(&h).layout;
            if layout == Layout::ByState {
                // Groups are states there; the title rows are inside each.
                continue;
            }
            let now = titles_hold(&h, false, &what);
            let (a, b): (BTreeSet<_>, BTreeSet<_>) =
                (now.iter().collect(), closed.iter().collect());
            assert_eq!(a, b, "{what}: a sort or a layout made or lost a title row");
        }
    }
    assert!(
        seen_titles > 200,
        "the fleets have title rows: {seen_titles}"
    );
}

/// The sessions of the rows: each row that is one session, and the sessions behind the
/// count of each closed row. Panics when a session is on two lines, behind two counts,
/// or on a line and behind a count; when an open row is not followed by its sessions.
fn listed(rows: &[LensRow], what: &str) -> BTreeSet<SessionId> {
    let (mut own, mut behind) = (BTreeSet::new(), BTreeSet::new());
    let follow = |i: usize, ids: &[SessionId]| {
        let next = &rows[(i + 1).min(rows.len())..(i + 1 + ids.len()).min(rows.len())];
        let next: Vec<Option<&SessionId>> = next.iter().map(LensRow::session).collect();
        let want: Vec<Option<&SessionId>> = ids.iter().map(Some).collect();
        assert_eq!(
            next, want,
            "{what}: row {i} is open, its sessions follow it"
        );
    };
    for (i, r) in rows.iter().enumerate() {
        if let Some(id) = r.session() {
            assert!(own.insert(id.clone()), "{what}: {id} is on two lines");
        }
        let (ids, open) = match r {
            LensRow::Fold { ids, open, .. } | LensRow::Title { ids, open, .. } => (ids, *open),
            // The subagents of an open parent row are lines before its children; they
            // are no sessions, so no count of sessions has them.
            LensRow::Parent {
                children,
                subagents,
                open,
                ..
            } => {
                assert!(
                    children.len() + subagents > 0,
                    "{what}: row {i} counts nothing"
                );
                if *open {
                    let lines = &rows[i + 1..i + 1 + subagents];
                    assert!(
                        lines.iter().all(|r| matches!(r, LensRow::Subagent { .. })),
                        "{what}: the subagents of row {i} follow it"
                    );
                    follow(i + subagents, children);
                } else {
                    for id in children {
                        assert!(
                            behind.insert(id.clone()),
                            "{what}: {id} is behind two counts"
                        );
                    }
                }
                continue;
            }
            LensRow::More { ids } | LensRow::Folded { ids, .. } => (ids, false),
            LensRow::Object(ObjectRef::Session(_))
            | LensRow::NeedsYou(_)
            | LensRow::Member { .. }
            | LensRow::Subagent { .. }
            | LensRow::Outside { .. }
            | LensRow::Head { .. } => continue,
            LensRow::Object(o) => panic!("{what}: {o:?} in the Sessions lens"),
            r @ (LensRow::Queued { .. } | LensRow::Handled(_)) => {
                panic!("{what}: {r:?} in the Sessions lens")
            }
        };
        assert!(!ids.is_empty(), "{what}: row {i} counts nothing");
        if open {
            follow(i, ids);
        } else {
            for id in ids {
                assert!(
                    behind.insert(id.clone()),
                    "{what}: {id} is behind two counts"
                );
            }
        }
    }
    let both: Vec<_> = own.intersection(&behind).collect();
    assert!(
        both.is_empty(),
        "{what}: on a line and behind a count: {both:?}"
    );
    own.extend(behind);
    own
}

/// `every_session_is_on_one_line_or_behind_one_count` (§9.3 "A session is listed once",
/// §18; with I16): over seeded fleets, filters, folds, sorts, layouts and pages, every
/// session the filter keeps is on one line of its own or behind exactly one count (a
/// title row, a fold, the more line, a closed parent row), and the sum is the count of
/// the head. With no filter that is every session that is not archived, and Needs you
/// holds what the queue counts as asks, stuck and opened.
#[test]
fn every_session_is_on_one_line_or_behind_one_count() {
    use neil_ui::rail::Bucket;
    let mut rng = Rng(0x6A09_E667_F3BC_C908);
    let (mut titles, mut folds, mut more) = (0, 0, 0);
    for case in 0..80 {
        let n = match case % 8 {
            0 => rng.below(6) as usize,
            _ => 10 + rng.below(190) as usize,
        };
        let mut h = H::new(random_fleet(&mut rng, n));
        h.press("alt+s");
        let rail = h.st().rail.clone();
        let all: BTreeSet<SessionId> = h.fx.views.iter().map(|v| v.facts.id.clone()).collect();
        let kept = |keep: &dyn Fn(&neil_ui::rail::Fact) -> bool| -> BTreeSet<SessionId> {
            (all.iter().filter(|id| keep(&rail[*id])).cloned()).collect()
        };
        let live = kept(&|f| !f.archived);
        let mut filter = "";
        for step in 0..14 {
            let op = if step == 0 { 0 } else { 1 + rng.below(9) };
            let what = format!("fleet {case} (n={n}), step {step}, op {op}, filter {filter:?}");
            match op {
                0 => {}
                1 => {
                    let lines = 6 + rng.below(40) as u32;
                    let cols = 1 + rng.below(2) as usize;
                    lens::set_page(&mut h.fx.state, S, lines * LENS_LINE_PX, cols);
                }
                2 => {
                    let words = [
                        "",
                        "",
                        "cloud",
                        "local",
                        "archived",
                        "needs",
                        "quiet",
                        "stale",
                        "import",
                        "api",
                        "fix cloud",
                        "deploy quiet",
                    ];
                    filter = words[rng.below(words.len() as u64) as usize];
                    set_filter(&mut h, filter);
                }
                3 => drop(h.press("s")),
                4 => drop(h.press("v")),
                5 | 6 => {
                    // A row with a count: fold it or unfold it.
                    let rows: Vec<RowId> = (h.rows(S).iter())
                        .filter(|r| !matches!(r, LensRow::Head { .. }) && r.session().is_none())
                        .filter_map(LensRow::id)
                        .collect();
                    if !rows.is_empty() {
                        select(&mut h, rows[rng.below(rows.len() as u64) as usize].clone());
                        h.press(if op == 5 { "l" } else { "h" });
                    }
                }
                7 => drop(h.press("j j j l")),
                8 => drop(h.press("end k h")),
                _ => drop(h.press("pagedown l pageup")),
            }
            // `c` folds the group of the row, or unfolds a folded head (§12.4).
            if step % 4 == 3 {
                h.press("c");
            }
            assert_eq!(
                h.object(),
                Some(ObjectRef::Lens(S)),
                "{what}: left the lens"
            );
            let b = lens::built(h.st(), S);
            let got = listed(&b.rows, &what);
            for r in &b.rows {
                titles += usize::from(matches!(r, LensRow::Title { .. }));
                folds += usize::from(matches!(r, LensRow::Fold { .. }));
                more += usize::from(matches!(r, LensRow::More { .. }));
            }
            // The sum is the count of the head.
            assert_eq!(got.len(), b.totals.shown, "{what}: the sum and the head");
            assert_eq!(b.totals.all, live.len(), "{what}");
            let head = h.vm(S, false).head.summary;
            let want = match filter {
                // Under 1,000 sessions: no digit groups.
                "" => format!("{} · ", live.len()),
                _ => format!("{} of {} · ", got.len(), live.len()),
            };
            assert!(head.starts_with(&want), "{what}: {head:?}, not {want:?}");
            // What the filter keeps (§9.3 "Filter").
            let needs = |f: &neil_ui::rail::Fact| matches!(f.bucket, Bucket::Needs | Bucket::Stuck);
            let want = match filter {
                "" => Some(live.clone()),
                "cloud" => Some(kept(&|f| !f.archived && !f.local)),
                "local" => Some(kept(&|f| !f.archived && f.local)),
                "archived" => Some(kept(&|f| f.archived)),
                "needs" => Some(kept(&|f| !f.archived && needs(f))),
                "quiet" => Some(kept(&|f| !f.archived && f.bucket == Bucket::Quiet)),
                _ => None,
            };
            match want {
                Some(want) => assert_eq!(got, want, "{what}: what is listed"),
                None => assert!(got.is_subset(&live), "{what}: an archived session"),
            }
            // I16: Needs you is the queue's asks and stuck sessions and the opened ones.
            if filter.is_empty() {
                let q = h.st().stage.queue.counts;
                assert_eq!(b.totals.all, q.sessions, "{what}: the head and the queue");
                let part: Vec<SessionId> = (b.rows.iter())
                    .flat_map(|r| match r {
                        LensRow::NeedsYou(id) => vec![id.clone()],
                        LensRow::More { ids } => ids.clone(),
                        _ => vec![],
                    })
                    .collect();
                assert_eq!(part, needs_you(&h), "{what}: Needs you, in queue order");
                assert_eq!(part.len(), q.asks + q.stuck + q.opened, "{what}");
            }
        }
    }
    assert!(
        titles > 100 && folds > 100 && more > 10,
        "the fleets have title rows, folds and more lines: {titles} {folds} {more}"
    );
}

/// `needs_you_is_first_open_and_within_its_budget` (§9.3 parts 1 to 3, "Budget of Needs
/// you"; §21.1): Needs you is the first part and is open; it shows floor((lines − 3) / 2)
/// rows with two columns and floor((lines / 2 − 3) / 2), at least 3, with one; the rest is
/// behind `+n more need you · oldest …`; the stale fold is directly after; so the first
/// group head is on the first page. `l` on the more line lifts the budget until the lens
/// closes.
#[test]
fn needs_you_is_first_open_and_within_its_budget() {
    // The numbers of §9.3: 900 high is 33 lines, 1080 high is 40.
    assert_eq!(lens::needs_budget(33, 2), 15);
    assert_eq!(lens::needs_budget(40, 2), 18);
    assert_eq!(lens::needs_budget(33, 1), 6);
    assert_eq!(lens::needs_budget(40, 1), 8);
    assert_eq!(lens::needs_budget(10, 1), 3, "at least 3 with one column");
    assert_eq!(lens::needs_budget(0, 1), 3);
    assert_eq!(lens::needs_budget(2, 2), 0);

    let mut h = H::new(fixture_f());
    h.press("alt+s");
    // Five quiet sessions had no event for 20 days: the stale fold.
    let old: Vec<SessionId> = (h.fx.views.iter().zip(&h.fx.meta))
        .filter(|(_, m)| m.kind == SessionKind::Quiet)
        .map(|(v, _)| v.facts.id.clone())
        .take(5)
        .collect();
    for id in &old {
        let rail = std::sync::Arc::make_mut(&mut h.fx.state.rail);
        rail.get_mut(id).unwrap().last_change = NOW - 20 * 86_400;
    }
    lens::refresh(&mut h.fx.state);
    let needs = needs_you(&h);
    assert_eq!(needs.len(), 40 + 23 + 2, "F: 40 asks, 23 stuck, 2 opened");
    let opened: Vec<SessionId> = h.st().stage.opened.keys().cloned().collect();
    assert_eq!(needs[63..], opened[..], "opened sessions are last");

    // The parts of the list before the first group, and where that group's head is.
    struct Top {
        shown: Vec<SessionId>,
        more: Vec<SessionId>,
        /// The row of the first group head.
        group: usize,
    }
    let top = |h: &H, what: &str| -> Top {
        let rows = h.rows(S);
        assert_eq!(
            rows.first(),
            Some(&LensRow::Head {
                name: lens::NEEDS_YOU.into()
            }),
            "{what}: Needs you is part 1"
        );
        let mut at = 1;
        let mut shown = vec![];
        while let Some(LensRow::NeedsYou(id)) = rows.get(at) {
            shown.push(id.clone());
            at += 1;
        }
        let mut more = vec![];
        if let Some(LensRow::More { ids }) = rows.get(at) {
            more = ids.clone();
            at += 1;
        }
        // The stale fold is directly after, closed.
        let Some(LensRow::Fold { key, ids, open }) = rows.get(at) else {
            panic!("{what}: row {at} is {:?}, not the stale fold", rows.get(at));
        };
        assert_eq!((key.as_str(), *open), (lens::STALE_FOLD, false), "{what}");
        assert_eq!(
            ids.iter().collect::<BTreeSet<_>>(),
            old.iter().collect(),
            "{what}"
        );
        let group = at + 1;
        assert!(
            matches!(rows.get(group), Some(LensRow::Head { name }) if name != lens::NEEDS_YOU),
            "{what}: row {group} is {:?}, not a group head",
            rows.get(group)
        );
        // No session of Needs you is listed again below.
        let below: BTreeSet<&SessionId> = (rows[group..].iter())
            .flat_map(|r| r.session().into_iter().chain(r.counted()))
            .collect();
        assert!(needs.iter().all(|id| !below.contains(id)), "{what}");
        Top { shown, more, group }
    };

    for (lines, cols, budget) in [(33, 2, 15), (40, 2, 18), (33, 1, 6), (40, 1, 8), (9, 1, 3)] {
        let what = format!("{cols} columns of {lines} lines");
        lens::set_page(&mut h.fx.state, S, lines * LENS_LINE_PX, cols);
        let t = top(&h, &what);
        assert_eq!(t.shown.len(), budget, "{what}: the budget");
        assert_eq!(t.shown[..], needs[..budget], "{what}: queue order");
        assert_eq!(
            t.more[..],
            needs[budget..],
            "{what}: the rest is behind the more line"
        );
        // The lens opens on the first row of Needs you (§9.1).
        let first = RowId::Object(ObjectRef::Session(needs[0].clone()));
        assert_eq!(h.selected(S), Some(first), "{what}");
        // Head, rows of two lines, the more line and the stale fold: within the first
        // column with two columns, within half of it with one (but 3 rows at least).
        let b = lens::built(h.st(), S);
        let used: u32 = b.lines[..t.group].iter().map(|l| u32::from(l & 3)).sum();
        assert_eq!(used as usize, 2 * budget + 3, "{what}");
        if cols == 2 {
            assert!(used <= lines, "{what}: Needs you is over the first column");
        } else if budget > 3 {
            assert!(
                used <= lines / 2,
                "{what}: Needs you is over half the column"
            );
        }
        // So the first group head is on the first page (but where "at least 3" rows are
        // more than half of a short column).
        let w = lens::window(h.st(), S);
        assert_eq!(seen_state(&h).offset, 0, "{what}");
        if cols == 2 || budget > 3 {
            assert!(
                t.group < w.end,
                "{what}: the first group head is on page {w:?}"
            );
        }
        // The more line says how many and how old.
        let line = (h.page(S, false).into_iter())
            .find(|r| r.id == Some(RowId::More))
            .unwrap_or_else(|| panic!("{what}: the more line is on the first page"));
        let words = format!("+{} more need you · oldest ", 65 - budget);
        assert!(line.title.starts_with(&words), "{what}: {:?}", line.title);
    }

    // `l` on the more line lifts the budget: every row, no more line; the stale fold
    // stays directly after. It stays lifted when the room changes.
    lens::set_page(&mut h.fx.state, S, 33 * LENS_LINE_PX, 2);
    select(&mut h, RowId::More);
    assert!(h.press("l").is_empty());
    assert!(seen_state(&h).budget_lifted);
    let t = top(&h, "lifted");
    assert_eq!((t.shown[..].to_vec(), t.more.len()), (needs.clone(), 0));
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    lens::set_page(&mut h.fx.state, S, 40 * LENS_LINE_PX, 1);
    assert_eq!(top(&h, "lifted, another page").shown.len(), 65);
    // Until the lens closes: opened again, it is within its budget.
    h.press("alt+g alt+s");
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    assert!(!seen_state(&h).budget_lifted);
    assert_eq!(top(&h, "opened again").shown.len(), 8);

    // Within the budget there is no more line; with nothing stale there is no stale fold;
    // with nothing that needs the person there is no Needs you.
    use Is::*;
    let api = "acme/api";
    let mut h = H::new(fleet(&[
        (api, "One", AskHere),
        (api, "Two", Stuck),
        (api, "Three", Moving),
    ]));
    h.press("alt+s");
    let rows = h.rows(S);
    assert_eq!(
        rows[..4],
        [
            LensRow::Head {
                name: lens::NEEDS_YOU.into()
            },
            LensRow::NeedsYou(nth(0)),
            LensRow::NeedsYou(nth(1)),
            LensRow::Head {
                name: "acme/api".into()
            },
        ]
    );
    assert_eq!(rows[4..], [LensRow::Object(ObjectRef::Session(nth(2)))]);
    let mut h = H::new(fleet(&[(api, "Three", Moving)]));
    h.press("alt+s");
    assert_eq!(
        h.rows(S),
        [
            LensRow::Head {
                name: "acme/api".into()
            },
            LensRow::Object(ObjectRef::Session(nth(0)))
        ]
    );
}

/// `title_row_enter_only_unfolds` (§9.3, §12.4, §14.1): `Enter`, `l` and a double click on
/// a title row unfold it and select its first session; they never open a session. `h` on
/// the row or on a member closes it. `Space` marks all its sessions, `a` opens the archive
/// confirm with all of them. `Shift`+arrow, `t` and `Alt+Enter` do nothing there and are
/// not drawn. The I7 fuzz over title rows is in `stage_safety.rs`
/// (`fuzz_no_outside_effect_without_own_key_and_commit_title_row`).
#[test]
fn title_row_enter_only_unfolds() {
    use Is::*;
    let api = "acme/api";
    let made = || {
        let mut of = vec![
            (api, "Add the CSV import (12)", Moving),
            (api, "Add the CSV import (7)", Moving),
            (api, "Add the CSV import", Review),
            (api, "Add the CSV import (3)", Quiet),
            (api, "Asks", AskHere),
        ];
        of.extend((0..30).map(|_| (api, "", Moving)));
        let mut h = H::new(fleet(&of));
        h.press("alt+s");
        lens::set_page(&mut h.fx.state, S, SMALL.0, SMALL.1);
        h
    };
    let title = TitleId {
        group: "acme/api".into(),
        key: "add the csv import".into(),
    };
    let row = RowId::Title(title.clone());
    // The title row as it is in the list, with the rows after it.
    let found = |h: &H| -> (Vec<SessionId>, bool, Vec<LensRow>) {
        let rows = h.rows(S);
        let at = (rows.iter().position(|r| r.id().as_ref() == Some(&row))).expect("the title row");
        let LensRow::Title { ids, open, .. } = &rows[at] else {
            panic!("{:?}", rows[at]);
        };
        (ids.clone(), *open, rows[at + 1..].to_vec())
    };
    let member = |id: &SessionId| LensRow::Member {
        id: id.clone(),
        of: row.clone(),
    };
    let session = |id: &SessionId| RowId::Object(ObjectRef::Session(id.clone()));

    for way in ["enter", "l", "double click"] {
        let mut h = made();
        let (ids, open, _) = found(&h);
        assert_eq!((ids.len(), open), (4, false), "closed by default");
        select(&mut h, row.clone());
        assert_eq!(h.selected(S), Some(row.clone()));
        let undo = h.st().stage_vm.undo.len();
        let out = match way {
            "double click" => h.click(&row, DOUBLE),
            key => h.press(key),
        };
        assert!(out.is_empty(), "{way}: {out:?}");
        assert_eq!(
            h.object(),
            Some(ObjectRef::Lens(S)),
            "{way} opened a session"
        );
        let (_, open, after) = found(&h);
        assert!(open, "{way} unfolds the title row");
        assert!(seen_state(&h).open_titles.contains(&title), "{way}");
        let members: Vec<LensRow> = ids.iter().map(member).collect();
        assert_eq!(
            after[..4],
            members[..],
            "{way}: its sessions follow as member rows"
        );
        assert_eq!(
            h.selected(S),
            Some(session(&ids[0])),
            "{way}: the first is selected"
        );
        assert_eq!(h.st().stage_vm.undo.len(), undo, "{way} is no act");
        assert!(h.marks(S).is_empty(), "{way}");

        // `h` on a member closes the row and selects it.
        h.press("j");
        assert_eq!(h.selected(S), Some(session(&ids[1])));
        assert!(h.press("h").is_empty());
        assert!(!found(&h).1, "`h` on a member closes the title row");
        assert_eq!(h.selected(S), Some(row.clone()));
        assert!(!seen_state(&h).open_titles.contains(&title));
        // `h` on the row itself closes it; on a closed row it does nothing.
        h.press("l k");
        assert_eq!(h.selected(S), Some(row.clone()));
        assert!(found(&h).1);
        h.press("h");
        assert!(!found(&h).1, "`h` on the title row closes it");
        h.press("h");
        assert_eq!((found(&h).1, h.selected(S)), (false, Some(row.clone())));

        // §14.1 `⏎⏎`: the first unfolds, the second opens that session.
        assert!(h.press("enter").is_empty());
        assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
        h.press("enter");
        assert_eq!(h.object(), Some(ObjectRef::Session(ids[0].clone())));
        // `Esc` comes back to the member; the row is still open (kept for the run).
        h.press("esc");
        assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
        assert_eq!((found(&h).1, h.selected(S)), (true, Some(session(&ids[0]))));
    }

    // A single click selects the row and opens no session.
    let mut h = made();
    assert!(h.click(&row, CLICK).is_empty());
    assert_eq!(h.selected(S), Some(row.clone()));
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));

    // `Space` marks all its sessions, and takes the marks off again.
    let (ids, ..) = found(&h);
    let all: BTreeSet<SessionId> = ids.iter().cloned().collect();
    assert!(h.press("space").is_empty());
    assert_eq!(h.marks(S).into_iter().collect::<BTreeSet<_>>(), all);
    h.press("space");
    assert!(h.marks(S).is_empty());
    // `a`: the archive confirm with all its sessions; any other key closes it.
    assert!(h.press("a").is_empty());
    let confirm = |h: &H| h.st().stage_vm.pane().and_then(|p| p.input.confirm.clone());
    let Some(Confirm::ArchiveRows(rows)) = confirm(&h) else {
        panic!("`a` on a title row: {:?}", confirm(&h));
    };
    assert_eq!(rows.iter().cloned().collect::<BTreeSet<_>>(), all);
    assert!(
        h.vm(S, false)
            .confirm
            .expect("drawn")
            .text
            .starts_with("Archive 4 sessions in Neil?")
    );
    assert!(h.press("r").is_empty());
    assert_eq!(confirm(&h), None);
    assert_eq!(h.selected(S), Some(row.clone()));

    // Not bound on a title row, and not drawn (§9.3, §12.4): the queue order, the
    // terminal view, "go type in it". Nothing is sent, opened or changed.
    for key in ["shift+down", "shift+up", "shift+right", "t", "alt+enter"] {
        let mut h = made();
        select(&mut h, row.clone());
        let before = (h.rows(S), h.st().stage_vm.undo.len());
        let out = h.press(key);
        assert!(out.is_empty(), "{key} on a title row: {out:?}");
        assert_eq!(h.object(), Some(ObjectRef::Lens(S)), "{key}");
        let typing = matches!(h.st().mode, Mode::Terminal { .. });
        assert!(!typing, "{key}: a terminal has the keyboard");
        assert_eq!((h.rows(S), h.st().stage_vm.undo.len()), before, "{key}");
        assert!(h.marks(S).is_empty(), "{key}");
    }
    let mut h = made();
    select(&mut h, row.clone());
    let vm = h.vm(S, false);
    let labels: Vec<&str> = vm.actions.iter().map(|a| a.label.as_str()).collect();
    for a in [
        &stage::keys::act::SNOOZE,
        &stage::keys::act::PIN,
        &stage::keys::act::MUTE,
        &stage::keys::act::TERMINAL_VIEW,
        &stage::keys::act::GO_TYPE,
    ] {
        assert!(
            !labels.contains(&a.label),
            "{} is drawn on a title row",
            a.label
        );
    }
    // `Enter` is drawn with what it does there: `Enter show its 4`.
    let enter = stage::keys::chord_text(&"enter".parse().unwrap());
    let chip = (vm.actions.iter().find(|a| a.keys.contains(&enter))).expect("an Enter chip");
    assert_eq!(chip.label, "show its 4");
    assert_eq!(vm.selected, Some(row));
}

/// §9.3 "Sort and order": the row under the selection keeps its screen line when rows
/// above it change. Here a title row above it opens and four member rows come in. And
/// the keys of the groups (§12.4): `]` and `[` select the first row of the next group
/// and of the group before, `Home` the first row; the head of §9.3 says the rows of the
/// page and the page, and a column inside a group names its head again.
#[test]
fn the_selected_row_keeps_its_screen_line_and_group_keys_move_by_heads() {
    use Is::*;
    use neil_ui::view::lens_place;
    let names: Vec<String> = (0..60).map(|n| format!("Zed task {n:02}")).collect();
    let mut of = vec![
        ("acme/api", "Add the CSV import (12)", Moving),
        ("acme/api", "Add the CSV import (7)", Moving),
        ("acme/api", "Add the CSV import", Review),
        ("acme/api", "Add the CSV import (3)", Quiet),
        ("acme/api", "Asks", AskHere),
    ];
    of.extend(
        names
            .iter()
            .take(40)
            .map(|t| ("acme/api", t.as_str(), Moving)),
    );
    of.extend(
        names
            .iter()
            .skip(40)
            .map(|t| ("acme/web", t.as_str(), Moving)),
    );
    let mut h = H::new(fleet(&of));
    h.press("alt+s");
    let (height, cols) = (10 * LENS_LINE_PX, 2);
    lens::set_page(&mut h.fx.state, S, height, cols);
    let title = TitleId {
        group: "acme/api".into(),
        key: "add the csv import".into(),
    };
    let place = |h: &H| {
        let (rows, sel) = (h.rows(S), h.selected(S));
        let at = rows.iter().position(|r| r.id() == sel).expect("selected");
        let offset = seen_state(h).offset;
        let lines = lens::lines(&rows);
        (at, lens_place(&lines, offset, at, height, cols))
    };
    for steps in [3, 12, 27, 45] {
        let mut h2 = H::new(fleet(&of));
        h2.press("alt+s");
        lens::set_page(&mut h2.fx.state, S, height, cols);
        let rows = h2.rows(S);
        let from = (rows.iter())
            .position(|r| r.id() == Some(RowId::Title(title.clone())))
            .expect("the title row");
        let to = (from + 1..rows.len())
            .filter(|i| rows[*i].id().is_some())
            .nth(steps)
            .expect("a row under the title row");
        select(&mut h2, rows[to].id().unwrap());
        let (at, was) = place(&h2);
        assert!(was.is_some(), "{steps}: the selection is on its page");
        lens_state(&mut h2).open_titles.insert(title.clone());
        lens::refresh(&mut h2.fx.state);
        let (now, is) = place(&h2);
        assert_eq!(now, at + 4, "{steps}: four member rows came in above");
        assert_eq!(is, was, "{steps}: the row left its screen line");
    }

    // `]`: the first row of the next group; `[`: the first row of this group, then of the
    // group before; `Home`: the first row of the list.
    let rows = h.rows(S);
    let heads: Vec<usize> = (0..rows.len())
        .filter(|i| matches!(rows[*i], LensRow::Head { .. }))
        .collect();
    assert_eq!(heads.len(), 3, "Needs you, api, web");
    let first = |g: usize| rows[heads[g] + 1].id();
    assert_eq!(h.selected(S), first(0));
    h.press("]");
    assert_eq!(h.selected(S), first(1));
    h.press("]");
    assert_eq!(h.selected(S), first(2));
    h.press("]");
    assert_eq!(h.selected(S), first(2), "no group after the last");
    h.press("j j [");
    assert_eq!(h.selected(S), first(2), "inside a group: its first row");
    h.press("[");
    assert_eq!(h.selected(S), first(1));
    h.press("end home");
    assert_eq!(h.selected(S), first(0));
    assert_eq!(seen_state(&h).offset, 0);

    // The head: the rows of the page and the page. Column 2 is inside a group.
    let vm = h.vm(S, false);
    let w = lens::window(h.st(), S);
    assert_eq!(vm.head.rows, format!("rows 1–{} of {}", w.end, rows.len()));
    let pages = neil_ui::view::lens_pages(&lens::lines(&rows), height, cols).len();
    assert_eq!(vm.head.page, format!("page 1 of {pages}"));
    assert_eq!(vm.continued, [None, Some("acme/api".to_string())]);
    let drawn: usize = vm.columns.iter().map(Vec::len).sum();
    assert_eq!(drawn, w.end, "a continued head is no row");
    h.press("end");
    let vm = h.vm(S, false);
    assert_eq!(vm.head.page, format!("page {pages} of {pages}"));
    assert!(vm.head.rows.ends_with(&format!("{0} of {0}", rows.len())));
}

// ---------------------------------------------------------------------------------------
// Tasks 10b.6 and 10b.7: the filter words, the toggle, the sort, the layouts
// ---------------------------------------------------------------------------------------

/// The sessions of the rows of the Sessions lens, behind a count or not.
fn kept(h: &H) -> BTreeSet<SessionId> {
    (h.rows(S).iter())
        .flat_map(|r| r.session().into_iter().chain(r.counted()).cloned())
        .collect()
}

/// A fleet with one of each kind, in three repositories; `Hotel` is unread.
fn word_fleet() -> H {
    use Is::*;
    let (api, web, infra) = ("acme/api", "acme/web", "acme/infra");
    let mut h = H::new(fleet(&[
        (api, "Alpha", Moving),
        (api, "Bravo", Review),
        (web, "Charlie", Quiet),
        (web, "Delta", Stuck),
        (api, "Echo", AskHere),
        (infra, "Foxtrot", Stale),
        (api, "Golf", Archived),
        (web, "Hotel", Quiet),
        (web, "Hotel (2)", Moving),
        (api, "India", Opened),
        (infra, "Juliet", AskAway),
    ]));
    // `Hotel` changed after the person last had it selected.
    let f = std::sync::Arc::make_mut(&mut h.fx.state.rail);
    let f = f.get_mut(&nth(7)).unwrap();
    f.seen = Some(f.last_change - 10);
    h.press("alt+s");
    h
}

/// §9.3 "Filter": every word keeps what its fact says; `is:` reads the same; all words
/// must match; other text is matched with case ignored.
#[test]
fn each_filter_word_keeps_its_sessions() {
    let mut h = word_fleet();
    let rail = h.st().rail.clone();
    let opened: BTreeSet<SessionId> = h.st().stage.opened.keys().cloned().collect();
    let live: Vec<(&SessionId, &neil_ui::rail::Fact)> =
        rail.iter().filter(|(_, f)| !f.archived).collect();
    let want = |p: &dyn Fn(&SessionId, &neil_ui::rail::Fact) -> bool| -> BTreeSet<SessionId> {
        (live.iter())
            .filter(|(id, f)| p(id, f))
            .map(|(id, _)| (*id).clone())
            .collect()
    };
    use neil_ui::rail::Bucket as B;
    #[allow(clippy::type_complexity)]
    let cases: Vec<(&str, BTreeSet<SessionId>)> = vec![
        ("asks", want(&|_, f| f.bucket == B::Needs)),
        ("stuck", want(&|_, f| f.bucket == B::Stuck)),
        ("review", want(&|_, f| f.bucket == B::Ready)),
        ("moving", want(&|_, f| f.bucket == B::Moving)),
        ("quiet", want(&|_, f| f.bucket == B::Quiet)),
        (
            "needs",
            want(&|_, f| matches!(f.bucket, B::Needs | B::Stuck)),
        ),
        ("cloud", want(&|_, f| !f.local)),
        ("local", want(&|_, f| f.local)),
        ("here", want(&|_, f| f.local)),
        ("opened", want(&|id, _| opened.contains(id))),
        ("unread", want(&|_, f| neil_ui::rail::unread(f))),
        ("stale", BTreeSet::from([nth(5)])),
    ];
    for (word, expect) in cases {
        for text in [word.to_string(), format!("is:{word}")] {
            set_filter(&mut h, &text);
            assert_eq!(kept(&h), expect, "{text}");
            assert!(h.vm(S, false).head.summary.starts_with(&format!(
                "{} of {} · ",
                expect.len(),
                live.len()
            )));
        }
        // The word is a hint of the field.
        assert!(h.vm(S, false).filter.words.contains(&word), "{word}");
    }
    assert_eq!(kept(&h), BTreeSet::from([nth(5)]));
    assert!(!rail[&nth(5)].archived);
    // Spot checks of the facts themselves.
    for (word, id, n) in [
        ("asks", 4, 3),
        ("stuck", 3, 1),
        ("review", 1, 1),
        ("unread", 7, 1),
    ] {
        set_filter(&mut h, word);
        assert!(kept(&h).contains(&nth(id)), "{word}");
        assert_eq!(kept(&h).len(), n, "{word}");
    }
    // `archived`: the archived group, and only it.
    set_filter(&mut h, "archived");
    assert_eq!(kept(&h), BTreeSet::from([nth(6)]));
    assert!(h.rows(S).contains(&LensRow::Head {
        name: "Archived".into()
    }));
    // Other text: title, repository, group; case ignored; all words must match.
    lens_state(&mut h).filter.set_text("CHARLIE Is:QUIET");
    lens::refresh(&mut h.fx.state);
    assert_eq!(kept(&h), BTreeSet::from([nth(2)]));
    set_filter(&mut h, "hotel");
    assert_eq!(kept(&h), BTreeSet::from([nth(7), nth(8)]));
    set_filter(&mut h, "hotel moving");
    assert_eq!(kept(&h), BTreeSet::from([nth(8)]));
    set_filter(&mut h, "hotel moving review");
    assert!(kept(&h).is_empty());
    set_filter(&mut h, "infra");
    assert_eq!(kept(&h), BTreeSet::from([nth(5), nth(10)]));
    set_filter(&mut h, "infra quiet");
    assert_eq!(kept(&h), BTreeSet::from([nth(5)]), "both words must match");
    set_filter(&mut h, "infra asks");
    assert_eq!(kept(&h), BTreeSet::from([nth(10)]));
    // The Line has the chip.
    let line = neil_ui::stage::line::line_vm(h.st(), None, None);
    assert!(
        line.chips.iter().any(|c| c.text == "filter: infra asks"),
        "{:?}",
        line.chips
    );
}

/// A title row counts what matches; one match is a session row.
#[test]
fn a_filter_counts_inside_title_rows() {
    use Is::*;
    let api = "acme/api";
    let mut h = H::new(fleet(&[
        (api, "Dup (1)", Quiet),
        (api, "Dup (2)", Quiet),
        (api, "Dup (3)", Moving),
        (api, "Solo", Moving),
    ]));
    h.press("alt+s");
    lens::set_page(&mut h.fx.state, S, SMALL.0, SMALL.1);
    let title = |h: &H| -> Vec<String> {
        h.page(S, false)
            .iter()
            .filter(|r| r.kind == RowKind::Title)
            .map(|r| format!("{} {}", r.title, r.times))
            .collect()
    };
    assert_eq!(title(&h), ["Dup 3 sessions"]);
    set_filter(&mut h, "quiet");
    assert_eq!(title(&h), ["Dup 2 of 3 sessions"]);
    set_filter(&mut h, "moving");
    assert!(
        h.rows(S)
            .iter()
            .all(|r| !matches!(r, LensRow::Title { .. }))
    );
    assert!(kept(&h).contains(&nth(2)));
}

/// `toggle_word`, and the click on a count of the head: the word goes in, a second click
/// takes it out; other words stay.
#[test]
fn the_state_counts_toggle_their_word() {
    assert_eq!(lens::toggle_word("", "asks"), "asks");
    assert_eq!(lens::toggle_word("  ", "asks"), "asks");
    assert_eq!(lens::toggle_word("web", "asks"), "web asks");
    assert_eq!(lens::toggle_word("web asks", "asks"), "web");
    assert_eq!(lens::toggle_word("asks web", "asks"), "web");
    assert_eq!(lens::toggle_word("is:asks", "asks"), "");
    assert_eq!(lens::toggle_word("ASKS stuck", "asks"), "stuck");
    assert_eq!(lens::toggle_word("asks", "stuck"), "asks stuck");
    assert_eq!(lens::toggle_word("asks asks", "asks"), "");

    let mut h = word_fleet();
    let all = h.rows(S);
    h.click_word("quiet");
    assert_eq!(seen_state(&h).filter.text, "quiet");
    assert_eq!(kept(&h), BTreeSet::from([nth(2), nth(7), nth(5)]));
    assert_eq!(h.selected(S), lens::first(&h.rows(S)));
    h.click_word("web");
    assert_eq!(seen_state(&h).filter.text, "quiet web");
    h.click_word("quiet");
    assert_eq!(seen_state(&h).filter.text, "web");
    h.click_word("web");
    assert_eq!(seen_state(&h).filter.text, "");
    assert_eq!(h.rows(S), all);
}

/// §9.3 "Sort and order": `s` cycles name, last event, state. The order changes by the
/// sort key and by `s`; an age or a dot does not move a row.
#[test]
fn sort_cycles_and_the_order_is_stable() {
    use Is::*;
    let api = "acme/api";
    let mut h = H::new(fleet(&[
        (api, "Delta", Moving),
        (api, "Alpha", Quiet),
        (api, "Charlie", Review),
        (api, "Bravo", Moving),
    ]));
    h.press("alt+s");
    let order = |h: &H| -> Vec<String> {
        (h.rows(S).iter())
            .filter_map(|r| r.session())
            .map(|id| h.st().rail[id].title.clone())
            .collect()
    };
    assert_eq!(order(&h), ["Alpha", "Bravo", "Charlie", "Delta"]);
    h.press("s");
    assert_eq!(h.vm(S, false).sort.word(), "last event");
    let newest = {
        let r = &h.st().rail;
        let mut v: Vec<_> = r
            .values()
            .map(|f| (std::cmp::Reverse(f.last_change), f.title.clone()))
            .collect();
        v.sort();
        v.into_iter().map(|x| x.1).collect::<Vec<_>>()
    };
    assert_eq!(order(&h), newest);
    h.press("s");
    assert_eq!(h.vm(S, false).sort.word(), "state");
    assert_eq!(order(&h), ["Charlie", "Bravo", "Delta", "Alpha"]);
    // An age and a dot change: no row moves.
    let before = h.rows(S);
    {
        let rail = std::sync::Arc::make_mut(&mut h.fx.state.rail);
        for f in rail.values_mut() {
            f.seen = Some(f.last_change - 1);
        }
        rail.get_mut(&nth(0)).unwrap().seen = Some(0);
        h.fx.state.rail_now += 3600;
    }
    assert_eq!(h.rows(S), before);
    // The sort key of a row changes: it moves.
    std::sync::Arc::make_mut(&mut h.fx.state.rail)
        .get_mut(&nth(1))
        .unwrap()
        .bucket = neil_ui::rail::Bucket::Moving;
    assert_eq!(order(&h), ["Charlie", "Alpha", "Bravo", "Delta"]);
    std::sync::Arc::make_mut(&mut h.fx.state.rail)
        .get_mut(&nth(1))
        .unwrap()
        .bucket = neil_ui::rail::Bucket::Ready;
    h.press("s");
    assert_eq!(order(&h), ["Alpha", "Bravo", "Charlie", "Delta"]);
}

/// `v` cycles by repository, by state, table; by state has Needs you, then Review,
/// Moving, Quiet, with title rows inside and the seen fold in Quiet; the table is one
/// column with a head line.
#[test]
fn layouts_cycle_and_by_state_has_its_groups() {
    use Is::*;
    let (api, web) = ("acme/api", "acme/web");
    let mut h = H::new(fleet(&[
        (api, "Ask", AskHere),
        (api, "Look (1)", Review),
        (web, "Look (2)", Review),
        (api, "Same (1)", Moving),
        (api, "Same (2)", Moving),
        (web, "Rest", Quiet),
        (api, "Seen", Seen),
        (web, "Seen too", Seen),
    ]));
    h.press("alt+s");
    lens::set_page(&mut h.fx.state, S, SMALL.0, SMALL.1);
    let heads = |h: &H| -> Vec<String> {
        (h.rows(S).iter())
            .filter_map(|r| match r {
                LensRow::Head { name } => Some(name.clone()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(heads(&h), ["Needs you", "acme/api", "acme/web"]);
    assert_eq!(h.vm(S, false).head.order, "by repository · name");
    h.press("v");
    assert_eq!(h.vm(S, false).layout, Layout::ByState);
    assert_eq!(h.vm(S, false).head.order, "by state · name");
    assert_eq!(heads(&h), ["Needs you", "Review", "Moving", "Quiet"]);
    let rows = h.rows(S);
    let at = |name: &str| {
        rows.iter()
            .position(|r| *r == LensRow::Head { name: name.into() })
            .unwrap()
    };
    // Review holds the two sessions of one key (two repositories: two rows); Moving one
    // title row; the seen fold is in Quiet.
    let moving = &rows[at("Moving")..at("Quiet")];
    assert!(
        matches!(&moving[1], LensRow::Title { ids, .. } if ids.len() == 2),
        "{moving:?}"
    );
    let review = &rows[at("Review")..at("Moving")];
    // §21.1: a title row never spans two repositories, in any layout: "Look (1)" in api
    // and "Look (2)" in web are two session rows.
    assert!(
        review.iter().all(|r| !matches!(r, LensRow::Title { .. })),
        "{review:?}"
    );
    assert_eq!(review.len(), 3, "{review:?}");
    let quiet = &rows[at("Quiet")..];
    assert!(
        matches!(quiet.last(), Some(LensRow::Fold { key, ids, .. }) if key == "Quiet/seen" && ids.len() == 2),
        "{quiet:?}"
    );
    assert_eq!(
        listed(&rows, "by state").len(),
        8,
        "a session is listed once"
    );
    h.press("v");
    lens_state(&mut h).page = lens::Page::default();
    let vm = h.vm(S, false);
    assert_eq!(vm.layout, Layout::Table);
    assert_eq!(vm.head.order, "table · name");
    assert_eq!(vm.table, lens::TABLE_COLUMNS.to_vec());
    assert_eq!(heads(&h), ["Needs you", "acme/api", "acme/web"]);
    assert_eq!(vm.columns.len(), 1, "one list column");
    let cells: Vec<_> = vm.columns[0]
        .iter()
        .filter_map(|r| r.cells.clone())
        .collect();
    assert!(!cells.is_empty());
    assert!(cells.iter().any(|c| c.repository == "acme/web"));
    assert!(cells.iter().any(|c| c.pr.starts_with('#')), "{cells:?}");
    assert!(vm.col_w > h.vm(S, false).col_w - 1);
    h.press("v");
    let vm = h.vm(S, false);
    assert_eq!((vm.layout, vm.table.len()), (Layout::ByRepository, 0));
    assert!(vm.columns.iter().flatten().all(|r| r.cells.is_none()));
}

/// `rail.group_by` sets the layout a lens starts in.
#[test]
fn group_by_sets_the_first_layout() {
    use neil_ui::rail::GroupBy;
    for (by, layout) in [
        (GroupBy::Repo, Layout::ByRepository),
        (GroupBy::Status, Layout::ByState),
    ] {
        assert_eq!(Layout::first(by), layout);
        let mut h = word_fleet();
        h.fx.state.group_by = by;
        h.press("alt+g alt+s");
        assert_eq!(h.vm(S, false).layout, layout, "{by:?}");
        h.press("v");
        assert_ne!(h.vm(S, false).layout, layout);
    }
}

/// §12.5: `Enter` in the filter field opens the first match: a session row on the stage,
/// a title row unfolded with its first session selected. `Down` only leaves the field.
#[test]
fn enter_in_the_filter_opens_the_first_match() {
    use Is::*;
    let api = "acme/api";
    let mut h = H::new(fleet(&[
        (api, "Dup (1)", Moving),
        (api, "Dup (2)", Moving),
        (api, "Solo", Quiet),
    ]));
    h.press("alt+s");
    lens::set_page(&mut h.fx.state, S, SMALL.0, SMALL.1);
    // A session row: opens on the stage; `Esc` comes back with the filter kept.
    h.press("/");
    h.press("s o l o");
    h.press("enter");
    assert_eq!(h.st().stage_vm.layer, None);
    assert_eq!(h.object(), Some(ObjectRef::Session(nth(2))));
    h.press("esc");
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    assert_eq!(seen_state(&h).filter.text, "solo");
    h.press("esc");
    // A title row: unfolded, its first session selected, the lens stays.
    set_filter(&mut h, "");
    h.press("/");
    h.press("d u p");
    h.press("enter");
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    assert!(matches!(
        h.rows(S)
            .iter()
            .find(|r| matches!(r, LensRow::Title { .. })),
        Some(LensRow::Title { open: true, .. })
    ));
    assert_eq!(
        h.selected(S),
        Some(RowId::Object(ObjectRef::Session(nth(0))))
    );
    assert_eq!(seen_state(&h).filter.text, "dup");
}

// ---------------------------------------------------------------------------------------
// Task 10b.8: the view-models (rows per kind, the head, the peek, the foot, the loader)
// ---------------------------------------------------------------------------------------

/// The fleet of the row and peek tests: every row kind of §9.3 on one page.
/// 0 away ask · 1 hosted ask · 2 hosted stuck · 3 watched stuck · 4 opened · 5 an away
/// ask with the title of 6 to 8 · 6 to 8 one title (quiet lo, moving cl, review lo with
/// #108) · 9 the child of 10 · 10 hosted, moving · 11 seen · 12 stale · 13 unread, web.
fn vm_fleet() -> H {
    use Is::*;
    let api = "acme/api";
    let fx = fleet(&[
        (api, "Rotate auth tokens", AskAway),
        (api, "Upgrade axum", AskHere),
        (api, "Fix flaky upload test", Stuck),
        (api, "Tidy the CI cache", Stuck),
        (api, "Dark mode for settings", Opened),
        (api, "Add the CSV import (3)", AskAway),
        (api, "Add the CSV import (12)", Quiet),
        (api, "Add the CSV import (7)", Moving),
        (api, "Add the CSV import", Review),
        (api, "Explore the router", Moving),
        (api, "Split the router module", Moving),
        (api, "Old thing", Seen),
        (api, "Older thing", Stale),
        ("acme/web", "Announce the release flow", Quiet),
    ]);
    let mut views = fx.views.clone();
    views[9].parent = Some(nth(10));
    views[9].branch = Some("claude/explore-the-router-with-a-very-long-branch-name".into());
    views[6].branch = Some("csv-import-12".into());
    views[10].branch = Some("split-router-module".into());
    // 10 has two subagents (mockup 12: "Split the router module ▾ +…": Explore, Plan).
    views[10].subagents = [("Explore", true), ("Plan", false)]
        .map(|(kind, running)| neil_board::SubagentView {
            id: kind.to_lowercase(),
            kind: kind.into(),
            running,
        })
        .into();
    // 11 was seen after its last change (the seen fold); 13 changed since it was seen.
    let seen = BTreeMap::from([(nth(11), NOW - 86_400), (nth(13), NOW - 3 * 86_400)]);
    let mut h = H::new(fixture_of(views, fx.meta.clone(), &seen));
    h.press("alt+s");
    lens::set_page(&mut h.fx.state, S, 40 * LENS_LINE_PX, 1);
    h
}

fn row_of(page: &[LensRowVm], n: usize) -> LensRowVm {
    let id = RowId::Object(ObjectRef::Session(nth(n)));
    let row = page.iter().find(|r| r.id.as_ref() == Some(&id));
    row.unwrap_or_else(|| panic!("no row of session {n}"))
        .clone()
}

/// §9.3 "Rows": the parts of every row kind, left to right, in the words of the mockups
/// (`lens-r1/12`, `26`), and what a screen reader says of each (§16).
#[test]
fn row_vms_have_the_parts_of_their_kind() {
    let mut h = vm_fleet();
    let page = h.page(S, false);
    let kinds: Vec<RowKind> = page.iter().map(|r| r.kind).collect();
    use RowKind::*;
    assert_eq!(
        kinds,
        [
            Head, Needs, Needs, Needs, Needs, Needs, Needs, Fold, Head, Title, Member, Member,
            Member, Parent, Subagent, Subagent, Member, Fold, Head, Session
        ]
    );
    // Subagents are lines, no sessions: every session is still on one line or behind one
    // count, and no head counts them.
    assert_eq!(listed(&h.rows(S), "with subagents").len(), 14);
    assert!(
        page.iter()
            .all(|r| r.lines == if r.kind == Needs { 2 } else { 1 })
    );

    // The head of Needs you: `Needs you · 6 · oldest ≥ 1h`. No state counts.
    let head = &page[0];
    assert_eq!(
        (head.title.as_str(), head.count.as_str(), head.note.as_str()),
        ("Needs you", "6", "oldest 1h")
    );
    assert!(head.states.is_empty() && head.id.is_none());
    assert_eq!(head.expanded, Some(true));
    assert_eq!(
        lens::row_aria(head),
        "Needs you, group, 6 sessions, oldest 1h"
    );

    // Needs-you rows: mark · title · where · wait (`≥` when watched); line 2 reason · repo.
    let line = |n: usize| {
        let r = row_of(&page, n);
        assert_eq!(r.kind, Needs);
        assert!(r.mark.is_some() && r.sub.starts_with(&r.reason));
        (r.place, r.age, r.sub)
    };
    let own = |a: &'static str, b: &str, c: &str| (a, b.to_string(), c.to_string());
    assert_eq!(
        line(0),
        own("cl", "10m", "asks a question · on claude.ai · acme/api")
    );
    assert_eq!(line(1), own("lo", "11m", "asks a question · acme/api"));
    assert_eq!(
        line(2),
        own("lo", "17m", "stalled · no output for 17m · acme/api")
    );
    assert_eq!(line(3), own("cl", "18m", "failed · acme/api"));
    assert_eq!(
        line(4),
        own("cl", "1h", "opened 0s ago · still waits · acme/api")
    );
    assert!(row_of(&page, 4).dim, "an opened session is last and dim");
    assert_eq!(page[6].id, row_of(&page, 4).id);
    assert!(!row_of(&page, 0).dim);
    assert_eq!(
        lens::row_aria(&row_of(&page, 1)),
        "Upgrade axum, asks a question · acme/api, asks you, local, 11m"
    );
    // With more than one profile the line names the profile.
    h.fx.state.profiles = ["default", "work"]
        .map(|n| neil_ui::profiles::ProfileTag {
            name: n.into(),
            label: n.into(),
        })
        .into();
    let two = h.page(S, false);
    assert_eq!(
        row_of(&two, 0).sub,
        "asks a question · on claude.ai · acme/api · default"
    );
    assert_eq!(
        row_of(&two, 4).sub,
        "opened 0s ago · still waits · acme/api · default"
    );
    h.fx.state.profiles.clear();

    // The stale fold: `▸` text, a check box.
    let fold = &page[7];
    assert_eq!(fold.title, "1 stale · no event for 14d or more");
    assert!(fold.can_mark && fold.expanded == Some(false) && fold.mark.is_none());

    // A group head: `▾` name · session count · the state counts above zero, of the whole
    // group with its sessions in Needs you.
    let api = &page[8];
    assert_eq!((api.title.as_str(), api.count.as_str()), ("acme/api", "13"));
    let m = |i: usize| lens::STATES[i].1;
    assert_eq!(
        api.states,
        [(m(0), 4), (m(1), 2), (m(2), 1), (m(3), 3), (m(4), 3)]
    );
    assert_eq!(
        lens::row_aria(api),
        "acme/api, group, 13 sessions, 4 asks, 2 stuck, 1 review, 3 moving, 3 quiet"
    );
    assert_eq!(page[18].title, "acme/web");
    assert_eq!(page[18].states, [(m(4), 1)], "only counts above zero");

    // A title row: `▸` · title without counter · `× n` · a count for each state present ·
    // `+1 in Needs you` · where (`mix`) · the age of the newest.
    let t = &page[9];
    assert_eq!(
        (t.title.as_str(), t.times.as_str(), t.above.as_str()),
        ("Add the CSV import", "3 sessions", "+1 in Needs you")
    );
    assert_eq!(t.states, [(m(2), 1), (m(3), 1), (m(4), 1)]);
    assert_eq!((t.place, t.age.as_str()), ("mix", "37s"));
    assert!(t.mark.is_none() && t.can_mark && t.expanded == Some(t.open));
    assert_eq!(
        lens::row_aria(t),
        "Add the CSV import, 3 sessions, 1 review, 1 moving, 1 quiet, 1 more in Needs you, \
         cloud and local, 37s"
    );

    // Member rows: indent 16 · mark · title as given · branch (cut with `…`) · where · age.
    let member = row_of(&page, 6);
    assert_eq!(member.kind, Member);
    assert_eq!(
        (member.title.as_str(), member.branch.as_str(), member.indent),
        ("Add the CSV import (12)", "csv-import-12", 16)
    );
    assert!(!member.rule && member.mark.is_some());
    let child = row_of(&page, 9);
    assert_eq!(child.branch, "claude/explore-the-router-w…");
    assert_eq!(child.branch.chars().count(), lens::BRANCH_CHARS);
    assert!(
        child.rule,
        "a child of a parent row has the line at the indent"
    );

    // A parent row: a session row with `▸ +n`, its children and its subagents.
    let parent = row_of(&page, 10);
    assert_eq!(
        (parent.kind, parent.children.as_str(), parent.place),
        (Parent, "+3", "lo")
    );
    // Its subagents first: the type, the state word in the place of where, the line at
    // the indent; never selected, never marked.
    let subs: Vec<(&str, &str, &str, bool)> = (page[14..16].iter())
        .map(|r| (r.title.as_str(), r.state_word, r.place, r.dim))
        .collect();
    assert_eq!(
        subs,
        [
            ("Explore", "running", "", false),
            ("Plan", "done", "", true)
        ]
    );
    for r in &page[14..16] {
        assert!(r.id.is_none() && r.mark.is_none() && !r.can_mark && r.rule);
        assert_eq!(r.indent, 16);
        assert!(r.end().starts_with(r.state_word));
    }
    assert_eq!(lens::row_aria(&page[14]), "Explore, subagent, running");
    assert_eq!(row_of(&page, 9).kind, Member, "then the child sessions");
    assert_eq!(page[16].id, row_of(&page, 9).id);
    assert_eq!(parent.expanded, Some(parent.open));
    assert_eq!(
        lens::row_aria(&parent),
        "Split the router module, 3 children, moving, local, 40s"
    );

    // The seen fold, and a session row with its unread dot.
    assert_eq!(page[17].title, "1 quiet · seen · newest 2d");
    let last = row_of(&page, 13);
    assert_eq!(
        (last.kind, last.place, last.age.as_str()),
        (Session, "cl", "2d")
    );
    assert!(last.unread, "changed since the person last saw it");
    assert!(lens::row_aria(&last).contains("unread"));
    assert_eq!(page.iter().filter(|r| r.unread).count(), 1);

    // The continued head of a column and a subagent child line are no rows of the list.
    let cont = LensRowVm::continued("acme/api");
    assert_eq!(
        (cont.kind, cont.title.as_str(), cont.note.as_str(), cont.dim),
        (Continued, "acme/api", "continued", true)
    );
    assert!(cont.id.is_none() && cont.expanded.is_none());
    // A session in one of the person's own groups: line 2 names the group, not the
    // repository (mockup 12: "asks a question · on claude.ai · Auth epic").
    let own = neil_board::UserGroup {
        id: 1,
        title: "Auth epic".into(),
        collapsed: false,
        auto: false,
        members: vec![nth(0)],
    };
    let rank = neil_core::LightRank::default_rank();
    let board = neil_board::build(&neil_board::BoardInput {
        cfg: &h.cfg,
        user_groups: &[own],
        rank: &rank,
        sessions: &h.fx.views,
        now: NOW,
        filter: neil_board::BoardFilter::default(),
    });
    let before = h.fx.state.all.clone();
    neil_ui::set_board(&mut h.fx.state, board);
    lens::refresh(&mut h.fx.state);
    let grouped = h.page(S, false);
    assert_eq!(
        row_of(&grouped, 0).sub,
        "asks a question · on claude.ai · Auth epic"
    );
    assert_eq!(row_of(&grouped, 1).sub, "asks a question · acme/api");
    neil_ui::set_board(&mut h.fx.state, before);
    lens::refresh(&mut h.fx.state);

    // The keys step over the subagent lines: from the parent row to its first child.
    select(&mut h, RowId::Object(ObjectRef::Session(nth(10))));
    h.press("j");
    assert_eq!(
        h.selected(S),
        Some(RowId::Object(ObjectRef::Session(nth(9))))
    );
    // Closed, the row keeps its count and the lines are gone.
    h.press("h h");
    let closed = h.page(S, false);
    if !row_of(&closed, 10).open {
        assert_eq!(row_of(&closed, 10).children, "+3");
        assert!(closed.iter().all(|r| r.kind != Subagent));
    }

    // The more line, with a budget of three rows: `▸ +3 more need you · oldest …`.
    lens::set_page(&mut h.fx.state, S, SMALL.0, SMALL.1);
    let more = (h.rows(S).iter())
        .position(|r| matches!(r, LensRow::More { .. }))
        .expect("over its budget Needs you has the more line");
    lens_state(&mut h).offset = more;
    let page = h.page(S, false);
    let line = page.iter().find(|r| r.kind == More).expect("the more line");
    assert_eq!(line.title, "+3 more need you · oldest 1h");
    assert_eq!((line.note.as_str(), line.can_mark), ("l unfold", false));
    assert_eq!(line.expanded, Some(false));
}

/// §9.3 "Head": the filter field, the count, the five count buttons, cloud and local, the
/// order words, rows and page, the source ages; the drop order as a priority per part;
/// §17 rows 28 to 29a.
#[test]
fn the_head_has_the_filter_field_the_buttons_and_a_drop_order() {
    let mut h = vm_fleet();
    h.fx.state.source_as_of.cloud = Some(h.fx.now - 12);
    let vm = h.vm(S, false);
    let head = &vm.head;
    assert_eq!(head.field.placeholder, "filter: title, repo, branch, state");
    assert_eq!((head.field.key, head.field.value.as_str()), ("/", ""));
    assert!(!head.field.accent && !head.field.open);
    assert_eq!(head.field.label, "Filter sessions");
    assert_eq!(head.count, "14");
    let buttons: Vec<(&str, usize, bool, bool)> = (head.buttons.iter())
        .map(|b| (b.word, b.count, b.active, b.word_drops))
        .collect();
    assert_eq!(
        buttons,
        [
            ("asks", 4, false, false),
            ("stuck", 2, false, false),
            ("review", 1, false, true),
            ("moving", 3, false, true),
            ("quiet", 4, false, true)
        ]
    );
    for (b, s) in head.buttons.iter().zip(lens::STATES) {
        assert_eq!(b.mark, s.1);
        assert_eq!(b.text, b.count.to_string());
    }
    assert_eq!(head.buttons[0].label, "4 asks, filter");
    assert_eq!(head.places, "8 cloud (cl) · 6 local (lo)");
    assert_eq!(head.order, "by repository · name");
    assert_eq!(
        (head.rows.as_str(), head.page.as_str()),
        ("rows 1–20 of 20", "page 1 of 1")
    );
    assert_eq!(head.right, "cloud 12s ago · age = last event");
    assert!(vm.empty.is_empty() && vm.needs_none.is_empty());

    // The drop order of a narrow head: ages → order → cloud and local → the words
    // review, moving, quiet → rows. Wide: nothing is dropped; each step is narrower.
    use lens::HeadPart::*;
    assert_eq!(lens::HEAD_DROP, [Ages, Order, Places, StateWords, Rows]);
    let prio: Vec<u8> = lens::HEAD_DROP.iter().map(|p| p.priority()).collect();
    assert_eq!(prio, [1, 2, 3, 4, 5]);
    assert_eq!(head.drops(4000.0), 0);
    assert_eq!(head.drops(0.0), 5);
    let widths: Vec<f32> = (0..=5).map(|n| head.width(n)).collect();
    assert!(widths.windows(2).all(|w| w[1] < w[0]), "{widths:?}");
    for n in 0..=5u8 {
        assert_eq!(head.drops(head.width(n)), n);
        assert_eq!(lens::LensHead::keeps(Ages, n), n < 1);
        assert_eq!(lens::LensHead::keeps(Rows, n), n < 5);
    }

    // A click on a count writes its word: the button is active, the field has the accent
    // and the head says "4 of 14".
    h.click_word("asks");
    let vm = h.vm(S, false);
    assert_eq!(vm.head.field.value, "asks");
    assert!(vm.head.field.accent);
    assert_eq!(vm.head.count, "4 of 14");
    assert_eq!(vm.head.field.label, "Filter sessions, 4 of 14");
    let active: Vec<bool> = vm.head.buttons.iter().map(|b| b.active).collect();
    assert_eq!(active, [true, false, false, false, false]);
    assert_eq!(vm.head.buttons[0].label, "4 asks, filter on");
    assert_eq!(vm.head.buttons[0].count, 4, "a count is of the whole fleet");
    h.click_word("asks");
    assert!(h.vm(S, false).head.buttons.iter().all(|b| !b.active));
    lens_state(&mut h).filter.set_text("is:stuck web");
    assert!(
        h.vm(S, false).head.buttons[1].active,
        "`is:stuck` is the word too"
    );

    // §17 row 29: a filter that matches nothing; the field keeps the text.
    lens_state(&mut h).filter.set_text("zzzz");
    lens::refresh(&mut h.fx.state);
    let vm = h.vm(S, false);
    assert_eq!(vm.empty, "No match for “zzzz” in 14 sessions.");
    assert_eq!(vm.head.field.value, "zzzz");
    assert!(vm.columns.iter().all(Vec::is_empty) && vm.peek.is_none());

    // §17 row 29a: nothing asks and nothing is stuck.
    let calm = fleet(&[
        ("acme/api", "One", Is::Moving),
        ("acme/api", "Two", Is::Quiet),
    ]);
    let mut h = H::new(calm);
    h.press("alt+s");
    let vm = h.vm(S, false);
    assert_eq!(vm.needs_none, "Nothing needs you.");
    assert!(vm.empty.is_empty());
    // §17 row 28: no session at all.
    let mut h = H::new(fleet(&[]));
    h.press("alt+s");
    let vm = h.vm(S, false);
    assert!(vm.empty.starts_with("Sessions is empty."), "{}", vm.empty);
    assert!(vm.needs_none.is_empty());
}

fn event_at(kind: &str, at: i64) -> neil_core::Event {
    neil_core::Event {
        id: 1,
        session_id: nth(10),
        ts: time::OffsetDateTime::from_unix_timestamp(at).unwrap(),
        kind: kind.into(),
        data: serde_json::json!({}),
    }
}

/// What the window loaded for session 10: a draft pull request with five checks, the
/// spawn event, three of four changed files and four commits.
fn loaded() -> (neil_ui::SessionDetail, neil_ui::brief::Lists) {
    let pr = neil_ui::PrInfo {
        repo: "acme/api".into(),
        number: 489,
        stage: "draft".into(),
        updated_at: NOW - 60,
        check_runs: [
            ("lint", "pass"),
            ("build", "pass"),
            ("integration tests", "pending"),
            ("unit tests", "fail"),
            ("docs check", "pass"),
        ]
        .map(|(n, b)| (n.to_string(), b.to_string()))
        .into(),
        ..neil_ui::PrInfo::default()
    };
    let detail = neil_ui::SessionDetail {
        events: vec![event_at("session.spawned", NOW - 7800)],
        prs: vec![pr],
        now: NOW,
        ..neil_ui::SessionDetail::default()
    };
    let commit =
        |sha: &str, subject: &str| ("3m".to_string(), subject.to_string(), sha.to_string());
    let file = |p: &str, a: u64, d: u64| (p.to_string(), a, d);
    let lists = neil_ui::brief::Lists {
        commits: vec![
            commit("a41f9c2", "Move read routes into router/read.rs"),
            commit("7be03d1", "Move write routes into router/write.rs"),
            commit("c90e5a8", "Mount nested routers under the prefix"),
            commit("0000001", "Start the split"),
        ],
        ahead: Some(4),
        last_hour: Some(4),
        files: vec![
            file("src/router/read.rs", 148, 0),
            file("src/router/write.rs", 131, 0),
            file("src/router/mod.rs", 14, 286),
            file("tests/router/fixtures.rs", 6, 6),
        ],
        files_total: Some(4),
        add_del: Some((299, 292)),
        ..neil_ui::brief::Lists::default()
    };
    (detail, lists)
}

/// §9.3 "Peek", a hosted session (`lens-r1/12`): title, state word and age · verdict ·
/// the terminal lines · Changed (newest 3 subjects, top 3 files, total) · Checks by name,
/// failed first · Facts, only what exists. A block without data is not drawn; a block
/// that loads is a skeleton; a block that failed is one warn line.
#[test]
fn the_hosted_peek_has_its_blocks_and_a_failed_block_is_one_warn_line() {
    use neil_ui::stage::peek::{PeekBlock, PeekKind};
    let mut h = vm_fleet();
    select(&mut h, RowId::Object(ObjectRef::Session(nth(10))));
    let (detail, lists) = loaded();
    let src = lens::PeekSrc {
        detail: Some(&detail),
        lists: Some(&lists),
        checks_error: None,
    };
    // A page of 16 lines: the peek lists the least, 3 commits and 3 files.
    lens_state(&mut h).page.height = 16 * LENS_LINE_PX;
    let peek = h.vm_with(S, false, &src).peek.expect("a peek");
    assert_eq!(peek.kind, PeekKind::Hosted);
    assert!(peek.hosted && !peek.cloud);
    assert_eq!(peek.title, "Split the router module");
    assert_eq!(peek.state, "moving · 40s ago");
    assert_eq!(peek.sub, "acme/api · lo · split-router-module · default");
    assert_eq!(peek.verdict, "Working. 4 commits in the last hour.");
    assert!(peek.reason.is_empty(), "no needs-you row: no reason line");
    assert_eq!(peek.lines, ["Compiling demo", "working"]);
    assert_eq!(peek.lines_head, "Terminal lo · last 2 lines");
    let Some(PeekBlock::Ready(changed)) = &peek.changed else {
        panic!("Changed: {:?}", peek.changed);
    };
    assert_eq!(changed.head, "4 files · +299 −292");
    assert_eq!(
        changed.commits,
        [
            ("a41f9c2", "Move read routes into router/read.rs"),
            ("7be03d1", "Move write routes into router/write.rs"),
            ("c90e5a8", "Mount nested routers under the prefix")
        ]
        .map(|(a, b)| (a.to_string(), b.to_string()))
    );
    assert_eq!(
        changed.files,
        [
            ("src/router/read.rs", "+148", ""),
            ("src/router/write.rs", "+131", ""),
            ("src/router/mod.rs", "+14", "−286")
        ]
        .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
    );
    assert_eq!(changed.foot, "+1 more file · 4 commits ahead of main");
    lens_state(&mut h).page.height = 40 * LENS_LINE_PX;
    let Some(PeekBlock::Ready(checks)) = &peek.checks else {
        panic!("Checks: {:?}", peek.checks);
    };
    assert_eq!(checks.head, "#489 · 3 of 5 passed");
    let rows: Vec<(&str, &str)> = checks.rows.iter().map(|r| (r.0.as_str(), r.1)).collect();
    assert_eq!(
        rows,
        [
            ("unit tests", "failed"),
            ("integration tests", "running"),
            ("lint", "passed"),
            ("build", "passed"),
            ("docs check", "passed")
        ]
    );
    let facts: Vec<(&str, &str)> = peek.facts.iter().map(|f| (f.0, f.1.as_str())).collect();
    assert_eq!(
        facts,
        [
            ("Repository", "acme/api"),
            ("Branch", "split-router-module"),
            ("PR", "#489 · draft"),
            ("Profile", "default"),
            ("Subagents", "2 · 1 running"),
            ("Started", "2h 10m ago"),
            ("Context", "40%")
        ],
        "only what exists: no group, no parent, no tokens"
    );
    assert!(peek.facts.iter().all(|f| !f.1.is_empty() && f.1 != "—"));
    // A peek of 880 or wider has two inner columns (a list in one column at mid or wide).
    assert!(!peek.two_columns);
    lens_state(&mut h).page.peek = stage::fit::Peek::Side(880);
    assert!(h.vm_with(S, false, &src).peek.unwrap().two_columns);
    lens_state(&mut h).page.peek = stage::fit::Peek::Side(480);

    // Nothing loaded: no Changed, no Checks, and a verdict that names no number.
    let bare = h.vm(S, false).peek.unwrap();
    assert!(bare.changed.is_none() && bare.checks.is_none());
    assert_eq!(bare.verdict, "Working.");
    assert_eq!(
        bare.facts.iter().map(|f| f.0).collect::<Vec<_>>(),
        ["Repository", "Branch", "Profile", "Subagents", "Context"]
    );
    // Under way: a skeleton. Failed: one warn line in the place of the block.
    let loading = neil_ui::brief::Lists {
        load: neil_ui::brief::Load::Loading,
        ..Default::default()
    };
    let failed = neil_ui::brief::Lists {
        load: neil_ui::brief::Load::Failed("GitHub answered 502".into()),
        ..Default::default()
    };
    let with = |lists: &neil_ui::brief::Lists, checks_error| {
        let src = lens::PeekSrc {
            detail: Some(&detail),
            lists: Some(lists),
            checks_error,
        };
        h.vm_with(S, false, &src).peek.unwrap()
    };
    assert_eq!(with(&loading, None).changed, Some(PeekBlock::Loading));
    let p = with(&failed, Some("rate limit, retry at 14:05"));
    assert_eq!(
        p.changed,
        Some(PeekBlock::Failed(
            "Could not load changes — GitHub answered 502".into()
        ))
    );
    assert_eq!(
        p.checks,
        Some(PeekBlock::Failed(
            "Could not load checks — rate limit, retry at 14:05".into()
        ))
    );
    assert_eq!(
        neil_ui::stage::peek::warn_line("checks", "timeout"),
        "Could not load checks — timeout"
    );
    assert!(
        !p.facts.is_empty() && !p.lines.is_empty(),
        "the other blocks stay"
    );

    // A needs-you row: its reason with `Enter`; a watched one has `CLOUD`, no terminal
    // line and no last message.
    select(&mut h, RowId::Object(ObjectRef::Session(nth(1))));
    let ask = h.vm(S, false).peek.unwrap();
    assert_eq!(
        ask.reason,
        "Asks a question. `Enter` shows it on the stage."
    );
    assert_eq!(ask.reason_words, "asks a question");
    assert_eq!(ask.state, "asks · waiting 11m");
    assert_eq!(ask.lines, ["Compiling demo", "tests: ok"]);
    assert!(ask.verdict.is_empty());
    select(&mut h, RowId::Object(ObjectRef::Session(nth(0))));
    let away = h.vm(S, false).peek.unwrap();
    assert_eq!(away.kind, PeekKind::Watched);
    assert!(away.cloud && !away.hosted && away.lines.is_empty() && away.lines_head.is_empty());
    assert_eq!(away.reason_words, "asks a question · on claude.ai");
    assert_eq!(away.state, "asks · waiting 10m");
    select(&mut h, RowId::Object(ObjectRef::Session(nth(2))));
    let stuck = h.vm(S, false).peek.unwrap();
    assert_eq!(
        stuck.reason,
        "Stalled. No output for 17m. `Enter` shows it on the stage."
    );

    // An ended session: "Ended with exit 1." · next steps · Changed · the last lines.
    let i = h.index[&nth(10)];
    h.fx.views[i].facts.status = "exited".into();
    select(&mut h, RowId::Object(ObjectRef::Session(nth(10))));
    let mut exit = event_at("session.exited", NOW - 7800 + 41 * 60);
    exit.data = serde_json::json!({"code": 1});
    let mut ended = detail.clone();
    ended.events.push(exit);
    let src = lens::PeekSrc {
        detail: Some(&ended),
        lists: Some(&lists),
        checks_error: None,
    };
    let peek = h.vm_with(S, false, &src).peek.unwrap();
    assert_eq!(peek.kind, PeekKind::Ended);
    assert_eq!(peek.verdict, "Ended with exit 1.");
    assert!(peek.state.starts_with("ended · "), "{}", peek.state);
    assert!(!peek.next_steps.is_empty() && peek.changed.is_some());
    assert_eq!(peek.lines, ["Compiling demo", "working"]);
    ended.events.last_mut().unwrap().data = serde_json::json!({"code": 0});
    let src = lens::PeekSrc {
        detail: Some(&ended),
        lists: Some(&lists),
        checks_error: None,
    };
    assert_eq!(
        h.vm_with(S, false, &src).peek.unwrap().verdict,
        "Ended ok after 41 min."
    );
}

/// §9.3 "Peek": a title row ("3 sessions · Add the CSV import · acme/api", state counts, the
/// table mark · branch · state or reason · where · age, "1 more is in Needs you"); a
/// fold and a group head (verdict with counts, the table with why kept); §9.4: with
/// marks the table of the marked sessions and "3 marked, 1 safe to archive.".
#[test]
fn the_peek_of_a_title_row_a_fold_a_head_and_the_marks_is_a_table() {
    use neil_ui::stage::peek::{self, PeekKind};
    let mut h = vm_fleet();
    let title = (h.rows(S).iter())
        .find_map(|r| match r {
            LensRow::Title { id, .. } => Some(RowId::Title(id.clone())),
            _ => None,
        })
        .expect("a title row");
    select(&mut h, title);
    let p = h.vm(S, false).peek.expect("a title row has a peek");
    assert_eq!(p.kind, PeekKind::Title);
    assert_eq!(p.title, "Add the CSV import");
    assert_eq!(p.sub, "3 sessions · Add the CSV import · acme/api");
    let m = |i: usize| lens::STATES[i].1;
    assert_eq!(
        p.counts,
        [(m(2), 1, "review"), (m(3), 1, "moving"), (m(4), 1, "quiet")]
    );
    let t = p.table.as_ref().unwrap();
    assert_eq!(t.columns, ["", "Branch", "State", "Where", "Age"]);
    let cells: Vec<Vec<&str>> = (t.rows.iter())
        .map(|r| r.cells.iter().map(String::as_str).collect())
        .collect();
    assert_eq!(
        cells,
        [
            vec!["", "review · #108", "lo", "3h 0m"],
            vec!["csv-import-12", "quiet", "lo", "2d"],
            vec!["", "moving", "cl", "37s"]
        ]
    );
    assert!(t.rows.iter().all(|r| r.mark.is_some() && r.id.is_some()));
    assert_eq!(
        (t.more.as_str(), p.note.as_str()),
        ("", "1 more is in Needs you")
    );

    // The stale fold: a verdict with counts and the table.
    select(&mut h, RowId::Fold(lens::STALE_FOLD.into()));
    let p = h.vm(S, false).peek.unwrap();
    assert_eq!(p.kind, PeekKind::Set);
    assert_eq!(p.title, "1 stale · no event for 14d or more");
    assert_eq!(p.verdict, "1 session, 1 safe to archive.");
    let t = p.table.as_ref().unwrap();
    // The columns with no data in any row are not drawn (user feedback round 2).
    assert_eq!(t.columns, ["", "Title", "Age"]);
    assert_eq!(t.rows[0].cells, ["Older thing", "20d"]);

    // A group head and the head of Needs you (a head is never selected: by its name).
    let now = h.fx.now;
    let p = peek::head_peek(h.st(), S, "acme/api", now).expect("the group api");
    assert_eq!(
        p.verdict,
        "6 sessions, 2 safe to archive. 1 has an open pull request."
    );
    let why: Vec<&str> = (p.table.as_ref().unwrap().rows.iter())
        .map(|r| r.cells[3].as_str())
        .collect();
    assert_eq!(
        why,
        [
            "kept · PR open",
            "",
            "kept · moving",
            "kept · moving",
            "kept · moving",
            ""
        ]
    );
    let mut today = h.st().rail[&nth(12)].clone();
    assert_eq!(peek::why_kept(&today, now), None);
    today.last_change = now - 3600;
    assert_eq!(peek::why_kept(&today, now), Some("kept · moved today"));
    let p = peek::head_peek(h.st(), S, lens::NEEDS_YOU, now).unwrap();
    assert_eq!(p.verdict, "6 sessions wait for you. 4 ask, 2 are stuck.");
    assert_eq!(p.table.as_ref().unwrap().rows.len(), 6);
    assert!(peek::head_peek(h.st(), S, "no such group", now).is_none());

    // Marks: the peek is the table of the marked sessions, whatever row is selected.
    lens_state(&mut h).marks = [nth(1), nth(8), nth(12)].into();
    let vm = h.vm(S, false);
    let p = vm.peek.expect("with marks the peek is their table");
    assert_eq!(p.kind, PeekKind::Marks);
    assert_eq!(p.id, vm.selected);
    assert_eq!(p.verdict, "3 marked, 1 safe to archive.");
    let tb = p.table.as_ref().unwrap();
    // Columns with no data are not drawn: find a cell by the name of its column.
    let col = |name: &str| tb.columns.iter().position(|c| *c == name).unwrap() - 1;
    let rows: Vec<(&str, &str)> = (tb.rows.iter())
        .map(|r| (r.cells[0].as_str(), r.cells[col("Why kept")].as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("Upgrade axum", "kept · asks"),
            ("Add the CSV import", "kept · PR open"),
            ("Older thing", "")
        ]
    );
    assert_eq!(tb.rows[1].cells[col("PR")], "#108");
    // §16: a marked check box says "marked".
    let page = h.page(S, false);
    assert_eq!(lens::box_label(&row_of(&page, 1)), "marked");
    assert_eq!(lens::box_label(&row_of(&page, 0)), "not marked");

    // A long set: the first rows and "+n more".
    let mut h = H::new(fixture_f2());
    h.press("alt+s");
    select(&mut h, RowId::More);
    let p = h.vm(S, false).peek.unwrap();
    let t = p.table.unwrap();
    assert_eq!(t.rows.len(), peek::TABLE_ROWS);
    assert!(
        t.more.starts_with('+') && t.more.ends_with(" more"),
        "{}",
        t.more
    );
}

/// §9.3 "Compact and a lens in a pane": the foot has four lines of the selected row:
/// title, state and age · verdict or reason · repository, branch, PR and checks in one
/// line · the last terminal line above the question (hosted; a watched row has none).
#[test]
fn the_compact_foot_has_four_lines() {
    let mut h = vm_fleet();
    select(&mut h, RowId::Object(ObjectRef::Session(nth(10))));
    let (detail, lists) = loaded();
    let src = lens::PeekSrc {
        detail: Some(&detail),
        lists: Some(&lists),
        checks_error: None,
    };
    let wide = h.vm_with(S, false, &src);
    assert!(wide.foot.is_none() && wide.peek.is_some());
    let vm = h.vm_with(S, true, &src);
    assert!(vm.peek.is_none(), "one column, no peek");
    let foot = vm.foot.expect("the foot");
    assert_eq!(
        foot.lines(),
        [
            "Split the router module · moving · 40s ago",
            "Working. 4 commits in the last hour.",
            "acme/api · split-router-module · 3 of 5 passed",
            "working"
        ]
    );
    // A list in a pane with no room for a side peek has the foot too.
    lens_state(&mut h).page.peek = stage::fit::Peek::Foot;
    assert!(h.vm(S, false).foot.is_some() && h.vm(S, false).peek.is_none());
    // A needs-you row: its reason; hosted: the line above the question, never the
    // question. Watched: no last line.
    select(&mut h, RowId::Object(ObjectRef::Session(nth(1))));
    let foot = h.vm(S, true).foot.unwrap();
    assert_eq!(
        foot.lines(),
        [
            "Upgrade axum · asks · waiting 11m",
            "asks a question",
            "acme/api",
            "tests: ok"
        ]
    );
    select(&mut h, RowId::Object(ObjectRef::Session(nth(0))));
    let foot = h.vm(S, true).foot.unwrap();
    assert_eq!(foot.verdict, "asks a question · on claude.ai");
    assert_eq!(foot.last, "");
    // A review row with no detail: the pull request and its checks in words.
    select(&mut h, RowId::Fold(lens::STALE_FOLD.into()));
    let foot = h.vm(S, true).foot.unwrap();
    assert_eq!(foot.title, "1 stale · no event for 14d or more");
    assert_eq!(foot.verdict, "1 session, 1 safe to archive.");
}

/// I10 over every view-model of the lens: no row, no label, no peek and no foot holds
/// the question, an option or the command of a session, on F and F2, for every row of
/// the page as the selected one. A reason is one of the fixed words.
#[test]
fn i10_no_question_text_in_any_row_peek_or_foot() {
    const WORDS: [&str; 8] = [
        "asks a question",
        "needs a permission",
        "asks to run a command locally",
        "CI failed · #",
        "stalled",
        "failed",
        "no event for ",
        "opened ",
    ];
    for fx in [fixture_f(), fixture_f2()] {
        let mut h = H::new(fx);
        h.press("alt+s j k");
        let questions: Vec<String> = (h.fx.meta.iter())
            .filter_map(|m| m.ask.as_ref().map(|a| a.question.clone()))
            .collect();
        let clean = |what: &str, text: &str| {
            assert!(
                !text.contains("(y/n)") && !text.contains("Demo question"),
                "{what}"
            );
            assert!(
                questions.iter().all(|q| !text.contains(q.as_str())),
                "{what}"
            );
        };
        let ids: Vec<RowId> = (h.page(S, false).iter())
            .filter_map(|r| r.id.clone())
            .collect();
        let mut needs = 0;
        for id in ids.into_iter().take(24) {
            lens_state(&mut h).selected = Some(id.clone());
            for compact in [false, true] {
                let vm = h.vm(S, compact);
                clean("the lens", &format!("{vm:?}"));
                for r in vm.columns.iter().flatten() {
                    clean("a label", &lens::row_aria(r));
                    if r.kind == RowKind::Needs {
                        needs += 1;
                        assert!(
                            WORDS.iter().any(|w| r.reason.starts_with(w)),
                            "not of the fixed list: {:?}",
                            r.reason
                        );
                    } else {
                        assert!(r.reason.is_empty() && r.sub.is_empty());
                    }
                }
                assert_eq!(vm.peek.is_some(), !compact, "{id:?}");
                assert_eq!(vm.foot.is_some(), compact, "{id:?}");
            }
        }
        assert!(needs > 0);
    }
}

/// §9.1 "Peek", §21 row 26: one detail load per rest of the selection (after the 120 ms
/// of the follow), a generation number so a late result is dropped, the last 32 kept, a
/// failed load as the cause of one warn line.
#[test]
fn the_peek_loader_loads_once_per_rest_drops_late_results_and_keeps_32() {
    use neil_core::detail::{CACHE_MAX, CommitRow, Lists, Outcome, REST_MS};
    use neil_ui::{brief::Load, stage::peek::PeekLoader};
    assert_eq!(
        REST_MS as i64,
        lens::PEEK_FOLLOW_MS,
        "the rest is the follow"
    );
    assert_eq!(CACHE_MAX, 32);
    let row = |n: usize| RowId::Object(ObjectRef::Session(nth(n)));
    let fresh = || Outcome::Fresh {
        lists: Lists {
            commits: vec![CommitRow {
                sha7: "a41f9c2".into(),
                subject: "Move read routes".into(),
                at: NOW - 60,
            }],
            total_commits: 1,
            ..Lists::default()
        },
        etag: None,
    };
    let mut l = PeekLoader::default();
    // Not before the selection has rested; then one load, and no second one.
    l.rest(Some(&row(1)), 7, 1_000);
    assert_eq!(l.due_at(), Some(1_000 + REST_MS));
    assert!(l.due(1_000 + REST_MS - 1).is_none(), "not before the rest");
    let a = l.due(1_000 + REST_MS).expect("one load for the rest");
    assert_eq!(
        (a.id.as_str(), a.generation),
        (nth(1).as_str(), l.generation())
    );
    assert!(
        l.due(5_000).is_none() && l.due_at().is_none(),
        "one load per rest"
    );
    assert_eq!(
        l.lists(&nth(1), NOW).load,
        Load::Loading,
        "a skeleton meanwhile"
    );
    // The selection moves on before the result: the late result is dropped.
    l.rest(Some(&row(2)), 7, 6_000);
    assert_ne!(a.generation, l.generation());
    assert!(!l.finish(&a, fresh(), 6_050), "a late result is dropped");
    assert_eq!(l.kept(), 0);
    assert_eq!(l.lists(&nth(1), NOW).load, Load::Loading);
    let b = l.due(6_000 + REST_MS).unwrap();
    assert!(l.finish(&b, fresh(), 6_300));
    let lists = l.lists(&nth(2), NOW);
    assert_eq!(lists.load, Load::Idle);
    assert_eq!(lists.commits[0].1, "Move read routes");
    // The same row again, unchanged: no load. A row that is no session: nothing waits.
    l.rest(Some(&row(2)), 7, 7_000);
    assert!(l.due(8_000).is_none());
    l.rest(Some(&RowId::More), 0, 8_000);
    assert!(l.due_at().is_none() && l.due(9_000).is_none());
    l.rest(Some(&row(2)), 7, 9_000);
    assert!(
        l.due(9_000 + REST_MS).is_none(),
        "kept and unchanged: no load"
    );
    // A failed load: the cause, for the one warn line of the block.
    l.rest(Some(&row(3)), 1, 10_000);
    let c = l.due(10_000 + REST_MS).unwrap();
    let failed = Outcome::Failed {
        cause: "GitHub answered 502".into(),
    };
    assert!(l.finish(&c, failed, 10_200));
    assert_eq!(
        l.lists(&nth(3), NOW).load,
        Load::Failed("GitHub answered 502".into())
    );
    // The last 32 are kept, the oldest goes.
    let mut t = 20_000;
    for n in 100..100 + 2 * CACHE_MAX {
        l.rest(Some(&row(n)), 1, t);
        let r = l.due(t + REST_MS).unwrap();
        assert!(l.finish(&r, fresh(), t + REST_MS + 1));
        t += 1_000;
        assert!(l.kept() <= CACHE_MAX);
    }
    assert_eq!(l.kept(), CACHE_MAX);
    assert_eq!(
        l.lists(&nth(2), NOW).load,
        Load::Loading,
        "the oldest is gone"
    );
    assert_eq!(l.lists(&nth(100 + 2 * CACHE_MAX - 1), NOW).load, Load::Idle);
}

// ---------------------------------------------------------------------------------------
// Review round of 10b: the stuck verdict, the stall fact, the action row fit, the cells
// of a title row, the mode word
// ---------------------------------------------------------------------------------------

/// A session that is stuck never reads as moving (§9.3 "Verdict"): a stalled terminal
/// that still runs has no "Working." verdict, its reason sentence says the stall; with
/// failed checks it has the "CI failed" row. "no output for N" counts from the stall fact
/// (`vt.stall`), not from the newest event (a note, a pin, the stall event itself).
#[test]
fn a_stuck_row_never_reads_working_and_counts_from_the_last_output() {
    let mut h = H::new(fleet(&[
        ("acme/api", "Fix flaky upload test", Is::Stuck),
        ("acme/api", "One", Is::Moving),
        ("acme/api", "Two", Is::Stuck),
    ]));
    h.press("alt+s");
    let id = nth(0);
    assert!(!h.watched(&id));
    select(&mut h, RowId::Object(ObjectRef::Session(id.clone())));
    // What the window loaded: a terminal that runs, no pull request.
    let detail = neil_ui::SessionDetail {
        events: vec![event_at("session.spawned", NOW - 7800)],
        now: NOW,
        ..neil_ui::SessionDetail::default()
    };
    let (_, lists) = loaded();
    let src = lens::PeekSrc {
        detail: Some(&detail),
        lists: Some(&lists),
        checks_error: None,
    };
    for src in [&src, &lens::PeekSrc::default()] {
        let peek = h.vm_with(S, false, src).peek.expect("a peek");
        assert!(peek.state.starts_with("stuck"), "{}", peek.state);
        assert_eq!(peek.verdict, "", "no row of the verdict table is a stall");
        assert_eq!(
            peek.reason,
            "Stalled. No output for 15m. `Enter` shows it on the stage."
        );
    }
    let foot = h.vm_with(S, true, &src).foot.expect("a foot");
    assert_eq!(foot.verdict, "stalled · no output for 15m");

    // The stall fact: the last output was 2 h ago; the newest event is the stall event.
    let stall = neil_core::Event {
        data: serde_json::json!({"secs": 3600}),
        ..event_at("vt.stall", NOW - 3600)
    };
    let events = [event_at("vt.activity", NOW - 7300), stall.clone()];
    assert_eq!(neil_ui::rail::stalled_output_at(&events), Some(NOW - 7200));
    let resumed = [stall, event_at("vt.resumed", NOW - 60)];
    assert_eq!(neil_ui::rail::stalled_output_at(&resumed), None);
    assert_eq!(neil_ui::rail::stalled_output_at(&[]), None);
    let mut rail = (*h.fx.state.rail).clone();
    let stalls = [(id.clone(), NOW - 7200), (nth(1), NOW - 7200)].into();
    neil_ui::rail::mark_stalls(&mut rail, &stalls);
    assert_eq!(rail[&id].output_at, NOW - 7200);
    assert_eq!(rail[&nth(1)].output_at, 0, "only a stuck session has it");
    assert_eq!(rail[&nth(2)].output_at, 0, "no stall fact: the last event");
    assert_eq!(
        rail[&id].last_change,
        NOW - 900,
        "the age is the last event"
    );
    h.fx.state.rail = std::sync::Arc::new(rail);
    lens::refresh(&mut h.fx.state);
    let vm = h.vm(S, false);
    let row = vm.columns.iter().flatten().find(|r| r.selected).unwrap();
    assert!(
        row.sub.starts_with("stalled · no output for 2h"),
        "{}",
        row.sub
    );
    assert_eq!(vm.peek.unwrap().reason_words, "stalled · no output for 2h");

    // Failed checks: the "CI failed" row, with or without the detail; never "Working.".
    let mut fx = fleet(&[("acme/api", "Paginate", Is::Stuck)]);
    fx.views[0].prs = vec![PrView {
        repo: "acme/api".into(),
        number: 479,
        light: Light::Red,
        stage: "open".into(),
    }];
    let fx = fixture_of(fx.views, fx.meta, &BTreeMap::new());
    let mut h = H::new(fx);
    h.press("alt+s");
    select(&mut h, RowId::Object(ObjectRef::Session(nth(0))));
    for src in [&src, &lens::PeekSrc::default()] {
        let peek = h.vm_with(S, false, src).peek.expect("a peek");
        assert_eq!(
            peek.verdict,
            "Checks failed on #479. The session is idle and does not know."
        );
        assert_eq!(peek.reason_words, "CI failed · #479");
    }
}

/// §4.3, §9.3: the action row fits its width. The chips of the row are dropped from the
/// right, `.` says how many; `Enter`, `/` filter, `.` and `,` are never dropped.
#[test]
fn the_action_row_fits_its_width() {
    let mut h = H::new(fixture_f());
    h.press("alt+s");
    select_hosted(&mut h);
    // A page with room for every chip.
    lens_state(&mut h).page.col_w = 2000;
    let wide = h.vm(S, false).actions;
    let own = 2..wide.len() - 3;
    assert!(own.len() >= 5, "{wide:?}");
    assert!(wide.iter().all(|a| !a.label.contains("(+")), "{wide:?}");
    // A cap is the key as the screen writes it; the key is the registry's.
    assert_eq!(
        (wide[0].keys.join(" "), wide[0].caps.join(" ")),
        ("enter".into(), "Enter".into())
    );
    let text = |a: &lens::LensAction| format!("{} {}", a.keys.join(" "), a.label);
    let mut last = wide.len();
    for width in [1440.0, 1024.0, 760.0, 560.0, 300.0, 0.0] {
        let fit = lens::fit_actions(wide.clone(), own.clone(), width);
        let dropped = wide.len() - fit.len();
        assert!(fit.len() <= last, "{width}: narrower never has more");
        last = fit.len();
        let t: Vec<String> = fit.iter().map(text).collect();
        assert_eq!(t[..2], [text(&wide[0]), text(&wide[1])], "{width}");
        assert!(t.iter().any(|x| x == ", menu"), "{width}: {t:?}");
        let dot = fit.iter().find(|a| a.keys == ["."]).expect("the `.` chip");
        if dropped == 0 {
            assert_eq!(fit, wide);
            continue;
        }
        // What is dropped first is the row's own, from the right.
        let own_dropped = dropped.min(own.len());
        assert_eq!(
            dot.label,
            format!("all actions (+{own_dropped})"),
            "{width}"
        );
        let kept = own.len() - own_dropped;
        assert_eq!(fit[2..2 + kept], wide[2..2 + kept], "{width}");
        // `Esc back` goes only when no chip of the row is left.
        assert_eq!(fit.len() == 4, dropped > own.len(), "{width}: {t:?}");
        assert!(lens::actions_px(&fit) <= width || fit.len() == 4, "{width}");
    }
    // The lens fits the row to its page: 760 wide and one column.
    lens_state(&mut h).page = lens::Page {
        cols: 1,
        col_w: 760,
        peek: neil_ui::stage::fit::Peek::Foot,
        ..lens_state(&mut h).page
    };
    let narrow = h.vm(S, true).actions;
    assert!(narrow.len() < wide.len());
    assert!(lens::actions_px(&narrow) <= 760.0);
    assert_eq!(narrow, lens::fit_actions(wide, own, 760.0));
}

/// A title row draws the count cells that a title row of the page fills, and no other:
/// the title has the room of the rest (a column of 480).
#[test]
fn a_title_row_leaves_out_the_cells_no_row_of_the_page_fills() {
    use neil_ui::rail::Mark;
    let title = |states: &[(Mark, usize)], above: &str| LensRowVm {
        kind: RowKind::Title,
        states: states.to_vec(),
        above: above.into(),
        ..LensRowVm::default()
    };
    let session = LensRowVm {
        kind: RowKind::Session,
        ..LensRowVm::default()
    };
    let mut page = vec![
        vec![title(&[(Mark::Rest, 2)], ""), session.clone()],
        vec![title(&[(Mark::Flowing, 1), (Mark::Rest, 4)], "")],
    ];
    lens::title_cells(&mut page, 2000);
    let no = lens::TitleCells {
        review: true,
        moving: false,
        quiet: false,
        above: true,
        short: false,
    };
    assert_eq!(page[0][0].no_cells, no);
    assert_eq!(page[1][0].no_cells, no, "the cells of a page are aligned");
    assert_eq!(page[0][1].no_cells, lens::TitleCells::default());
    page[1].push(title(&[(Mark::Ready, 1)], "+1 in Needs you"));
    lens::title_cells(&mut page, 2000);
    assert_eq!(page[0][0].no_cells, lens::TitleCells::default());

    // In the lens: two quiet sessions with one title, nothing above.
    let mut h = H::new(fleet(&[
        ("acme/web", "Bump dependencies (2)", Is::Quiet),
        ("acme/web", "Bump dependencies [3]", Is::Quiet),
        ("acme/web", "Other", Is::Moving),
    ]));
    h.press("alt+s");
    let row = (h.page(S, false).into_iter())
        .find(|r| r.kind == RowKind::Title)
        .expect("a title row");
    assert_eq!(
        row.no_cells,
        lens::TitleCells {
            review: true,
            moving: true,
            quiet: false,
            above: true,
            // B16: "Bump dependencies" is short; the long total fits beside it.
            short: false,
        }
    );
}

/// §2: the mode word of the Line is `Triage` · `Focus` · a lens name (mockups 12, 26).
#[test]
fn the_mode_word_is_the_name_of_the_lens_in_focus() {
    use neil_ui::stage::line::line_vm;
    let mut h = H::new(fixture_f());
    assert_eq!(line_vm(h.st(), None, None).mode, "Triage");
    h.press("alt+s");
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)));
    assert_eq!(line_vm(h.st(), None, None).mode, "Sessions");
    h.press("esc");
    assert_eq!(line_vm(h.st(), None, None).mode, "Triage");
}

/// §3: a watched session with no event beyond the stuck limit is stuck by Neil's own
/// rule, while the rail has it moving. The lens says stuck everywhere: the count of the
/// head (the count of the Line), the mark and the reason of the row, the peek.
#[test]
fn stuck_by_neils_own_rule_is_stuck_in_the_head_the_row_and_the_peek() {
    use neil_ui::rail::Mark;
    let fx = fleet(&[
        ("acme/api", "Zero", Is::Moving),
        ("acme/api", "Silent", Is::Moving),
        ("acme/api", "Two", Is::Moving),
    ]);
    let (mut views, meta) = (fx.views, fx.meta);
    assert!(meta[1].watched);
    views[1].last_change = NOW - 3 * 3600;
    let mut h = H::new(fixture_of(views, meta, &BTreeMap::new()));
    assert_eq!(h.st().stage.queue.counts.stuck, 1);
    h.press("alt+s");
    let vm = h.vm(S, false);
    let counts: Vec<(&str, usize)> = vm.head.buttons.iter().map(|b| (b.word, b.count)).collect();
    assert_eq!(
        counts,
        [
            ("asks", 0),
            ("stuck", 1),
            ("review", 0),
            ("moving", 2),
            ("quiet", 0)
        ]
    );
    let page: Vec<LensRowVm> = vm.columns.into_iter().flatten().collect();
    let row = page
        .iter()
        .find(|r| r.kind == RowKind::Needs)
        .expect("a needs-you row");
    assert_eq!(row.title, "Silent");
    assert_eq!((row.mark, row.age.as_str()), (Some(Mark::Stuck), "3h"));
    assert_eq!(row.reason, "no event for 3h");
    let head = page
        .iter()
        .find(|r| r.title == "acme/api")
        .expect("the group head");
    assert_eq!(head.states, [(Mark::Stuck, 1), (Mark::Flowing, 2)]);
    // The filter words follow: `stuck` keeps it, `moving` does not.
    set_filter(&mut h, "stuck");
    assert_eq!(kept(&h), [nth(1)].into());
    set_filter(&mut h, "moving");
    assert_eq!(kept(&h), [nth(0), nth(2)].into());
    set_filter(&mut h, "");
    select(&mut h, RowId::Object(ObjectRef::Session(nth(1))));
    let peek = h.vm(S, false).peek.expect("a peek");
    assert_eq!(peek.mark, Some(Mark::Stuck));
    assert_eq!(peek.state, "stuck · waiting 3h 0m");
    assert_eq!(peek.verdict, "", "never \"Working.\"");
    assert_eq!(peek.reason_words, "no event for 3h");
}

/// A resize from 3 columns to 1 (§4.1, §9.1): one paging offset, so the page is found
/// again for the new room: the selected row stays on screen and the column is full.
#[test]
fn width_class_change_repages_and_fills_the_column() {
    let mut h = H::new(fixture_f());
    h.press("alt+s");
    // Wide: 3 columns of 10 lines; go to a later page.
    lens::set_page(&mut h.fx.state, S, 10 * LENS_LINE_PX, 3);
    h.press("pagedown");
    assert!(lens::window(h.st(), S).cols.len() == 3 && h.vm(S, false).offset > 0);
    let sel = h.selected(S).expect("a selection");
    // Compact: one column of 33 lines.
    lens::set_page(&mut h.fx.state, S, 33 * LENS_LINE_PX, 1);
    let vm = h.vm(S, true);
    let col: Vec<&LensRowVm> = vm.columns.iter().flatten().collect();
    assert_eq!(vm.columns.len(), 1);
    assert!(col.iter().any(|r| r.selected), "selection on screen");
    assert_eq!(vm.selected, Some(sel));
    assert!(col.len() >= 25, "a full column: {}", col.len());
}

// ---------------------------------------------------------------------------------------
// §9.2: the Queue lens (PLAN task 11.1)
// ---------------------------------------------------------------------------------------

const Q: LensId = LensId::Queue;

/// The kept rows of the Queue lens: (position, item key) in the order drawn.
fn queued(h: &H) -> Vec<(usize, ObjectRef)> {
    (h.rows(Q).into_iter())
        .filter_map(|r| match r {
            LensRow::Queued { object, pos } => Some((pos, object)),
            _ => None,
        })
        .collect()
}

/// The filter text of the Queue lens is typed; the keyboard is back on the list.
fn qfilter(h: &mut H, text: &str) {
    h.press("/");
    for c in text.chars() {
        match c {
            ' ' => h.press("space"),
            c => h.press(&c.to_string()),
        };
    }
    h.press("down");
    assert_eq!(h.st().stage_vm.layer, None, "`Down` goes to the list");
}

/// Every text of a view-model, for a search for a word that must not be there (I10).
fn all_text(vm: &LensVm) -> String {
    format!("{vm:?}")
}

/// §9.2: the rows are the queue in rank order, with the position (its place in the queue)
/// and the count of the head is the queue length (I16).
#[test]
fn queue_lens_is_rank_order_with_the_position() {
    let mut h = H::new(fixture_f());
    h.press("alt+g");
    let items = h.st().stage.queue.items.clone();
    assert_eq!(items.len(), 75);
    let rows = queued(&h);
    assert_eq!(rows.len(), 75);
    for (i, (pos, o)) in rows.iter().enumerate() {
        assert_eq!(*pos, i + 1, "the position is the place in the queue");
        assert!(o.is_item(&items[i].key), "row {i}: {o:?}");
    }
    // The ranks fall (§3: wait × weight, Neil items first, pinned first).
    let now = h.fx.now;
    assert!(items.windows(2).all(|w| w[0].rank(now) >= w[1].rank(now)));
    let vm = h.vm(Q, false);
    let page: Vec<&LensRowVm> = vm.columns.iter().flatten().collect();
    assert!(page.iter().all(|r| r.kind == RowKind::Queued));
    assert_eq!(page[0].pos, "1");
    assert!(!page[0].title.is_empty(), "a row has its title cell");
    assert_eq!(
        vm.queue_keep, [true; 8],
        "at the default room every cell fits"
    );
    assert_eq!(
        neil_ui::stage::lens::queue_keep(664),
        [true, true, true, false, false, false, false, true],
        "narrower: profile, repo, wait, what it needs go in that order"
    );
    let k = neil_ui::stage::lens::queue_keep(400);
    assert!(k[0] && k[1] && k[2] && k[7] && !k[3] && !k[4] && !k[5] && !k[6]);
    assert_eq!(page[3].pos, "4");
    assert!(vm.queue_cols && vm.table.len() == 8, "{:?}", vm.table);
    // I16: the head counts the queue; the Line reads the same function.
    let c = h.st().stage.queue.counts;
    assert_eq!(vm.head.count, "75 waiting");
    assert_eq!(c.total, 75);
    assert_eq!(vm.head.buttons[0].count, c.asks);
    assert_eq!(vm.head.buttons[1].count, c.stuck);
    assert_eq!(vm.head.places, "9 PRs · 2 runs · 1 config");
    assert_eq!(vm.head.order, "by rank (wait × weight)");
    assert!(
        vm.head
            .summary
            .starts_with("75 waiting · 40 asks · 23 stuck")
    );
    // A row of a session: the marks of ask and stuck, the words of the kinds.
    assert_eq!(page[0].kind_word, "ask");
    assert_eq!(page[0].mark, Some(neil_ui::rail::Mark::Blocked));
    let pr = page.iter().find(|r| r.kind_word == "PR").expect("a PR row");
    assert_eq!(pr.mark, None);
    assert!(!pr.can_mark, "only a session row takes a mark");
}

/// The start of the selection is the first row that is no head (§9.1), with Handled
/// at the end of the list; a remembered row wins only after `Esc` from a row it opened.
#[test]
fn queue_lens_starts_on_its_first_row_not_a_head() {
    let mut h = H::new(fixture_f());
    // One act in Handled: its head and row are last.
    h.press("alt+g shift+down");
    let rows = h.rows(Q);
    let at = rows.len() - 2;
    assert!(
        matches!(&rows[at], LensRow::Head { name } if name == "Handled"),
        "{:?}",
        &rows[at..]
    );
    assert!(matches!(&rows[at + 1], LensRow::Handled(_)));
    let first = h.rows(Q)[0].id();
    assert!(matches!(h.rows(Q)[0], LensRow::Queued { pos: 1, .. }));
    assert_eq!(lens::first(&rows), first);
    h.press("j j j");
    h.press("alt+s alt+g");
    assert_eq!(
        h.selected(Q),
        first,
        "opened by its key: the first row again"
    );
    // Only Handled rows: the first one that is no head.
    let mut h = H::new(fleet(&[("acme/api", "Quiet one", Is::Quiet)]));
    let id = nth(0);
    h.fx.state.stage_vm.handled.push(stage::HandledAct {
        key: stage::queue::ItemKey::new(stage::queue::ItemKind::Ask, id.as_str()),
        act: ActKind::Snoozed,
        at: h.fx.now - 60,
    });
    h.press("alt+g");
    assert!(matches!(h.selected(Q), Some(RowId::Handled(_))));
}

/// §9.2 `why here`: `ask, waited 19h, weight 4×`; a watched wait is a lower bound; a
/// Neil item is first; the sort never changes the words.
#[test]
fn queue_lens_why_here_says_kind_wait_and_weight() {
    let mut h = H::new(fixture_f());
    h.press("alt+g");
    let vm = h.vm(Q, false);
    let page: Vec<&LensRowVm> = vm.columns.iter().flatten().collect();
    let items = h.st().stage.queue.items.clone();
    for (r, i) in page.iter().zip(&items) {
        let w = i.kind.weight();
        assert!(
            r.why.starts_with(&format!("{}, waited ", i.kind.word())),
            "{}",
            r.why
        );
        assert!(r.why.ends_with(&format!(", weight {w}×")), "{}", r.why);
        assert!(
            !r.age.is_empty() && r.why.contains(&r.age),
            "{} / {}",
            r.why,
            r.age
        );
    }
    // The oldest ask waits 2 d on claude.ai: `≥`.
    assert_eq!(page[0].why, "ask, waited 2d, weight 4×");
    assert!(page.iter().any(|r| r.why.starts_with("stuck, waited ")));
    assert!(page.iter().any(|r| r.why.starts_with("PR, waited ")));
    // A Neil item: class 0, first, by age.
    let neil = stage::queue::QueueItem {
        kind: stage::queue::ItemKind::Neil,
        ..items[0].clone()
    };
    assert_eq!(
        stage::queue::why_here(&neil, h.fx.now),
        "Neil, waited 2d, first"
    );
    // The aria label of a row says the position and the reason.
    let label = lens::row_aria(page[0]);
    assert!(
        label.contains("position 1") && label.contains("asks you"),
        "{label}"
    );
    // The reason is a word of the fixed list; no question text in any row (I10).
    assert!(!all_text(&vm).contains("Demo question"), "I10");
}

/// §9.2 `s`: rank, age, kind; stable; the position stays the place in the queue.
#[test]
fn queue_lens_s_sorts_by_age_or_by_kind_and_is_stable() {
    let mut h = H::new(fixture_f());
    h.press("alt+g");
    let rank = queued(&h);
    let items = h.st().stage.queue.items.clone();
    let key = |o: &ObjectRef| items.iter().position(|i| o.is_item(&i.key)).unwrap();

    h.press("s");
    let by_age = queued(&h);
    assert_eq!(by_age.len(), 75);
    let since: Vec<i64> = by_age.iter().map(|r| items[key(&r.1)].since).collect();
    assert!(
        since.windows(2).all(|w| w[0] <= w[1]),
        "the longest wait first"
    );
    assert!(
        by_age.iter().all(|(p, o)| *p == key(o) + 1),
        "the position is the queue's"
    );
    assert_ne!(rank, by_age);
    let vm = h.vm(Q, false);
    assert_eq!(vm.head.order, "by age");
    // Equal waits keep the rank order (stable).
    for w in by_age.windows(2) {
        if items[key(&w[0].1)].since == items[key(&w[1].1)].since {
            assert!(w[0].0 < w[1].0, "{w:?}");
        }
    }
    h.press("s");
    let by_kind = queued(&h);
    let kinds: Vec<_> = by_kind.iter().map(|r| items[key(&r.1)].kind).collect();
    assert!(kinds.windows(2).all(|w| w[0] <= w[1]), "{kinds:?}");
    for w in by_kind.windows(2) {
        if items[key(&w[0].1)].kind == items[key(&w[1].1)].kind {
            assert!(w[0].0 < w[1].0, "rank order within a kind");
        }
    }
    assert_eq!(h.vm(Q, false).head.order, "by kind");
    // A second pass gives the same order (a pure function of the queue).
    assert_eq!(queued(&h), by_kind);
    h.press("s");
    assert_eq!(queued(&h), rank, "back to rank order");
    assert_eq!(h.vm(Q, false).head.order, "by rank (wait × weight)");
}

/// §6.5 rule 5, §7.4: Handled is the end of the lens; its rows hold no text of a session
/// (I10); `opened` says when it returns; `Enter` opens the item.
#[test]
fn queue_lens_ends_with_handled_and_holds_no_question_text() {
    let mut h = H::new(fixture_f());
    h.press("alt+g");
    let first = h.sessions(Q)[0].clone();
    // Snooze the first row (no marks: queue order on the row, §12.4).
    h.press("shift+down");
    let rows = h.rows(Q);
    let n = rows.len();
    let LensRow::Handled(act) = &rows[n - 1] else {
        panic!("{:?}", rows[n - 1]);
    };
    assert_eq!(act.act, ActKind::Snoozed);
    assert_eq!(act.key.id, first.as_str());
    assert!(matches!(&rows[n - 2], LensRow::Head { name } if name == "Handled"));
    assert_eq!(
        n,
        75 + 2,
        "Handled is in no count: the queue rows are the same 75"
    );
    assert_eq!(h.vm(Q, false).head.count, "75 waiting");

    // An opened item: `opened · ask · {title} · {age} · returns at {time}`.
    let away = h.sessions(Q)[1].clone();
    let at = h.fx.now - 120;
    h.fx.state.stage.opened.insert(away.clone(), at);
    h.fx.state.stage_vm.handled.insert(
        0,
        stage::HandledAct {
            key: stage::queue::ItemKey::new(stage::queue::ItemKind::Ask, away.as_str()),
            act: ActKind::Opened,
            at,
        },
    );
    lens::refresh(&mut h.fx.state);
    lens::set_page(&mut h.fx.state, Q, 100 * LENS_LINE_PX, 2);
    let vm = h.vm(Q, false);
    let handled: Vec<&LensRowVm> = vm
        .columns
        .iter()
        .flatten()
        .filter(|r| r.kind == RowKind::Handled)
        .collect();
    assert_eq!(handled.len(), 2);
    let opened = handled[0];
    assert_eq!(opened.act, "opened");
    assert_eq!(opened.kind_word, "ask");
    assert_eq!(opened.title, h.st().rail.get(&away).unwrap().title);
    assert_eq!(opened.age, "2m ago");
    let zone = h.cfg.notify.quiet.utc_offset_minutes.unwrap_or(0) * 60;
    let back = neil_ui::views::ledger::limits::clock(at + stage::queue::OPENED_SECS, zone);
    assert_eq!(opened.note, format!("returns at {back}"));
    assert_eq!(handled[1].act, "snoozed");
    assert_eq!(handled[1].note, "wakes by itself · Ctrl+Z restores it");
    // Never question, option or answer text, in a row, the peek or a label (I10).
    assert!(!all_text(&vm).contains("Demo question"));
    for r in &handled {
        assert!(!lens::row_aria(r).contains("question"));
    }
    // `Enter` on a row of Handled opens its item; `Esc` comes back to the row.
    h.press("end");
    let sel = h.selected(Q).unwrap();
    assert!(matches!(sel, RowId::Handled(_)), "{sel:?}");
    h.press("enter");
    assert_eq!(h.object(), Some(ObjectRef::Session(first)));
    h.press("esc");
    assert_eq!(h.object(), Some(ObjectRef::Lens(Q)));
    assert_eq!(h.selected(Q), Some(sel), "the row it opened");
    // Handled rows take no mark and no queue order.
    assert!(h.press("space").is_empty());
    assert!(h.marks(Q).is_empty());
    assert!(h.press("shift+down").is_empty());
}

/// §9.2 filter word `here`, §3, §17 row 3 and I17: only what can be acted on in Neil;
/// when only away items wait the list says so, never an all-clear.
#[test]
fn queue_lens_here_filter_and_no_false_all_clear() {
    let mut h = H::new(fixture_f());
    h.press("alt+g");
    let items = h.st().stage.queue.items.clone();
    let here: Vec<_> = items.iter().filter(|i| i.here).collect();
    assert!(
        here.len() < items.len() && here.len() > 12,
        "{}",
        here.len()
    );
    qfilter(&mut h, "here");
    let kept = queued(&h);
    assert_eq!(kept.len(), here.len());
    for (pos, o) in &kept {
        let i = &items[pos - 1];
        assert!(o.is_item(&i.key) && i.here, "{i:?}");
    }
    let vm = h.vm(Q, false);
    assert_eq!(vm.head.count, format!("{} of 75 waiting", here.len()));
    assert!(vm.head.field.accent && vm.head.field.value == "here");
    assert_eq!(vm.empty, "");
    // The count buttons are the queue's, not the rows' (I16).
    assert_eq!(vm.head.buttons[0].count, h.st().stage.queue.counts.asks);
    // `Esc` clears the filter and every row is back.
    h.press("esc");
    assert_eq!(queued(&h).len(), 75);

    // Only away items wait: `here` keeps nothing and says how many wait on claude.ai.
    let mut h = H::new(fleet(&[
        ("acme/api", "A", Is::AskAway),
        ("acme/web", "B", Is::AskAway),
        ("acme/web", "C", Is::Moving),
    ]));
    h.press("alt+g");
    assert_eq!(queued(&h).len(), 2);
    qfilter(&mut h, "here");
    assert!(queued(&h).is_empty());
    let vm = h.vm(Q, false);
    assert_eq!(vm.empty, "Nothing here needs you. 2 wait on claude.ai.");
    assert!(
        !vm.empty.contains("Nothing needs you"),
        "no false all-clear"
    );
    // Another word that matches nothing: not an all-clear either.
    h.press("esc");
    qfilter(&mut h, "zzz");
    assert_eq!(h.vm(Q, false).empty, "No match for “zzz” in 2 items.");
    // A kind word keeps the kinds; two words keep both.
    h.press("esc");
    qfilter(&mut h, "stuck");
    assert!(queued(&h).is_empty());
    h.press("esc");
    qfilter(&mut h, "asks");
    assert_eq!(queued(&h).len(), 2);

    // An empty queue says what the stage says (clear, filtered or stale), via one function.
    let mut h = H::new(fleet(&[("acme/web", "C", Is::Moving)]));
    h.press("alt+g");
    let text = h.read(|st, _| {
        let c = stage::clear::clear_vm(st, st.stage_clock).expect("an empty queue");
        [Some(c.text), c.card]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ")
    });
    assert_eq!(h.vm(Q, false).empty, text);
    assert!(!text.is_empty());
}

/// §9.4 in the Queue lens: marks on session rows, a bulk act is one undo entry and a
/// line each in Handled; archive and the `.` list are the lens's own.
#[test]
fn queue_lens_marks_and_a_bulk_act_is_one_undo_entry() {
    let mut h = H::new(fixture_f());
    h.press("alt+g");
    assert!(h.press("space shift+j shift+j shift+down").is_empty());
    let marked = h.marks(Q);
    assert_eq!(marked.len(), 4);
    assert_eq!(marked, h.sessions(Q)[..4], "the first four rows, in order");
    let vm = h.vm(Q, false);
    let page: Vec<&LensRowVm> = vm.columns.iter().flatten().collect();
    assert!(page[..4].iter().all(|r| r.marked));
    assert!(lens::row_aria(page[0]).contains("marked"));
    assert_eq!(vm.marked, 4);
    let undo = h.st().stage_vm.undo.len();
    let handled = h.st().stage_vm.handled.len();
    h.press(".");
    let out = h.press("down enter");
    assert!(
        matches!(&out[..], [Cmd::Batch(Batch::Overlay { ids, edit: OverlayEdit::Snooze(Some(_)) })]
            if *ids == marked),
        "{out:?}"
    );
    let vm = &h.st().stage_vm;
    assert_eq!(vm.undo.len(), undo + 1, "one entry for the bulk act");
    assert_eq!(vm.handled.len(), handled + 4, "a line each in Handled");
    assert!(h.marks(Q).is_empty());
    // The four lines are the end of the list.
    let rows = h.rows(Q);
    assert_eq!(
        rows.iter()
            .filter(|r| matches!(r, LensRow::Handled(_)))
            .count(),
        4
    );
    let back = h.press("ctrl+z");
    assert_eq!(back.len(), 4);
    assert_eq!(h.st().stage_vm.undo.len(), undo);
    assert_eq!(h.st().stage_vm.handled.len(), handled);
    assert!(!h.rows(Q).iter().any(|r| matches!(r, LensRow::Handled(_))));
    // Archive of marked rows: the confirm lists them, `Ctrl+Enter` does it, one entry.
    h.press("space shift+j");
    let marked = h.marks(Q);
    h.press("a");
    let out = h.press("ctrl+enter");
    assert!(
        matches!(&out[..], [Cmd::Batch(Batch::Archive(ids))] if *ids == marked),
        "{out:?}"
    );
    assert_eq!(h.st().stage_vm.undo.len(), undo + 1);
}

/// The peek of a Queue row says the position and why it is here; a row that is no session
/// has its own words; the action row names `s`.
#[test]
fn queue_lens_peek_and_action_row() {
    let mut h = H::new(fixture_f());
    h.press("alt+g");
    let peek = h.vm(Q, false).peek.expect("a peek");
    assert!(peek.sub.ends_with("position 1"), "{}", peek.sub);
    assert_eq!(peek.note, "Why here: ask, waited 2d, weight 4×");
    // A pull request: select its row by its id.
    h.press("j k");
    let (pos, o) = queued(&h)
        .into_iter()
        .find(|r| matches!(r.1, ObjectRef::Pr(_)))
        .unwrap();
    h.fx.state
        .stage_vm
        .lenses
        .iter_mut()
        .find(|l| l.0 == Q)
        .unwrap()
        .1
        .selected = Some(RowId::Object(o));
    lens::refresh(&mut h.fx.state);
    let vm = h.vm(Q, false);
    let peek = vm.peek.expect("a peek");
    assert!(
        peek.sub.contains(&format!("position {pos}")) && peek.sub.starts_with("PR"),
        "{}",
        peek.sub
    );
    assert!(peek.state.starts_with("PR, waited "), "{}", peek.state);
    assert_eq!(
        peek.reason,
        "review and approve. `Enter` shows it on the stage."
    );
    let words: Vec<&str> = vm.actions.iter().map(|a| a.label.as_str()).collect();
    assert!(
        words.contains(&"sort") && words.contains(&"filter"),
        "{words:?}"
    );
    // One wide column: the room of both, one line less for the column names.
    lens::set_page(&mut h.fx.state, Q, 40 * LENS_LINE_PX, 2);
    let win = lens::window(h.st(), Q);
    assert_eq!(win.cols.len(), 1);
    assert_eq!(win.cols[0].len(), 39);
}

/// §3: the word `here` in the Queue lens filter is the stage filter, as by the menu: the
/// field, `Esc` and a count click set and clear `stage.here_only`, ask for one board read
/// and show the Line chip. A filter the menu set is not cleared by an unrelated word.
#[test]
fn queue_lens_here_word_sets_and_clears_the_stage_filter() {
    use neil_ui::stage::line::line_vm;
    let mut h = H::new(fixture_f());
    h.press("alt+g /");
    let out: Vec<Cmd> = "here"
        .chars()
        .flat_map(|c| h.press(&c.to_string()))
        .collect();
    assert!(h.st().stage.here_only);
    assert_eq!(
        out.iter().filter(|c| matches!(c, Cmd::Refresh)).count(),
        1,
        "{out:?}"
    );
    h.press("down");
    let chips = format!("{:?}", line_vm(h.st(), None, None).chips);
    assert!(chips.contains("filter: here"), "{chips}");
    assert_eq!(
        chips.matches("filter: here").count(),
        1,
        "one chip: {chips}"
    );
    // Other words keep their own `filter: …` chip.
    h.press("/ space a p i down");
    let chips = format!("{:?}", line_vm(h.st(), None, None).chips);
    assert!(
        chips.contains("filter: api") && chips.matches("filter: here").count() == 1,
        "{chips}"
    );
    h.press("/ backspace backspace backspace backspace down");
    // `Esc` clears the word and the stage filter, with one refresh.
    let out = h.press("esc");
    assert!(!h.st().stage.here_only);
    assert!(out.iter().any(|c| matches!(c, Cmd::Refresh)), "{out:?}");
    assert!(!format!("{:?}", line_vm(h.st(), None, None).chips).contains("filter: here"));
    // A menu filter stays through an unrelated filter word.
    h.fx.state.stage.here_only = true;
    qfilter(&mut h, "api");
    h.press("esc");
    assert!(h.st().stage.here_only);
    h.fx.state.stage.here_only = false;
    // I17: an empty queue under the filter is never an all-clear.
    let mut h = H::new(fleet(&[("acme/api", "A", Is::AskAway)]));
    h.press("alt+g /");
    for c in "here".chars() {
        h.press(&c.to_string());
    }
    assert!(h.st().stage.here_only);
}

// ---------------------------------------------------------------------------------------
// Hub views as lenses (§9.5, §12.4; PLAN task 11.2)
// ---------------------------------------------------------------------------------------

fn watched_pr(n: u64, mine: bool, ready: bool) -> neil_ui::views::prs::Watched {
    neil_ui::views::prs::Watched {
        repo: "acme/api".into(),
        number: n,
        title: format!("Demo pull request {n}"),
        author: if mine { "me" } else { "alice" }.into(),
        mine,
        ready,
        reasons: if ready {
            vec![]
        } else {
            vec!["changes requested".into()]
        },
        head_sha: format!("{n:040x}"),
        url: format!("https://github.com/acme/api/pull/{n}"),
        label: "team".into(),
    }
}

/// The classic PRs data: 301 and 304 of others and ready, 302 my own, 303 not ready, 305
/// with no known head, 300 not ready (it is first in the list of the view).
fn hub_prs() -> neil_ui::views::prs::Data {
    let mut no_head = watched_pr(305, false, true);
    no_head.head_sha.clear();
    neil_ui::views::prs::Data {
        watched: vec![
            watched_pr(300, false, false),
            watched_pr(301, false, true),
            watched_pr(302, true, true),
            watched_pr(303, false, false),
            watched_pr(304, false, true),
            no_head,
        ],
        policies: vec![neil_ui::views::prs::RepoPolicy {
            repo: "acme/api".into(),
            approve_allowed: true,
            auto_merge_allowed: true,
        }],
        configured: vec!["acme/api".into()],
        ..Default::default()
    }
}

fn hub_h() -> H {
    let mut fx = fixture_f();
    fx.state.hub.data.prs = hub_prs();
    fx.state.hub.data.ledger.today = "2026-12-08".into();
    H::new(fx)
}

/// The pull request of the row the PRs list has selected.
fn selected_pr(h: &H) -> Option<String> {
    let st = h.st();
    let rows = neil_ui::views::prs::rows(st);
    neil_ui::views::list::selected(&rows, &st.hub.prs.list)
        .filter(|r| !r.header)
        .map(|r| r.key)
}

fn approves(out: &[Cmd]) -> Vec<&Vec<neil_ui::views::prs::PrTarget>> {
    out.iter()
        .filter_map(|c| match c {
            Cmd::ApprovePrs(items, _) => Some(items),
            _ => None,
        })
        .collect()
}

fn confirm_of(h: &H) -> Option<Confirm> {
    h.st().stage_vm.pane().and_then(|p| p.input.confirm.clone())
}

/// §9.5: Pull requests, Feed, Ledger, Diary and Settings each open by their `Alt` key (and
/// by the menu) as a lens in the pane, and show the body of their view: the screen the
/// classic layout draws for it (`views::screen`, one `ViewScreen`), selected from the view's
/// own list.
#[test]
fn hub_lenses_open_by_their_key_and_show_their_view_body() {
    use neil_ui::registry::ViewId;
    let km = neil_ui::Keymap::defaults();
    let all = [
        ("alt+r", LensId::PullRequests, ViewId::Prs),
        ("alt+f", LensId::Feed, ViewId::Feed),
        ("alt+l", LensId::Ledger, ViewId::Ledger),
        ("alt+d", LensId::Diary, ViewId::Diary),
        ("ctrl+,", LensId::Settings, ViewId::Settings),
    ];
    for (key, lens, view) in all {
        for by_menu in [false, true] {
            let mut h = hub_h();
            // The menu is `Ctrl+Shift+Space`; its panel has the same chords (§9.6).
            let menu = if by_menu { "ctrl+shift+space " } else { "" };
            h.press(&format!("{menu}{key}"));
            assert_eq!(
                h.object(),
                Some(ObjectRef::Lens(lens)),
                "{key} menu {by_menu}"
            );
            assert_eq!(h.st().stage_vm.kind, StageKind::Lens);
            assert_eq!(h.st().stage_vm.layer, None);
            assert_eq!(stage::hub_lens::view_in_focus(h.st()), Some(view));
            // The body is the view's: the same screen the classic layout draws.
            let scr = neil_ui::views::screen(h.st(), view, &km);
            assert_eq!(scr.view, Some(view));
            assert!(!scr.title.is_empty() || !scr.rows.is_empty() || scr.empty.is_some());
            // The lens has no rows of the stage's own: the view's rows are its rows.
            assert!(h.rows(lens).is_empty(), "{key}");
        }
    }
    // The Sessions lens keeps its own rows.
    let mut h = hub_h();
    h.press("alt+s");
    assert_eq!(stage::hub_lens::view_in_focus(h.st()), None);
    // A key moves the list of the view: `j` is the next row of the PRs list.
    let mut h = hub_h();
    h.press("alt+r");
    let first = selected_pr(&h);
    h.press("j");
    assert_ne!(selected_pr(&h), first, "j moves the list of the view");
    h.press("k");
    assert_eq!(selected_pr(&h), first);
    // `Esc` goes back; nothing was sent on the way.
    assert!(h.press("esc").is_empty());
    assert_ne!(h.st().stage_vm.kind, StageKind::Lens);
}

/// §9.1 S4: the PR lens lists what is ready to approve first, so `Alt+R` selects its first
/// ready row (300, the first row of the view, is not ready). A lens opened again starts
/// there again.
#[test]
fn pr_lens_starts_on_its_first_ready_row() {
    let mut h = hub_h();
    h.press("alt+r");
    assert_eq!(selected_pr(&h).as_deref(), Some("acme/api#301"));
    h.press("j j j");
    assert_ne!(selected_pr(&h).as_deref(), Some("acme/api#301"));
    // Left and opened again by its key: the start again.
    h.press("esc alt+r");
    assert_eq!(selected_pr(&h).as_deref(), Some("acme/api#301"));
    // Nothing ready: the first row that is no head.
    let mut h = hub_h();
    h.fx.state.hub.data.prs.watched.retain(|w| !w.ready);
    h.press("alt+r");
    assert_eq!(selected_pr(&h).as_deref(), Some("acme/api#300"));
}

/// I9 in the PR lens: `Shift+A` opens a confirm that lists the pull request at its head;
/// `Ctrl+Enter` sends it, every other key closes it; an own pull request, one that is
/// not ready, one with no head and `Esc` send nothing. `Ctrl+Shift+A` is approve all with
/// the list.
#[test]
fn pr_lens_approve_is_the_gate_and_the_confirm() {
    let mut h = hub_h();
    h.press("alt+r");
    assert_eq!(selected_pr(&h).as_deref(), Some("acme/api#301"));
    assert!(h.press("shift+a").is_empty());
    let want = neil_ui::views::prs::PrTarget {
        repo: "acme/api".into(),
        number: 301,
        head: format!("{:040x}", 301),
        title: "Demo pull request 301".into(),
    };
    assert_eq!(
        confirm_of(&h),
        Some(Confirm::ApprovePrs(vec![want.clone()], vec![]))
    );
    // The classic mode is not left open under the stage confirm.
    assert!(matches!(h.st().mode, Mode::Normal));
    // The head moves under the open confirm: what is sent is the head that was shown.
    for w in &mut h.fx.state.hub.data.prs.watched {
        w.head_sha = "f".repeat(40);
    }
    let out = h.press("ctrl+enter");
    assert_eq!(approves(&out), [&vec![want]]);
    assert_eq!(out.len(), 1);
    assert_eq!(confirm_of(&h), None);

    // Any other key closes it and sends nothing.
    for close in ["esc", "enter", "y", "j"] {
        let mut h = hub_h();
        h.press("alt+r shift+a");
        assert!(h.press(close).is_empty());
        assert!(h.press("ctrl+enter").is_empty(), "{close}");
    }
    // Own (302), not ready (303), no head (305): the gate of the view says no, no confirm.
    for n in [302, 303, 305] {
        let mut h = hub_h();
        h.press("alt+r");
        h.fx.state.hub.prs.list.sel = neil_ui::views::prs::rows(h.st())
            .iter()
            .position(|r| r.key == format!("acme/api#{n}"))
            .unwrap();
        h.press("shift+a");
        assert_eq!(confirm_of(&h), None, "#{n}");
        assert!(h.press("ctrl+enter").is_empty(), "#{n}");
        assert!(h.st().toast.is_some(), "#{n} says why");
    }
    // Approve all: the targets of the view's `approvable`, the list in the confirm.
    let mut h = hub_h();
    h.press("alt+r ctrl+shift+a");
    let all = neil_ui::views::prs::approvable(&h.st().hub.data.prs);
    assert_eq!(all.iter().map(|t| t.number).collect::<Vec<_>>(), [301, 304]);
    let text = h.read(stage::confirm_text).expect("its words");
    assert!(
        text.contains("acme/api#301") && text.contains("acme/api#304"),
        "{text}"
    );
    let out = h.press("ctrl+enter");
    assert_eq!(approves(&out), [&all]);
    // A repeat event of a held `Ctrl+Enter` commits nothing (F5).
    let mut h = hub_h();
    h.press("alt+r shift+a");
    assert!(h.press_repeat("ctrl+enter").is_empty());
    // Auto-merge is for my own pull request only: on 301 there is no confirm.
    let mut h = hub_h();
    h.press("alt+r shift+m");
    assert_eq!(confirm_of(&h), None);
}

/// §12.4: `[` and `]` in the Ledger lens are its period keys, in both directions.
#[test]
fn ledger_lens_period_keys_change_the_period() {
    let mut h = hub_h();
    h.press("alt+l");
    let today = h.st().hub.data.ledger.today.clone();
    let now = h.st().hub.ledger.period.clone();
    assert!(now.is_current(&today));
    h.press("[");
    let before = h.st().hub.ledger.period.clone();
    assert_eq!(before, now.prev(&today));
    assert_ne!(before, now);
    h.press("]");
    assert_eq!(h.st().hub.ledger.period, before.next(&today));
    assert!(h.st().hub.ledger.period.is_current(&today));
    // The same keys in another lens do not touch the Ledger.
    let mut h = hub_h();
    h.press("alt+f [ ]");
    assert_eq!(h.st().hub.ledger.period, now);
    // Neither key sends or locks the pane.
    let mut h = hub_h();
    h.press("alt+l");
    assert!(h.press("[ ]").is_empty());
    assert_eq!(
        h.st().stage_vm.pane().and_then(|p| p.input.locked.clone()),
        None
    );
}

/// §9.5: the Settings draft is kept when the lens is left, the Line says
/// `settings: unsaved`, and `Shift+X` discards it after a confirm that `Ctrl+Enter` ends.
#[test]
fn settings_lens_keeps_the_draft_and_discards_with_a_confirm() {
    let chips = |h: &H| -> Vec<String> {
        stage::line::line_of(h.st())
            .chips
            .iter()
            .map(|c| c.text.clone())
            .collect()
    };
    let mut h = hub_h();
    h.press("ctrl+,");
    assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::Settings)));
    assert!(chips(&h).is_empty());
    neil_ui::views::settings::draft::set(
        &mut h.fx.state.hub.settings.edits,
        "global.layout",
        toml::Value::String("stage".into()),
    );
    assert_eq!(chips(&h), ["settings: unsaved"]);
    let changes = neil_ui::views::settings::changes(h.st());
    assert!(changes > 0);
    // Leave the lens, come back: the draft is the same, the chip is on the whole way.
    assert!(h.press("esc").is_empty());
    assert_ne!(h.object(), Some(ObjectRef::Lens(LensId::Settings)));
    assert_eq!(chips(&h), ["settings: unsaved"]);
    assert_eq!(
        h.st().hub.settings.prompt,
        None,
        "no leave prompt: the draft is kept"
    );
    h.press("ctrl+,");
    assert_eq!(neil_ui::views::settings::changes(h.st()), changes);

    // Discard: a key in the lens that only asks; any other key keeps the draft.
    assert!(h.press("shift+x").is_empty());
    assert_eq!(confirm_of(&h), Some(Confirm::DiscardSettings));
    assert_eq!(neil_ui::views::settings::changes(h.st()), changes);
    let words = h.read(stage::confirm_text).expect("its words");
    assert!(words.starts_with("Discard"), "{words}");
    h.press("j");
    assert_eq!(
        neil_ui::views::settings::changes(h.st()),
        changes,
        "a stray key keeps it"
    );
    h.press("shift+x");
    // `Ctrl+Enter` does it, and the view reads the file again.
    let out = h.press("ctrl+enter");
    assert!(
        matches!(
            out[..],
            [Cmd::ReloadView(neil_ui::registry::ViewId::Settings)]
        ),
        "{out:?}"
    );
    assert_eq!(neil_ui::views::settings::changes(h.st()), 0);
    assert!(chips(&h).is_empty());
    // With no draft the key asks nothing.
    h.press("shift+x");
    assert_eq!(confirm_of(&h), None);
}

fn named_h() -> H {
    use neil_ui::artifacts::{Artifact, Loaded};
    let mut fx = fixture_f();
    fx.state.profile = "work".into();
    let art = |id: &str, published: bool, at: i64| Artifact {
        id: id.into(),
        url: format!("https://claude.ai/code/artifact/{id}"),
        title: Some(format!("Page {id}")),
        published,
        session_id: Some(nth(3).to_string()),
        cloud: false,
        local_file: None,
        updated_at: at,
    };
    fx.state.artifacts.data = Loaded {
        profile: "work".into(),
        rows: vec![art("aaaaaaaa01", true, 900), art("bbbbbbbb02", false, 950)],
        scanned_at: Some(990),
    };
    fx.state.notices = vec![neil_ui::Notice {
        session: nth(3),
        at: 980,
        bridge: "os".into(),
        reason: "needs_me".into(),
    }];
    H::new(fx)
}

/// §9.5, §9.6 (PLAN 15.2): Artifacts and Notices have no chord; the menu finds them by
/// name and they open as lenses with their first row. The row keys move, `Enter` opens the
/// page of an artifact (a `Cmd::OpenArtifact`, never a send) or the session of a notice on
/// the stage, `Esc` leaves, and the filter narrows. Notices count as seen once opened.
#[test]
fn artifacts_and_notices_lenses_open_by_name_and_take_the_lens_keys() {
    use neil_ui::views::named::{Which, screen};
    let km = neil_ui::Keymap::defaults();
    let mut h = named_h();
    // By name, from the menu: `Enter` only after the `Down` that chose the row.
    assert!(
        h.press("ctrl+shift+space a r t i f a c t s down enter")
            .is_empty()
    );
    assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::Artifacts)));
    assert_eq!(h.st().stage_vm.kind, StageKind::Lens);
    assert!(h.st().hub.named.want_load, "opening asks for a read");
    let s = screen(h.st(), Which::Artifacts, &km);
    assert_eq!(s.rows[0].row.text, "Page bbbbbbbb02", "newest first");
    h.press("j");
    assert!(screen(h.st(), Which::Artifacts, &km).rows[1].selected);
    h.press("k");
    // `Enter` on a page with no text file is the page in the browser.
    let out = h.press("enter");
    assert!(matches!(&out[..], [Cmd::OpenArtifact { .. }]), "{out:?}");
    // The filter field narrows; `Esc` clears it, then leaves.
    h.press("/ a a a a enter");
    assert_eq!(screen(h.st(), Which::Artifacts, &km).rows.len(), 1);
    h.press("esc");
    assert_eq!(screen(h.st(), Which::Artifacts, &km).rows.len(), 2);
    assert!(h.press("esc").is_empty());
    assert_ne!(h.st().stage_vm.kind, StageKind::Lens);

    // Notices: opened by name, seen at once, `Enter` opens the session on the stage.
    assert!(h.st().notices_seen < 980);
    h.press("ctrl+shift+space n o t i c e s down enter");
    assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::Notices)));
    assert_eq!(h.st().notices_seen, 980);
    let s = screen(h.st(), Which::Notices, &km);
    assert_eq!(s.rows.len(), 1);
    assert!(
        s.rows[0]
            .row
            .detail
            .starts_with("needs you · desktop notification")
    );
    assert!(h.press("enter").is_empty(), "nothing is sent");
    assert_eq!(h.object(), Some(ObjectRef::Session(nth(3))));
    h.press("esc");
    assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::Notices)));
}

/// §9.5 (PLAN 15.6): leaving the Settings lens with a draft says so once, in the notice;
/// without a draft it says nothing. The chord is the registry's (`Ctrl+,`; round 6 moved it
/// from `Alt+,`), and it goes back to the lens with the draft.
#[test]
fn leaving_settings_with_a_draft_says_draft_kept() {
    let said = |h: &H| {
        h.st()
            .stage_vm
            .notice
            .as_ref()
            .map(|n| n.text(&|t| t.to_string()))
    };
    let mut h = hub_h();
    // No draft: leaving says nothing.
    h.press("ctrl+,");
    h.press("esc");
    assert_eq!(said(&h), None);
    // A draft: `Esc` leaves, the notice names the way back, exactly once.
    h.press("ctrl+,");
    neil_ui::views::settings::draft::set(
        &mut h.fx.state.hub.settings.edits,
        "global.layout",
        toml::Value::String("stage".into()),
    );
    let changes = neil_ui::views::settings::changes(h.st());
    h.press("esc");
    assert_ne!(h.object(), Some(ObjectRef::Lens(LensId::Settings)));
    assert_eq!(
        said(&h).as_deref(),
        Some("Draft kept. `Alt+,` goes back to it.")
    );
    // The next act of the person ends it; it does not come back.
    h.press("j");
    assert_eq!(said(&h), None);
    // The chord goes back to the lens with the draft; leaving by another lens key says it too.
    h.press("ctrl+,");
    assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::Settings)));
    assert_eq!(neil_ui::views::settings::changes(h.st()), changes);
    assert_eq!(said(&h), None);
    h.press("alt+l");
    assert_eq!(
        said(&h).as_deref(),
        Some("Draft kept. `Alt+,` goes back to it.")
    );
    // Discarded: nothing is kept, nothing is said.
    h.press("ctrl+,");
    h.press("shift+x");
    h.press("ctrl+enter");
    assert_eq!(neil_ui::views::settings::changes(h.st()), 0);
    h.press("esc");
    assert_eq!(said(&h), None);
}

fn watched_event(n: usize, kind: &str, at: i64, data: serde_json::Value) -> neil_core::Event {
    neil_core::Event {
        id: n as i64,
        session_id: nth(7),
        ts: time::OffsetDateTime::from_unix_timestamp(at).unwrap(),
        kind: kind.into(),
        data,
    }
}

/// §9.3 "Peek", Watched session (PLAN 11.5): title, boxed `CLOUD`, state block · verdict ·
/// reason · Activity (equal events in a row are one row `× n`, the head has the source
/// ages) · Changed and Checks with the github age · Facts with the dim "Not reported" row.
/// No terminal line, no last message, no question text (I10, I19); the compact foot has the
/// last Activity row.
#[test]
fn the_watched_peek_has_state_block_activity_ages_and_facts() {
    use neil_ui::stage::{
        cloud_pane::NOT_REPORTED,
        peek::{PeekBlock, PeekKind},
        reach::SourceAsOf,
        watch_pane::StateTone,
    };
    let mut h = vm_fleet();
    h.fx.state.source_as_of = SourceAsOf {
        cloud: Some(NOW - 12),
        github: Some(NOW - 120),
    };
    select(&mut h, RowId::Object(ObjectRef::Session(nth(7))));
    let (mut detail, lists) = loaded();
    let fail = |n, at| {
        watched_event(
            n,
            "pr.checks_failed",
            at,
            serde_json::json!({"number": 489, "check": "unit tests"}),
        )
    };
    detail.events = vec![
        watched_event(1, "session.discovered", NOW - 3000, serde_json::json!({})),
        watched_event(
            2,
            "session.cloud_status",
            NOW - 2900,
            serde_json::json!({"state": "cloud_active", "detail": "Demo question 7: apply?"}),
        ),
        fail(3, NOW - 600),
        fail(4, NOW - 300),
        fail(5, NOW - 100),
        watched_event(
            6,
            "pr.pushed",
            NOW - 60,
            serde_json::json!({"number": 489, "head_sha": "a41f9c2aaaa"}),
        ),
    ];
    let src = lens::PeekSrc {
        detail: Some(&detail),
        lists: Some(&lists),
        checks_error: None,
    };
    let peek = h.vm_with(S, false, &src).peek.expect("a peek");
    assert_eq!(peek.kind, PeekKind::Watched);
    assert!(peek.cloud && !peek.hosted);
    let b = peek.state_block.as_ref().expect("the state block");
    assert_eq!((b.word, b.tone), ("Working", StateTone::Moving));
    assert!(b.info.contains("running for"), "{}", b.info);
    assert!(b.info.contains("last event"), "{}", b.info);
    // Activity: newest first, equal neighbours one row, the source ages in the head.
    let a = peek.activity.as_ref().expect("Activity");
    assert_eq!(a.head, "cloud 12s ago · github 2m ago");
    // The last good cloud check that saw no change is the newest row.
    assert_eq!(a.rows[0].text, "cloud check: still working");
    assert_eq!(a.rows[0].age, "12s");
    assert_eq!(
        a.rows[1].text,
        "push a41f9c2 “Move read routes into router/read.rs” to #489"
    );
    assert_eq!(a.rows[1].age, "1m");
    assert_eq!(a.rows[2].text, "check unit tests failed on #489");
    assert_eq!(a.rows[2].times.as_deref(), Some("× 3"));
    assert_eq!(a.rows[2].age, "1m");
    assert!(a.rows.last().unwrap().text.contains("first seen"));
    assert_eq!(a.foot, "Start of what Neil has seen.");
    // Changed and Checks: the github age.
    let Some(PeekBlock::Ready(c)) = &peek.changed else {
        panic!("Changed: {:?}", peek.changed);
    };
    assert_eq!(c.age, "github 2m ago");
    let Some(PeekBlock::Ready(c)) = &peek.checks else {
        panic!("Checks: {:?}", peek.checks);
    };
    assert_eq!(c.age, "github 2m ago");
    // Facts: the cloud pane's, what the state block does not say; the dim last row.
    assert_eq!(peek.not_reported, NOT_REPORTED);
    let keys: Vec<&str> = peek.facts.iter().map(|f| f.0).collect();
    assert!(
        keys.contains(&"Origin") && !keys.contains(&"State"),
        "{keys:?}"
    );
    assert!(
        !keys.contains(&"Tokens") && !keys.contains(&"Context"),
        "{keys:?}"
    );
    assert!(
        peek.facts_head.contains("cloud 12s ago"),
        "{}",
        peek.facts_head
    );
    // No terminal line, no last message, no question text, no word of how it is read.
    assert!(peek.lines.is_empty() && peek.lines_head.is_empty());
    let all = format!("{peek:?}");
    assert!(!all.contains("Demo question") && !all.contains("(y/n)"));
    let low = all.to_lowercase();
    for w in ["live", "tail", "terminal", "last message"] {
        assert!(!low.contains(w), "{w}");
    }
    // The compact foot: the last Activity row, never a message.
    let foot = h.vm_with(S, true, &src).foot.expect("the foot");
    assert_eq!(foot.last, "cloud check: still working · 12s");
    // No detail yet: the state block and Activity are there; no block is made up.
    let bare = h.vm(S, false).peek.expect("a peek");
    assert!(bare.state_block.is_some() && bare.activity.is_some());
    assert!(bare.changed.is_none() && bare.checks.is_none());
    // A failed session reads Failed in yellow; a hosted peek has neither block.
    select(&mut h, RowId::Object(ObjectRef::Session(nth(3))));
    let b = h.vm(S, false).peek.unwrap().state_block.expect("block");
    assert_eq!((b.word, b.tone), ("Failed", StateTone::Warn));
    select(&mut h, RowId::Object(ObjectRef::Session(nth(10))));
    let hosted = h.vm(S, false).peek.unwrap();
    assert!(hosted.state_block.is_none());
    // B22: a hosted peek has Activity exactly when it has no screen lines to show.
    assert_eq!(hosted.activity.is_some(), hosted.lines.is_empty());
    assert!(hosted.not_reported.is_empty());
}

fn wf_h() -> H {
    use neil_ui::views::workflows::{Data, Run, Workflow};
    let run = |id: &str, status: &str| Run {
        id: id.into(),
        trigger: "schedule".into(),
        status: status.into(),
        started: 1_000,
        ended: Some(1_090),
        ..Run::default()
    };
    let wf = |name: &str, runs: Vec<Run>| Workflow {
        name: name.into(),
        rule: "every 6h".into(),
        enabled: true,
        runs,
        ..Workflow::default()
    };
    let mut fx = fixture_f();
    fx.state.hub.data.workflows = Data {
        items: vec![
            wf("nightly-docs", vec![run("r2", "ok"), run("r1", "failed")]),
            wf("weekly-metrics", vec![run("r3", "ok")]),
        ],
        dir: "/w".into(),
        error: None,
        loaded: true,
    };
    H::new(fx)
}

/// §9.5, §12.4 (PLAN 15.1): the Workflows lens opens by `Alt+O` with the first workflow
/// selected, asks the app to read the data, moves with the row keys, opens a workflow's
/// runs with `Enter`, goes back with `Esc` one level at a time and leaves at the top. The
/// filter narrows the workflows. Nothing is sent on the way.
#[test]
fn workflows_lens_opens_on_its_first_row_and_takes_the_lens_keys() {
    use neil_ui::views::workflows::Level;
    let name = |h: &H| {
        let (d, s) = (&h.st().hub.data.workflows, &h.st().hub.workflows);
        neil_ui::views::list::selected(&neil_ui::views::workflows::rows(h.st()), &s.wf).and_then(
            |r| {
                d.items
                    .iter()
                    .find(|w| w.name == r.key)
                    .map(|w| w.name.clone())
            },
        )
    };
    let mut h = wf_h();
    assert!(h.press("alt+o").is_empty());
    assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::Workflows)));
    assert_eq!(h.st().stage_vm.kind, StageKind::Lens);
    assert!(stage::wf_lens::in_focus(h.st()));
    assert!(h.st().hub.workflows.want_load, "opening asks for a read");
    assert_eq!(name(&h).as_deref(), Some("nightly-docs"));
    h.press("j");
    assert_eq!(name(&h).as_deref(), Some("weekly-metrics"));
    h.press("k");
    h.press("enter");
    assert_eq!(h.st().hub.workflows.level, Level::Runs);
    h.press("r");
    assert!(h.st().hub.workflows.want_load, "r asks for a read");
    // `Esc` goes up one level; the lens stays.
    h.press("esc");
    assert_eq!(h.st().hub.workflows.level, Level::Workflows);
    assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::Workflows)));
    // The filter field of the lens narrows the workflows.
    h.press("/");
    for c in "week".chars() {
        h.press(&c.to_string());
    }
    h.press("enter");
    let scr = neil_ui::views::workflows::screen(h.st(), &neil_ui::Keymap::defaults());
    assert_eq!(scr.rows.len(), 1);
    assert_eq!(scr.rows[0].row.key, "weekly-metrics");
    // `Esc` clears the filter, then leaves.
    h.press("esc");
    assert_eq!(
        neil_ui::views::workflows::screen(h.st(), &neil_ui::Keymap::defaults())
            .rows
            .len(),
        2
    );
    assert!(h.press("esc").is_empty());
    assert_ne!(h.st().stage_vm.kind, StageKind::Lens);
    // Opened again: the first row again.
    h.press("alt+o");
    assert_eq!(name(&h).as_deref(), Some("nightly-docs"));
}

/// §4.4, §9.3: the peek of a tall page lists more commits and files (up to 7), so the
/// room of a 1920 screen is not left empty; a short page keeps 3.
#[test]
fn a_tall_peek_lists_more_commits_and_files() {
    use neil_ui::stage::peek::{self, PeekBlock};
    assert_eq!(peek::changed_rows(peek::MIN_LINES), 3);
    assert_eq!(peek::changed_rows(0), 3);
    assert_eq!(peek::changed_rows(10), 4);
    assert_eq!(peek::changed_rows(peek::MAX_LINES), peek::CHANGED_ROWS_MAX);
    let mut h = vm_fleet();
    select(&mut h, RowId::Object(ObjectRef::Session(nth(10))));
    let (detail, lists) = loaded();
    let src = lens::PeekSrc {
        detail: Some(&detail),
        lists: Some(&lists),
        checks_error: None,
    };
    // 1080 px of page: all four commits and all four files, nothing "more".
    lens_state(&mut h).page.height = 41 * LENS_LINE_PX;
    let peek = h.vm_with(S, false, &src).peek.expect("a peek");
    let Some(PeekBlock::Ready(c)) = &peek.changed else {
        panic!("Changed: {:?}", peek.changed);
    };
    assert_eq!((c.commits.len(), c.files.len()), (4, 4));
    assert_eq!(c.foot, "4 commits ahead of main");
}

/// §9.3 "Rows", §21.1 item 6, backlog F7: a title row gives its title the width and keeps
/// the counts as words (`2 review · 4 moving · 12 quiet`, user feedback round 2). A narrow
/// column makes the total `× n`, then drops quiet, moving, review in that order; `+n in
/// Needs you` stays. The title keeps at least what "Document the billing export" needs,
/// and a longer one ends with `…`.
#[test]
fn a_title_row_gives_its_title_the_width() {
    use neil_ui::{rail::Mark, view::ellipsize};
    let long = "Document the billing export for the finance team and the auditors";
    let page = |title: &str| {
        vec![vec![LensRowVm {
            kind: RowKind::Title,
            title: title.into(),
            states: vec![(Mark::Ready, 2), (Mark::Flowing, 4), (Mark::Rest, 12)],
            above: "+1 in Needs you".into(),
            ..LensRowVm::default()
        }]]
    };
    // Wide: the words stay, the total is `n sessions` and the title is whole.
    let mut p = page(long);
    lens::title_cells(&mut p, 1000);
    assert_eq!(p[0][0].no_cells, lens::TitleCells::default());
    assert!(p[0][0].cut.is_empty());
    let words: Vec<_> = (p[0][0].states.iter())
        .map(|&(m, n)| format!("{n} {}", lens::state_count_word(m, n)))
        .collect();
    assert_eq!(words, ["2 review", "4 moving", "12 quiet"]);
    let need = "Document the billing export";
    // The drop order (round 2, counts are words): `+n in Needs you`, quiet, moving,
    // review, and the short total last. (column, above, short, review, moving, quiet).
    for (col_w, above, short, review, moving, quiet) in [
        (860, false, false, false, false, false),
        (700, true, false, false, false, false),
        (640, true, false, false, false, true),
        (560, true, false, false, true, true),
        (480, true, false, true, true, true),
        (420, true, true, true, true, true),
    ] {
        let mut p = page(long);
        lens::title_cells(&mut p, col_w);
        let r = &p[0][0];
        assert_eq!(
            (
                r.no_cells.short,
                r.no_cells.review,
                r.no_cells.moving,
                r.no_cells.quiet
            ),
            (short, review, moving, quiet),
            "{col_w}"
        );
        assert_eq!(
            r.no_cells.above, above,
            "{col_w}: `+n in Needs you` goes first"
        );
        let room = lens::title_room(col_w, &r.no_cells);
        assert_eq!(
            ellipsize(need, room as f32, 12.0, true),
            need,
            "{col_w}: {room} px"
        );
        assert!(
            r.cut.ends_with('…') && r.cut.len() < long.len(),
            "{col_w}: {}",
            r.cut
        );
        assert_eq!(r.drawn_title(), r.cut);
        assert_eq!(r.title, long, "the label keeps the whole title");
        assert_eq!(
            ellipsize(&r.cut, room as f32, 12.0, true),
            r.cut,
            "{col_w}: cut to its room"
        );
        let mut p = page("Fix the CSV import");
        lens::title_cells(&mut p, col_w);
        assert_eq!(
            p[0][0].drawn_title(),
            "Fix the CSV import",
            "{col_w}: it fits"
        );
    }
}

/// B16: cells drop by the real width of the page's titles, not by a fixed minimum: a
/// short title keeps every count and the long total where they fit beside it whole.
#[test]
fn short_titles_keep_their_cells() {
    use neil_ui::rail::Mark;
    let page = |title: &str| {
        vec![vec![LensRowVm {
            kind: RowKind::Title,
            title: title.into(),
            states: vec![(Mark::Ready, 2), (Mark::Flowing, 4), (Mark::Rest, 12)],
            above: "+1 in Needs you".into(),
            ..LensRowVm::default()
        }]]
    };
    let mut p = page("Fix the CSV import");
    lens::title_cells(&mut p, 700);
    assert_eq!(p[0][0].no_cells, lens::TitleCells::default());
    assert_eq!(p[0][0].drawn_title(), "Fix the CSV import");
    // A page with one long title drops for that title (the cells stay aligned).
    let mut p = page("Fix the CSV import");
    p[0].push(page("Document the billing export for the finance team")[0][0].clone());
    lens::title_cells(&mut p, 700);
    // Round 2: `+n in Needs you` goes first; the total keeps its words.
    let no = p[0][0].no_cells;
    assert!(no.above && !no.short && no == p[0][1].no_cells);
}

/// §4.3, §9.3: the action row drops a chip only when it does not fit. The estimate is
/// not smaller than the drawing (shots 314: 1163 px drawn; 347: 992; 315: 703); at 1024
/// and at 760 the row keeps every chip that fits, and the next one would not.
#[test]
fn the_action_row_drops_only_what_does_not_fit() {
    let act = |keys: &[&str], label: &str| lens::LensAction {
        action: "",
        keys: keys.iter().map(|k| k.to_lowercase()).collect(),
        caps: keys.iter().map(|k| k.to_string()).collect(),
        label: label.into(),
    };
    let all = vec![
        act(&["Enter"], "open on the stage"),
        act(&["/"], "filter"),
        act(&["Shift+Down"], "snooze"),
        act(&["Shift+Up"], "pin"),
        act(&["Shift+→"], "mute"),
        act(&["a"], "archive…"),
        act(&["Space"], "mark"),
        act(&["[", "]"], "group"),
        act(&["."], "all actions"),
        act(&[","], "menu"),
        act(&["Esc"], "back"),
    ];
    let px = lens::actions_px(&all);
    assert!((1163.0..=1175.0).contains(&px), "1920: {px}");
    let own = 2..8;
    for (width, kept) in [(1024.0, 4), (760.0, 1), (1200.0, 6)] {
        let fit = lens::fit_actions(all.clone(), own.clone(), width);
        assert!(lens::actions_px(&fit) <= width, "{width}: {fit:?}");
        let dot = fit.iter().find(|a| a.keys == ["."]).expect("the `.` chip");
        let dropped = own.len() - kept;
        assert_eq!(
            dot.label,
            match dropped {
                0 => "all actions".into(),
                n => format!("all actions (+{n})"),
            },
            "{width}"
        );
        assert_eq!(fit.len(), all.len() - dropped, "{width}");
        // One more chip of the row would not fit.
        let mut more = fit.clone();
        more.insert(2 + kept, all[2 + kept].clone());
        let n = dropped.saturating_sub(1);
        let d = more.iter_mut().find(|a| a.keys == ["."]).unwrap();
        d.label = if n == 0 {
            "all actions".into()
        } else {
            format!("all actions (+{n})")
        };
        assert!(
            dropped == 0 || lens::actions_px(&more) > width,
            "{width}: it fits"
        );
    }
}

/// A compact head's field (160 px) draws `filter`, not a cut text.
#[test]
fn compact_head_placeholder_is_short() {
    use neil_ui::stage::lens::{FILTER_PLACEHOLDER, placeholder_for};
    assert_eq!(placeholder_for(FILTER_PLACEHOLDER, true), "filter");
    assert_eq!(
        placeholder_for(FILTER_PLACEHOLDER, false),
        FILTER_PLACEHOLDER
    );
}

/// §12.4 (B24): `u` in the Sessions lens puts the word `unread` into the filter, and a
/// second `u` takes it out.
#[test]
fn u_filters_the_unread_sessions() {
    let mut h = H::new(fixture_f());
    h.press("alt+s");
    let text = |h: &H| {
        lens::state(h.st(), S)
            .map(|s| s.filter.text.clone())
            .unwrap_or_default()
    };
    h.press("u");
    assert_eq!(text(&h), "unread");
    h.press("u");
    assert_eq!(text(&h), "");
}

/// A fleet for the group fold (§12.4 `c`): Needs you (one ask of api), the group api with
/// a title of three, five plain rows and a seen fold, and the group web.
fn fold_fleet() -> H {
    use Is::*;
    let mut of = vec![
        ("acme/api", "Add the CSV import (12)", Moving),
        ("acme/api", "Add the CSV import (7)", Moving),
        ("acme/api", "Add the CSV import (3)", Quiet),
        ("acme/api", "Asks", AskHere),
        ("acme/api", "Seen one", Seen),
        ("acme/web", "Web one", Moving),
        ("acme/web", "Web two", Review),
        ("acme/web", "Web three", Quiet),
    ];
    of.extend((0..5).map(|n| {
        (
            "acme/api",
            ["Zed a", "Zed b", "Zed c", "Zed d", "Zed e"][n],
            Moving,
        )
    }));
    let mut h = H::new(fleet(&of));
    h.press("alt+s");
    h
}

/// The folded head `name` and its sessions, if the group is folded.
fn folded(h: &H, name: &str) -> Option<Vec<SessionId>> {
    h.rows(S).into_iter().find_map(|r| match r {
        LensRow::Folded { name: n, ids } if n == name => Some(ids),
        _ => None,
    })
}

/// The first row that can be selected after the head of group `name`.
fn first_of_group(h: &H, name: &str) -> Option<RowId> {
    let rows = h.rows(S);
    let at = (rows.iter()).position(|r| matches!(r, LensRow::Head { name: n } if n == name))?;
    rows[at + 1..].iter().find_map(LensRow::id)
}

/// §12.4 `c` "collapse the group" (§9.3 "Rows", group head): `c` on any row of a group
/// folds it; the head stays, with `▸` and its counts, takes the sessions behind its count
/// and is selected. `c`, `l`, `Enter` and a click on the folded head unfold it, and the
/// selection goes to the first row of the group. Needs you is part 1, no group: `c` there
/// does nothing.
#[test]
fn c_folds_the_group_of_the_row_and_unfolds_it() {
    let mut h = fold_fleet();
    let group = RowId::Group("acme/api".into());
    // Needs you: nothing folds.
    let before = h.rows(S);
    let sel = h.selected(S);
    assert!(matches!(sel, Some(RowId::Object(_))));
    assert!(h.press("c").is_empty());
    assert_eq!(h.rows(S), before, "Needs you stays open");
    assert_eq!(h.selected(S), sel);

    // A row of api: the group folds; its sessions are behind the head's count.
    h.press("]");
    let first = first_of_group(&h, "acme/api");
    assert_eq!(h.selected(S), first);
    h.press("j");
    assert!(h.press("c").is_empty(), "nothing leaves Neil");
    let ids: BTreeSet<SessionId> = folded(&h, "acme/api")
        .expect("folded")
        .into_iter()
        .collect();
    assert_eq!(ids.len(), 9, "all of api but the ask in Needs you: {ids:?}");
    assert_eq!(h.selected(S), Some(group.clone()));
    let rows = h.rows(S);
    let at = rows
        .iter()
        .position(|r| r.id().as_ref() == Some(&group))
        .unwrap();
    assert!(
        matches!(&rows[at + 1], LensRow::Head { name } if name == "acme/web"),
        "no row of api follows its head: {:?}",
        rows[at + 1]
    );
    assert_eq!(lens::lines(&rows)[at], 1 | LENS_HEAD);

    // The head as drawn: `▸`, the count of the whole group, its state counts, selected.
    let page = h.page(S, false);
    let head = page
        .iter()
        .find(|r| r.id.as_ref() == Some(&group))
        .expect("drawn");
    assert_eq!(head.kind, RowKind::Head);
    assert_eq!(head.title, "acme/api");
    assert_eq!(
        (head.open, head.expanded, head.selected),
        (false, Some(false), true)
    );
    assert_eq!(head.count, "10");
    assert!(!head.states.is_empty());
    assert!(
        lens::row_aria(head).contains("10 sessions"),
        "{}",
        lens::row_aria(head)
    );
    // The action row: `Enter` shows its sessions, `c` unfolds.
    let acts = h.vm(S, false).actions;
    let has = |keys: &[&str], label: &str| acts.iter().any(|a| a.keys == keys && a.label == label);
    assert!(has(&["c"], "unfold"), "{acts:?}");
    assert!(has(&["enter"], "show its 9"), "{acts:?}");

    // `j` `k` stop on the folded head; `]` and `[` too.
    h.press("k");
    assert_ne!(h.selected(S), Some(group.clone()));
    h.press("j");
    assert_eq!(h.selected(S), Some(group.clone()));
    h.press("j");
    assert_eq!(h.selected(S), first_of_group(&h, "acme/web"));
    h.press("[");
    assert_eq!(
        h.selected(S),
        Some(group.clone()),
        "`[` stops on a folded head"
    );
    h.press("home ]");
    assert_eq!(
        h.selected(S),
        Some(group.clone()),
        "`]` stops on a folded head"
    );
    // Space, `a` and the queue-order keys do nothing on a head.
    for k in ["space", "a", "shift+down", "t"] {
        assert!(h.press(k).is_empty(), "{k}");
        assert!(lens::marked(h.st(), S).is_empty(), "{k}");
        assert!(
            h.st().stage_vm.pane().unwrap().input.confirm.is_none(),
            "{k}"
        );
    }

    // `c` unfolds, the selection is the first row of the group.
    h.press("c");
    assert_eq!(folded(&h, "acme/api"), None);
    assert_eq!(h.selected(S), first);
    // `l`, `Enter`, a click on the head unfold it too.
    for how in ["l", "enter", "click"] {
        h.press("c");
        assert!(folded(&h, "acme/api").is_some(), "{how}");
        match how {
            "click" => drop(h.click(
                &group,
                Pointer {
                    double: true,
                    ..Pointer::default()
                },
            )),
            k => drop(h.press(k)),
        }
        assert_eq!(folded(&h, "acme/api"), None, "{how} unfolds");
        assert_eq!(h.selected(S), first, "{how}");
        assert_eq!(
            h.object(),
            Some(ObjectRef::Lens(S)),
            "{how}: nothing opened"
        );
    }
    // In an open group the action row names `c fold group`.
    let acts = h.vm(S, false).actions;
    assert!(
        acts.iter()
            .any(|a| a.keys == ["c"] && a.label == "fold group"),
        "{acts:?}"
    );
}

/// §12.4 `h` "fold (a group, …)": on a session row of a group (nothing to close there)
/// `h` folds the group. On a member row it still closes its title row first, and on a
/// closed title row it still does nothing (`title_row_enter_only_unfolds`).
#[test]
fn h_on_a_session_row_folds_its_group() {
    let mut h = fold_fleet();
    lens::set_page(&mut h.fx.state, S, SMALL.0, SMALL.1);
    let title = RowId::Title(TitleId {
        group: "acme/api".into(),
        key: "add the csv import".into(),
    });
    select(&mut h, title.clone());
    h.press("l");
    assert!(
        matches!(h.selected(S), Some(RowId::Object(_))),
        "on a member row"
    );
    h.press("h");
    assert_eq!(
        h.selected(S),
        Some(title.clone()),
        "`h` on a member closes its title row"
    );
    h.press("h");
    assert_eq!(folded(&h, "acme/api"), None, "a closed title row: nothing");
    // A plain session row of api.
    let zed = (h.rows(S).into_iter())
        .find_map(|r| match r {
            LensRow::Object(o @ ObjectRef::Session(_)) => Some(RowId::Object(o)),
            _ => None,
        })
        .expect("a session row");
    select(&mut h, zed);
    h.press("h");
    assert!(
        folded(&h, "acme/api").is_some(),
        "`h` on a session row folds the group"
    );
    assert_eq!(h.selected(S), Some(RowId::Group("acme/api".into())));
    h.press("h");
    assert!(
        folded(&h, "acme/api").is_some(),
        "`h` on a folded head keeps it folded"
    );
    h.press("l");
    assert_eq!(folded(&h, "acme/api"), None);
}

/// The group fold is kept for the run (§2.2): through a board read and the rows made
/// again, through a filter, by the grouping it is of (by repository and the table share
/// one; by state has its own groups).
#[test]
fn a_folded_group_survives_a_refresh_a_filter_and_a_layout() {
    let mut h = fold_fleet();
    h.press("] c");
    assert!(folded(&h, "acme/api").is_some());
    // A board read: the rows are made again; the fold and the selection stay.
    let was = lens::built(h.st(), S);
    let now = h.fx.now;
    std::sync::Arc::make_mut(&mut h.fx.state.rail)
        .values_mut()
        .for_each(|f| f.last_change = now - 60);
    lens::refresh(&mut h.fx.state);
    assert!(!std::sync::Arc::ptr_eq(&was, &lens::built(h.st(), S)));
    assert!(folded(&h, "acme/api").is_some(), "a refresh keeps the fold");
    assert_eq!(h.selected(S), Some(RowId::Group("acme/api".into())));
    // A filter looks inside the folded group: its count is what matches.
    set_filter(&mut h, "zed");
    assert_eq!(folded(&h, "acme/api").map(|i| i.len()), Some(5));
    set_filter(&mut h, "");
    // By state: the groups are states; api is no group there.
    h.press("v");
    assert_eq!(seen_state(&h).layout, Layout::ByState);
    assert!(
        !h.rows(S)
            .iter()
            .any(|r| matches!(r, LensRow::Folded { .. }))
    );
    h.press("home ] c");
    let name = match h.selected(S) {
        Some(RowId::Group(n)) => n,
        s => panic!("a folded state group is selected: {s:?}"),
    };
    assert!(folded(&h, &name).is_some());
    // The table: the groups of by repository, with their fold.
    h.press("v");
    assert_eq!(seen_state(&h).layout, Layout::Table);
    assert!(folded(&h, "acme/api").is_some());
    assert!(folded(&h, &name).is_none());
    h.press("v");
    assert!(folded(&h, "acme/api").is_some());
    h.press("v");
    assert!(folded(&h, &name).is_some(), "by state kept its own fold");
}

/// B19: a wheel-scrolled page stays through a board read, with the selection off the page.
/// A key that moves the selection shows it again.
#[test]
fn a_wheel_scrolled_offset_survives_a_refresh() {
    let mut h = H::new(fixture_f2());
    h.press("alt+s");
    lens::set_page(&mut h.fx.state, S, 10 * LENS_LINE_PX, 1);
    assert_eq!(lens_state(&mut h).offset, 0);
    assert!(lens::scroll(&mut h.fx.state, S, 25));
    let moved = lens_state(&mut h).offset;
    assert_eq!(moved, 25);
    for _ in 0..3 {
        lens::refresh(&mut h.fx.state);
        assert_eq!(lens_state(&mut h).offset, moved, "refresh keeps the wheel");
    }
    // A key moves the selection, and the page shows it.
    h.press("j");
    let shown = lens_state(&mut h).offset;
    assert!(shown < moved, "j shows the selection ({shown})");
    lens::refresh(&mut h.fx.state);
    assert_eq!(lens_state(&mut h).offset, shown);
}

/// B15: a session row and a needs-you row end a title that is too long for their column
/// with `…`, computed from the column width; the label keeps the whole title.
#[test]
fn session_rows_end_a_long_title_with_an_ellipsis() {
    use neil_ui::rail::Mark;
    let long = "Document the billing export for the finance team and the audit trail";
    let row = |kind: RowKind| LensRowVm {
        kind,
        title: long.into(),
        mark: Some(Mark::Flowing),
        place: "cl",
        age: "3m".into(),
        lines: if kind == RowKind::Needs { 2 } else { 1 },
        ..LensRowVm::default()
    };
    for kind in [RowKind::Session, RowKind::Member, RowKind::Needs] {
        // Wide: whole, no cut.
        let mut p = vec![vec![row(kind)]];
        lens::title_cells(&mut p, 1400);
        assert!(p[0][0].cut.is_empty(), "{kind:?} wide");
        assert_eq!(p[0][0].drawn_title(), long);
        // Narrow: a cut that ends with `…`, shorter as the column is.
        let mut last = long.chars().count();
        for col_w in [480, 360, 280] {
            let mut p = vec![vec![row(kind)]];
            lens::title_cells(&mut p, col_w);
            let r = &p[0][0];
            assert!(r.cut.ends_with('…'), "{kind:?} {col_w}: {}", r.cut);
            assert_eq!(r.drawn_title(), r.cut);
            assert_eq!(r.title, long, "the label keeps the whole title");
            assert!(r.cut.chars().count() <= last, "{kind:?} {col_w}");
            last = r.cut.chars().count();
            // The cut itself fits its room.
            let font = if kind == RowKind::Needs { 13.0 } else { 12.0 };
            let again = neil_ui::view::ellipsize(&r.cut, col_w as f32, font, true);
            assert_eq!(again, r.cut, "{kind:?} {col_w}: inside the column");
        }
    }
    // A short title is never cut; a branch cell takes room from the title.
    let mut short = row(RowKind::Session);
    short.title = "Fix the CSV import".into();
    let mut p = vec![vec![short.clone()]];
    lens::title_cells(&mut p, 480);
    assert!(p[0][0].cut.is_empty());
    let mut with_branch = row(RowKind::Session);
    let mut plain = vec![vec![row(RowKind::Session)]];
    lens::title_cells(&mut plain, 700);
    with_branch.branch = "feature/billing-export".into();
    let mut p = vec![vec![with_branch]];
    lens::title_cells(&mut p, 700);
    assert!(p[0][0].cut.chars().count() < plain[0][0].drawn_title().chars().count());
    // Rows that are no session row are left to their own cells.
    let mut other = vec![vec![LensRowVm {
        kind: RowKind::Queued,
        title: long.into(),
        ..LensRowVm::default()
    }]];
    lens::title_cells(&mut other, 280);
    assert!(other[0][0].cut.is_empty());
}

/// B41: `f` in the PR lens is start a session on it… for the selected pull request: its
/// pane opens with the field naming it. It never locks the lens ("Keys are off"); nothing
/// leaves until `Ctrl+Enter` with a task.
#[test]
fn f_in_the_pr_lens_starts_a_session_on_the_selected_pr() {
    let mut h = hub_h();
    let out = h.press("alt+r f");
    assert!(out.is_empty(), "{out:?}");
    let p = h.st().stage_vm.pane().expect("a pane");
    assert!(p.input.locked.is_none(), "f locked the lens");
    assert_eq!(h.object(), Some(ObjectRef::Pr("acme/api#301".into())));
    let f = p.input.field.as_ref().expect("the start field");
    assert!(f.buf.text.contains("acme/api#301"), "{:?}", f.buf.text);
    assert!(
        f.buf.text.contains("Demo pull request 301"),
        "{:?}",
        f.buf.text
    );
}

// ---------------------------------------------------------------------------------------
// Enterprise track B (docs/design/enterprise/PLAN.md): the cloud list refused or missing,
// local sessions not started by Neil, `Alt+Enter` on a cloud row.
// ---------------------------------------------------------------------------------------

fn outside(title: &str, status: &str) -> neil_ui::model::LocalAgent {
    neil_ui::model::LocalAgent {
        title: title.into(),
        status: status.into(),
        kind: "interactive".into(),
        cwd: "/home/demo/src/acme-web".into(),
        ..Default::default()
    }
}

/// The state line is one sentence in its own strip under the head (no spinner, never
/// blank, not beside the page count) and the first chip opens claude.ai (`o`: the row on
/// claude.ai for a cloud row, else the claude.ai list).
fn assert_state_line(vm: &LensVm, want: &str) {
    assert!(vm.head.strip.starts_with(want), "{:?}", vm.head.strip);
    assert!(
        vm.head.stale.iter().all(|l| !l.contains("cloud sessions")),
        "{:?}",
        vm.head.stale
    );
    for l in vm.head.stale.iter().chain([&vm.head.strip]) {
        assert!(!l.trim().is_empty(), "a blank line");
        let spinner = l
            .chars()
            .any(|c| ('\u{2800}'..='\u{28ff}').contains(&c) || "◐◓◑◒⟳↻".contains(c));
        assert!(!spinner && !l.to_lowercase().contains("loading"), "{l}");
    }
    let first = vm.actions.first().expect("an action row");
    assert_eq!(first.action, "claude_home", "{:?}", vm.actions);
    assert!(first.label.ends_with("claude.ai"), "{}", first.label);
}

#[test]
fn refused_cloud_list_shows_a_state_line_and_a_claude_ai_chip() {
    let mut h = H::new(fixture_f2());
    let as_of = h.fx.now - 600;
    h.fx.state.cloud_list_state = neil_ui::model::CloudListState::Refused {
        reason: "policy".into(),
        as_of,
    };
    h.fx.state.local_agents = vec![
        outside("fix flaky login test", "waiting"),
        outside("refactor billing client", "busy"),
    ];
    for (key, l) in [("alt+s", S), ("alt+g", LensId::Queue)] {
        h.press(key);
        assert_state_line(&h.vm(l, false), neil_ui::stage::sessions_head::REFUSED);
    }
    // Zero queue items of the cloud list: no watched row in the Queue lens or in Needs you.
    for r in h.rows(LensId::Queue) {
        assert!(r.session().is_none_or(|id| !h.watched(id)), "{r:?}");
    }
    h.press("alt+s");
    for r in h.rows(S) {
        if let LensRow::NeedsYou(id) = &r {
            assert!(!h.watched(id), "{r:?}");
        }
    }
    // Local rows are still drawn: the hosted ones and the two Neil did not start.
    assert!(h.sessions(S).iter().any(|id| !h.watched(id)), "hosted rows");
    let rows = h.rows(S);
    let head = rows
        .iter()
        .position(|r| matches!(r, LensRow::Head { name } if name == lens::OUTSIDE));
    let outside: Vec<_> = (rows.iter())
        .filter_map(|r| match r {
            LensRow::Outside { title, sub, .. } => Some((title.as_str(), sub.as_str())),
            _ => None,
        })
        .collect();
    assert!(head.is_some(), "the group of outside sessions");
    // Z: the one that waits is in Needs you (first), the busy one in the group.
    assert_eq!(
        outside,
        [
            ("fix flaky login test", "waiting · acme-web"),
            ("refactor billing client", "busy · acme-web")
        ]
    );
    let waits = (rows.iter()).position(
        |r| matches!(r, LensRow::Outside { title, .. } if title == "fix flaky login test"),
    );
    assert!(waits.is_some() && waits < head, "{rows:?}");
    // The cloud rows of the last good poll: greyed, with their own end cell; the time of
    // that poll is said once, in the strip.
    let page = h.page(S, false);
    assert!(page.iter().any(|r| r.dim), "a greyed row");
    assert!(
        page.iter().all(|r| !r.end().contains("as of")),
        "as of on a row"
    );
    let vm = h.vm(S, false);
    assert!(
        vm.head.strip.contains("Cloud rows as of "),
        "{}",
        vm.head.strip
    );
    // After a day they go.
    h.fx.state.cloud_list_state = neil_ui::model::CloudListState::Refused {
        reason: "policy".into(),
        as_of: h.fx.now - neil_ui::stage::sessions_head::KEEP_SECS - 1,
    };
    lens::refresh(&mut h.fx.state);
    assert!(h.sessions(S).iter().all(|id| h.st().rail[id].local));
}

/// Z (goal 1, "see which ones need me"): an outside local session that waits is counted
/// in Needs you, its head count and its rows, and not in the group of outside sessions.
#[test]
fn an_outside_session_that_waits_needs_you() {
    let mut h = H::new(fixture_f());
    h.press("alt+s");
    let count = |h: &H| {
        let vm = h.vm(S, false);
        let head = (vm.columns.iter().flatten())
            .find(|r| r.title == lens::NEEDS_YOU)
            .map(|r| r.count.clone());
        head.unwrap_or_default()
    };
    let before = count(&h);
    h.fx.state.local_agents = vec![
        outside("fix flaky login test", "waiting"),
        outside("draft release notes", "idle"),
    ];
    lens::refresh(&mut h.fx.state);
    let after = count(&h);
    let n = |s: &str| s.replace(',', "").parse::<usize>().unwrap_or(0);
    assert_eq!(n(&after), n(&before) + 1, "{before} -> {after}");
    let rows = h.rows(S);
    let needs_end = (rows.iter().skip(1))
        .position(|r| !matches!(r, LensRow::NeedsYou(_) | LensRow::Outside { .. }))
        .map_or(rows.len(), |p| p + 1);
    assert!(matches!(&rows[0], LensRow::Head { name } if name == lens::NEEDS_YOU));
    assert!(
        rows[..needs_end].iter().any(
            |r| matches!(r, LensRow::Outside { title, .. } if title == "fix flaky login test")
        ),
        "{rows:?}"
    );
    let group =
        (rows.iter()).position(|r| matches!(r, LensRow::Head { name } if name == lens::OUTSIDE));
    let in_group: Vec<_> = rows[group.expect("the group") + 1..]
        .iter()
        .filter_map(|r| match r {
            LensRow::Outside { title, .. } => Some(title.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(in_group, ["draft release notes"]);
}

#[test]
fn unsupported_cli_says_update_claude() {
    let mut h = H::new(fixture_f());
    h.fx.state.cloud_list_state = neil_ui::model::CloudListState::Unsupported;
    h.press("alt+s");
    let vm = h.vm(S, false);
    assert_state_line(&vm, neil_ui::stage::sessions_head::OLD_CLI);
    assert!(vm.head.strip.contains("update claude"));
    assert!(
        !vm.head.strip.contains("as of"),
        "no poll time for an old CLI"
    );
    // A list that works says nothing; the claude.ai chip is only a cloud row's.
    h.fx.state.cloud_list_state = neil_ui::model::CloudListState::Ok;
    let vm = h.vm(S, false);
    assert!(vm.head.strip.is_empty());
    let cloud = match h.selected(S) {
        Some(RowId::Object(ObjectRef::Session(id))) => !h.st().rail[&id].local,
        _ => false,
    };
    assert_eq!(
        vm.actions.iter().any(|a| a.action == "claude_home"),
        cloud,
        "{:?}",
        vm.actions
    );
}

#[test]
fn alt_enter_on_a_cloud_row_opens_claude_ai_and_gives_no_keyboard() {
    let mut h = H::new(fixture_f2());
    h.press("alt+s");
    let linked = |h: &H, id: &SessionId| {
        h.watched(id)
            && h.read(|_, ctx| (ctx.view)(id))
                .is_some_and(|v| v.cloud_session_id.is_some())
    };
    let mut steps = 0;
    let id = loop {
        if let Some(RowId::Object(ObjectRef::Session(id))) = h.selected(S)
            && linked(&h, &id)
        {
            break id;
        }
        assert!(steps < 2000, "F2 has linked cloud rows");
        h.press("j");
        steps += 1;
    };
    // Z: the visible key of a cloud row is `o` (the same while the list is refused).
    let vm = h.vm(S, false);
    let first = vm.actions.first().expect("an action row");
    assert_eq!(
        (first.action, first.label.as_str()),
        ("claude_home", "open on claude.ai"),
        "{:?}",
        vm.actions
    );
    match &h.press("o")[..] {
        [Cmd::OpenClaude { link, .. }] => {
            // The session page, or the list for an id claude.ai would not take.
            assert!(neil_core::claude_ai::is_claude_ai_url(&link.url()));
        }
        out => panic!("{out:?}"),
    }
    let out = h.press("alt+enter");
    match &out[..] {
        [Cmd::OpenClaude { link, .. }] => {
            // The session page, or the list for an id claude.ai would not take.
            assert!(
                neil_core::claude_ai::is_claude_ai_url(&link.url()),
                "{}",
                link.url()
            )
        }
        _ => panic!("{out:?}"),
    }
    assert_eq!(h.object(), Some(ObjectRef::Lens(S)), "the lens stays");
    assert!(!matches!(h.st().mode, Mode::Terminal { .. }), "no keyboard");
    let _ = id;
}

// ---------------------------------------------------------------------------------------
// No silent act in a lens: every action a lens offers ends in a confirm, a command, a toast
// or a change of what is shown, never in nothing. By name (`,`) and from the `.` list.
// ---------------------------------------------------------------------------------------

use neil_core::Location;

/// A cloud session `neil` can work alongside: every view is a cloud session with a claude.ai
/// id, a branch and a checkout. The lenses then have a row to act on.
fn cloud_ready(h: &mut H) {
    for v in &mut h.fx.views {
        v.location = Location::Cloud;
        v.cloud_session_id = Some("session_01AbCdEfGhJkMnPqRsTuVw".into());
        v.work_dir = Some("/home/demo/acme-api".into());
        v.branch = Some("claude/fix-login".into());
        v.archived = false;
        v.facts.status = "exited".into();
    }
}

/// The lenses, with the keys that open them.
const LENS_KEYS: [(LensId, &str); 8] = [
    (LensId::Queue, "alt+g"),
    (LensId::Sessions, "alt+s"),
    (LensId::PullRequests, "alt+r"),
    (LensId::Workflows, "alt+o"),
    (LensId::Feed, "alt+f"),
    (LensId::Ledger, "alt+l"),
    (LensId::Diary, "alt+d"),
    (LensId::Settings, "ctrl+,"),
];

/// What a person can see changed after an act: the commands, the toast, an open confirm,
/// field or layer, another object in the pane, or a toggle of the app.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    object: Option<ObjectRef>,
    confirm: bool,
    field: bool,
    layer: String,
    toast: bool,
    toggles: (bool, bool, bool),
    zoom: u16,
    hub: neil_ui::views::Hub,
    panes: (usize, usize),
}

impl H {
    fn seen(&self) -> Seen {
        let st = self.st();
        let p = st.stage_vm.pane();
        Seen {
            object: self.object(),
            confirm: p.is_some_and(|p| p.input.confirm.is_some()),
            field: p.is_some_and(|p| p.input.field.is_some()),
            layer: format!("{:?}", st.stage_vm.layer),
            toast: st.toast.is_some(),
            toggles: (st.light_theme, st.notify_muted, st.stage.here_only),
            zoom: st.zoom.percent(),
            hub: st.hub.clone(),
            panes: (st.stage_vm.panes.len(), st.stage_vm.focus),
        }
    }

    /// Whether the act since `before` did something a person sees.
    fn did(&self, before: &Seen, cmds: &[Cmd]) -> bool {
        !cmds.is_empty() || self.seen() != *before
    }

    /// Opens `lens` by its key, or by name when it has none.
    fn open_lens(&mut self, lens: LensId) {
        match LENS_KEYS.iter().find(|(l, _)| *l == lens) {
            Some((_, k)) => {
                self.press(k);
            }
            None => {
                let name = match lens {
                    LensId::Artifacts => "artifacts",
                    LensId::Notices => "notices",
                    _ => "allow rules",
                };
                self.press(",");
                self.press(&name.chars().map(String::from).collect::<Vec<_>>().join(" "));
                self.press("down enter");
            }
        }
        assert_eq!(h_lens(self), Some(lens), "{lens:?} is open");
    }

    /// The labels of the by-name list of the lens in focus (the menu rows that are
    /// commands, keys and acts of the lens), with the menu closed again.
    fn menu_labels(&mut self) -> Vec<(String, Option<&'static str>)> {
        self.press(",");
        let m = stage::menu::menu(self.st()).expect("the menu is open");
        let out = (m.entries.iter())
            .filter(|r| {
                matches!(
                    r.target,
                    stage::menu::Target::Command(_)
                        | stage::menu::Target::Key(_)
                        | stage::menu::Target::LensAct(_)
                )
            })
            .map(|r| match &r.target {
                stage::menu::Target::Command(a) => (r.label.clone(), Some(a.name)),
                _ => (r.label.clone(), None),
            })
            .collect();
        self.press("esc");
        out
    }

    /// An act of the selected cloud row: `new local session alongside…` by its key
    /// (`Shift+L`), the others by name.
    fn cloud_act(&mut self, label: &str) -> Vec<Cmd> {
        if label == "new local session alongside…" {
            self.press("shift+l")
        } else {
            self.by_name(label)
        }
    }

    /// Runs the by-name row `label`: `,`, the words, `Down`, `Enter`.
    fn by_name(&mut self, label: &str) -> Vec<Cmd> {
        self.press(",");
        let typed: Vec<String> = label
            .chars()
            .map(|c| {
                if c == ' ' {
                    "space".into()
                } else {
                    c.to_string()
                }
            })
            .collect();
        self.press(&typed.join(" "));
        self.press("down");
        let m = stage::menu::menu(self.st()).expect("the menu is open");
        assert_eq!(m.target().map(|r| r.label.as_str()), Some(label), "{label}");
        let before = self.seen();
        let cmds = self.press("enter");
        let _ = before;
        cmds
    }
}

fn h_lens(h: &H) -> Option<LensId> {
    lens::lens_in_focus(h.st())
}

/// Every action offered by name in every lens ends in a command, a confirm, a field, a
/// layer, a toast, another object or a toggle: never in nothing. (The classic bug: `new
/// local session alongside…` on the selected cloud row of the Sessions lens did nothing.)
#[test]
fn every_action_offered_by_name_in_a_lens_does_something() {
    let mut silent = vec![];
    // A command of the app does the same in every lens: it is run once. The acts of the
    // selected row, of a key and of a lens are run in every lens.
    let mut done: Vec<String> = vec![];
    let of_object = [
        "teleport",
        "from_pr",
        "alongside",
        "memory",
        "slack_thread",
        "attach_files",
        "attach_clipboard",
        "claude_home",
    ];
    for lens in [
        LensId::Sessions,
        LensId::Queue,
        LensId::PullRequests,
        LensId::Workflows,
        LensId::Feed,
        LensId::Ledger,
        LensId::Diary,
        LensId::Settings,
        LensId::Artifacts,
        LensId::Notices,
        LensId::AllowRules,
    ] {
        let mut h = H::new(fixture_f());
        cloud_ready(&mut h);
        h.open_lens(lens);
        let labels = h.menu_labels();
        assert!(!labels.is_empty(), "{lens:?} offers acts by name");
        for (label, command) in labels {
            if command.is_some_and(|n| !of_object.contains(&n)) && done.contains(&label) {
                continue;
            }
            done.push(label.clone());
            let mut h = H::new(fixture_f());
            cloud_ready(&mut h);
            h.open_lens(lens);
            h.press(",");
            let typed: Vec<String> = label
                .chars()
                .map(|c| {
                    if c == ' ' {
                        "space".into()
                    } else {
                        c.to_string()
                    }
                })
                .collect();
            h.press(&typed.join(" "));
            h.press("down");
            let first = stage::menu::menu(h.st()).and_then(|m| m.target().cloned());
            let Some(row) = first.filter(|r| r.label == label) else {
                continue; // another row with the same words comes first; it is tested itself
            };
            // The menu closes by itself: that is no act. A layer that opens is.
            let before = Seen {
                layer: format!("{:?}", None::<Layer>),
                ..h.seen()
            };
            let cmds = h.press("enter");
            if !h.did(&before, &cmds) {
                silent.push(format!("{lens:?}: {}", row.label));
            }
        }
    }
    assert!(silent.is_empty(), "silent acts: {silent:#?}");
}

/// Selects the first row of `lens` that is one session; the session.
fn select_session(h: &mut H, lens: LensId) -> SessionId {
    for _ in 0..200 {
        if let Some(RowId::Object(ObjectRef::Session(id))) = h.selected(lens) {
            return id;
        }
        h.press("down");
    }
    panic!("{lens:?} has no session row to select");
}

fn set_view(h: &mut H, id: &SessionId, f: impl FnOnce(&mut neil_board::SessionView)) {
    let i = h.index[id];
    f(&mut h.fx.views[i]);
}

/// The acts of a cloud session that have no key (`work on it here…`, `work on this PR
/// here…`, `new local session alongside…`) run from the selected row of a lens as they do
/// from its pane: the by-name row opens the Shift-confirm, drawn in the lens; `Ctrl+Enter`
/// commits; any other key closes it. (The bug: in a lens the row did nothing at all.)
#[test]
fn the_acts_of_a_cloud_session_confirm_and_commit_from_the_row_of_a_lens() {
    use neil_orchestrator::CloudFollow;
    for lens in [LensId::Sessions, LensId::Queue] {
        let mut h = H::new(fixture_f());
        cloud_ready(&mut h);
        h.open_lens(lens);
        let id = select_session(&mut h, lens);
        set_view(&mut h, &id, |v| {
            v.prs = vec![PrView {
                repo: "acme/api".into(),
                number: 7,
                light: Light::Blue,
                stage: "open".into(),
            }];
        });
        let cases: [(&str, Confirm, Cmd); 3] = [
            (
                "new local session alongside…",
                Confirm::Alongside,
                Cmd::Alongside(id.clone(), "claude/fix-login".into()),
            ),
            (
                "work on it here…",
                Confirm::Teleport,
                Cmd::FollowCloud(id.clone(), CloudFollow::Teleport),
            ),
            (
                "work on this PR here…",
                Confirm::FromPr,
                Cmd::FollowCloud(id.clone(), CloudFollow::FromPr(7)),
            ),
        ];
        for (label, confirm, cmd) in cases {
            let at = format!("{lens:?}: {label}");
            let out = h.cloud_act(label);
            assert!(out.is_empty(), "{at}: the name only asks: {out:?}");
            assert_eq!(
                h.object(),
                Some(ObjectRef::Lens(lens)),
                "{at}: still the lens"
            );
            let p = h.st().stage_vm.pane().unwrap();
            assert_eq!(p.input.confirm.as_ref(), Some(&confirm), "{at}");
            // The lens draws the confirm, with the words of the pane's.
            let drawn = h
                .vm(lens, false)
                .confirm
                .unwrap_or_else(|| panic!("{at}: drawn"));
            assert_eq!(Some(drawn.text), h.read(stage::confirm_text), "{at}");
            // Another key closes it and commits nothing.
            assert!(h.press("x").is_empty(), "{at}");
            assert!(
                h.st().stage_vm.pane().unwrap().input.confirm.is_none(),
                "{at}"
            );
            h.cloud_act(label);
            // The window sends the held `Ctrl` as a key-down of its own first: it is no
            // key and leaves the confirm open (the bug: it closed it, and `Ctrl+Enter`
            // then did nothing).
            assert!(h.press("control").is_empty(), "{at}");
            assert_eq!(
                h.st().stage_vm.pane().unwrap().input.confirm.as_ref(),
                Some(&confirm),
                "{at}: a modifier alone keeps the confirm"
            );
            assert_eq!(
                format!("{:?}", h.press("ctrl+enter")),
                format!("{:?}", vec![cmd]),
                "{at}"
            );
            assert!(
                h.st().stage_vm.pane().unwrap().input.confirm.is_none(),
                "{at}"
            );
        }
    }
}

/// A refusal of those acts shows its reason in the lens, as in the pane: no confirm, no
/// command, a toast. The guard is the stage's own (`commit::refusal`), one function.
#[test]
fn a_refused_act_of_a_cloud_session_says_why_in_a_lens() {
    // (label, what makes the guard refuse)
    type Spoil = fn(&mut neil_board::SessionView);
    let cases: [(&str, &str, Spoil); 6] = [
        ("new local session alongside…", "no branch", |v| {
            v.branch = None
        }),
        ("new local session alongside…", "no checkout", |v| {
            v.work_dir = None
        }),
        ("new local session alongside…", "archived", |v| {
            v.archived = true
        }),
        ("work on it here…", "running", |v| {
            v.facts.status = "running".into()
        }),
        ("work on it here…", "no checkout", |v| v.work_dir = None),
        ("work on this PR here…", "no PR", |v| v.prs.clear()),
    ];
    for lens in [LensId::Sessions, LensId::Queue] {
        for (label, why, spoil) in cases {
            let mut h = H::new(fixture_f());
            cloud_ready(&mut h);
            h.open_lens(lens);
            let id = select_session(&mut h, lens);
            set_view(&mut h, &id, spoil);
            let at = format!("{lens:?}: {label}, {why}");
            h.fx.state.toast = None;
            let out = h.cloud_act(label);
            assert!(out.is_empty(), "{at}: {out:?}");
            assert!(
                h.st().stage_vm.pane().unwrap().input.confirm.is_none(),
                "{at}"
            );
            assert!(h.st().toast.is_some(), "{at}: a refusal says why");
        }
    }
}

/// An act of one session with no one session selected (a title row, a group head) says so.
#[test]
fn an_act_of_a_session_with_no_session_selected_says_so() {
    for lens in [LensId::PullRequests, LensId::Workflows, LensId::Feed] {
        let mut h = H::new(fixture_f());
        cloud_ready(&mut h);
        h.open_lens(lens);
        // (`new local session alongside…` has a key of the cloud row, `Shift+L`, and is
        // no name of the menu.)
        for label in ["work on it here…", "work on this PR here…"] {
            h.fx.state.toast = None;
            let out = h.by_name(label);
            assert!(out.is_empty(), "{lens:?}: {label}: {out:?}");
            assert!(h.st().toast.is_some(), "{lens:?}: {label}");
            assert!(h.st().stage_vm.pane().unwrap().input.confirm.is_none());
        }
    }
}

/// The `.` list of marked rows: every row it offers ends in a command or a toast.
#[test]
fn every_row_of_the_dot_list_of_marked_rows_does_something() {
    for lens in [LensId::Sessions, LensId::Queue] {
        let mut h = H::new(fixture_f());
        h.open_lens(lens);
        select_session(&mut h, lens);
        h.press("space");
        h.press(".");
        let n = h.read(stage::dot_rows).len();
        assert!(n > 0, "{lens:?}: marked rows have acts");
        for i in 0..n {
            let mut h = H::new(fixture_f());
            h.open_lens(lens);
            select_session(&mut h, lens);
            h.press("space");
            h.press(".");
            h.press(&"down ".repeat(i + 1));
            let before = h.seen();
            let before = Seen {
                layer: format!("{:?}", None::<Layer>),
                ..before
            };
            let out = h.press("enter");
            assert!(
                h.did(&before, &out),
                "{lens:?}: row {i} of the `.` list did nothing"
            );
        }
    }
}

/// C1: a session started from another is its child: a parent row says how many, the
/// child is under it and repeats no title; with the parent out of the list it is a plain
/// row that says where it came from.
#[test]
fn a_linked_session_is_a_child_of_the_one_it_was_started_from() {
    let mut h = H::new(fixture_f());
    let rows = h.rows(S);
    let ids: Vec<SessionId> = (rows.iter())
        .filter(|r| matches!(r, LensRow::Object(ObjectRef::Session(_))))
        .filter_map(|r| r.session().cloned())
        .take(2)
        .collect();
    let (p, c) = (ids[0].clone(), ids[1].clone());
    let link = |o: &SessionId, child| neil_ui::model::Link {
        other_id: o.to_string(),
        kind: "alongside".into(),
        created_at: 1,
        child,
    };
    h.fx.state.links.insert(c.clone(), vec![link(&p, true)]);
    h.fx.state.links.insert(p.clone(), vec![link(&c, false)]);
    assert!(h.press("alt+s").is_empty());
    let rows = h.rows(S);
    let kids = rows.iter().find_map(|r| match r {
        LensRow::Parent { id, children, .. } if *id == p => Some(children.clone()),
        _ => None,
    });
    assert_eq!(kids, Some(vec![c.clone()]), "{rows:?}");
    let page = h.page(S, false);
    let sub = |id: &SessionId| {
        page.iter()
            .find(|r| r.id == Some(RowId::Object(ObjectRef::Session(id.clone()))))
            .map(|r| r.sub.clone())
    };
    assert_eq!(sub(&p).as_deref(), Some("one local session"));
    if let Some(s) = sub(&c) {
        assert!(!s.contains("linked to"), "{s}");
    }
}
