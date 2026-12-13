//! Command palette: every action and every session by name, with fuzzy matching.
//! An entry only names an `Action`; running it goes through the reducer like the key would.
use crate::{
    keymap::{Action, Keymap},
    model::UiState,
    view::state_label,
};
use neil_board::{SessionView, TreeNode};
use neil_core::{Light, config::Config};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteItem {
    pub label: String,
    /// Quiet second column: what kind of entry this is (`session · acme/api · working`).
    pub detail: String,
    /// The key bound to the action, if any.
    pub keys: Option<String>,
    pub action: Action,
    /// Sessions carry their light.
    pub light: Option<Light>,
}

/// Fuzzy score of `text` for `query` (higher is better, `None` = no match). Every
/// whitespace-separated word of the query must match: as a substring (best at a word
/// start) or as a subsequence.
pub fn score(query: &str, text: &str) -> Option<i32> {
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let mut total = 0;
    for word in query.to_lowercase().split_whitespace() {
        let w: Vec<char> = word.chars().collect();
        total += substring(&w, &text).or_else(|| subsequence(&w, &text))?;
    }
    Some(total)
}

fn word_start(text: &[char], i: usize) -> bool {
    i == 0 || !text[i - 1].is_alphanumeric()
}

pub(crate) fn substring(w: &[char], text: &[char]) -> Option<i32> {
    let hits = (0..text.len().saturating_sub(w.len() - 1)).filter(|i| text[*i..].starts_with(w));
    hits.map(|i| {
        let start = if word_start(text, i) { 40 } else { 0 };
        200 + start + w.len() as i32 * 4 - (i as i32).min(30)
    })
    .max()
}

pub(crate) fn subsequence(w: &[char], text: &[char]) -> Option<i32> {
    let (mut score, mut at, mut last) = (0, 0, None::<usize>);
    for c in w {
        let i = (at..text.len()).find(|i| text[*i] == *c)?;
        score += 10;
        if word_start(text, i) {
            score += 12;
        }
        match last {
            Some(l) if l + 1 == i => score += 8,
            Some(l) => score -= ((i - l) as i32).min(6),
            None => score -= (i as i32).min(6),
        }
        last = Some(i);
        at = i + 1;
    }
    Some(score)
}

fn allowed(cfg: &Config, kind: &str) -> bool {
    cfg.overlay.allow.iter().any(|a| a == kind)
}

