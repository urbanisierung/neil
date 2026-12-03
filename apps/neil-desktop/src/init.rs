//! `neil init`: detect, ask (or take flags), write a minimal `neil.toml` (onboarding spec §8).
//!
//! Exit codes: 0 ok, 1 runtime failure or cancelled input, 2 usage or invalid config,
//! 3 the file exists and would be overwritten.

use crate::doctor;
use crate::wire;
use anyhow::Result;
use clap::Args;
use neil_core::{
    config::{Config, default_paths_from, docs, load_outcome, load_str, user_config_path},
    local::{Agent, Location},
    onboard::{
        Answers, Checklist, Claude, Detected, Field, FieldCheck, Fix, Inputs, Item, ItemState,
        Page, Probe, State, Step, SystemProbe, detect, evaluate,
        state::{ALL_STEPS, step_name},
        status,
        write::{self, Edits, Mode},
    },
};
use std::{
    io::{BufRead, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Args, Clone, Debug, Default)]
pub struct InitArgs {
    /// Accept detected values and flags; never prompt
    #[arg(long)]
    pub yes: bool,
    /// Print the config to stdout; write nothing
    #[arg(long)]
    pub print: bool,
    /// Existing file: add only keys that are not present
    #[arg(long, conflicts_with = "force")]
    pub merge: bool,
    /// Existing file: replace it (neil.toml.bak is kept)
    #[arg(long)]
    pub force: bool,
    /// The Claude Code program
    #[arg(long)]
    pub claude_bin: Option<String>,
    /// Where new sessions run: cloud or local
    #[arg(long)]
    pub location: Option<Location>,
    /// Folder local sessions may work in (repeatable)
    #[arg(long = "work-dir")]
    pub work_dir: Vec<String>,
    /// Repository owner/name to offer in the picker (repeatable)
    #[arg(long = "repo")]
    pub repo: Vec<String>,
    /// List no repositories
    #[arg(long, conflicts_with = "repo")]
    pub no_repos: bool,
    /// Also offer your GitHub repositories (`gh repo list`; needs `gh auth login`)
    #[arg(long)]
    pub gh_repos: bool,
    /// Turn desktop notifications off
    #[arg(long)]
    pub no_notify: bool,
    /// Enable the read-only web page (optional port)
    #[arg(long, num_args = 0..=1, value_name = "PORT")]
    pub web: Option<Option<u16>>,
    /// Run one step or page only: claude|location|repos|notify|gh|narro|web|backup|profile,
    /// or config|profiles|agents|workdirs|repos|integrations|notify|keys|review
    #[arg(long)]
    pub step: Option<String>,
    /// Interactive: walk every page, also those that are complete
    #[arg(long)]
    pub all: bool,
}

impl InitArgs {
    fn has_flags(&self) -> bool {
        self.claude_bin.is_some()
            || self.location.is_some()
            || !self.work_dir.is_empty()
            || !self.repo.is_empty()
            || self.no_repos
            || self.gh_repos
            || self.no_notify
            || self.web.is_some()
    }
}

/// How the interactive flow ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Answers are final; write them.
    Done,
    /// The user chose "cancel".
    Cancelled,
    /// Input ended early.
    Eof,
}

const NOT_A_TERMINAL: &str =
    "neil: not a terminal: run `neil init --yes` (accept detected values) or pass flags";
const WEB_PORT: u16 = 8787;
const INSTALL_HINT: &str = "npm install -g @anthropic-ai/claude-code";

fn parse_step(s: &str) -> Option<Step> {
    ALL_STEPS.into_iter().find(|st| step_name(*st) == s)
}

/// The setup pages a step belongs to.
fn pages_of(s: Step) -> Vec<Page> {
    match s {
        Step::Claude => vec![Page::Agents],
        Step::Location => vec![Page::Profiles, Page::WorkDirs],
        Step::Repos => vec![Page::Repos],
        Step::Notify => vec![Page::Notify],
        Step::Gh | Step::Narro => vec![Page::Integrations],
        Step::Profile => vec![Page::Profiles],
        Step::Web | Step::Backup => vec![],
    }
}

/// The steps that write config answers.
const ANSWER_STEPS: [Step; 5] = [
    Step::Claude,
    Step::Location,
    Step::Repos,
    Step::Notify,
    Step::Web,
];

