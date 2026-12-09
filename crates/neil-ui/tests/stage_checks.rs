//! The build checks of stage-spec §18 ("Checks of the mockup build ... the same rules are
//! tests in the app where they apply"; PLAN task 16.10), each as a test over view-models
//! the real reducer made. One walk (`obs`) drives fixtures F and F2 through the stage
//! reducer: every queue item and a few other sessions as a pane, with the `.` list, the
//! reply field and the lock open; every lens with marks and the lock; the stage without an
//! item; at 760, 1024, 1440 and 1920 px. A test then reads what the walk saw.
//!
//! What needs the renderer is not here: a cell narrower than its text, a full page without
//! the Line, a `1 asks` as pixels, and the 11 px rule of a computed style (the CSS file is
//! scanned instead). The closest view-model rule is tested in each such case.
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_core::{
    SessionId,
    config::{Config, load_str},
};
use neil_runner::PtyGuard;
use neil_ui::{
    KeyChord, ReduceCtx, UiState,
    stage::{
        self, Input, LensId, ObjectRef,
        keys::{self, Scope},
        line::{fit_line, line_of},
        pane::{
            ActionRow, Block, Chip, ChipRole, PaneSrc, PaneVm, StageScreen, fit_row, screens_with,
        },
    },
};
use stage_fixture::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
    time::Instant,
};

const WIDTHS: [f32; 4] = [760.0, 1024.0, 1440.0, 1920.0];
/// The longest wrapped prose line (stage-spec §4 "Prose").
const PROSE_MAX: usize = 110;

// ---------------------------------------------------------------------------------------
// The driver: the window's loop without the window
// ---------------------------------------------------------------------------------------

struct H {
    fx: Fixture,
    cfg: Config,
    now_ms: i64,
    index: BTreeMap<SessionId, usize>,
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

