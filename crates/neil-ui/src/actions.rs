use crate::{
    keymap::Action,
    model::{Confirm, ConfirmKind, Mode, PrLink, Toast, UiState},
    palette,
    wizard::{WizardProgress, WizardRun},
};
use neil_board::{Board, SessionView};
use neil_core::{SessionId, config::Config};
use neil_orchestrator::{OverlayEdit, SpawnRequest};
use neil_runner::{Answer, MenuDigit, PtyGuard};

#[derive(Debug)]
pub enum Cmd {
    Answer {
        guard: PtyGuard,
        a: Answer,
    },
    SendLine {
        guard: PtyGuard,
        line: String,
    },
    Compact {
        guard: PtyGuard,
    },
    Spawn(SpawnRequest),
    Archive(SessionId),
    /// Bring an archived session back to the fleet (local, reversible, no terminal).
    Unarchive(SessionId),
    Terminate(SessionId),
    /// Personal overlay edit (pin / mute / snooze / note); never reaches a terminal.
    Overlay {
        id: SessionId,
        edit: OverlayEdit,
    },
    OpenPr(PrLink),
    Refresh,
}

pub struct ReduceCtx<'a> {
    pub cfg: &'a Config,
    /// Fresh guard for a session now (None = not live).
    pub guard: &'a dyn Fn(&SessionId) -> Option<PtyGuard>,
    /// Whether the session currently shows a decision prompt.
    pub has_decision: &'a dyn Fn(&SessionId) -> bool,
    /// Current view of a session (status, overlay, PRs).
    pub view: &'a dyn Fn(&SessionId) -> Option<SessionView>,
    /// Current terminal text of a session hosted here.
    pub screen: &'a dyn Fn(&SessionId) -> Option<String>,
    pub now: i64,
}

fn overlay_allowed(cfg: &Config, kind: &str) -> bool {
    cfg.overlay.allow.iter().any(|a| a == kind)
}

/// The selected session's view, or a toast saying why there is none.
fn selected_view(st: &mut UiState, ctx: &ReduceCtx) -> Option<SessionView> {
    let v = st.selected.as_ref().and_then(|id| (ctx.view)(id));
    if v.is_none() {
        st.toast = Some(Toast::warn("No session selected"));
    }
    v
}

fn active(status: &str) -> bool {
    matches!(status, "queued" | "spawning" | "running")
}

/// One overlay edit for the selected session, refused in words when config disallows it.
fn overlay(
    st: &mut UiState,
    ctx: &ReduceCtx,
    edit: impl FnOnce(&SessionView) -> OverlayEdit,
) -> Vec<Cmd> {
    let Some(v) = selected_view(st, ctx) else {
        return vec![];
    };
    let edit = edit(&v);
    if !overlay_allowed(ctx.cfg, edit.kind()) {
        return toast(
            st,
            &format!(
                "“{}” is switched off in config (overlay.allow)",
                edit.kind()
            ),
        );
    }
    vec![Cmd::Overlay {
        id: v.facts.id.clone(),
        edit,
    }]
}

const NOT_LIVE: &str = "Terminal not attached here — nothing was sent";

fn flat(st: &UiState) -> Vec<SessionId> {
    crate::view::visible_ids(st)
}

/// Unfold the group a session sits in, so a selection made by a jump is on screen.
fn reveal(st: &mut UiState, id: &SessionId) {
    if let Some(key) = crate::view::group_of(&st.board, id) {
        st.collapsed.remove(&key);
    }
    let mut at = id.clone();
    while let Some(p) = crate::view::parent_of(&st.board, &at) {
        st.folded.remove(&p);
        at = p;
    }
}

fn select(st: &mut UiState, id: SessionId) {
    reveal(st, &id);
    st.selected = Some(id);
}

fn toast(st: &mut UiState, m: &str) -> Vec<Cmd> {
    st.toast = Some(Toast::warn(m));
    vec![]
}

/// Pure reducer: side effects are returned as commands.
pub fn reduce(st: &mut UiState, a: Action, ctx: &ReduceCtx) -> Vec<Cmd> {
    let was = st.selected.clone();
    let cmds = reduce_inner(st, a, ctx);
    if st.selected != was {
        // Another session: its terminal starts at the live tail, the rail follows it.
        st.term_back = 0;
        st.fleet_top = None;
    }
    cmds
}

/// Marked sessions that still exist, in board order.
fn marked(st: &UiState) -> Vec<SessionId> {
    crate::view::flat_ids(&st.all)
        .into_iter()
        .filter(|id| st.marked.contains(id))
        .collect()
}

