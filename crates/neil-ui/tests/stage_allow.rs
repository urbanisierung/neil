//! The Allow rules lens and the spawn notice (improve PLAN 12.4; stage-spec §9.5, §9.7,
//! §17 row 35): the real reducer (`neil_ui::stage::event`) on fixture F. The app's side is
//! fed as `Input::Allow`, as the window feeds it. The I7 fuzz from this lens is in
//! `stage_safety.rs` (`fuzz_no_outside_effect_without_own_key_and_commit_lens`).
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_core::{
    SessionId,
    config::{AllowRule, Config, load_str},
};
use neil_orchestrator::AllowSuggestion;
use neil_ui::{
    Cmd, KeyChord, ReduceCtx,
    stage::{
        self, Confirm, Input, LensId, Notice, ObjectRef, StageKind,
        allow_lens::{AllowCmd, AllowIn, screen},
    },
};
use stage_fixture::*;
use std::collections::BTreeMap;

const HERE: &str = "/home/demo/acme-api";
const THERE: &str = "/home/demo/web";

fn rule(cwd: &str, c: &str) -> AllowRule {
    AllowRule {
        cwd: cwd.into(),
        command: c.into(),
    }
}

fn sugg(c: &str, asks: usize, sessions: usize, days: usize) -> AllowSuggestion {
    AllowSuggestion {
        claude_rule: format!("Bash({c})"),
        rule: rule(HERE, c),
        sessions,
        days,
        asks,
    }
}

struct H {
    fx: Fixture,
    cfg: Config,
    now_ms: i64,
    index: BTreeMap<SessionId, usize>,
}

/// `"shift+a"`, `"space"`, `"j"`: the chord and the text the window makes of it.
fn chord(s: &str) -> (KeyChord, Option<String>) {
    let c: KeyChord = s.parse().unwrap_or_else(|_| panic!("bad key {s:?}"));
    let typed = match c.key.as_str() {
        "enter" if !c.ctrl => Some("\r".to_string()),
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
    fn new() -> H {
        let fx = fixture_f();
        let index = (fx.views.iter().enumerate())
            .map(|(i, v)| (v.facts.id.clone(), i))
            .collect();
        let mut cfg = load_str(include_str!("../../../examples/neil.toml")).unwrap();
        cfg.allow_rules.rule = vec![rule(HERE, "git log"), rule(THERE, "ls")];
        H {
            cfg,
            now_ms: fx.now * 1000,
            index,
            fx,
        }
    }

    fn event(&mut self, ev: Input) -> Vec<Cmd> {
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
        *now_ms += 50;
        stage::event(state, ev, &ctx, *now_ms)
    }

    /// The keys of `s` (blank between); the commands they gave.
    fn press(&mut self, s: &str) -> Vec<Cmd> {
        let mut out = vec![];
        for k in s.split_whitespace() {
            let (c, typed) = chord(k);
            out.extend(self.event(Input::Key {
                chord: &c,
                typed: typed.as_deref(),
                repeat: false,
            }));
        }
        out
    }

    /// Text typed into a field, character by character.
    fn type_text(&mut self, t: &str) -> Vec<Cmd> {
        let mut out = vec![];
        for ch in t.chars() {
            let c = match ch {
                ' ' => KeyChord::plain("space"),
                '\n' => KeyChord::plain("enter"),
                c => KeyChord::plain(&c.to_string()),
            };
            let s = ch.to_string();
            out.extend(self.event(Input::Key {
                chord: &c,
                typed: Some(&s),
                repeat: false,
            }));
        }
        out
    }

    fn feed(&mut self, i: AllowIn) -> Vec<Cmd> {
        self.event(Input::Allow(&i))
    }

    fn st(&self) -> &neil_ui::UiState {
        &self.fx.state
    }

    fn object(&self) -> Option<ObjectRef> {
        self.st().stage_vm.pane().map(|p| p.object.clone())
    }

    fn confirm(&self) -> Option<Confirm> {
        self.st().stage_vm.pane()?.input.confirm.clone()
    }

    fn notice(&self) -> Option<String> {
        (self.st().stage_vm.notice.as_ref()).map(|n| n.text(&|_| String::new()))
    }

    fn confirm_text(&self) -> Option<String> {
        let view = |id: &SessionId| self.index.get(id).map(|i| self.fx.views[*i].clone());
        let ctx = ReduceCtx {
            cfg: &self.cfg,
            guard: &|_| None,
            has_decision: &|_| false,
            view: &view,
            screen: &|_| None,
            now: self.fx.now,
        };
        stage::confirm_text(&self.fx.state, &ctx)
    }

    /// The lens opened by name, its read answered with `s`.
    fn opened(s: Vec<AllowSuggestion>) -> H {
        let mut h = H::new();
        let out = h.press("ctrl+shift+space a l l o w space r u l e s down enter");
        assert!(
            matches!(&out[..], [Cmd::Allow(AllowCmd::Fetch)]),
            "opening asks for one read: {out:?}"
        );
        assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::AllowRules)));
        assert!(h.feed(AllowIn::Suggestions(s)).is_empty());
        h
    }
}