/// Commands that make sense right now, in a fixed order: selected session first.
fn commands(
    st: &UiState,
    cfg: &Config,
    sel: Option<&SessionView>,
    now: i64,
) -> Vec<(String, &'static str, Action)> {
    let mut v: Vec<(String, &'static str, Action)> = vec![];
    let mut add = |label: &str, group: &'static str, a: Action| {
        if crate::registry::palette_allows(&a) {
            v.push((label.into(), group, a));
        }
    };
    if let Some(s) = sel {
        let running = matches!(s.facts.status.as_str(), "queued" | "spawning" | "running");
        // Answers are not offered here: a prompt is answered on its card, where the
        // question is in view, never from a list that covers it.
        if s.facts.status == "running" {
            add("Send a line…", "session", Action::LineInput);
            add("Send /compact", "session", Action::Compact);
            if s.agent == neil_core::local::Agent::Claude {
                add("Claude commands", "session", Action::SlashPicker);
            }
            add(
                "Session info: refresh /context",
                "session",
                Action::RefreshContext,
            );
        }
        // Manual shells (docs/design/session-terminals-eval.md): any session, any state.
        if st.shells.full(&s.facts.id).is_none() {
            add("New shell for this session", "session", Action::ShellNew);
        }
        if st.shells.active(&s.facts.id).is_some() {
            add("Close this shell tab", "session", Action::ShellClose);
        }
        add("Shell command history", "session", Action::ShellHistory);
        if !s.prs.is_empty() {
            add("Open pull request in browser", "session", Action::OpenPr);
        }
        if allowed(cfg, "pin") {
            let l = if s.overlay.pinned {
                "Unpin session"
            } else {
                "Pin session to the top"
            };
            add(l, "session", Action::TogglePin);
        }
        if allowed(cfg, "mute") {
            let l = if s.overlay.muted {
                "Unmute session"
            } else {
                "Mute session"
            };
            add(l, "session", Action::ToggleMute);
        }
        if allowed(cfg, "snooze") {
            if s.overlay.snooze_until.is_some_and(|t| t > now) {
                add("Wake session (end snooze)", "session", Action::Snooze);
            } else {
                add(
                    "Snooze session for 1 hour",
                    "session",
                    Action::SnoozeFor(3600),
                );
                add(
                    "Snooze session for 4 hours",
                    "session",
                    Action::SnoozeFor(4 * 3600),
                );
                add(
                    "Snooze session until tomorrow",
                    "session",
                    Action::SnoozeFor(24 * 3600),
                );
                add("Snooze session for…", "session", Action::SnoozeCustom);
            }
        }
        if allowed(cfg, "note") {
            add("Edit note…", "session", Action::EditNote);
        }
        add("New group from selection…", "session", Action::GroupNew);
        add("Move to group…", "session", Action::GroupMoveTo);
        add("Move up in its group", "session", Action::MoveUp);
        add("Move down in its group", "session", Action::MoveDown);
        if st
            .all
            .groups
            .iter()
            .any(|g| g.user.is_some() && g.roots.iter().any(|r| crate::view::holds(r, &s.facts.id)))
        {
            add("Rename group…", "session", Action::GroupRename);
            add("Delete group…", "session", Action::GroupDelete);
        }
        add("Assign a topic…", "session", Action::AssignTopic);
        add("Add a learning…", "session", Action::AddLearning);
        add("Memory files of this repo", "session", Action::OpenMemory);
        if cfg.integrations.narro.as_ref().is_some_and(|n| n.enabled) {
            add(
                "Run UI test in a browser (Narro)…",
                "session",
                Action::NarroTest,
            );
            add("Capture screenshot (Narro)…", "session", Action::NarroShot);
        }
        add("Explain state (rule trace)", "session", Action::ToggleWhy);
        add(
            "Session info (environment, context, pull request)",
            "session",
            Action::ToggleInfo,
        );
        add("Open session on claude.ai", "session", Action::OpenClaude);
        if !running
            && !s.archived
            && s.location == neil_core::Location::Cloud
            && s.cloud_session_id.is_some()
        {
            // Account-gated in claude; hidden once claude refused it for this profile.
            if !st.attach_unavailable.contains(&s.profile) {
                add(
                    "Send message to cloud session…",
                    "session",
                    Action::CloudAttach,
                );
            }
            add(
                "Teleport cloud session to this machine",
                "session",
                Action::CloudTeleport,
            );
        }
        if !running && !s.archived && s.facts.repo.is_some() {
            add(
                "Follow-up in the same repository…",
                "session",
                Action::FollowUp,
            );
        }
        if running {
            add("Terminate session…", "session", Action::Terminate);
        } else if s.archived {
            add("Unarchive session", "session", Action::Archive);
        } else {
            add("Archive session…", "session", Action::Archive);
        }
        let mark = if st.marked.contains(&s.facts.id) {
            "Unmark session"
        } else {
            "Mark session for a bulk action"
        };
        add(mark, "session", Action::ToggleMark);
    }
    if !st.marked.is_empty() {
        add(
            &format!("Archive / unarchive {} marked sessions…", st.marked.len()),
            "fleet",
            Action::Archive,
        );
    }
    for w in &cfg.wizard {
        add(
            &crate::wizard::palette_label(w),
            "fleet",
            Action::OpenWizard(w.id.clone()),
        );
    }
    for c in &st.plugin_commands {
        add(
            &format!("{} ({})", c.title, c.plugin),
            "plugin",
            Action::RunPlugin {
                plugin: c.plugin.clone(),
                command: c.command.clone(),
            },
        );
    }
    add(
        "Jump to next session that needs you",
        "fleet",
        Action::NextNeedsMe,
    );
    if !st.board.needs_me.is_empty() {
        add(
            "Inbox: what needs you, longest waiting first",
            "fleet",
            Action::ToggleInbox,
        );
    }
    add(
        if st.advance {
            "Auto-advance after an answer: turn off"
        } else {
            "Auto-advance after an answer: turn on"
        },
        "view",
        Action::ToggleAdvance,
    );
    // Profiles: only with more than one. Entries are names from config, never free text.
    if st.profiles.len() > 1 {
        for p in st.profiles.iter().filter(|_| !st.profile_pinned) {
            let mut label = crate::profiles::switch_label(p);
            if p.name == st.profile {
                label.push_str(" (current)");
            }
            v.push((label, "profile", Action::SwitchProfile(p.name.clone())));
        }
        v.push((
            if st.profile_only {
                "Filter: all profiles".into()
            } else {
                "Filter: this profile only".into()
            },
            "view",
            Action::ToggleProfileFilter,
        ));
    }
    v.push(("Open claude.ai".into(), "fleet", Action::OpenClaudeHome));
    let mut add = |label: &str, group: &'static str, a: Action| {
        if crate::registry::palette_allows(&a) {
            v.push((label.into(), group, a));
        }
    };
    add(
        if neil_core::notify_rt::muted() {
            "Desktop notifications: unmute"
        } else {
            "Desktop notifications: mute until restart"
        },
        "settings",
        Action::ToggleNotifyMute,
    );
    add(
        if neil_core::focus::until(now).is_some() {
            "Focus: end"
        } else {
            "Focus: hold all but questions"
        },
        "settings",
        Action::ToggleFocus,
    );
    add(
        if crate::perf::enabled() {
            "Performance overlay: hide"
        } else {
            "Performance overlay: show"
        },
        "view",
        Action::TogglePerf,
    );
    add("Filter sessions…", "view", Action::Filter);
    if !st.query.is_empty() {
        add("Clear filter", "view", Action::ClearFilter);
    }
    add("Toggle unread only", "view", Action::ToggleUnread);
    let drawer = if st.filter.show_archived {
        "Close the Archived drawer"
    } else {
        "Open the Archived drawer"
    };
    add(drawer, "view", Action::ToggleArchived);
    add(
        "Rail: show all / local / cloud sessions",
        "view",
        Action::CycleWhere,
    );
    if st.relevance.is_some() {
        add(
            "Sidebar: group by repo/status",
            "view",
            Action::CycleGroupBy,
        );
    }
    add("Notification trace", "view", Action::ToggleNotices);
    add(
        "Updates: workflow results and subscriptions",
        "view",
        Action::ToggleUpdates,
    );
    add(
        "Artifacts: claude.ai pages your sessions made",
        "view",
        Action::ToggleArtifacts,
    );
    add("Charts", "view", Action::OpenCharts);
    add("Organize sessions", "view", Action::OpenOrganize);
    add("Home: projects", "view", Action::OpenHome);
    add("Home: new project", "view", Action::NewProject);
    add("Home: accounts", "view", Action::OpenAccounts);
    add("Home: prompts", "view", Action::OpenPrompts);
    add("Post to Slack thread", "view", Action::OpenSlackThread);
    add("Workflow log", "view", Action::ToggleWfLog);
    let theme = if st.light_theme {
        "Switch to dark theme"
    } else {
        "Switch to light theme"
    };
    add(theme, "view", Action::ToggleTheme);
    let order = if st.stable {
        "Order fleet by urgency"
    } else {
        "Order fleet by name (rows stay put)"
    };
    add(order, "view", Action::ToggleStable);
    if sel.is_some() {
        add("Fold / unfold this group", "view", Action::ToggleCollapse);
        add("Fold child sessions", "view", Action::FoldTree);
        add("Unfold child sessions", "view", Action::UnfoldTree);
    }
    if sel.is_some() {
        add("Search terminal history…", "view", Action::SearchOpen);
        add("Copy the visible terminal page", "view", Action::CopyTerm);
        add(
            "Attach files to the next message…",
            "session",
            Action::AttachFiles,
        );
        add(
            "Attach the clipboard image",
            "session",
            Action::AttachClipboard,
        );
    }
    add("Keyboard shortcuts", "view", Action::ToggleHelp);
    add("What can I do", "overview", Action::OpenCapabilities);
    add("Send feedback to Neil…", "overview", Action::SendFeedback);
    add("Try cloud discovery", "onboarding", Action::OpenCloudGuide);
    add("Copy agent config guide", "config", Action::CopyAgentGuide);
    add("Configure with agent", "config", Action::ConfigureWithAgent);
    v
}