pub fn run(a: InitArgs, explicit: Option<&Path>) -> Result<ExitCode> {
    let env = |k: &str| std::env::var_os(k);
    let probe = SystemProbe;
    let Some(target) = explicit
        .map(Path::to_path_buf)
        .or_else(|| {
            env("NEIL_CONFIG")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| user_config_path(&env))
    else {
        eprintln!(
            "neil: cannot tell where the config file goes (HOME is not set). Pass --config PATH"
        );
        return Ok(ExitCode::from(1));
    };

    // `--step` names a setup step (claude, location, ...) or a page (config, profiles, ...).
    let mut step = None;
    let mut named: Vec<Page> = vec![];
    if let Some(s) = a.step.as_deref() {
        if let Some(st) = parse_step(s) {
            step = Some(st);
            named = pages_of(st);
        } else if let Some(p) = Page::ALL.into_iter().find(|p| p.name() == s) {
            named = vec![p];
        } else {
            eprintln!(
                "neil: unknown step {s:?}. Steps: claude, location, repos, notify, gh, narro, web, backup, profile; pages: config, profiles, agents, workdirs, repos, integrations, notify, keys, review"
            );
            return Ok(ExitCode::from(2));
        }
    }
    let noninteractive = a.yes || a.print || a.has_flags();
    // Without a terminal a page-only or step-less run has nothing to write: it repairs.
    let page_only = a.step.is_some() && step.is_none_or(|st| !ANSWER_STEPS.contains(&st));
    if noninteractive
        && page_only
        && let Some(st) = step
    {
        println!(
            "neil: step {} has nothing to write here. Check it with: neil doctor",
            step_name(st)
        );
        return Ok(ExitCode::SUCCESS);
    }

    let mut existing = std::fs::read_to_string(&target).ok();
    let paths = default_paths_from(explicit, &env);
    let cfg = if a.force {
        Config::default()
    } else {
        load_outcome(&paths).map(|l| l.cfg).unwrap_or_default()
    };
    let home = doctor::home_dir();
    let cwd = std::env::current_dir().unwrap_or_else(|_| home.clone());
    let det = detect(&probe, &cfg, &home, &cwd, doctor::build_limits());
    let state_dir = wire::data_dir(&cfg);
    let state = State::load(&state_dir);

    // Where setup stands: asked pages resume from here.
    let (list, _) = eval_text(&target, existing.as_deref(), &det, &state, &home, &probe);
    if !noninteractive {
        let open = existing.is_none()
            || Page::ALL
                .iter()
                .any(|p| matches!(list.page_state(*p), ItemState::Missing | ItemState::Broken));
        if named.is_empty() && !a.all && !open {
            println!("Setup is complete: nothing to ask. Check it with: neil doctor");
            return Ok(ExitCode::SUCCESS);
        }
        if !probe.is_tty() {
            eprintln!("{NOT_A_TERMINAL}");
            return Ok(ExitCode::from(2));
        }
        let mut gh_repos: Vec<String> = vec![];
        if let (neil_core::onboard::Gh::Ready, Some(gh)) = (det.gh, probe.which("gh"))
            && (a.all || named.is_empty() || named.contains(&Page::Repos))
        {
            gh_repos = neil_core::onboard::pick::gh_repo_list(
                &probe,
                &gh,
                neil_core::onboard::pick::GH_LIST_LIMIT,
            )
            .iter()
            .map(ToString::to_string)
            .collect();
        }
        print_findings(&mut std::io::stdout(), &det)?;
        let mut session = Session {
            target: target.clone(),
            probe: &probe,
            home,
            det,
            state,
            state_dir,
            gh_repos,
        };
        let stdin = std::io::stdin();
        return Ok(
            match walk(
                &mut stdin.lock(),
                &mut std::io::stdout(),
                &mut session,
                &named,
                a.all,
            )? {
                Outcome::Done => ExitCode::SUCCESS,
                Outcome::Cancelled => ExitCode::SUCCESS,
                Outcome::Eof => {
                    eprintln!("neil: input ended; what was saved stays");
                    ExitCode::from(1)
                }
            },
        );
    }

    // Safe repairs of an existing file: unknown keys, bridges `neil` does not know, and
    // the like. Comments and unknown-but-valid content stay.
    let mut repaired = 0;
    if let Some(text) = existing.clone()
        && !a.force
        && !a.print
    {
        let (fixed, n) = repair_text(&target, &text, &det, &state, &home, &probe);
        if n > 0 {
            if let Err(e) = write::write(&target, &fixed) {
                eprintln!("neil: cannot write {}: {e}", target.display());
                return Ok(ExitCode::from(1));
            }
            println!(
                "Repaired {} ({n} fix(es); {}.bak keeps the old file)",
                target.display(),
                target.display()
            );
            repaired = n;
            existing = Some(fixed);
        }
    }
    if page_only {
        // `--step config` and other page names: repairs are all there is to do here.
        let (list, _) = eval_text(&target, existing.as_deref(), &det, &state, &home, &probe);
        let open: Vec<&Item> = list
            .items
            .iter()
            .filter(|i| i.page == Page::Config && i.state == ItemState::Broken)
            .collect();
        for i in &open {
            eprintln!("neil: {}", i.detail);
            if let Some(f) = &i.fix {
                eprintln!("  fix: {}", doctor::fix_line(f));
            }
        }
        return Ok(if open.is_empty() {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(2)
        });
    }

    // An existing file we cannot parse is never edited; only --force replaces it.
    if let Some(text) = &existing
        && !a.force
        && let Err(e) = load_str(text)
    {
        eprintln!("{}: {e}", target.display());
        eprintln!(
            "neil: the existing config is invalid. Fix the file (check it with: neil config check), or replace it with: neil init --force"
        );
        return Ok(ExitCode::from(2));
    }
    let mode = match (&existing, a.force, a.merge) {
        (None, _, _) => Mode::New,
        (Some(_), true, _) => Mode::Replace,
        (Some(_), _, true) => Mode::Merge,
        (Some(_), _, _) => Mode::Edit,
    };
    if mode == Mode::Edit && a.yes && !a.print && step.is_none() {
        if repaired > 0 {
            return Ok(ExitCode::SUCCESS);
        }
        eprintln!(
            "neil: {0} already exists. Use `neil init --merge` (add only keys that are not present) or `neil init --force` (replace it; {0}.bak is kept).",
            target.display()
        );
        return Ok(ExitCode::from(3));
    }
    let mut answers = Answers::suggest(&det, &cfg);

    // Flags win over detection.
    if let Some(b) = &a.claude_bin {
        if !answers.check(Field::ClaudePath, b, &probe).is_ok() {
            eprintln!("neil: warning: no program found at {b}");
        }
        answers.claude_bin = Some(b.clone());
    }
    if let Some(l) = a.location {
        answers.location = Some(l);
    }
    if !a.work_dir.is_empty() {
        answers.work_dirs = a.work_dir.clone();
    }
    if a.no_repos {
        answers.repos.clear();
    }
    // GitHub repositories: offered in the questions when gh is logged in; with --yes
    // they are added only when asked for with --gh-repos.
    let gh_repos: Vec<String> = match (det.gh, probe.which("gh")) {
        (neil_core::onboard::Gh::Ready, Some(gh)) if a.gh_repos || !noninteractive => {
            neil_core::onboard::pick::gh_repo_list(
                &probe,
                &gh,
                neil_core::onboard::pick::GH_LIST_LIMIT,
            )
            .iter()
            .map(ToString::to_string)
            .collect()
        }
        _ => vec![],
    };
    if a.gh_repos && noninteractive && !a.no_repos {
        if det.gh != neil_core::onboard::Gh::Ready {
            eprintln!("neil: warning: --gh-repos: gh is not logged in (run: gh auth login)");
        }
        for r in &gh_repos {
            if !answers.repos.contains(r) {
                answers.repos.push(r.clone());
            }
        }
    }
    if !a.repo.is_empty() {
        answers.repos = a.repo.clone();
    }
    if a.no_notify {
        answers.notify = Some(false);
    }
    if let Some(port) = a.web {
        answers.web = Some(port.unwrap_or(WEB_PORT));
    }
    let mut checks: Vec<(Field, String)> = vec![];
    checks.extend(a.work_dir.iter().map(|d| (Field::WorkDir, d.clone())));
    checks.extend(a.repo.iter().map(|r| (Field::Repo, r.clone())));
    if let Some(Some(p)) = a.web {
        checks.push((Field::Port, p.to_string()));
    }
    let mut bad = false;
    for (f, t) in &checks {
        if let FieldCheck::Bad { message, .. } = answers.check(*f, t, &probe) {
            eprintln!("neil: {message}");
            bad = true;
        }
    }
    if bad {
        return Ok(ExitCode::from(2));
    }

    if !noninteractive {
        print_findings(&mut std::io::stdout(), &det)?;
        let stdin = std::io::stdin();
        let outcome = run_interactive(
            &mut stdin.lock(),
            &mut std::io::stdout(),
            &det,
            &mut answers,
            &probe,
            &gh_repos,
        )?;
        match outcome {
            Outcome::Done => {}
            Outcome::Cancelled => {
                println!("Nothing written.");
                return Ok(ExitCode::SUCCESS);
            }
            Outcome::Eof => {
                eprintln!("neil: input ended; nothing written");
                return Ok(ExitCode::from(1));
            }
        }
    } else if !matches!(det.claude, Claude::Found { .. }) {
        eprintln!(
            "neil: warning: Claude Code was not found. Install it ({INSTALL_HINT}), then run: neil doctor"
        );
    }

    if let Some(only) = step {
        for s in ANSWER_STEPS {
            if s != only {
                answers.skip(s);
            }
        }
        answers.skipped.clear();
    }
    let edits = answers.edits();
    let text = match write::render(existing.as_deref(), &edits, mode, &doctor::validator) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("neil: {e}");
            return Ok(ExitCode::from(2));
        }
    };
    if a.print {
        print!("{text}");
        return Ok(ExitCode::SUCCESS);
    }
    if let Err(e) = write::write(&target, &text) {
        eprintln!("neil: cannot write {}: {e}", target.display());
        return Ok(ExitCode::from(1));
    }
    println!("Wrote {}", target.display());
    print_edits(&mut std::io::stdout(), &edits)?;

    // Remember progress so the GUI badge agrees.
    let dir = wire::data_dir(&cfg);
    let mut st = State::load(&dir);
    st.seen_plan = true;
    for s in ANSWER_STEPS {
        if step.is_some_and(|o| o != s) {
            continue;
        }
        if answers.skipped.contains(&s) {
            st.mark_skipped(s);
        } else if s != Step::Web || answers.web.is_some() {
            st.mark_done(s);
        }
    }
    if let Err(e) = st.save(&dir) {
        eprintln!("neil: warning: could not save setup progress: {e}");
    }
    Ok(ExitCode::SUCCESS)
}