    /// A reducer context as the window gives it: hosted sessions have a guard and a screen.
    fn with<R>(&mut self, f: impl FnOnce(&mut UiState, &ReduceCtx) -> R) -> R {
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
            index
                .get(id)
                .is_some_and(|i| views[*i].facts.state == "needs_me")
        };
        let view = |id: &SessionId| index.get(id).map(|i| views[*i].clone());
        let screen = |id: &SessionId| {
            hosted(id).map(|i| match &meta[i].ask {
                Some(a) => match &a.options {
                    AskOptions::YesNo => format!("{} (y/n)\n", a.question),
                    AskOptions::Numbered(v) => {
                        let mut s = format!("{}\n", a.question);
                        for (i, o) in v.iter().enumerate() {
                            let cur = if i == 0 { "❯" } else { " " };
                            s.push_str(&format!("{cur} {}. {o}\n", i + 1));
                        }
                        s
                    }
                },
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
        f(state, &ctx)
    }

    fn event(&mut self, ev: Input) {
        let now = self.now_ms;
        self.with(|st, ctx| stage::event(st, ev, ctx, now));
    }

    fn press(&mut self, s: &str) {
        for k in s.split_whitespace() {
            let c: KeyChord = k.parse().unwrap_or_else(|_| panic!("bad key {k:?}"));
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
            self.event(Input::Key {
                chord: &c,
                typed: typed.as_deref(),
                repeat: false,
            });
        }
    }

    /// The clock runs past the hold that follows a change of the stage (§11), so a text
    /// key is not dropped.
    fn settle(&mut self) {
        self.now_ms += 2 * i64::from(neil_ui::model::HOLD_MS);
        self.event(Input::Tick);
    }

    fn open(&mut self, o: ObjectRef) {
        self.with(|st, _| stage::open(st, o));
        self.settle();
    }

    /// What the stage shows: the objects of its panes and the focus.
    fn shown(&self) -> (Vec<ObjectRef>, usize) {
        let vm = &self.fx.state.stage_vm;
        (
            vm.panes.iter().map(|p| p.object.clone()).collect(),
            vm.focus,
        )
    }

    fn screens(&mut self, width: f32) -> Vec<stage::pane::PaneScreen> {
        let now = self.fx.now;
        self.with(|st, ctx| screens_with(st, ctx, &PaneSrc::default(), width, now))
    }
}

// ---------------------------------------------------------------------------------------
// What the walk saw
// ---------------------------------------------------------------------------------------

/// One chip as the debug text of a view-model has it.
#[derive(Clone, Debug)]
struct ChipSeen {
    cap: String,
    action: String,
    inert: bool,
}

/// One pane of one observation.
#[derive(Clone, Debug)]
struct PaneSeen {
    locked: bool,
    /// The action row.
    row: Vec<Chip>,
    dropped: usize,
    /// The object is a queue item with a card that has the selection armed.
    armed: bool,
    bars: Vec<Vec<u16>>,
    /// Every cap the pane draws: the action row, the cards, the strip, the options.
    caps: Vec<String>,
}

/// One lens of one observation.
#[derive(Clone, Debug)]
struct LensSeen {
    columns: usize,
    marked: usize,
    lock_caps: Option<Vec<String>>,
    action_caps: Vec<String>,
}

struct Obs {
    scene: String,
    width: f32,
    chips: Vec<ChipSeen>,
    /// Every cap the screens draw, chips and options alike.
    caps: Vec<String>,
    /// Every string of the screens with the name of the field it is in.
    strings: Vec<(String, String)>,
    panes: Vec<PaneSeen>,
    lens: Vec<LensSeen>,
    /// The Line after the fit: where each text is and the text.
    line: Vec<(&'static str, String)>,
    /// `Shift+O` is among the chips of the focused pane; and what the key does then.
    related: Option<RelatedProbe>,
}

#[derive(Clone, Debug)]
struct RelatedProbe {
    /// The panes, and the focus, before and after the key.
    before: (Vec<ObjectRef>, usize),
    after: (Vec<ObjectRef>, usize),
}

impl Obs {
    fn at(&self) -> String {
        format!("{} @ {}px", self.scene, self.width)
    }
}

/// The strings and chips of the pretty debug text of a view-model. A string is named by the
/// field it is the value of, or by the list it is an item of.
fn scrape(dbg: &str, o: &mut Obs) {
    let mut names: Vec<String> = vec![];
    let mut pending: Option<(String, Option<String>)> = None;
    let unq = |s: &str| {
        s.trim_end_matches(',')
            .trim_matches('"')
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    };
    for line in dbg.lines() {
        let t = line.trim();
        if t.starts_with(['}', ')', ']']) {
            names.pop();
            continue;
        }
        if t.starts_with('"') {
            let name = names.last().cloned().unwrap_or_default();
            o.strings.push((name, unq(t)));
            continue;
        }
        let (field, rest) = match t.split_once(": ") {
            Some((f, r)) if !f.contains(['"', ' ', '(', '{']) => (Some(f), r),
            _ => (None, t),
        };
        if rest.ends_with(['{', '(', '[']) {
            let name = field.map_or_else(
                || rest.trim_end_matches(['{', '(', '[', ' ']).to_string(),
                str::to_string,
            );
            names.push(name);
            continue;
        }
        let (Some(f), true) = (field, rest.starts_with('"')) else {
            if field == Some("inert")
                && let Some((cap, Some(action))) = pending.take()
            {
                o.chips.push(ChipSeen {
                    cap,
                    action,
                    inert: rest.trim_end_matches(',') == "true",
                });
            }
            continue;
        };
        let v = unq(rest);
        match f {
            "cap" => {
                // A chip with no cap draws none (a locked pane, §9.7).
                if !v.is_empty() {
                    o.caps.push(v.clone());
                }
                pending = Some((v.clone(), None));
            }
            "action" => {
                if let Some(p) = pending.as_mut() {
                    p.1 = Some(v.clone());
                }
            }
            _ => {}
        }
        o.strings.push((f.to_string(), v));
    }
}

fn blocks(vm: &PaneVm) -> impl Iterator<Item = &Block> {
    vm.blocks.iter().map(|p| &p.block)
}

fn observe(h: &mut H, scene: &str, out: &mut Vec<Obs>) {
    for w in WIDTHS {
        h.fx.state.win_w = w;
        let screens = h.screens(w);
        let mut o = Obs {
            scene: scene.to_string(),
            width: w,
            chips: vec![],
            caps: vec![],
            strings: vec![],
            panes: vec![],
            lens: vec![],
            line: vec![],
            related: None,
        };
        for p in &screens {
            let n = o.caps.len();
            scrape(&format!("{:#?}", p.screen), &mut o);
            match &p.screen {
                StageScreen::Pane(vm) => {
                    let bars = (blocks(vm))
                        .filter_map(|b| match b {
                            Block::StateToday(t) => {
                                Some(t.bar.iter().map(|p| p.permille).collect())
                            }
                            _ => None,
                        })
                        .collect();
                    o.panes.push(PaneSeen {
                        locked: vm.lock.is_some(),
                        row: vm.actions.chips.clone(),
                        dropped: vm.actions.dropped,
                        armed: (blocks(vm)).any(|b| match b {
                            Block::Decision(d) => d.options.iter().any(|x| x.selected),
                            _ => false,
                        }),
                        bars,
                        caps: o.caps[n..].to_vec(),
                    });
                }
                StageScreen::Lens(l) => o.lens.push(LensSeen {
                    columns: l.columns.iter().filter(|c| !c.is_empty()).count(),
                    marked: l.marked,
                    lock_caps: l.lock.as_ref().map(|k| k.caps.clone()),
                    action_caps: l.actions.iter().flat_map(|a| a.caps.clone()).collect(),
                }),
                StageScreen::Clear(_) => {}
            }
        }
        for l in &o.lens {
            o.caps.extend(l.action_caps.iter().cloned());
            o.caps.extend(l.lock_caps.iter().flatten().cloned());
        }
        let line = fit_line(line_of(&h.fx.state), w);
        o.line = line_texts(&line);
        // `Shift+O`: the chip is drawn only when the key opens something (§12.3). The key
        // is pressed on a copy of the stage; it is put back.
        let drawn = (screens.iter()).any(|p| {
            p.focused
                && matches!(&p.screen, StageScreen::Pane(v) if v.actions.chips.iter().any(|c| c.action == "related_beside"))
        });
        if drawn {
            let saved = h.fx.state.stage_vm.clone();
            let before = h.shown();
            h.press("shift+o");
            o.related = Some(RelatedProbe {
                before,
                after: h.shown(),
            });
            h.fx.state.stage_vm = saved;
        }
        out.push(o);
    }
}

/// Every text of the Line, by where it stands. Titles of items are the person's words and
/// are left out.
fn line_texts(l: &stage::line::LineVm) -> Vec<(&'static str, String)> {
    let mut v = vec![("mode", l.mode.clone()), ("total", l.total_text())];
    for words in [true, false] {
        v.extend(l.kinds.iter().map(|k| ("kind", k.text(words))));
        v.extend(l.fleet.iter().map(|k| ("fleet", k.text(words))));
    }
    v.extend(l.more_kinds.iter().map(|m| ("more kinds", m.text())));
    v.extend(l.source.iter().map(|s| ("source", s.clone())));
    v.extend(l.chips.iter().map(|c| ("chip", c.text.clone())));
    v.extend(l.usage.iter().map(|u| ("usage", u.label.clone())));
    v.push(("aria", stage::line::aria_label(l)));
    v
}

/// The panes the walk sets up for one item: plain, the `.` list, the reply field, the
/// lock, and `Shift+O` pressed when its chip is drawn.
fn item_scenes(h: &mut H, name: &str, out: &mut Vec<Obs>) {
    observe(h, name, out);
    for (what, keys, leave) in [
        ("dot", ".", "esc"),
        ("reply", "i", "esc"),
        ("lock", "q", "esc"),
    ] {
        h.press(keys);
        observe(h, &format!("{name} +{what}"), out);
        h.press(leave);
        h.settle();
    }
}

fn walk(f2: bool) -> Vec<Obs> {
    let mut out = vec![];
    let fx = if f2 { fixture_f2() } else { fixture_f() };
    let tag = if f2 { "F2" } else { "F" };
    let mut h = H::new(fx);
    h.with(|st, _| stage::start(st));
    h.settle();
    observe(&mut h, &format!("{tag} triage start"), &mut out);
    // Every kind of queue item, the first three of each.
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let items: Vec<_> = (h.fx.state.stage.queue.items.iter())
        .map(|i| {
            (
                i.key.clone(),
                format!("{:?} {} {:?}", i.kind, i.here, i.ask),
            )
        })
        .collect();
    for (key, class) in items {
        let n = seen.entry(class).or_default();
        *n += 1;
        if *n > 3 {
            continue;
        }
        let Some(o) = ObjectRef::of_item(&key) else {
            continue;
        };
        h.open(o);
        item_scenes(&mut h, &format!("{tag} item {key:?}"), &mut out);
    }
    // Sessions that are no queue item: opened, moving, review, quiet.
    let picks: Vec<_> = [
        SessionKind::Opened,
        SessionKind::Moving,
        SessionKind::Review,
        SessionKind::Quiet,
    ]
    .into_iter()
    .filter_map(|k| h.fx.meta.iter().position(|m| m.kind == k))
    .collect();
    for i in picks {
        let id = h.fx.views[i].facts.id.clone();
        h.open(ObjectRef::Session(id));
        let name = format!("{tag} session {:?}", h.fx.meta[i].kind);
        item_scenes(&mut h, &name, &mut out);
    }
    // Split panes.
    h.press("alt+v");
    observe(&mut h, &format!("{tag} split"), &mut out);
    h.press("alt+v");
    observe(&mut h, &format!("{tag} split 3"), &mut out);
    h.press("alt+c alt+c");
    // Lenses, plain, with marks and locked.
    for l in [
        LensId::Queue,
        LensId::Sessions,
        LensId::PullRequests,
        LensId::Workflows,
        LensId::Feed,
        LensId::Ledger,
        LensId::Diary,
        LensId::Settings,
        LensId::Artifacts,
        LensId::Notices,
    ] {
        h.open(ObjectRef::Lens(l));
        let name = format!("{tag} lens {l:?}");
        observe(&mut h, &name, &mut out);
        if matches!(l, LensId::Queue | LensId::Sessions) {
            h.press("down space down space down space");
            observe(&mut h, &format!("{name} +marks"), &mut out);
            h.press("space");
        }
        h.press("q");
        observe(&mut h, &format!("{name} +lock"), &mut out);
        h.press("esc");
        h.settle();
    }
    out
}

/// The stage with no item (§17 rows 1 to 7): the queue is empty.
fn clear_walk() -> Vec<Obs> {
    let mut out = vec![];
    // The moving sessions of F alone: nothing needs the person.
    let f = fixture_f();
    let pick: Vec<usize> = (0..f.meta.len())
        .filter(|i| matches!(f.meta[*i].kind, SessionKind::Moving | SessionKind::Quiet))
        .take(40)
        .collect();
    let views: Vec<_> = pick.iter().map(|i| f.views[*i].clone()).collect();
    let meta: Vec<_> = pick.iter().map(|i| f.meta[*i].clone()).collect();
    let mut h = H::new(fixture_of(views, meta, &Default::default()));
    h.with(|st, _| stage::start(st));
    observe(&mut h, "clear: nothing needs you", &mut out);
    let mut h = H::new(fixture_of(vec![], vec![], &Default::default()));
    h.with(|st, _| stage::start(st));
    observe(&mut h, "clear: no sessions", &mut out);
    out
}

fn obs() -> &'static [Obs] {
    static O: OnceLock<Vec<Obs>> = OnceLock::new();
    O.get_or_init(|| {
        let mut v = walk(false);
        v.extend(walk(true));
        v.extend(clear_walk());
        v
    })
}

// ---------------------------------------------------------------------------------------
// The walk itself covers what the checks need
// ---------------------------------------------------------------------------------------

#[test]
fn the_walk_reaches_the_states_the_checks_read() {
    let o = obs();
    let any = |f: &dyn Fn(&Obs) -> bool| o.iter().any(f);
    assert!(any(&|o| o.panes.iter().any(|p| p.locked)), "no locked pane");
    assert!(
        any(&|o| o.lens.iter().any(|l| l.lock_caps.is_some())),
        "no locked lens"
    );
    assert!(
        any(&|o| o.lens.iter().any(|l| l.marked > 0)),
        "no lens with marks"
    );
    assert!(
        any(&|o| o.panes.iter().any(|p| p.dropped > 0)),
        "no dropped chip"
    );
    assert!(any(&|o| o.chips.iter().any(|c| c.inert)), "no dim chip");
    assert!(any(&|o| o.related.is_some()), "no Shift+O chip");
    assert!(
        any(&|o| o.panes.len() + o.lens.len() >= 2),
        "no stage with two panes"
    );
    assert!(any(&|o| o.scene.contains("Pr")), "no pull request pane");
    assert!(any(&|o| o.scene.contains("Run")), "no run pane");
    assert!(
        any(&|o| o.scene.contains("clear")),
        "no stage without an item"
    );
    assert!(
        any(&|o| o.line.iter().any(|(w, _)| *w == "kind")),
        "no Line"
    );
}

// ---------------------------------------------------------------------------------------
// 1. Text under 11 px
// ---------------------------------------------------------------------------------------

/// The font sizes of the stage rules of `neil.css`, in px: the rules after the stage
/// marker, and the `--cv-fs*` tokens everywhere. A size that is not px or a `--cv-fs*`
/// token is a fault: the check cannot read it.
fn css_sizes() -> Vec<(String, f32)> {
    let css = include_str!("../assets/neil.css");
    let tokens: BTreeMap<&str, f32> = css
        .split(';')
        .filter_map(|d| {
            let (k, v) = d.rsplit_once('{').map_or(d, |x| x.1).split_once(':')?;
            let k = k.trim();
            (k.starts_with("--cv-fs")).then_some(())?;
            Some((k, v.trim().strip_suffix("px")?.parse().ok()?))
        })
        .collect();
    let at = css
        .find("/* Stage layout")
        .expect("the stage rules start at `/* Stage layout`");
    let mut out: Vec<(String, f32)> = tokens.iter().map(|(k, v)| (k.to_string(), *v)).collect();
    for rule in css[at..].split('}') {
        let Some((sel, body)) = rule.split_once('{') else {
            continue;
        };
        let sel = sel.rsplit("*/").next().unwrap_or(sel).trim();
        for d in body.split(';') {
            let Some((k, v)) = d.split_once(':') else {
                continue;
            };
            if k.trim() != "font-size" {
                continue;
            }
            let v = v.trim();
            let px = if let Some(t) = v.strip_prefix("var(").and_then(|t| t.strip_suffix(')')) {
                tokens.get(t.split(',').next().unwrap().trim()).copied()
            } else {
                v.strip_suffix("px").and_then(|n| n.parse().ok())
            };
            match px {
                Some(px) => out.push((format!("{sel} {{ font-size: {v} }}"), px)),
                None => panic!("cannot read the size `{v}` of `{sel}`: use px or a --cv-fs token"),
            }
        }
    }
    out
}

/// §4 "Type": nothing under 11 px.
#[test]
fn no_stage_text_is_under_11px() {
    let sizes = css_sizes();
    assert!(sizes.len() > 20, "the scan found {} sizes", sizes.len());
    let low: Vec<_> = sizes.iter().filter(|(_, px)| *px < 11.0).collect();
    assert!(low.is_empty(), "text under 11 px: {low:#?}");
}

// ---------------------------------------------------------------------------------------
// 2. A bar that overflows
// ---------------------------------------------------------------------------------------

/// The bar of State today (§7.3) is shares of its track: each part 1 to 1000 thousandths,
/// and the parts add to the track, give or take the one thousandth a part is kept at.
fn bar_in_track(parts: &[u16]) -> Result<(), String> {
    if let Some(p) = parts.iter().find(|p| !(1..=1000).contains(*p)) {
        return Err(format!("a part of {p} thousandths is outside the track"));
    }
    let sum: u32 = parts.iter().map(|p| u32::from(*p)).sum();
    let slack = parts.len() as u32;
    if !parts.is_empty() && sum.abs_diff(1000) > slack {
        return Err(format!("{parts:?} add to {sum}, not the track's 1000"));
    }
    Ok(())
}

#[test]
fn no_bar_overflows_its_track() {
    // The bars of the walk.
    for o in obs() {
        for p in &o.panes {
            for b in &p.bars {
                bar_in_track(b).unwrap_or_else(|e| panic!("{}: {e}", o.at()));
            }
        }
    }
    // State today over many records: every cut of a day into three states.
    use neil_core::Event;
    use neil_ui::stage::watch_pane::state_today;
    let day = 1_999_900_000 - 1_999_900_000_i64.rem_euclid(86_400);
    let ev = |at: i64, st: &str| Event {
        id: at,
        session_id: "auth".parse().unwrap(),
        ts: time::OffsetDateTime::from_unix_timestamp(at).unwrap(),
        kind: "session.cloud_status".into(),
        data: serde_json::json!({"state": st}),
    };
    let states = ["cloud_busy", "cloud_waiting", "cloud_idle"];
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for case in 0..2000 {
        let n = 1 + next() % 6;
        let mut at = day + (next() % 3600) as i64;
        let mut events = vec![];
        for _ in 0..n {
            events.push(ev(at, states[(next() % 3) as usize]));
            // Seconds to hours, so a part can be a thousandth or the whole day.
            at += 1 + (next() % 20_000) as i64 * [1, 7, 60][(next() % 3) as usize];
        }
        let now = at + (next() % 30_000) as i64;
        let Some(t) = state_today(&events, now, 0) else {
            continue;
        };
        let parts: Vec<u16> = t.bar.iter().map(|p| p.permille).collect();
        bar_in_track(&parts).unwrap_or_else(|e| panic!("case {case}: {e}; {events:?} now {now}"));
        assert_eq!(t.bar.len(), t.rows.len(), "a bar part for each row");
    }
}

// ---------------------------------------------------------------------------------------
// 3. A prose line over 110 characters
// ---------------------------------------------------------------------------------------

/// Fields whose strings are not prose of the stage: names the person gave, paths and
/// terminal or diff lines ("keep their own length", §4), ids, and what a source reported.
const NOT_PROSE: &[&str] = &[
    "title", "subject", "path", "sha", "repo", "name", "id", "branch", "Terminal", "Live",
    "Snapshot", "lines", "question", "evidence",
];

#[test]
fn no_prose_line_is_over_110_characters() {
    let mut bad = BTreeSet::new();
    for o in obs() {
        for (field, s) in &o.strings {
            if NOT_PROSE.contains(&field.as_str()) || s.contains('\n') {
                continue;
            }
            let n = s.chars().count();
            if n > PROSE_MAX {
                bad.insert(format!("{field} ({n}): {s}"));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "prose over {PROSE_MAX} characters: {bad:#?}"
    );
}

/// The lines the view-models wrap themselves (recap, question, evidence, terminal lines
/// of a card) are never over 110 characters either, at any width; the question is the
/// session's own text and is wrapped to the card.
#[test]
fn wrapped_lines_of_the_view_models_are_within_110() {
    for o in obs() {
        for (field, s) in &o.strings {
            if matches!(field.as_str(), "question" | "evidence" | "Recap") {
                for line in s.lines() {
                    assert!(
                        line.chars().count() <= PROSE_MAX,
                        "{}: `{field}` line of {} characters: {line}",
                        o.at(),
                        line.chars().count()
                    );
                }
            }
        }
    }
}

/// The notices (§4.2, §6.5) in one line each, with a long title the way the stage cuts it.
#[test]
fn notices_are_lines_within_110() {
    use stage::{ActKind, Notice};
    let time = |t: i64| format!("14:{:02}:{:02}", t % 60, t % 59);
    let title = "Dark mode: make the chart palette follow the system";
    let notices = [
        Notice::Checked {
            ago_s: 12,
            next_at: 2_000_000_030,
        },
        Notice::TookBack {
            act: ActKind::Snoozed,
            title: title.into(),
        },
        Notice::Opened {
            title: title.into(),
        },
        Notice::Sent {
            key: stage::AnswerKey::Option(3),
            title: title.into(),
            delivered: false,
        },
        Notice::OldKey {
            old: "Ctrl+Shift+Enter".into(),
            new: "the commit chord",
        },
        Notice::DraftKept {
            chord: "Ctrl+Shift+S".into(),
        },
        Notice::AllowedHere {
            rules: (0..9)
                .map(|i| format!("Bash(git diff src/stage/file_{i}.rs)"))
                .collect(),
        },
        Notice::AllowSet {
            rule: "Bash(git log --stat --since=yesterday src/stage/allow_lens.rs)".into(),
            accept: true,
        },
        Notice::AllowRefused {
            rule: "Bash(git log --stat --since=yesterday src/stage/allow_lens.rs)".into(),
            accept: false,
            reason: "allow_rules.rule is not an array of tables in the user config file".into(),
        },
    ];
    for n in &notices {
        let t = n.text(&time);
        let words = t.replace(title, "");
        assert!(
            words.chars().count() <= PROSE_MAX,
            "{n:?}: {} characters besides the title: {t}",
            words.chars().count()
        );
        let p = n.parts(&time);
        assert!(
            p.lead.chars().count() + p.text.chars().count() <= PROSE_MAX,
            "{n:?}: parts too long: {p:?}"
        );
    }
}

// ---------------------------------------------------------------------------------------
// 4. A key cap outside the allow-list; `z` `m` `p` `g` `x` as a cap
// ---------------------------------------------------------------------------------------

/// The caps the registry knows: the label of every chord of every scope, and its words as
/// the registry writes them.
fn known_caps() -> BTreeSet<String> {
    let mut set: BTreeSet<String> = keys::all_bindings()
        .flat_map(|(_, b)| [b.chord.label(), keys::chord_text(&b.chord)])
        .map(|c| c.to_lowercase())
        .collect();
    // The answer keys of a card are digits (§6.2), and the stage with no item names two
    // keys no scope binds (`clear::own_action`).
    set.extend((0..=9).map(|d| d.to_string()));
    set.extend(["r".into(), "o".into()]);
    set
}

/// A cap is one label, a run of labels (`y n`), or a run of digits (`1–3`, `Alt+1–5`).
fn cap_known(cap: &str, known: &BTreeSet<String>) -> bool {
    cap.split(' ').all(|t| {
        let t = t.to_lowercase();
        known.contains(&t)
            || t.split_once('–').is_some_and(|(a, b)| {
                known.contains(a) && b.len() == 1 && b.chars().all(|c| c.is_ascii_digit())
            })
    })
}

#[test]
fn every_cap_is_in_the_allow_list() {
    let known = known_caps();
    let mut bad = BTreeSet::new();
    for o in obs() {
        for c in &o.caps {
            if !cap_known(c, &known) {
                bad.insert(format!("`{c}` at {}", o.at()));
            }
        }
    }
    assert!(bad.is_empty(), "caps the registry does not know: {bad:#?}");
}

#[test]
fn z_m_p_g_x_are_never_a_cap() {
    for o in obs() {
        for c in &o.caps {
            for t in c.split(' ') {
                assert!(
                    !matches!(t, "z" | "m" | "p" | "g" | "x" | "Z" | "M" | "P" | "G" | "X"),
                    "{}: `{t}` is a cap ({c})",
                    o.at()
                );
            }
        }
    }
}

/// The same rule on the registry: no scope offers a chip for the bare keys `z m p g x`
/// (§12.1: the keys that are the old rail's, now only chords with a modifier).
#[test]
fn no_scope_binds_z_m_p_g_x_bare_to_an_act() {
    for (scope, b) in keys::all_bindings() {
        let bare = !b.chord.ctrl && !b.chord.alt && !b.chord.shift && !b.chord.meta;
        if bare && matches!(b.chord.key.as_str(), "z" | "m" | "p" | "g" | "x") {
            panic!(
                "{}: `{}` is bound to {:?}",
                scope.name(),
                b.chord.key,
                b.action.map(|a| a.name)
            );
        }
    }
}

// ---------------------------------------------------------------------------------------
// 5. `all actions` without `(+n)` when chips were dropped
// ---------------------------------------------------------------------------------------

fn dot_label(row: &[Chip]) -> Option<&str> {
    (row.iter().find(|c| c.role == ChipRole::AllActions)).map(|c| c.label.as_str())
}

#[test]
fn all_actions_says_how_many_chips_were_dropped() {
    for o in obs() {
        for p in &o.panes {
            let Some(label) = dot_label(&p.row) else {
                continue;
            };
            if p.dropped > 0 {
                assert!(
                    label.ends_with(&format!("(+{})", p.dropped)),
                    "{}: {} chips dropped, the dot chip says `{label}`",
                    o.at(),
                    p.dropped
                );
            } else {
                assert!(
                    !label.contains("(+"),
                    "{}: nothing dropped, the dot chip says `{label}`",
                    o.at()
                );
            }
        }
    }
}

/// The fit itself, at every width: the rows the walk made are fitted again from 120 to
/// 1600 px; whatever is dropped, `.` says so, and `.` and `,` stay.
#[test]
fn the_fit_of_the_action_row_keeps_the_dot_count() {
    let mut rows = 0;
    for o in obs() {
        for p in o.panes.iter().filter(|p| p.row.len() >= 4) {
            let acts: Vec<Chip> = (p.row.iter())
                .filter(|c| c.role == ChipRole::Act)
                .cloned()
                .collect();
            // The words the registry gives the chip, before a count was put on them.
            let dot = (p.row.iter().find(|c| c.role == ChipRole::AllActions))
                .cloned()
                .map(|mut d| {
                    d.label = d.label.split(" (+").next().unwrap().to_string();
                    d
                });
            let menu = (p.row.iter().find(|c| c.role == ChipRole::Menu)).cloned();
            for w in (120..1600).step_by(23) {
                let r: ActionRow = fit_row(acts.clone(), dot.clone(), menu.clone(), w as f32);
                rows += 1;
                assert_eq!(
                    r.chips.iter().filter(|c| c.role == ChipRole::Act).count() + r.dropped,
                    acts.len()
                );
                if dot.is_some() {
                    let l = dot_label(&r.chips).expect("`.` is never dropped");
                    assert_eq!(
                        l.contains("(+"),
                        r.dropped > 0,
                        "{}: {} dropped at {w} px, dot chip `{l}`",
                        o.at(),
                        r.dropped
                    );
                }
                assert_eq!(
                    r.chips.iter().any(|c| c.role == ChipRole::Menu),
                    menu.is_some(),
                    "`,` is never dropped"
                );
            }
        }
    }
    assert!(rows > 100, "only {rows} fits made");
}

// ---------------------------------------------------------------------------------------
// 6. A dim `Enter send` chip
// ---------------------------------------------------------------------------------------

/// §18 says a chip is drawn only when its key acts; §6.1 (line 400) keeps the one dim
/// `Enter send` of a decision card with nothing selected (scores J4 lists the two as
/// open). The rule tested is the one both agree on: a dim chip is that one, or the dim
/// `Enter` of the `.` list before a row is chosen; never a dim chip once a selection
/// arms `Enter`, and never any other chip.
#[test]
fn only_the_unarmed_enter_chips_are_dim() {
    for o in obs() {
        for c in o.chips.iter().filter(|c| c.inert) {
            assert!(
                matches!(c.action.as_str(), "answer_enter" | "dot_enter"),
                "{}: the chip `{}` ({}) is dim: its key does nothing, so it is not drawn",
                o.at(),
                c.cap,
                c.action
            );
        }
        for p in &o.panes {
            for c in p.row.iter().filter(|c| c.inert) {
                assert!(
                    (c.action == "answer_enter" && !p.armed) || c.action == "dot_enter",
                    "{}: `{}` is dim with a selection armed",
                    o.at(),
                    c.cap
                );
            }
        }
    }
}

/// A locked pane has no `Enter send` at all (§9.7).
#[test]
fn a_locked_pane_has_no_enter_send() {
    for o in obs() {
        for p in o.panes.iter().filter(|p| p.locked) {
            assert!(
                p.row.iter().all(|c| c.action != "answer_enter"),
                "{}: `Enter send` in a locked pane",
                o.at()
            );
        }
    }
}

// ---------------------------------------------------------------------------------------
// 7. `Shift+O` with no related object
// ---------------------------------------------------------------------------------------

#[test]
fn shift_o_is_drawn_only_when_it_opens_something() {
    let mut probes = 0;
    for o in obs() {
        if let Some(r) = &o.related {
            probes += 1;
            assert!(
                r.after != r.before,
                "{}: `Shift+O` is drawn and opens nothing (the stage shows {:?} before and after)",
                o.at(),
                r.before
            );
        }
    }
    assert!(probes > 0, "no pane drew `Shift+O`");
}

// ---------------------------------------------------------------------------------------
// More checks of the list that a view-model makes cheap
// ---------------------------------------------------------------------------------------

/// Any cap but the three in a locked pane (§9.7), a pane and a lens alike.
#[test]
fn a_locked_pane_has_the_three_caps_and_no_other() {
    let three: BTreeSet<&str> = ["esc", "ctrl+z", "ctrl+shift+space"].into();
    let mut seen = 0;
    let mut bad = BTreeSet::new();
    for o in obs() {
        for p in o.panes.iter().filter(|p| p.locked) {
            seen += 1;
            let caps: BTreeSet<String> = p.caps.iter().map(|c| c.to_lowercase()).collect();
            if !caps.iter().all(|c| three.contains(c.as_str())) {
                bad.insert(format!("{}: caps of a locked pane {caps:?}", o.scene));
            }
        }
        for l in &o.lens {
            if let Some(caps) = &l.lock_caps {
                seen += 1;
                let caps: BTreeSet<String> = caps.iter().map(|c| c.to_lowercase()).collect();
                assert!(
                    caps.iter().all(|c| three.contains(c.as_str())) && caps.len() == 3,
                    "{}: caps of a locked lens {caps:?}",
                    o.at()
                );
            }
        }
    }
    assert!(seen > 0, "no locked pane was seen");
    assert!(bad.is_empty(), "{bad:#?}");
}

/// `1 asks`: a count of one has the singular word (§3.1), in every text of the Line.
#[test]
fn the_line_never_says_1_asks() {
    for o in obs() {
        for (at, t) in &o.line {
            assert!(
                !t.contains("1 asks") && !t.contains("1 stucks"),
                "{} ({at}): `{t}`",
                o.at()
            );
        }
    }
    // One ask and no more: the word is `ask`.
    use stage::line::KindSeg;
    use stage::queue::ItemKind;
    for n in [0, 1, 2, 11, 21] {
        let k = KindSeg {
            kind: ItemKind::Ask,
            n,
            here: None,
            dim: n == 0,
        };
        let t = k.text(true);
        assert_eq!(t.ends_with("asks"), n != 1, "{n}: `{t}`");
    }
}

/// `other` in the Line (§5): no segment names a kind `other`.
#[test]
fn the_line_never_says_other() {
    for o in obs() {
        for (at, t) in o.line.iter().filter(|(at, _)| *at != "aria") {
            assert!(
                !t.to_lowercase()
                    .split(|c: char| !c.is_alphabetic())
                    .any(|w| w == "other"),
                "{} ({at}): `{t}`",
                o.at()
            );
        }
    }
}

/// A lens has at most two list columns (§9.1).
#[test]
fn a_lens_has_at_most_two_list_columns() {
    for o in obs() {
        for l in &o.lens {
            assert!(l.columns <= 2, "{}: {} list columns", o.at(), l.columns);
        }
    }
}

/// The caps of a pane are the registry's: every chip of an action row resolves in the
/// scope of the object, to the action the chip names (a chip is drawn only when its key
/// acts, §2.1), and a key that is a plain letter is never a chip of a pane in a field.
#[test]
fn no_chip_is_drawn_for_a_key_the_scope_does_not_bind() {
    let mut seen = 0;
    for (scope, b) in keys::all_bindings() {
        if scope == Scope::Normal {
            continue;
        }
        if let Some(a) = b.action {
            let r = scope.resolve(&b.chord).map(|x| x.name);
            assert!(
                r == Some(a.name) || r.is_none(),
                "{}: `{}` resolves to {r:?}, not {}",
                scope.name(),
                b.chord.label(),
                a.name
            );
            seen += 1;
        }
    }
    assert!(seen > 100);
}