fn sessions(st: &UiState) -> Vec<PaletteItem> {
    fn go(n: &TreeNode, out: &mut Vec<PaletteItem>) {
        let mut detail = vec!["session".to_string()];
        detail.extend(n.repo.clone());
        detail.push(state_label(&n.state));
        out.push(PaletteItem {
            label: n.title.clone(),
            detail: detail.join(" · "),
            keys: None,
            action: Action::Select(n.id.clone()),
            light: Some(n.own_light),
        });
        n.children.iter().for_each(|c| go(c, out));
    }
    let mut out = vec![];
    for g in &st.all.groups {
        g.roots.iter().for_each(|r| go(r, &mut out));
    }
    out
}

/// The `Setup:` / `Settings:` group (onboarding §5 "Reopening later"). Always listed once the
/// shell supplies setup info; done and skipped steps stay, with their state as the detail.
fn setup_items(info: &crate::model::SetupInfo, km: Option<&Keymap>) -> Vec<PaletteItem> {
    use neil_core::onboard::Page;
    let item = |label: String, detail: String, action: Action| PaletteItem {
        keys: km.and_then(|k| k.key_for(&action)),
        label,
        detail,
        action,
        light: None,
    };
    let left = info.left();
    let mut out = vec![item(
        "Setup".into(),
        if left == 0 {
            "setup · complete".into()
        } else {
            format!("setup · {left} open")
        },
        Action::OpenSetup(None),
    )];
    for p in Page::ALL {
        if p == Page::Review {
            continue;
        }
        let state = info.checklist.as_ref().map(|c| c.page_state(p));
        if p == Page::Config
            && !matches!(
                state,
                Some(
                    neil_core::onboard::ItemState::Broken | neil_core::onboard::ItemState::Missing
                )
            )
        {
            continue;
        }
        let detail = match state {
            Some(s) => format!("setup · {}", crate::setup::state_tag(s).text),
            None => "setup".into(),
        };
        out.push(item(
            format!("Setup: {}", crate::setup::page_title(p)),
            detail,
            Action::OpenSetupPage(p),
        ));
    }
    out.push(item(
        "Setup: hide the reminder".into(),
        "setup".into(),
        Action::DismissSetup,
    ));
    for (label, a) in [
        ("Setup: repositories...", Action::OpenScopeSetup),
        ("Settings: config sync (git)...", Action::OpenConfigSync),
        ("Settings: open config file", Action::OpenConfigFile),
        ("Settings: explain a setting…", Action::ExplainSetting),
        ("Settings: check config", Action::CheckConfig),
        ("Settings: show config and log paths", Action::ShowPaths),
    ] {
        out.push(item(label.into(), "settings".into(), a));
    }
    out
}