fn two() -> Vec<AllowSuggestion> {
    vec![sugg("git status", 7, 4, 3), sugg("ls src", 3, 3, 2)]
}

/// Texts of the rows of the screen (heads included).
fn rows(h: &H) -> Vec<(String, String)> {
    (screen(h.st()).rows.into_iter())
        .map(|r| (r.row.text, r.row.detail))
        .collect()
}

/// Opened by name: one read, and the fed result is listed: the suggestions with their
/// evidence and folder, then the rules of the config. The selection starts at the first
/// suggestion.
#[test]
fn open_lists_suggestions_from_a_fed_result() {
    let mut h = H::new();
    let h2 = H::opened(two());
    assert_eq!(h2.st().stage_vm.kind, StageKind::Lens);
    let r = rows(&h2);
    assert_eq!(r[0].0, "Suggested · 2");
    assert_eq!(r[1].0, "Bash(git status)");
    // B35: the folder's last segment first; the whole path is in the detail pane.
    assert_eq!(r[1].1, "acme-api · asked 7 times in 4 sessions over 3 days");
    assert_eq!(r[2].0, "Bash(ls src)");
    assert_eq!(r[3].0, "Allowed without asking · 2");
    assert_eq!(r[4], ("Bash(git log)".into(), "acme-api".into()));
    assert_eq!(r[5], ("Bash(ls)".into(), "web".into()));
    let s = screen(h2.st());
    assert!(s.rows[1].selected, "the first suggestion");
    assert_eq!(s.title, "Bash(git status)");
    // B36: the detail says what the rule is, where it applies and where it is kept.
    let fields: Vec<(&str, &str)> = (s.lines.iter())
        .filter(|l| !l.label.is_empty())
        .map(|l| (l.label.as_str(), l.text.as_str()))
        .collect();
    for (k, v) in [
        ("Command", "git status"),
        ("Folder", HERE),
        ("Claude rule", "Bash(git status)"),
        ("Applies to", "new local sessions started in this folder"),
    ] {
        assert!(fields.contains(&(k, v)), "{k}: {fields:?}");
    }
    // Before the answer the lens says it reads; a suggestion that is a rule already is
    // not offered again.
    h.press("ctrl+shift+space a l l o w space r u l e s down enter");
    let s = screen(h.st());
    assert_eq!(s.error.as_deref(), Some("Reading the suggestions…"));
    h.feed(AllowIn::Suggestions(vec![
        sugg("git log", 9, 5, 4),
        sugg("git status", 3, 3, 2),
    ]));
    let r = rows(&h);
    assert_eq!(r[0].0, "Suggested · 1");
    assert_eq!(r[1].0, "Bash(git status)");
}