/// `a` with marks: unarchive when every marked session is archived, else archive the
/// ended ones after one question that also says how many are skipped.
fn bulk_archive(st: &mut UiState, ctx: &ReduceCtx) -> Vec<Cmd> {
    let ids = marked(st);
    let views: Vec<SessionView> = ids.iter().filter_map(|id| (ctx.view)(id)).collect();
    if !views.is_empty() && views.iter().all(|v| v.archived) {
        st.marked.clear();
        return views
            .into_iter()
            .map(|v| Cmd::Unarchive(v.facts.id))
            .collect();
    }
    let ended: Vec<SessionId> = views
        .iter()
        .filter(|v| !v.archived && !active(&v.facts.status))
        .map(|v| v.facts.id.clone())
        .collect();
    let Some(first) = ended.first().cloned() else {
        return toast(
            st,
            "None of the marked sessions has ended — terminate them before archiving",
        );
    };
    st.mode = Mode::Confirm(Confirm {
        kind: ConfirmKind::ArchiveMany,
        id: first,
        ids: ended,
    });
    vec![]
}

fn reduce_inner(st: &mut UiState, a: Action, ctx: &ReduceCtx) -> Vec<Cmd> {
    st.toast = None;
    // The app just moved the selection: an answer now could hit a session nobody looked at.
    if st.jumped
        && matches!(
            a,
            Action::AnswerYes | Action::AnswerNo | Action::AnswerEnter | Action::AnswerOption(_)
        )
    {
        return toast(
            st,
            "The selection just changed — check the session, then answer",
        );
    }
    // History on screen may show an old prompt; an answer would go to the live one.
    if st.term_back > 0
        && matches!(
            a,
            Action::AnswerYes | Action::AnswerNo | Action::AnswerEnter | Action::AnswerOption(_)
        )
    {
        return toast(
            st,
            "The terminal is scrolled back — return to live (End) before answering",
        );
    }
    match a {
        Action::OpenWizard(id) => match ctx.cfg.wizard.iter().find(|w| w.id == id) {
            Some(w) => {
                st.wizard = Some(WizardRun::start(w));
                st.input.clear();
                st.mode = Mode::Wizard;
                vec![]
            }
            None => toast(st, "unknown wizard"),
        },
        Action::NextNeedsMe => {
            // A filter must never hide something that needs you: drop it and jump.
            if st.board.needs_me.is_empty() && !st.all.needs_me.is_empty() {
                set_query(st, String::new());
            }
            if let Some(id) = st.board.next_needs_me(st.selected.as_ref()).cloned() {
                select(st, id);
            } else {
                st.toast = Some(Toast::ok("Nothing needs you — all clear"));
            }
            vec![]
        }
        Action::JumpLight(l) => {
            let rows = crate::view::fleet_rows(&st.board, None);
            let ids: Vec<_> = rows
                .iter()
                .filter(|r| r.light == l)
                .filter_map(|r| r.id.clone())
                .collect();
            let at = st
                .selected
                .as_ref()
                .and_then(|s| ids.iter().position(|x| x == s));
            match ids.get(at.map_or(0, |i| (i + 1) % ids.len().max(1))) {
                Some(id) => select(st, id.clone()),
                None => st.toast = Some(Toast::warn("no such session on the board")),
            }
            vec![]
        }
        Action::ToggleUnread => {
            st.filter.unread_only = !st.filter.unread_only;
            vec![Cmd::Refresh]
        }
        Action::ToggleArchived => {
            st.filter.show_archived = !st.filter.show_archived;
            vec![Cmd::Refresh]
        }
        Action::SelectUp | Action::SelectDown | Action::SelectBy(_) => {
            let v = flat(st);
            if v.is_empty() {
                return vec![];
            }
            let by = match a {
                Action::SelectDown => 1,
                Action::SelectUp => -1,
                Action::SelectBy(n) => i64::from(n),
                _ => 0,
            };
            let i = st
                .selected
                .as_ref()
                .and_then(|s| v.iter().position(|x| x == s));
            let n = match i {
                None => 0,
                Some(i) => (i as i64 + by).clamp(0, v.len() as i64 - 1) as usize,
            };
            st.selected = Some(v[n].clone());
            vec![]
        }
        Action::AnswerOption(n) => {
            let Some(id) = st.selected.clone() else {
                return toast(st, "No session selected");
            };
            if !(ctx.has_decision)(&id) {
                return toast(st, "No pending prompt on this session");
            }
            // Only a number the prompt on screen offers; the orchestrator checks again.
            let offered = (ctx.screen)(&id)
                .and_then(|s| crate::decision::extract(&s))
                .is_some_and(|d| d.has_option(n));
            let Some(digit) = MenuDigit::new(n).filter(|_| offered) else {
                return toast(st, &format!("This prompt has no option {n}"));
            };
            match (ctx.guard)(&id) {
                Some(guard) => vec![Cmd::Answer {
                    guard,
                    a: Answer::Option(digit),
                }],
                None => toast(st, NOT_LIVE),
            }
        }
        Action::Palette => {
            st.help = false;
            st.mode = Mode::Palette;
            st.input.clear();
            st.choice = 0;
            let sel = st.selected.as_ref().and_then(|id| (ctx.view)(id));
            st.palette = palette::snapshot(st, ctx.cfg, sel.as_ref(), None, ctx.now);
            vec![]
        }
        Action::Archive if !st.marked.is_empty() => bulk_archive(st, ctx),
        Action::Archive | Action::Terminate => {
            let Some(v) = selected_view(st, ctx) else {
                return vec![];
            };
            let (id, running) = (v.facts.id.clone(), active(&v.facts.status));
            let kind = match a {
                // Unarchiving loses nothing and is undone with the same key: no question.
                Action::Archive if v.archived => return vec![Cmd::Unarchive(id)],
                Action::Archive if running => {
                    return toast(st, "Still running — terminate it before archiving");
                }
                Action::Archive => ConfirmKind::Archive,
                _ if !running => return toast(st, "This session has already ended"),
                // A running session can only be stopped by the window that hosts it.
                _ if v.facts.status == "running" && (ctx.guard)(&id).is_none() => {
                    return toast(
                        st,
                        "Terminal not attached here — it cannot be stopped from this window",
                    );
                }
                _ => ConfirmKind::Terminate,
            };
            st.mode = Mode::Confirm(Confirm {
                kind,
                id,
                ids: vec![],
            });
            vec![]
        }
        Action::TogglePin => overlay(st, ctx, |v| OverlayEdit::Pin(!v.overlay.pinned)),
        Action::ToggleMute => overlay(st, ctx, |v| OverlayEdit::Mute(!v.overlay.muted)),
        Action::Snooze => {
            let now = ctx.now;
            overlay(st, ctx, |v| {
                let asleep = v.overlay.snooze_until.is_some_and(|t| t > now);
                OverlayEdit::Snooze((!asleep).then_some(3600))
            })
        }
        Action::SnoozeFor(secs) => overlay(st, ctx, |_| OverlayEdit::Snooze(Some(secs))),
        Action::SnoozeCustom => {
            let Some(v) = selected_view(st, ctx) else {
                return vec![];
            };
            if !overlay_allowed(ctx.cfg, "snooze") {
                return toast(st, "“snooze” is switched off in config (overlay.allow)");
            }
            st.choice = 1;
            st.mode = Mode::Snooze {
                buf: String::new(),
                id: v.facts.id.clone(),
            };
            vec![]
        }
        Action::FoldTree | Action::UnfoldTree => {
            let Some(id) = st.selected.clone() else {
                return vec![];
            };
            let kids: Vec<SessionId> = st
                .board
                .find(&id)
                .map(|n| n.children.iter().map(|c| c.id.clone()).collect())
                .unwrap_or_default();
            let folded = st.folded.contains(&id) && !kids.is_empty();
            match a {
                Action::FoldTree if !kids.is_empty() && !folded => {
                    st.folded.insert(id);
                }
                Action::FoldTree => {
                    if let Some(p) = crate::view::parent_of(&st.board, &id) {
                        st.selected = Some(p);
                    }
                }
                _ if folded => {
                    st.folded.remove(&id);
                }
                _ => {
                    if let Some(c) = kids.into_iter().next() {
                        st.selected = Some(c);
                    }
                }
            }
            vec![]
        }
        Action::ToggleMark => {
            let Some(id) = st.selected.clone() else {
                return toast(st, "No session selected");
            };
            if !st.marked.remove(&id) {
                st.marked.insert(id);
            }
            // Space walks down the rail, so a run of sessions is marked without `j`.
            reduce_inner(st, Action::SelectDown, ctx)
        }
        Action::ToggleNotices => {
            if matches!(st.mode, Mode::Notices) {
                st.mode = Mode::Normal;
                return vec![];
            }
            st.help = false;
            st.mode = Mode::Notices;
            st.choice = 0;
            st.notices_seen = st.notices.iter().map(|n| n.at).max().unwrap_or(0);
            vec![]
        }
        Action::ToggleTheme => {
            st.light_theme = !st.light_theme;
            vec![]
        }
        Action::ScrollTerm(by) => {
            // The shell clamps to what the terminal actually keeps (`TermSnap::max_back`).
            st.term_back = (st.term_back as i64 + i64::from(by)).clamp(0, 100_000) as usize;
            vec![]
        }
        Action::TermLive => {
            st.term_back = 0;
            vec![]
        }
        Action::EditNote => {
            let Some(v) = selected_view(st, ctx) else {
                return vec![];
            };
            if !overlay_allowed(ctx.cfg, "note") {
                return toast(st, "“note” is switched off in config (overlay.allow)");
            }
            st.mode = Mode::Note {
                buf: v.overlay.note.clone().unwrap_or_default(),
                id: v.facts.id.clone(),
            };
            vec![]
        }
        Action::OpenPr => {
            let Some(v) = selected_view(st, ctx) else {
                return vec![];
            };
            match v.prs.first().and_then(|p| PrLink::new(&p.repo, p.number)) {
                Some(l) => vec![Cmd::OpenPr(l)],
                None => toast(st, "No pull request tracked for this session"),
            }
        }
        Action::ToggleCollapse => {
            let key = st
                .selected
                .as_ref()
                .and_then(|id| crate::view::group_of(&st.board, id));
            match key {
                Some(k) => reduce(st, Action::ToggleGroup(k), ctx),
                None => vec![],
            }
        }
        Action::ToggleGroup(key) => {
            if !st.collapsed.remove(&key) {
                st.collapsed.insert(key);
            }
            vec![]
        }
        Action::ToggleStable => {
            st.stable = !st.stable;
            rederive(st);
            st.moved.clear();
            st.toast = Some(Toast::ok(if st.stable {
                "Order: by name — rows stay put when a light changes"
            } else {
                "Order: by urgency — what needs you rises to the top"
            }));
            vec![]
        }
        Action::ToggleWhy => {
            st.why = !st.why;
            vec![]
        }
        Action::WizardBack => {
            let Some(run) = st.wizard.as_mut() else {
                return vec![];
            };
            let Some(w) = ctx.cfg.wizard.iter().find(|w| w.id == run.id) else {
                return vec![];
            };
            let prev = run.back(w).unwrap_or_default();
            // A choice step comes back with the old pick highlighted; text comes back as typed.
            let picks = run.matches(w, ctx.cfg, "");
            st.choice = picks.iter().position(|p| *p == prev).unwrap_or(0);
            st.input = if picks.is_empty() {
                prev
            } else {
                String::new()
            };
            vec![]
        }
        Action::AnswerYes | Action::AnswerNo | Action::AnswerEnter => {
            let ans = match a {
                Action::AnswerYes => Answer::Yes,
                Action::AnswerNo => Answer::No,
                _ => Answer::Enter,
            };
            let Some(id) = st.selected.clone() else {
                return toast(st, "No session selected");
            };
            if !(ctx.has_decision)(&id) {
                return toast(st, "No pending prompt on this session");
            }
            match (ctx.guard)(&id) {
                Some(guard) => vec![Cmd::Answer { guard, a: ans }],
                None => toast(st, NOT_LIVE),
            }
        }
        Action::LineInput => match st.selected.as_ref().and_then(|id| (ctx.guard)(id)) {
            Some(guard) => {
                st.mode = Mode::LineInput {
                    buf: String::new(),
                    guard,
                };
                vec![]
            }
            None => toast(st, NOT_LIVE),
        },
        Action::Compact => match st.selected.as_ref().and_then(|id| (ctx.guard)(id)) {
            Some(guard) => vec![Cmd::Compact { guard }],
            None => toast(st, NOT_LIVE),
        },
        Action::Filter => {
            st.mode = Mode::Filter;
            vec![]
        }
        Action::ClearFilter => {
            set_query(st, String::new());
            vec![]
        }
        Action::ChoiceNext | Action::ChoicePrev => {
            let n = match st.mode {
                Mode::Palette => palette_hits(st).len(),
                Mode::Snooze { .. } => crate::duration::SNOOZE_PRESETS.len(),
                Mode::Notices => st.notices.len(),
                _ => wizard_matches(st, ctx.cfg).len(),
            };
            if n > 0 {
                let step = if a == Action::ChoiceNext { 1 } else { n - 1 };
                st.choice = (st.choice.min(n - 1) + step) % n;
            }
            vec![]
        }
        Action::PickChoice(c) => match st.mode {
            Mode::Wizard => {
                st.input = c;
                st.choice = 0;
                reduce_inner(st, Action::Submit, ctx)
            }
            // A preset chip of the snooze prompt.
            Mode::Snooze { ref mut buf, .. } => {
                *buf = c;
                reduce_inner(st, Action::Submit, ctx)
            }
            _ => vec![],
        },
        // A palette row is picked by its place in the list that is on screen, never by
        // its text (a session may be titled like a command).
        Action::PickHit(i) if matches!(st.mode, Mode::Notices) => {
            st.choice = i;
            reduce_inner(st, Action::Submit, ctx)
        }
        Action::PickHit(i) => {
            if !matches!(st.mode, Mode::Palette) {
                return vec![];
            }
            let hit = palette_hits(st).into_iter().nth(i);
            run_palette(st, hit, ctx)
        }
        Action::ToggleHelp => {
            st.help = !st.help;
            vec![]
        }
        Action::Select(id) => {
            // A session hidden by the text filter (palette jump) drops the filter.
            if st.board.find(&id).is_none() && st.all.find(&id).is_some() {
                set_query(st, String::new());
            }
            if st.board.find(&id).is_some() {
                select(st, id);
            }
            vec![]
        }
        Action::Cancel => {
            // Esc peels one layer: help, then an open prompt, then terminal scrollback,
            // the fleet filter, the marks.
            let plain = !st.help && matches!(st.mode, Mode::Normal);
            if plain && st.term_back > 0 {
                st.term_back = 0;
            } else if !st.help
                && (matches!(st.mode, Mode::Normal | Mode::Filter))
                && !st.query.is_empty()
            {
                set_query(st, String::new());
            } else if plain {
                st.marked.clear();
            }
            st.help = false;
            st.mode = Mode::Normal;
            st.palette.clear();
            st.wizard = None;
            st.input.clear();
            vec![]
        }
        Action::Submit => match std::mem::take(&mut st.mode) {
            Mode::LineInput { buf, guard } => vec![Cmd::SendLine { guard, line: buf }],
            // Enter keeps the filter and returns to the keys.
            Mode::Filter => vec![],
            Mode::Note { buf, id } => vec![Cmd::Overlay {
                id,
                edit: OverlayEdit::Note(Some(buf)),
            }],
            Mode::Confirm(c) => match c.kind {
                ConfirmKind::Archive => vec![Cmd::Archive(c.id)],
                ConfirmKind::Terminate => vec![Cmd::Terminate(c.id)],
                ConfirmKind::ArchiveMany => {
                    st.marked.clear();
                    c.ids.into_iter().map(Cmd::Archive).collect()
                }
            },
            Mode::Snooze { buf, id } => {
                // Nothing typed: the highlighted preset. Typed text is never guessed at.
                let presets = crate::duration::SNOOZE_PRESETS;
                let text = if buf.trim().is_empty() {
                    presets[st.choice.min(presets.len() - 1)].to_string()
                } else {
                    buf.clone()
                };
                match crate::duration::parse_duration(&text) {
                    Ok(secs) => vec![Cmd::Overlay {
                        id,
                        edit: OverlayEdit::Snooze(Some(secs)),
                    }],
                    Err(e) => {
                        st.mode = Mode::Snooze { buf, id };
                        toast(st, &e)
                    }
                }
            }
            Mode::Notices => {
                let hit = st.notices.get(st.choice).map(|n| n.session.clone());
                match hit {
                    Some(id) => reduce_inner(st, Action::Select(id), ctx),
                    None => vec![],
                }
            }
            Mode::Palette => {
                let hit = palette_hits(st).into_iter().nth(st.choice);
                run_palette(st, hit, ctx)
            }
            Mode::Wizard => {
                // Enter on a choice step takes the highlighted match (default: the first).
                let picks = wizard_matches(st, ctx.cfg);
                let typed = std::mem::take(&mut st.input);
                let input = match picks.get(st.choice.min(picks.len().saturating_sub(1))) {
                    Some(p) => p.clone(),
                    None => typed,
                };
                st.choice = 0;
                let Some(mut run) = st.wizard.take() else {
                    return vec![];
                };
                let Some(w) = ctx.cfg.wizard.iter().find(|w| w.id == run.id) else {
                    return vec![];
                };
                match run.submit(w, ctx.cfg, &input) {
                    Ok(WizardProgress::Next) => {
                        st.wizard = Some(run);
                        st.mode = Mode::Wizard;
                        vec![]
                    }
                    Ok(WizardProgress::Done(r)) => vec![Cmd::Spawn(r)],
                    Err(e) => {
                        st.wizard = Some(run);
                        st.mode = Mode::Wizard;
                        st.toast = Some(Toast::warn(e));
                        vec![]
                    }
                }
            }
            Mode::Normal => vec![],
        },
    }
}