fn print_edits(w: &mut dyn Write, e: &Edits) -> std::io::Result<()> {
    for (k, v) in &e.sets {
        writeln!(w, "  {k} = {v}")?;
    }
    for r in &e.add_repos {
        writeln!(w, "  repos: {r}")?;
    }
    if e.sets.is_empty() && e.add_repos.is_empty() {
        writeln!(w, "  (nothing differs from the defaults)")?;
    }
    Ok(())
}

pub fn print_findings(w: &mut dyn Write, det: &Detected) -> std::io::Result<()> {
    writeln!(w, "Neil found:")?;
    match &det.claude {
        Claude::Found { path, version, .. } => writeln!(
            w,
            "  Claude Code    {} {}",
            path.display(),
            version.as_deref().unwrap_or("")
        )?,
        _ => writeln!(w, "  Claude Code    not found ({INSTALL_HINT})")?,
    }
    match det.work_dirs.first() {
        Some(d) => writeln!(
            w,
            "  Work folder    {} ({} repositories)",
            d.path.display(),
            d.repos
        )?,
        None => writeln!(w, "  Work folder    none found")?,
    }
    writeln!(w, "  Repositories   {} found", det.repos.len())?;
    writeln!(w, "  Pull requests  gh: {:?}", det.gh)?;
    writeln!(w)
}

fn ask(r: &mut dyn BufRead, w: &mut dyn Write, prompt: &str) -> std::io::Result<Option<String>> {
    write!(w, "{prompt} ")?;
    w.flush()?;
    let mut line = String::new();
    if r.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    Ok(Some(line.trim().to_string()))
}

fn list(s: &str) -> Vec<String> {
    s.split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(String::from)
        .collect()
}

/// Numbered rows a question prints at most.
const LIST_SHOWN: usize = 30;

/// Folders offered at the folder question: detected work folders, then recently changed
/// repository folders, with what is known about each.
fn folder_choices(det: &Detected, answers: &Answers) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = det
        .work_dirs
        .iter()
        .map(|d| {
            (
                d.path.display().to_string(),
                format!("{} repositories", d.repos),
            )
        })
        .collect();
    for d in &det.recent_dirs {
        let p = d.display().to_string();
        if !v.iter().any(|(x, _)| *x == p) {
            v.push((p, "recent repository".into()));
        }
    }
    for d in &answers.work_dirs {
        if !v.iter().any(|(x, _)| x == d) {
            v.push((d.clone(), "configured".into()));
        }
    }
    v.truncate(LIST_SHOWN);
    v
}