/// `Shift+A` on a suggestion opens a confirm that names the rule and says it applies to
/// sessions started afterwards; only `Ctrl+Enter` writes. `Enter` and any other key close
/// it and write nothing (T2).
#[test]
fn accept_needs_the_confirm_and_ctrl_enter() {
    for closer in [
        "enter", "y", "space", "esc", "j", "shift+a", "a", "ctrl+z", "tab",
    ] {
        let mut h = H::opened(two());
        assert!(h.press("shift+a").is_empty(), "the key only asks");
        let want = Confirm::AllowRule {
            rule: rule(HERE, "git status"),
            accept: true,
        };
        assert_eq!(h.confirm(), Some(want));
        let words = h.confirm_text().expect("its words");
        assert!(words.contains("Allow Bash(git status)"), "{words}");
        assert!(words.contains(HERE), "{words}");
        assert!(words.contains("sessions started afterwards"), "{words}");
        let out = h.press(closer);
        assert!(
            !out.iter()
                .any(|c| matches!(c, Cmd::Allow(AllowCmd::Set { .. }))),
            "{closer}: {out:?}"
        );
        assert_eq!(h.confirm(), None, "{closer} closes it");
        assert_eq!(h.st().stage_vm.allow.writing, None);
    }
    let mut h = H::opened(two());
    h.press("shift+a");
    let out = h.press("ctrl+enter");
    assert!(
        matches!(&out[..], [Cmd::Allow(AllowCmd::Set { rule: r, accept: true })]
            if *r == rule(HERE, "git status")),
        "{out:?}"
    );
    assert_eq!(h.confirm(), None);
    // One write at a time: the key asks nothing while it is in flight.
    h.press("shift+a");
    assert_eq!(h.confirm(), None);
    // Done: the rule moves to the rules, and the notice says what changed.
    h.feed(AllowIn::Done {
        rule: rule(HERE, "git status"),
        accept: true,
        result: Ok(()),
    });
    let n = h.notice().unwrap();
    assert!(n.starts_with("allowed  Bash(git status)"), "{n}");
    assert!(n.contains("sessions started from now on"), "{n}");
    let r = rows(&h);
    assert_eq!(r[0].0, "Suggested · 1");
    assert!(
        r.iter()
            .any(|x| x.0 == "Bash(git status)" && x.1 == "acme-api")
    );
    // `Shift+A` on a rule, or on a head, asks nothing.
    h.press("end shift+a");
    assert_eq!(h.confirm(), None);
    h.press("home shift+a");
    assert_eq!(h.confirm(), None);
}

/// `Shift+X` on a rule opens the revoke confirm; `Ctrl+Enter` only; on a suggestion the key
/// asks nothing.
#[test]
fn revoke_needs_the_confirm_and_ctrl_enter() {
    let mut h = H::opened(two());
    h.press("shift+x");
    assert_eq!(h.confirm(), None, "a suggestion has nothing to revoke");
    h.press("end");
    for closer in ["enter", "n", "shift+x", "esc"] {
        assert!(h.press("shift+x").is_empty());
        assert_eq!(
            h.confirm(),
            Some(Confirm::AllowRule {
                rule: rule(THERE, "ls"),
                accept: false,
            })
        );
        let words = h.confirm_text().unwrap();
        assert!(
            words.starts_with("Revoke Bash(ls) in /home/demo/web?"),
            "{words}"
        );
        assert!(
            words.contains("sessions started afterwards ask again"),
            "{words}"
        );
        assert!(h.press(closer).is_empty(), "{closer}");
        assert_eq!(h.confirm(), None);
    }
    h.press("shift+x");
    let out = h.press("ctrl+enter");
    assert!(
        matches!(&out[..], [Cmd::Allow(AllowCmd::Set { rule: r, accept: false })]
            if *r == rule(THERE, "ls")),
        "{out:?}"
    );
    h.feed(AllowIn::Done {
        rule: rule(THERE, "ls"),
        accept: false,
        result: Ok(()),
    });
    assert!(h.notice().unwrap().starts_with("revoked  Bash(ls)"));
    assert!(!rows(&h).iter().any(|r| r.0 == "Bash(ls)"));
}

/// §17 row 35: a refused write is a notice with the reason; nothing moves.
#[test]
fn refusal_shows_the_reason() {
    let mut h = H::opened(two());
    h.press("shift+a ctrl+enter");
    h.feed(AllowIn::Done {
        rule: rule(HERE, "git status"),
        accept: true,
        result: Err("program on the deny-list".into()),
    });
    let n = h.notice().unwrap();
    assert_eq!(
        n,
        "Not allowed Bash(git status) — program on the deny-list. Nothing changed."
    );
    assert_eq!(rows(&h)[0].0, "Suggested · 2", "nothing moved");
    assert_eq!(h.st().stage_vm.allow.writing, None, "a new try is possible");
    // The lens body says it too.
    assert_eq!(screen(h.st()).error.as_deref(), Some(n.as_str()));
    h.press("shift+a");
    assert!(h.confirm().is_some());
}