fn palette_hits(st: &UiState) -> Vec<palette::PaletteItem> {
    palette::search(&st.palette, &st.input)
}

/// Close the palette and run the picked entry like the key it stands for.
fn run_palette(st: &mut UiState, hit: Option<palette::PaletteItem>, ctx: &ReduceCtx) -> Vec<Cmd> {
    st.mode = Mode::Normal;
    st.input.clear();
    st.choice = 0;
    st.palette.clear();
    match hit {
        Some(i) => reduce(st, i.action, ctx),
        None => toast(st, "No matching command"),
    }
}

fn wizard_matches(st: &UiState, cfg: &Config) -> Vec<String> {
    let Some(run) = st.wizard.as_ref() else {
        return vec![];
    };
    cfg.wizard
        .iter()
        .find(|w| w.id == run.id)
        .map(|w| run.matches(w, cfg, &st.input))
        .unwrap_or_default()
}

/// Set the fleet filter and re-derive the shown board and selection at once.
pub fn set_query(st: &mut UiState, q: String) {
    st.query = q;
    rederive(st);
}

/// Shown board = all sessions, narrowed by the text filter, in the chosen order.
fn rederive(st: &mut UiState) {
    let mut b = crate::view::filter_board(&st.all, &st.query);
    if st.stable {
        crate::view::sort_stable(&mut b);
    }
    st.board = b;
    crate::view::ensure_selection(st);
}

