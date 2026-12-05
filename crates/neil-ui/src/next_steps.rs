//! What to do after a session ended: archive it, look at its pull request, or start a
//! follow-up in the same repository (the spawn wizard, prefilled with the repo). No new
//! write path: each button is an existing action.
use crate::{
    keymap::{Action, Keymap},
    model::{PrInfo, PrLink},
    view::Choice,
    wizard::WizardRun,
};
use neil_board::SessionView;
use neil_core::config::{Config, Wizard};

/// State of the session's newest pull request, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrState {
    pub number: u64,
    /// "merged", "closed", "open", "draft", ... (the tracker's stage).
    pub label: String,
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextSteps {
    pub pr: Option<PrState>,
    pub buttons: Vec<Choice>,
}

/// The PR the pane talks about: the most recently updated one.
pub fn pr_state(prs: &[PrInfo]) -> Option<PrState> {
    let p = prs.iter().max_by_key(|p| p.updated_at)?;
    Some(PrState {
        number: p.number,
        label: p.stage.replace('_', " "),
        done: matches!(p.stage.as_str(), "merged" | "closed"),
    })
}

/// Whether a session has ended (nothing left to answer or watch).
pub fn ended(status: &str) -> bool {
    !matches!(status, "queued" | "spawning" | "running")
}

/// Next-step buttons for an ended session. `o` only when a valid PR link exists.
pub fn next_steps(v: &SessionView, prs: &[PrInfo], km: &Keymap, cfg: &Config) -> NextSteps {
    // The pull request `o` opens (the session's first) is the one the pane talks about.
    let first = v.prs.first().map(|p| p.number);
    let pr = match prs.iter().find(|p| Some(p.number) == first) {
        Some(p) => pr_state(std::slice::from_ref(p)),
        None => pr_state(prs),
    };
    let mut buttons = vec![];
    let mut add = |a: Action, label: String, primary: bool| {
        if let Some(keys) = km.key_for(&a) {
            buttons.push(Choice {
                keys,
                label,
                action: a,
                primary,
            });
        }
    };
    if let Some(p) = pr.as_ref().filter(|p| {
        !v.prs.is_empty()
            && prs
                .iter()
                .any(|i| i.number == p.number && PrLink::new(&i.repo, i.number).is_some())
    }) {
        add(
            Action::OpenPr,
            format!("open PR #{} ({})", p.number, p.label),
            false,
        );
    }
    if v.facts.repo.is_some() && cfg.wizard.iter().any(|w| w.run == "spawn") {
        add(Action::FollowUp, "follow-up in the same repo".into(), true);
    }
    if v.archived {
        add(Action::Archive, "back to the fleet".into(), false);
    } else {
        add(Action::Archive, "archive".into(), false);
    }
    NextSteps { pr, buttons }
}

/// Start the spawn wizard with the repository already chosen, at the next step. Only a
/// repository the config lists is accepted; the rest of the wizard is untouched, so the
/// spawn still goes through the same request, gate and limits as any other. A follow-up
/// runs where the ended session ran: `place` answers a `locations` step, if there is one.
pub fn prefilled_wizard(
    cfg: &Config,
    repo: &str,
    place: Option<neil_core::Location>,
) -> Option<WizardRun> {
    let w: &Wizard = cfg.wizard.iter().find(|w| w.run == "spawn")?;
    let mut run = WizardRun::start(w);
    let pos = w.steps.iter().position(|s| s.ask == "repo")?;
    run.step = pos;
    let known = run.current(w, cfg)?.choices.iter().any(|c| c == repo);
    if !known {
        return None;
    }
    run.answers.insert("repo".into(), repo.into());
    if let Some(l) = place
        && let Some(s) = w
            .steps
            .iter()
            .find(|s| s.from.as_deref() == Some("locations"))
    {
        run.answers.insert(s.ask.clone(), l.to_string());
    }
    // Steps before the repo step (if any) stay to be answered; start at the first open one.
    run.step = (0..w.steps.len())
        .find(|i| !run.answers.contains_key(&w.steps[*i].ask))
        .unwrap_or(w.steps.len().saturating_sub(1));
    run.skip_hidden(w, cfg);
    Some(run)
}

/// Longest follow-up note (it is part of the task text).
pub const NOTE_CHARS: usize = 120;

/// The note a follow-up starts with: which session and pull request it follows. Built only
/// from what the session already tracks (title, first PR number and stage), redacted like
/// every other session text and clipped. It is plain text in the wizard's task input —
/// visible, editable, removable — and travels as part of the task, on the same spawn path.
pub fn follow_up_note(v: &SessionView) -> String {
    let red = neil_runner::Redactor::default();
    // Control characters go first (one inside a token must not hide it from the
    // redaction), then the redaction, then the cut.
    let clean = |s: &str| -> String { s.chars().filter(|c| !c.is_control()).collect() };
    let clip = |s: &str, max: usize| -> String {
        if s.chars().count() <= max {
            s.to_string()
        } else {
            let mut t: String = s.chars().take(max - 1).collect();
            t.push('…');
            t
        }
    };
    let title = clip(red.redact(clean(&v.title).trim()).trim(), 60);
    let what = match v.prs.first() {
        Some(p) => {
            let stage = clip(&red.redact(&clean(&p.stage).replace('_', " ")), 20);
            if title.is_empty() {
                format!("#{} ({stage})", p.number)
            } else {
                format!("#{} “{title}” ({stage})", p.number)
            }
        }
        None if title.is_empty() => return String::new(),
        None => format!("“{title}”"),
    };
    // Once more over the whole line, then the final cut.
    let note = red.redact(&format!("Follow-up to {what}"));
    format!("{}: ", clip(&note, NOTE_CHARS))
}