/// At spawn: the notice lists the rules of that folder only, never a question.
#[test]
fn spawn_notice_lists_rules_for_the_cwd() {
    let mut h = H::new();
    h.cfg.allow_rules.rule.push(rule(HERE, "git status"));
    // `Ctrl+K` new session…: the command is the classic spawn; the notice comes with the
    // app's answer, once the session runs in its folder.
    h.press("ctrl+k");
    h.type_text("acme/api local\nfix the retry loop");
    let out = h.press("ctrl+enter");
    assert!(matches!(&out[..], [Cmd::Spawn(_)]), "{out:?}");
    assert!(h.feed(AllowIn::Spawned { cwd: HERE.into() }).is_empty());
    assert_eq!(
        h.notice().as_deref(),
        Some("Allowed without asking here: Bash(git log), Bash(git status)")
    );
    // A folder with no rules: no notice of rules.
    let mut h = H::new();
    h.feed(AllowIn::Spawned {
        cwd: "/home/demo/other".into(),
    });
    assert_eq!(h.notice(), None);
    // Many rules: cut, with the count of the rest.
    let mut h = H::new();
    h.cfg.allow_rules.rule = ["git status", "git diff", "git log", "ls", "pwd", "wc"]
        .iter()
        .map(|c| rule(HERE, c))
        .collect();
    h.feed(AllowIn::Spawned { cwd: HERE.into() });
    let n = h.notice().unwrap();
    assert!(n.ends_with("more"), "{n}");
    assert!(n.chars().count() <= 110, "{n}");
    let parts = (Notice::AllowedHere {
        rules: vec!["Bash(ls)".into()],
    })
    .parts(&|_| String::new());
    assert_eq!(parts.text, "Allowed without asking here: Bash(ls)");
}

/// The read is a command of the opening and of `r` only: keys, moves, a confirm and the
/// clock ask for nothing.
#[test]
fn no_fetch_per_frame_only_on_open() {
    let fetches = |out: &[Cmd]| {
        out.iter()
            .filter(|c| matches!(c, Cmd::Allow(AllowCmd::Fetch)))
            .count()
    };
    let mut h = H::opened(two());
    let mut out = vec![];
    for _ in 0..20 {
        out.extend(h.event(Input::Tick));
    }
    out.extend(h.press("j k j end home j shift+a esc / g i t esc"));
    out.extend(h.feed(AllowIn::Suggestions(two())));
    assert_eq!(fetches(&out), 0, "{out:?}");
    assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::AllowRules)));
    assert_eq!(fetches(&h.press("r")), 1, "`r` reads again");
    // Leaving and opening again: one read.
    h.press("esc");
    assert_ne!(h.object(), Some(ObjectRef::Lens(LensId::AllowRules)));
    let out = h.press("ctrl+shift+space a l l o w space r u l e s down enter");
    assert_eq!(fetches(&out), 1);
}

/// B33: the lens has a key row: `Shift+A` allow…, `Shift+X` revoke…, `r`, `Esc`, `,`; no
/// chip for a key it takes and does nothing with (`Enter`, `v`).
#[test]
fn the_lens_has_a_key_row_without_dead_keys() {
    let h = H::opened(two());
    let view = |_: &SessionId| None;
    let ctx = ReduceCtx {
        cfg: &h.cfg,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &view,
        screen: &|_| None,
        now: h.fx.now,
    };
    let row = stage::pane::hub_lens_row(h.st(), &ctx, 1440.0);
    let caps: Vec<&str> = row.chips.iter().map(|c| c.cap.as_str()).collect();
    for k in ["Shift+A", "Shift+X", "Esc", ","] {
        assert!(caps.contains(&k), "{k} not in {caps:?}");
    }
    let names: Vec<&str> = row.chips.iter().map(|c| c.action).collect();
    assert!(
        !names.contains(&"row_open") && !names.contains(&"layout"),
        "{names:?}"
    );
    assert_eq!(row.dropped, 0);
}