/// `3` → the third offered item; anything else as typed.
fn by_number(items: &[String], offered: &[String]) -> Vec<String> {
    items
        .iter()
        .map(|t| {
            t.parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|i| offered.get(i))
                .cloned()
                .unwrap_or_else(|| t.clone())
        })
        .collect()
}

fn explain(w: &mut dyn Write, key: &str) -> std::io::Result<()> {
    if let Some(d) = docs::get(key) {
        writeln!(w, "  {} (default: {})", d.summary, d.default)?;
    }
    Ok(())
}

fn first_bad(answers: &Answers, f: Field, items: &[String], probe: &dyn Probe) -> Option<String> {
    items.iter().find_map(|d| match answers.check(f, d, probe) {
        FieldCheck::Bad { message, .. } => Some(message),
        FieldCheck::Ok => None,
    })
}

/// Whether a prompt got an answer or the input ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Flow {
    Go,
    Eof,
}

macro_rules! input {
    ($r:expr, $w:expr, $p:expr) => {
        match ask($r, $w, $p)? {
            Some(s) => s,
            None => return Ok(Flow::Eof),
        }
    };
}

/// The Claude program path; Enter or `s` continues without.
fn ask_claude(
    r: &mut dyn BufRead,
    w: &mut dyn Write,
    answers: &mut Answers,
    probe: &dyn Probe,
) -> std::io::Result<Flow> {
    explain(w, "global.claude_bin")?;
    loop {
        let t = input!(
            r,
            w,
            "Path of the claude program (Enter or s to continue without):"
        );
        if t.eq_ignore_ascii_case("s") || t.is_empty() {
            answers.skip(Step::Claude);
            return Ok(Flow::Go);
        }
        match answers.check(Field::ClaudePath, &t, probe) {
            FieldCheck::Ok => {
                answers.claude_bin = Some(t);
                return Ok(Flow::Go);
            }
            FieldCheck::Bad {
                message,
                suggestion,
            } => {
                writeln!(w, "{message}")?;
                if let Some(s) = suggestion {
                    writeln!(w, "Did you mean {s}?")?;
                }
            }
        }
    }
}

/// Where sessions run; `s` skips (the location step is then in `answers.skipped`).
fn ask_location(
    r: &mut dyn BufRead,
    w: &mut dyn Write,
    answers: &mut Answers,
) -> std::io::Result<Flow> {
    explain(w, "profiles.<p>.default_location")?;
    let cur = answers.location.unwrap_or_default();
    loop {
        let t = input!(
            r,
            w,
            &format!("Where do sessions run? 1) cloud  2) local, s to skip [{cur}]:")
        );
        match t.as_str() {
            "" => return Ok(Flow::Go),
            "s" => {
                answers.skip(Step::Location);
                return Ok(Flow::Go);
            }
            "1" | "cloud" => {
                answers.location = Some(Location::Cloud);
                return Ok(Flow::Go);
            }
            "2" | "local" => {
                answers.location = Some(Location::Local);
                return Ok(Flow::Go);
            }
            _ => writeln!(w, "Answer cloud or local (or 1, 2).")?,
        }
    }
}

/// Folders local sessions may work in.
fn ask_workdirs(
    r: &mut dyn BufRead,
    w: &mut dyn Write,
    det: &Detected,
    answers: &mut Answers,
    probe: &dyn Probe,
) -> std::io::Result<Flow> {
    explain(w, "profiles.<p>.work_dirs")?;
    let offered = folder_choices(det, answers);
    writeln!(w, "Folders for local sessions")?;
    for (i, (p, d)) in offered.iter().enumerate() {
        writeln!(w, "  {}) {p:<28} {d}", i + 1)?;
    }
    loop {
        let dflt = answers.work_dirs.join(", ");
        let t = input!(
            r,
            w,
            &format!("Numbers (1,2) or paths, comma separated, Enter for [{dflt}], s to skip:")
        );
        if t == "s" {
            answers.skip(Step::Location);
            return Ok(Flow::Go);
        }
        if t.is_empty() {
            return Ok(Flow::Go);
        }
        let offered: Vec<String> = offered.iter().map(|(p, _)| p.clone()).collect();
        let dirs = by_number(&list(&t), &offered);
        match first_bad(answers, Field::WorkDir, &dirs, probe) {
            Some(m) => writeln!(w, "{m}")?,
            None => {
                answers.work_dirs = dirs;
                return Ok(Flow::Go);
            }
        }
    }
}

/// Repositories to offer in the picker.
fn ask_repos(
    r: &mut dyn BufRead,
    w: &mut dyn Write,
    det: &Detected,
    answers: &mut Answers,
    probe: &dyn Probe,
    gh_repos: &[String],
) -> std::io::Result<Flow> {
    explain(w, "repos.slug")?;
    let mut offered: Vec<String> = det.repos.iter().map(ToString::to_string).collect();
    let local = offered.len();
    for g in gh_repos {
        if !offered.contains(g) {
            offered.push(g.clone());
        }
    }
    if gh_repos.is_empty() && det.gh != neil_core::onboard::Gh::Ready {
        writeln!(w, "GitHub: not signed in (gh auth login)")?;
    }
    for (i, r) in offered.iter().enumerate().take(LIST_SHOWN) {
        let tag = if i < local { "local" } else { "GitHub" };
        writeln!(w, "  {}) {r:<36} {tag}", i + 1)?;
    }
    if offered.len() > LIST_SHOWN {
        writeln!(
            w,
            "  … {} more (type owner/name)",
            offered.len() - LIST_SHOWN
        )?;
    }
    loop {
        let dflt = answers.repos.join(", ");
        let t = input!(
            r,
            w,
            &format!(
                "Numbers or owner/name, comma separated, a for all local, s to skip [{dflt}]:"
            )
        );
        if t == "a" {
            answers.repos = offered[..local].to_vec();
            return Ok(Flow::Go);
        }
        if t == "s" {
            answers.skip(Step::Repos);
            return Ok(Flow::Go);
        }
        if t.is_empty() {
            return Ok(Flow::Go);
        }
        let repos = by_number(&list(&t), &offered);
        match first_bad(answers, Field::Repo, &repos, probe) {
            Some(m) => writeln!(w, "{m}")?,
            None => {
                answers.repos = repos;
                return Ok(Flow::Go);
            }
        }
    }
}