/// "Integrations" and one "Connect: <name>" per integration (design §5), with the status
/// as the detail once the first re-check is in.
fn integration_items(info: &crate::integrations::HubInfo, km: Option<&Keymap>) -> Vec<PaletteItem> {
    use neil_core::integrations::{Id, spec};
    let item = |label: String, detail: String, action: Action| PaletteItem {
        keys: km.and_then(|k| k.key_for(&action)),
        label,
        detail,
        action,
        light: None,
    };
    let mut out = vec![item(
        "Integrations".into(),
        match info.need_you {
            0 => "connect".into(),
            n => format!("connect · {n} need you"),
        },
        Action::OpenIntegrations(None),
    )];
    out.push(item(
        "Tools: add a tool".into(),
        "connect · neil tools add".into(),
        Action::AddTool,
    ));
    for id in Id::ALL {
        let detail = match info.status(id) {
            Some(s) => format!("connect · {}", s.label()),
            None => "connect".into(),
        };
        out.push(item(
            format!("Connect: {}", spec(id).name),
            detail,
            Action::OpenIntegrations(Some(id)),
        ));
    }
    out
}

/// Everything the palette can list at this moment: commands, then sessions. Taken once
/// when the palette opens (`UiState::palette`), so what Enter runs is what was on screen
/// even if a session changes state underneath.
pub fn snapshot(
    st: &UiState,
    cfg: &Config,
    sel: Option<&SessionView>,
    km: Option<&Keymap>,
    now: i64,
) -> Vec<PaletteItem> {
    let nm = st.marked.len();
    let mut all: Vec<PaletteItem> = commands(st, cfg, sel, now)
        .into_iter()
        .map(|(label, group, action)| {
            (
                if nm > 0 && group == "session" && crate::bulk::targets_marks(&action) {
                    crate::bulk::marked_label(&label, nm)
                } else {
                    label
                },
                group,
                action,
            )
        })
        .map(|(label, group, action)| PaletteItem {
            keys: km.and_then(|k| k.key_for(&action)),
            label,
            detail: group.into(),
            action,
            light: None,
        })
        .collect();
    all.extend(
        crate::views::palette(st)
            .into_iter()
            .map(|(label, action)| PaletteItem {
                keys: km.and_then(|k| k.key_for(&action)),
                label,
                detail: "view".into(),
                action,
                light: None,
            }),
    );
    if st.scope_hidden > 0 {
        let a = Action::OpenSetupPage(neil_core::onboard::Page::Config);
        all.push(PaletteItem {
            keys: km.and_then(|k| k.key_for(&a)),
            label: "Show profile scope setting".into(),
            detail: crate::profiles::scope_hidden_line(st.scope_hidden).unwrap_or_default(),
            action: a,
            light: None,
        });
    }
    if let Some(info) = &st.setup {
        all.extend(setup_items(info, km));
    }
    if let Some(info) = &st.integrations {
        all.extend(integration_items(info, km));
    }
    all.extend(st.resumable.iter().map(|(id, title)| PaletteItem {
        label: format!("Resume session: {title}"),
        detail: "left after restart".into(),
        keys: None,
        action: Action::ResumeSession(id.clone()),
        light: None,
    }));
    all.extend(st.workflows.iter().map(|w| PaletteItem {
        label: format!("Run workflow: {w}"),
        detail: "workflow".into(),
        keys: None,
        action: Action::RunWorkflow(w.clone()),
        light: None,
    }));
    for s in &st.schedules {
        use crate::model::ScheduleOp::*;
        let item = |label: String, op| PaletteItem {
            label,
            detail: format!("schedule · {}", s.next),
            keys: None,
            action: Action::Schedule(s.name.clone(), op),
            light: None,
        };
        all.push(item(format!("Schedule: run {} now", s.name), RunNow));
        all.push(if s.enabled {
            item(format!("Schedule: disable {}", s.name), Disable)
        } else {
            item(format!("Schedule: enable {}", s.name), Enable)
        });
    }
    all.extend(st.subs.iter().map(|s| PaletteItem {
        label: format!(
            "Subscription: {} {}",
            if s.paused { "resume" } else { "pause" },
            s.id
        ),
        detail: format!("subscription · {}", s.detail),
        keys: None,
        action: Action::SubPause(s.id.clone(), !s.paused),
        light: None,
    }));
    all.extend(st.tools.iter().map(|t| PaletteItem {
        label: format!("Tool: {}", t.name),
        detail: format!("tool · {}", t.detail),
        keys: None,
        action: Action::ToolInfo(t.name.clone()),
        light: None,
    }));
    if !st.anu.is_empty() {
        let active = st.anu.iter().find(|a| a.active).map(|a| a.name.as_str());
        all.push(PaletteItem {
            label: "Post to anu".into(),
            detail: match active {
                Some(n) => format!("anu · as {n} · preview before posting"),
                None => "anu · preview before posting".into(),
            },
            keys: None,
            action: Action::AnuComposeOpen,
            light: None,
        });
    }
    all.extend(st.anu.iter().filter(|a| !a.active).map(|a| PaletteItem {
        label: format!("anu: use identity {}", a.name),
        detail: match &a.handle {
            Some(h) => format!("anu · {h}"),
            None => "anu".into(),
        },
        keys: None,
        action: Action::AnuUse(a.name.clone()),
        light: None,
    }));
    all.extend(slash_items(st, sel));
    all.extend(sessions(st));
    all
}

