//! The lens reducer (stage-spec §9.1, §9.3, §9.4, §12.4; PLAN tasks 10.1, 10.2): marks and bulk
//! acts, the start of the selection, the column flow, and the lens side of I7, I8 and
//! I19. Every test drives the real reducer (`neil_ui::stage::event`) on fixtures F and F2.
//! The fuzz of I7 over the lens start states is in `stage_safety.rs`
//! (`fuzz_no_outside_effect_without_own_key_and_commit_lens`), with its allow-lists.
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_core::{
    SessionId,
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
        lens::{self, Layout, LensRow, LensRowVm, LensVm, Pointer, RowId, RowKind, Sort},
    },
    view::{
        LENS_HEAD, LENS_LINE_PX, lens_page_back, lens_page_next, lens_page_start, lens_reveal,
        lens_window,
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
                repeat: false,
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
        lens::lens_vm(&fx.state, l, &ctx, fx.now, compact)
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
    let rows = h.rows(S);
    let fold = (rows.iter())
        .find_map(|r| match r {
            LensRow::Fold { ids, open, .. } => Some((ids.clone(), *open)),
            _ => None,
        })
        .expect("a repository with asks has a fold line");
    assert!(!fold.1 && !fold.0.is_empty());
    // The first row is under the fold line: `k` goes up to it.
    h.press("k");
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
                    assert_eq!(h.object(), Some(ObjectRef::Lens(lens_of(lens))), "{what}");
                    let out = h.press("enter");
                    assert!(out.is_empty(), "{what} enter: {out:?}");
                    assert!(!matches!(h.st().mode, Mode::Terminal { .. }), "{what}");
                    assert!(h.st().stage_vm.undo.is_empty(), "{what}");
                }
            }
        }
    }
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
        matches!(rows[1], LensRow::Fold { .. }),
        "the asks of the first repository are one fold line: {:?}",
        rows[1]
    );
    let first = (rows.iter())
        .find(|r| matches!(r, LensRow::Object(_)))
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
    for k in ["t", "alt+enter"] {
        let out = h.press(k);
        assert!(out.is_empty(), "{k}: {out:?}");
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
    let sessions = h.sessions(S);
    let at = (sessions.iter())
        .position(|id| h.watched(id))
        .expect("F2 is mostly cloud");
    for _ in 0..at {
        h.press("j");
    }
    let id = sessions[at].clone();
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

/// No line is lost or doubled under paging (property): for random row counts, row
/// heights, column heights and column counts, the pages of `lens_window` from offset 0,
/// each from the end of the one before, hold every row once, in order; every column but
/// one with a single tall row fits its height; the fill is greedy.
#[test]
fn no_line_lost_or_doubled_under_paging() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for case in 0..2000 {
        let n = match case % 4 {
            0 => rng.below(4) as usize,
            _ => rng.below(400) as usize,
        };
        // Mostly one line a row (§9.1); a compact row has two, a few have more.
        let tall = rng.below(4) == 0;
        let lines: Vec<u8> = (0..n)
            .map(|_| match rng.below(10) {
                0..7 => 1,
                7..9 if tall => 2,
                9 if tall => rng.below(6) as u8,
                _ => 1,
            })
            .collect();
        let height = rng.below(1100) as u32;
        let cols = 1 + rng.below(4) as usize;
        let cap = (height / LENS_LINE_PX).max(1);
        let what = format!("case {case}: n={n} height={height} cols={cols}");
        let size = |r: std::ops::Range<usize>| -> u32 {
            lines[r].iter().map(|l| u32::from((*l).max(1))).sum()
        };

        let (mut offset, mut seen, mut pages) = (0, vec![], 0);
        while offset < n {
            let w = lens_window(&lines, offset, height, cols);
            assert!(!w.cols.is_empty() && w.cols.len() <= cols, "{what}");
            assert_eq!(w.cols[0].start, offset, "{what}: one offset");
            for (i, c) in w.cols.iter().enumerate() {
                assert!(c.start < c.end, "{what}: an empty column");
                if let Some(next) = w.cols.get(i + 1) {
                    assert_eq!(c.end, next.start, "{what}: columns are contiguous");
                    // Greedy: the next row did not fit.
                    assert!(
                        size(c.start..c.end + 1) > cap,
                        "{what}: column {i} had room for row {}",
                        c.end
                    );
                }
                assert!(
                    size(c.clone()) <= cap || c.len() == 1,
                    "{what}: column {i} overflows"
                );
                seen.extend(c.clone());
            }
            assert_eq!(w.cols.last().unwrap().end, w.end, "{what}");
            // A page that is not the last one is full.
            if w.end < n {
                assert_eq!(w.cols.len(), cols, "{what}: a page with columns left");
            }
            // The same call gives the same page (no state).
            assert_eq!(w, lens_window(&lines, offset, height, cols), "{what}");
            offset = w.end;
            pages += 1;
            assert!(pages <= n, "{what}: paging does not end");
        }
        assert_eq!(seen, (0..n).collect::<Vec<_>>(), "{what}: lost or doubled");
        // Past the end, and with no column asked for: nothing, and no panic.
        let end = lens_window(&lines, n + 3, height, cols);
        assert!(end.cols.is_empty() && end.end == n, "{what}");
        assert!(lens_window(&lines, 0, height, 0).cols.len() <= 1, "{what}");
    }
    // The numbers of §9.3: 4 columns of 40 lines hold 160 rows of 2,000.
    let lines = vec![1u8; 2000];
    let w = lens_window(&lines, 0, 40 * LENS_LINE_PX, 4);
    assert_eq!(w.cols, [0..40, 40..80, 80..120, 120..160]);
    assert_eq!(w.end, 160);
    let last = lens_window(&lines, 1990, 40 * LENS_LINE_PX, 4);
    assert_eq!(
        (last.cols.len(), last.cols[0].clone(), last.end),
        (1, 1990..2000, 2000)
    );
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
    assert_eq!(lens::window(h.st(), S).cols.len(), 4);
    assert_eq!(lens::window(h.st(), S).end, 160);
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
    let last = (0..n).rfind(|i| h.rows(S)[*i].id().is_some()).unwrap();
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
        };
        let heads: Vec<LensRowVm> = (h.page(S, false).into_iter())
            .filter(|r| r.kind == RowKind::Head)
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
    // Five quiet rows of the first repository had no event for 20 days.
    let old: Vec<SessionId> = h.sessions(S)[..5].to_vec();
    let now = h.fx.now;
    let rail = std::sync::Arc::make_mut(&mut h.fx.state.rail);
    for id in &old {
        rail.get_mut(id).unwrap().last_change = now - 20 * 86_400;
    }
    let rows = h.rows(S);
    let folds: Vec<(String, usize)> = (rows.iter())
        .filter_map(|r| match r {
            LensRow::Fold { key, ids, .. } => Some((key.clone(), ids.len())),
            _ => None,
        })
        .collect();
    assert_eq!(folds[0].0, "api/queue");
    assert_eq!(folds[1], ("api/stale".to_string(), 5));
    assert_eq!(
        folds.len(),
        4,
        "one queue fold a repository, one stale fold"
    );
    assert!(h.sessions(S).iter().all(|id| !old.contains(id)));
    // The stale fold is the last line of its repository.
    let at = |key: &str| {
        (rows.iter())
            .position(|r| r.id() == Some(RowId::Fold(key.into())))
            .unwrap()
    };
    assert!(matches!(rows[at("api/stale") + 1], LensRow::Head { .. }));

    // The words: the counts are the queue's.
    lens_state(&mut h).page = lens::Page {
        height: 4000 * LENS_LINE_PX,
        cols: 1,
    };
    let page = h.page(S, false);
    let fold = |key: &str| {
        (page.iter())
            .find(|r| r.id == Some(RowId::Fold(key.into())))
            .cloned()
            .unwrap()
    };
    let LensRow::Fold { ids, .. } = &rows[at("api/queue")] else {
        panic!()
    };
    let q = &h.st().stage.queue;
    let n = |kind| {
        (q.items.iter())
            .filter(|i| i.kind == kind && ids.iter().any(|id| id.as_str() == i.key.id))
            .count()
    };
    use neil_ui::stage::queue::ItemKind;
    assert_eq!(
        fold("api/queue").title,
        format!(
            "{} asks · {} stuck — in the queue",
            n(ItemKind::Ask),
            n(ItemKind::Stuck)
        )
    );
    assert_eq!(fold("api/stale").title, "5 stale — no event for 14d");
    assert_eq!(fold("api/stale").kind, RowKind::Fold);

    // `l` unfolds the stale fold, `Space` on it marks all in it, `h` folds it.
    lens_state(&mut h).selected = Some(RowId::Fold("api/stale".into()));
    let n = h.rows(S).len();
    h.press("l");
    assert_eq!(h.rows(S).len(), n + 5);
    assert!(fold_open(&h, "api/stale"));
    h.press("space");
    assert_eq!(
        h.marks(S).into_iter().collect::<BTreeSet<_>>(),
        old.iter().cloned().collect()
    );
    let vm = h.vm(S, false);
    assert_eq!(vm.marked, 5);
    let page = h.page(S, false);
    let line = (page.iter())
        .find(|r| r.id == Some(RowId::Fold("api/stale".into())))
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
            .flat_map(|r| match r {
                LensRow::Fold { ids, .. } => ids.clone(),
                r => r.session().cloned().into_iter().collect(),
            })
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

    // `Enter`: to the list. The filter stays, the first row is selected.
    assert!(h.press("enter").is_empty());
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
    h.press("enter esc");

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
    // `Esc` in the field closes the field; the next clears the filter, the next leaves.
    h.press("esc");
    assert_eq!(h.st().stage_vm.layer, None);
    assert_eq!(h.rows(S), rows);
    h.press("esc");
    assert_eq!(h.rows(S).len(), all);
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
    // In a repository, under its fold line: the newest event first.
    let mut groups = 0;
    for g in rows.split(|r| matches!(r, LensRow::Head { .. })) {
        let at: Vec<i64> = (g.iter().filter_map(LensRow::session))
            .map(|id| h.st().rail[id].last_change)
            .collect();
        assert!(at.windows(2).all(|w| w[0] >= w[1]));
        groups += usize::from(!at.is_empty());
    }
    assert_eq!(groups, 3);
    // The selection is on its page.
    assert!(h.page(S, false).iter().any(|r| r.selected));
    h.press("s");
    assert_eq!(h.rows(S), by_name);

    let mut seen = vec![h.vm(S, false).layout];
    for _ in 0..3 {
        h.press("v");
        seen.push(h.vm(S, false).layout);
    }
    assert_eq!(
        seen,
        [
            Layout::Columns,
            Layout::ByState,
            Layout::Table,
            Layout::Columns
        ]
    );
    assert_eq!(Layout::ByState.word(), "by state");
    assert_eq!(h.rows(S), by_name, "the layout is only a value");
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
    // F: the first row is hosted.
    let mut h = H::new(fixture_f());
    h.press("alt+s");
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
    h.press("k k k k l");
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
            assert!(!peek.verdict.is_empty() && !peek.facts.is_empty());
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
    assert_eq!(lock.caps, ["esc", "ctrl+z", "ctrl+shift+space"]);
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
                LensRow::Fold { key, ids, .. } if key.ends_with("/stale") => Some(ids),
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
            LensRow::Fold { key, ids, .. } if key.ends_with("/stale") => Some((key, ids)),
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

/// The head fits at compact: parts go in order (state counts, the note, `age = last
/// event`, summary words) and the source age is never cut.
#[test]
fn head_fits_by_dropping_whole_parts() {
    let mut h = H::new(fixture_f2());
    h.fx.state.source_as_of.cloud = Some(h.fx.now - 5);
    h.press("alt+s");
    let full = {
        let mut v = h.vm(S, false);
        lens::fit_head(&mut v, 3000.0);
        v.head
    };
    assert!(!full.states.is_empty() && !full.note.is_empty());
    let at = |w: f32| {
        let mut v = h.vm(S, true);
        lens::fit_head(&mut v, w);
        v.head
    };
    let m = at(760.0);
    assert!(m.states.is_empty(), "{m:?}");
    assert!(m.right.starts_with("cloud 5s ago"), "{m:?}");
    let narrow = at(520.0);
    assert!(narrow.note.is_empty() && narrow.right.contains("cloud 5s ago"));
    let tiny = at(300.0);
    assert_eq!(tiny.right, "cloud 5s ago");
    assert!(!tiny.summary.ends_with(" ·") && tiny.summary.starts_with("2,000"));
}