fn ask_notify(
    r: &mut dyn BufRead,
    w: &mut dyn Write,
    answers: &mut Answers,
) -> std::io::Result<Flow> {
    explain(w, "notify.enabled")?;
    let cur = answers.notify.unwrap_or(true);
    loop {
        let t = input!(
            r,
            w,
            &format!(
                "Desktop notifications? y/n, s to skip [{}]:",
                if cur { "y" } else { "n" }
            )
        );
        match t.to_ascii_lowercase().as_str() {
            "" => return Ok(Flow::Go),
            "s" => {
                answers.skip(Step::Notify);
                return Ok(Flow::Go);
            }
            "y" | "yes" => {
                answers.notify = Some(true);
                return Ok(Flow::Go);
            }
            "n" | "no" => {
                answers.notify = Some(false);
                return Ok(Flow::Go);
            }
            _ => writeln!(w, "Answer y or n.")?,
        }
    }
}

/// Ask the questions. `1` (or Enter) accepts what was found, `2` customises, `3` cancels.
/// Prompts show the default in brackets; Enter keeps it; `s` skips a step. Invalid input is
/// reported and asked again. Claude is asked about only when it was not found.
///
/// # Errors
/// I/O errors on the reader or writer.
pub fn run_interactive(
    r: &mut dyn BufRead,
    w: &mut dyn Write,
    det: &Detected,
    answers: &mut Answers,
    probe: &dyn Probe,
    gh_repos: &[String],
) -> std::io::Result<Outcome> {
    loop {
        let Some(t) = ask(r, w, "1) use these  2) customize  3) cancel [1]:")? else {
            return Ok(Outcome::Eof);
        };
        match t.as_str() {
            "" | "1" => return Ok(Outcome::Done),
            "3" => return Ok(Outcome::Cancelled),
            "2" => break,
            _ => writeln!(w, "Choose 1, 2 or 3.")?,
        }
    }
    writeln!(w, "Profile: {}", answers.profile)?;
    if !matches!(det.claude, Claude::Found { .. }) && ask_claude(r, w, answers, probe)? == Flow::Eof
    {
        return Ok(Outcome::Eof);
    }
    if ask_location(r, w, answers)? == Flow::Eof {
        return Ok(Outcome::Eof);
    }
    if !answers.skipped.contains(&Step::Location)
        && answers.location == Some(Location::Local)
        && ask_workdirs(r, w, det, answers, probe)? == Flow::Eof
    {
        return Ok(Outcome::Eof);
    }
    if ask_repos(r, w, det, answers, probe, gh_repos)? == Flow::Eof {
        return Ok(Outcome::Eof);
    }
    if ask_notify(r, w, answers)? == Flow::Eof {
        return Ok(Outcome::Eof);
    }
    Ok(Outcome::Done)
}

// ---------- the page walk ----------

/// The checklist of `text` (the config file; `None` = no file yet) and the config it parsed
/// to (defaults when it does not parse).
fn eval_text(
    target: &Path,
    text: Option<&str>,
    det: &Detected,
    state: &State,
    home: &Path,
    probe: &dyn Probe,
) -> (Checklist, Config) {
    let (cfg, problems) = match text {
        Some(t) => status::load(target, t, &doctor::validator),
        None => (Some(Config::default()), vec![]),
    };
    let list = evaluate(&Inputs {
        file: text.map(|t| (target, t)),
        problems: &problems,
        cfg: cfg.as_ref(),
        det,
        state,
        // The keymap crate lists no conflicts; the page then shows none.
        key_conflicts: &[],
        probe,
        home: Some(home),
    });
    (list, cfg.unwrap_or_default())
}

/// Apply every safe repair (a `Fix::Edit` of a broken item) until none is left. Keeps
/// comments and unknown keys; returns the new text and how many fixes were applied.
fn repair_text(
    target: &Path,
    text: &str,
    det: &Detected,
    state: &State,
    home: &Path,
    probe: &dyn Probe,
) -> (String, usize) {
    let mut text = text.to_string();
    let mut applied = 0;
    // A parse stops at the first problem, so one pass may reveal the next.
    for _ in 0..32 {
        let (list, _) = eval_text(target, Some(&text), det, state, home, probe);
        let fixes: Vec<&Edits> = list
            .items
            .iter()
            .filter(|i| i.state == ItemState::Broken)
            .filter_map(|i| match &i.fix {
                Some(Fix::Edit { edits, .. }) => Some(edits),
                _ => None,
            })
            .collect();
        if fixes.is_empty() {
            break;
        }
        let mut all = Edits::default();
        for e in &fixes {
            for k in &e.remove {
                if !all.remove.contains(k) {
                    all.remove.push(k.clone());
                }
            }
            all.sets.extend(e.sets.iter().cloned());
        }
        let before = applied;
        match write::render_repair(&text, &all, &doctor::validator) {
            Ok(t) if t != text => {
                text = t;
                applied += fixes.len();
            }
            _ => {
                // One at a time: a fix may no longer apply once another is made.
                for e in &fixes {
                    if let Ok(t) = write::render_repair(&text, e, &doctor::validator)
                        && t != text
                    {
                        text = t;
                        applied += 1;
                    }
                }
            }
        }
        if applied == before {
            break;
        }
    }
    (text, applied)
}