/// Take a freshly built board. Rows that changed place because their light changed are
/// remembered in `moved` so the rail can mark them instead of shuffling silently.
pub fn set_board(st: &mut UiState, all: Board) {
    let before = crate::view::fleet_rows(&st.board, None);
    let was = st.selected.clone();
    st.all = all;
    rederive(st);
    if was.is_some() && st.selected != was {
        st.jumped = true;
        st.term_back = 0;
        st.fleet_top = None;
    }
    // Marks and folds of sessions that left the board go with them.
    let all = &st.all;
    st.marked.retain(|id| all.find(id).is_some());
    st.folded.retain(|id| all.find(id).is_some());
    let after = crate::view::fleet_rows(&st.board, None);
    let moved: Vec<SessionId> = after
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let id = r.id.as_ref()?;
            let j = before.iter().position(|b| b.id.as_ref() == Some(id))?;
            (j != i && before[j].light != r.light).then(|| id.clone())
        })
        .collect();
    if !moved.is_empty() {
        st.moved = moved;
    }
}

/// Text typed while in `LineInput` / `Wizard` / `Filter`.
pub fn type_text(st: &mut UiState, text: &str) {
    match &mut st.mode {
        Mode::LineInput { buf, .. } => buf.push_str(text),
        Mode::Note { buf, .. } => buf.push_str(text),
        // A duration is short; anything else is refused at Enter.
        Mode::Snooze { buf, .. } => {
            if buf.chars().count() + text.chars().count() <= 12 {
                buf.push_str(text);
            }
        }
        Mode::Wizard | Mode::Palette => {
            st.input.push_str(text);
            st.choice = 0;
        }
        Mode::Filter => {
            let q = format!("{}{text}", st.query);
            set_query(st, q);
        }
        Mode::Normal | Mode::Confirm(_) | Mode::Notices => {}
    }
}

pub fn backspace(st: &mut UiState) {
    match &mut st.mode {
        Mode::LineInput { buf, .. } => {
            buf.pop();
        }
        Mode::Note { buf, .. } | Mode::Snooze { buf, .. } => {
            buf.pop();
        }
        Mode::Wizard | Mode::Palette => {
            st.input.pop();
            st.choice = 0;
        }
        Mode::Filter => {
            let mut q = std::mem::take(&mut st.query);
            q.pop();
            set_query(st, q);
        }
        Mode::Normal | Mode::Confirm(_) | Mode::Notices => {}
    }
}