/// The Claude commands of the selected session: only while it runs and its agent is Claude
/// (the reducer asks for the guard again when one is picked).
fn slash_items(st: &UiState, sel: Option<&SessionView>) -> Vec<PaletteItem> {
    let Some(s) = sel else { return vec![] };
    if s.agent != neil_core::local::Agent::Claude || s.facts.status != "running" {
        return vec![];
    }
    let builtin;
    let list: &[crate::slash::SlashCmd] = if st.slash_for.as_ref() == Some(&s.facts.id) {
        &st.slash
    } else {
        builtin = crate::slash::builtins();
        &builtin
    };
    list.iter()
        .map(|c| PaletteItem {
            label: format!("/{}", c.name),
            detail: c.detail(),
            keys: None,
            action: Action::Slash(c.name.clone()),
            light: None,
        })
        .collect()
}

/// Entries of a snapshot matching `query`, best first (ties keep the listing order). An
/// empty query lists everything.
pub fn search(all: &[PaletteItem], query: &str) -> Vec<PaletteItem> {
    let mut hits: Vec<(i32, usize, PaletteItem)> = all
        .iter()
        .cloned()
        .enumerate()
        .filter_map(|(i, it)| {
            // The label decides; the detail (repo, state) can only add a weaker match.
            let s = score(query, &it.label)
                .or_else(|| score(query, &format!("{} {}", it.label, it.detail)).map(|s| s / 2))?;
            Some((s, i, it))
        })
        .collect();
    neil_core::sort::by(&mut hits, |a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    hits.into_iter().map(|h| h.2).collect()
}

/// What the open palette shows for the typed query: commands and sessions (scored here, in
/// memory), then the search-everything hits the shell found off-thread. Hits for an older
/// query stay until the new ones arrive (no flicker); a hit is only ever navigation.
pub fn hits(st: &UiState) -> Vec<PaletteItem> {
    let q = st.input.as_str();
    // A query that starts with `/` lists the Claude commands only, and a free entry that
    // sends the line as typed (plugin commands and arguments).
    if q.starts_with('/')
        && st
            .palette
            .iter()
            .any(|i| matches!(i.action, Action::Slash(_)))
    {
        let cmds: Vec<PaletteItem> = st
            .palette
            .iter()
            .filter(|i| matches!(i.action, Action::Slash(_)))
            .cloned()
            .collect();
        let mut v = search(&cmds, q);
        let line = q.trim_end();
        if line.len() > 1 && !v.iter().any(|i| i.label == line) {
            v.push(PaletteItem {
                label: format!("Send `{line}` as typed"),
                detail: "claude · sent as a line to the session".into(),
                keys: None,
                action: Action::SlashLine(line.into()),
                light: None,
            });
        }
        return v;
    }
    let mut v = search(&st.palette, st.input.as_str());
    if !st.input.as_str().trim().is_empty() {
        v.extend(st.search_hits.iter().cloned());
    }
    v
}