/// What the walk works on.
pub struct Session<'a> {
    pub target: PathBuf,
    pub probe: &'a dyn Probe,
    pub home: PathBuf,
    pub det: Detected,
    pub state: State,
    pub state_dir: PathBuf,
    /// GitHub repositories to offer at the repository page.
    pub gh_repos: Vec<String>,
}

impl Session<'_> {
    fn read(&self) -> Option<String> {
        std::fs::read_to_string(&self.target).ok()
    }

    fn eval(&self) -> (Checklist, Config) {
        let text = self.read();
        eval_text(
            &self.target,
            text.as_deref(),
            &self.det,
            &self.state,
            &self.home,
            self.probe,
        )
    }

    fn save_state(&self, w: &mut dyn Write) -> std::io::Result<()> {
        if let Err(e) = self.state.save(&self.state_dir) {
            writeln!(w, "neil: warning: could not save setup progress: {e}")?;
        }
        Ok(())
    }

    /// Write one page's edits at once (the file keeps its comments; `.bak` stays).
    fn save_edits(&mut self, w: &mut dyn Write, edits: &Edits) -> std::io::Result<bool> {
        if edits.sets.is_empty() && edits.add_repos.is_empty() && edits.remove.is_empty() {
            return Ok(true);
        }
        let text = self.read();
        let out = match &text {
            None => write::render(None, edits, Mode::New, &doctor::validator),
            Some(t) => write::render_repair(t, edits, &doctor::validator),
        };
        match out.map_err(|e| e.to_string()).and_then(|t| {
            write::write(&self.target, &t)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }) {
            Ok(()) => {
                writeln!(w, "Saved {}", self.target.display())?;
                print_edits(w, edits)?;
                Ok(true)
            }
            Err(e) => {
                writeln!(w, "neil: {e}")?;
                Ok(false)
            }
        }
    }
}

fn set(e: &mut Edits, k: String, v: toml::Value) {
    e.sets.push((k, v));
}

fn finish(
    s: &mut Session<'_>,
    w: &mut dyn Write,
    page: Page,
    steps: &[Step],
    answers: &Answers,
    edits: &Edits,
) -> std::io::Result<()> {
    s.state.seen_plan = true;
    if steps.iter().all(|st| answers.skipped.contains(st)) && !steps.is_empty() {
        for st in steps {
            s.state.mark_skipped(*st);
        }
        s.state.skip_page(page);
    } else if s.save_edits(w, edits)? {
        s.state.unskip_page(page);
        for st in steps {
            if !answers.skipped.contains(st) {
                s.state.mark_done(*st);
            }
        }
    }
    s.save_state(w)
}

fn show_fixes(w: &mut dyn Write, list: &Checklist, page: Page) -> std::io::Result<()> {
    for i in list.items.iter().filter(|i| i.page == page) {
        if i.state == ItemState::Done {
            continue;
        }
        writeln!(
            w,
            "  {}: {}",
            i.title,
            i.detail.lines().next().unwrap_or("")
        )?;
        if let Some(f) = &i.fix {
            writeln!(w, "    fix: {}", doctor::fix_line(f))?;
        }
    }
    Ok(())
}

/// Walk the setup pages in order. `named` runs exactly those pages; `all` every page; else
/// only pages with something missing or broken (every page when there is no config file
/// yet). Each page saves at once, so a later run resumes where this one stopped.
///
/// # Errors
/// I/O errors on the reader or writer.
pub fn walk(
    r: &mut dyn BufRead,
    w: &mut dyn Write,
    s: &mut Session<'_>,
    named: &[Page],
    all: bool,
) -> std::io::Result<Outcome> {
    macro_rules! go {
        ($e:expr) => {
            if $e? == Flow::Eof {
                return Ok(Outcome::Eof);
            }
        };
    }
    let first_run = s.read().is_none();
    for page in Page::ALL {
        let (list, cfg) = s.eval();
        let want = if !named.is_empty() {
            named.contains(&page)
        } else if all {
            true
        } else if matches!(page, Page::Keys | Page::Review) {
            false
        } else if first_run {
            true
        } else {
            matches!(
                list.page_state(page),
                ItemState::Missing | ItemState::Broken
            )
        };
        if !want {
            continue;
        }
        let mut a = Answers::suggest(&s.det, &cfg);
        let mut e = Edits::default();
        match page {
            Page::Config => {
                let broken: Vec<&Item> = list
                    .items
                    .iter()
                    .filter(|i| i.page == page && i.state == ItemState::Broken)
                    .collect();
                if broken.is_empty() {
                    if !named.is_empty() {
                        writeln!(w, "Config: the file is valid.")?;
                    }
                    continue;
                }
                writeln!(w, "Config: {} problem(s)", broken.len())?;
                show_fixes(w, &list, page)?;
                let auto = broken
                    .iter()
                    .filter(|i| matches!(i.fix, Some(Fix::Edit { .. })))
                    .count();
                if auto > 0 {
                    let t = input_line(r, w, &format!("Apply {auto} automatic fix(es)? [Y/n]:"))?;
                    match t.as_deref() {
                        None => return Ok(Outcome::Eof),
                        Some("" | "y" | "Y" | "yes") => {
                            if let Some(text) = s.read() {
                                let (fixed, n) = repair_text(
                                    &s.target, &text, &s.det, &s.state, &s.home, s.probe,
                                );
                                if n > 0 {
                                    match write::write(&s.target, &fixed) {
                                        Ok(_) => writeln!(
                                            w,
                                            "Repaired {} ({n} fix(es); {}.bak keeps the old file)",
                                            s.target.display(),
                                            s.target.display()
                                        )?,
                                        Err(e) => writeln!(w, "neil: {e}")?,
                                    }
                                }
                            }
                        }
                        Some(_) => writeln!(w, "Left as it is.")?,
                    }
                }
            }
            Page::Profiles => {
                writeln!(w, "Profiles")?;
                loop {
                    let Some(t) = ask(r, w, &format!("Profile name [{}]:", a.profile))? else {
                        return Ok(Outcome::Eof);
                    };
                    if t.is_empty() {
                        break;
                    }
                    if neil_core::config::valid_profile_name(&t) {
                        a.profile = t;
                        break;
                    }
                    writeln!(w, "Use lowercase letters, digits, - and _ (at most 32).")?;
                }
                let cur = neil_core::config::profile(&cfg, &a.profile).map(|p| p.into_owned());
                a.location = Some(
                    cur.as_ref()
                        .map_or(Location::Cloud, |p| p.default_location()),
                );
                let cur_agent = cur.as_ref().map_or(Agent::Claude, |p| p.default_agent());
                go!(ask_location(r, w, &mut a));
                let mut agent = cur_agent;
                if !a.skipped.contains(&Step::Location) {
                    loop {
                        let Some(t) = ask(
                            r,
                            w,
                            &format!("Agent? 1) claude  2) opencode [{cur_agent}]:"),
                        )?
                        else {
                            return Ok(Outcome::Eof);
                        };
                        match t.as_str() {
                            "" => break,
                            "1" | "claude" => {
                                agent = Agent::Claude;
                                break;
                            }
                            "2" | "opencode" => {
                                agent = Agent::Opencode;
                                break;
                            }
                            _ => writeln!(w, "Answer claude or opencode (or 1, 2).")?,
                        }
                    }
                    let p = &a.profile;
                    let cur_loc = cur.as_ref().map(|p| p.default_location());
                    let mut loc = a.location.unwrap_or_default();
                    if !agent.supports_cloud() && loc == Location::Cloud {
                        writeln!(w, "opencode runs local sessions only: using local.")?;
                        loc = Location::Local;
                    }
                    if cur_loc != Some(loc) && (cur.is_some() || loc != Location::Cloud) {
                        set(
                            &mut e,
                            format!("profiles.{p}.default_location"),
                            toml::Value::String(loc.as_str().into()),
                        );
                    }
                    if agent != cur_agent {
                        set(
                            &mut e,
                            format!("profiles.{p}.default_agent"),
                            toml::Value::String(agent.as_str().into()),
                        );
                    }
                    let known = cfg.profiles.contains_key(p);
                    let count = cfg.profiles.len() + usize::from(!known);
                    if count > 1 && !cfg.profiles.contains_key(&cfg.global.default_profile) {
                        let Some(t) = ask(r, w, &format!("Default profile [{p}]:"))? else {
                            return Ok(Outcome::Eof);
                        };
                        let d = if t.is_empty() { p.clone() } else { t };
                        set(
                            &mut e,
                            "global.default_profile".into(),
                            toml::Value::String(d),
                        );
                    }
                }
            }
            Page::Agents => {
                writeln!(w, "Agents")?;
                if !matches!(s.det.claude, Claude::Found { .. }) {
                    go!(ask_claude(r, w, &mut a, s.probe));
                    if let Some(b) = &a.claude_bin {
                        set(
                            &mut e,
                            "global.claude_bin".into(),
                            toml::Value::String(b.clone()),
                        );
                    }
                }
                show_fixes(w, &list, page)?;
            }
            Page::WorkDirs => {
                writeln!(w, "Work folders")?;
                go!(ask_workdirs(r, w, &s.det, &mut a, s.probe));
                let cur = neil_core::config::profile(&cfg, &a.profile)
                    .map(|p| p.work_dirs.clone())
                    .unwrap_or_default();
                if !a.skipped.contains(&Step::Location)
                    && !a.work_dirs.is_empty()
                    && a.work_dirs != cur
                {
                    let dirs = a.work_dirs.iter().map(|d| toml::Value::String(d.clone()));
                    set(
                        &mut e,
                        format!("profiles.{}.work_dirs", a.profile),
                        toml::Value::Array(dirs.collect()),
                    );
                }
            }
            Page::Repos => {
                writeln!(w, "Repositories")?;
                go!(ask_repos(r, w, &s.det, &mut a, s.probe, &s.gh_repos));
                if !a.skipped.contains(&Step::Repos) {
                    let only = Answers {
                        claude_bin: None,
                        location: None,
                        work_dirs: vec![],
                        notify: None,
                        web: None,
                        ..a.clone()
                    };
                    e = only.edits();
                }
            }
            Page::Integrations | Page::Keys | Page::Review => {
                let open = list
                    .items
                    .iter()
                    .any(|i| i.page == page && i.state != ItemState::Done);
                if open || !named.is_empty() {
                    writeln!(w, "{}", page.name())?;
                    show_fixes(w, &list, page)?;
                }
                continue;
            }
            Page::Notify => {
                writeln!(w, "Notifications")?;
                go!(ask_notify(r, w, &mut a));
                if let Some(n) = a.notify
                    && n != cfg.notify.enabled
                {
                    set(&mut e, "notify.enabled".into(), toml::Value::Boolean(n));
                }
            }
        }
        let steps: &[Step] = match page {
            Page::Agents => &[Step::Claude],
            Page::Profiles => &[Step::Profile],
            Page::WorkDirs => &[Step::Location],
            Page::Repos => &[Step::Repos],
            Page::Notify => &[Step::Notify],
            _ => &[],
        };
        if page != Page::Config {
            if page == Page::Profiles && a.skipped.contains(&Step::Location) {
                a.skipped.push(Step::Profile);
            }
            finish(s, w, page, steps, &a, &e)?;
        }
    }
    Ok(Outcome::Done)
}

fn input_line(
    r: &mut dyn BufRead,
    w: &mut dyn Write,
    prompt: &str,
) -> std::io::Result<Option<String>> {
    ask(r, w, prompt)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;
    impl Probe for Fake {
        fn env(&self, _: &str) -> Option<String> {
            None
        }
        fn is_file(&self, _: &Path) -> bool {
            false
        }
        fn is_dir(&self, p: &Path) -> bool {
            p.starts_with("/ok")
        }
        fn read_dir_names(&self, _: &Path, _: usize) -> Vec<String> {
            vec![]
        }
        fn which(&self, _: &str) -> Option<PathBuf> {
            None
        }
        fn run(&self, _: &Path, _: &[&str], _: std::time::Duration) -> Option<(i32, String)> {
            None
        }
    }

    fn drive(input: &str) -> (Outcome, Answers, String) {
        let det = Detected::fixture_all_found();
        let mut a = Answers::suggest(&det, &Config::default());
        let mut out = Vec::new();
        let o = run_interactive(&mut input.as_bytes(), &mut out, &det, &mut a, &Fake, &[]).unwrap();
        (o, a, String::from_utf8(out).unwrap())
    }

    #[test]
    fn numbers_pick_offered_folders_and_repos() {
        let det = Detected {
            work_dirs: vec![neil_core::onboard::DirHit {
                path: "/ok/src".into(),
                repos: 3,
            }],
            recent_dirs: vec!["/ok/src/api".into()],
            ..Detected::fixture_all_found()
        };
        let mut a = Answers::suggest(&det, &Config::default());
        let mut out = Vec::new();
        let gh = ["acme/billing".to_string()];
        let o = run_interactive(
            &mut "2\nlocal\n2, /ok/x\n1,4\n\n".as_bytes(),
            &mut out,
            &det,
            &mut a,
            &Fake,
            &gh,
        )
        .unwrap();
        let out = String::from_utf8(out).unwrap();
        assert_eq!(o, Outcome::Done);
        assert!(out.contains("Profile: default"), "{out}");
        assert!(out.contains("1) /ok/src"), "{out}");
        assert!(
            out.contains("acme/billing") && out.contains("GitHub"),
            "{out}"
        );
        assert_eq!(a.work_dirs, ["/ok/src/api", "/ok/x"]);
        assert_eq!(a.repos, ["acme/api", "acme/billing"]);
    }

    #[test]
    fn all_local_and_no_gh_note() {
        let det = Detected {
            gh: neil_core::onboard::Gh::NotLoggedIn,
            ..Detected::fixture_all_found()
        };
        let mut a = Answers::suggest(&det, &Config::default());
        a.repos.clear();
        let mut out = Vec::new();
        run_interactive(
            &mut "2\n\na\n\n".as_bytes(),
            &mut out,
            &det,
            &mut a,
            &Fake,
            &[],
        )
        .unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains("GitHub: not signed in"), "{out}");
        assert_eq!(a.repos.len(), 3);
    }

    #[test]
    fn enter_accepts_all() {
        let (o, a, _) = drive("\n");
        assert_eq!(o, Outcome::Done);
        assert!(a.skipped.is_empty());
    }

    #[test]
    fn customise_with_skip() {
        let (o, a, _) = drive("2\nlocal\n\ns\n\n");
        assert_eq!(o, Outcome::Done);
        assert_eq!(a.location, Some(Location::Local));
        assert_eq!(a.skipped, vec![Step::Repos]);
        assert!(a.repos.is_empty());
    }

    #[test]
    fn invalid_input_reasks() {
        let (o, a, out) = drive("2\nbogus\ncloud\n\ns\n\n");
        assert_eq!(o, Outcome::Done);
        assert!(out.contains("Answer cloud or local"), "{out}");
        assert_eq!(a.location, Some(Location::Cloud));
        let (_, _, out) = drive("x\n3\n");
        assert!(out.contains("Choose 1, 2 or 3."));
    }

    #[test]
    fn eof_and_cancel() {
        assert_eq!(drive("").0, Outcome::Eof);
        assert_eq!(drive("2\nlocal\n").0, Outcome::Eof);
        assert_eq!(drive("3\n").0, Outcome::Cancelled);
    }

    #[test]
    fn bad_work_dir_reasks() {
        let (o, a, out) = drive("2\nlocal\n/nope\n/ok/x\ns\n\n");
        assert_eq!(o, Outcome::Done);
        assert!(out.contains("is not a folder"), "{out}");
        assert_eq!(a.work_dirs, vec!["/ok/x".to_string()]);
    }

    fn session<'a>(dir: &Path, probe: &'a dyn Probe) -> Session<'a> {
        Session {
            target: dir.join("neil.toml"),
            probe,
            home: dir.to_path_buf(),
            det: Detected::fixture_all_found(),
            state: State::default(),
            state_dir: dir.join("data"),
            gh_repos: vec![],
        }
    }

    #[test]
    fn config_page_repairs_after_confirmation() {
        let d = tempfile::tempdir().unwrap();
        let mut s = session(d.path(), &Fake);
        std::fs::write(&s.target, "# keep\n[global]\nbogus = 1\n").unwrap();
        let mut out = Vec::new();
        let o = walk(
            &mut "y\n".as_bytes(),
            &mut out,
            &mut s,
            &[Page::Config],
            false,
        )
        .unwrap();
        assert_eq!(o, Outcome::Done);
        let t = std::fs::read_to_string(&s.target).unwrap();
        assert!(t.contains("# keep") && !t.contains("bogus"), "{t}");
    }

    #[test]
    fn notify_page_saves_at_once_and_resume_skips_it() {
        let d = tempfile::tempdir().unwrap();
        let mut s = session(d.path(), &Fake);
        std::fs::write(&s.target, "# keep\n").unwrap();
        let mut out = Vec::new();
        walk(
            &mut "n\n".as_bytes(),
            &mut out,
            &mut s,
            &[Page::Notify],
            false,
        )
        .unwrap();
        let t = std::fs::read_to_string(&s.target).unwrap();
        assert!(t.contains("# keep") && t.contains("enabled = false"), "{t}");
        // Nothing is open any more: an unnamed walk asks nothing.
        let mut out = Vec::new();
        let o = walk(&mut "".as_bytes(), &mut out, &mut s, &[], false).unwrap();
        assert_eq!(o, Outcome::Done);
        assert!(!String::from_utf8(out).unwrap().contains("?"));
    }
}
