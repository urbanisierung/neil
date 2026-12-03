//! `neil init`: detect, ask (or take flags), write a minimal `neil.toml` (onboarding spec §8).
//!
//! Exit codes: 0 ok, 1 runtime failure or cancelled input, 2 usage or invalid config,
//! 3 the file exists and would be overwritten.

use crate::wire::{self, GUARD_CEILING};
use anyhow::Result;
use clap::Args;
use neil_core::{
    config::{
        Config, ValidateCtx, default_paths_from, docs, load_outcome, load_str, user_config_path,
        validate,
    },
    local::Location,
    onboard::{
        Answers, Claude, Detected, Field, FieldCheck, Limits, Probe, State, Step, SystemProbe,
        detect,
        detect::BuildFeatures,
        state::{ALL_STEPS, step_name},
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
    /// Run one step only: claude|location|repos|notify|gh|slack|narro|web|backup|profile
    #[arg(long)]
    pub step: Option<String>,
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

    let step = match a.step.as_deref() {
        None => None,
        Some(s) => match parse_step(s) {
            Some(st) => Some(st),
            None => {
                eprintln!(
                    "neil: unknown step {s:?}. Steps: claude, location, repos, notify, gh, slack, narro, web, backup, profile"
                );
                return Ok(ExitCode::from(2));
            }
        },
    };
    if let Some(st) = step
        && !ANSWER_STEPS.contains(&st)
    {
        println!(
            "neil: step {} has nothing to write here. Check it with: neil doctor",
            step_name(st)
        );
        return Ok(ExitCode::SUCCESS);
    }

    let noninteractive = a.yes || a.print || a.has_flags();
    if !noninteractive && !probe.is_tty() {
        eprintln!("{NOT_A_TERMINAL}");
        return Ok(ExitCode::from(2));
    }

    // An existing file we cannot parse is never edited; only --force replaces it.
    let existing = std::fs::read_to_string(&target).ok();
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
        eprintln!(
            "neil: {0} already exists. Use `neil init --merge` (add only keys that are not present) or `neil init --force` (replace it; {0}.bak is kept).",
            target.display()
        );
        return Ok(ExitCode::from(3));
    }

    let paths = default_paths_from(explicit, &env);
    let cfg = if mode == Mode::Replace {
        Config::default()
    } else {
        load_outcome(&paths).map(|l| l.cfg).unwrap_or_default()
    };
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    let cwd = std::env::current_dir().unwrap_or_else(|_| home.clone());
    let limits = Limits {
        features: BuildFeatures {
            keychain: cfg!(feature = "keychain"),
            os_notify: cfg!(feature = "os-notify"),
            gui: cfg!(feature = "gui"),
        },
        ..Limits::default()
    };
    let det = detect(&probe, &cfg, &home, &cwd, limits);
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
    let validator = |c: &Config| {
        validate(
            c,
            &ValidateCtx {
                ceiling: &GUARD_CEILING,
                compile_expr: &neil_rules::compile_check,
            },
        )
    };
    let text = match write::render(existing.as_deref(), &edits, mode, &validator) {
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
    macro_rules! input {
        ($p:expr) => {
            match ask(r, w, $p)? {
                Some(s) => s,
                None => return Ok(Outcome::Eof),
            }
        };
    }
    loop {
        match input!("1) use these  2) customize  3) cancel [1]:").as_str() {
            "" | "1" => return Ok(Outcome::Done),
            "3" => return Ok(Outcome::Cancelled),
            "2" => break,
            _ => writeln!(w, "Choose 1, 2 or 3.")?,
        }
    }
    writeln!(w, "Profile: {}", answers.profile)?;

    if !matches!(det.claude, Claude::Found { .. }) {
        explain(w, "global.claude_bin")?;
        loop {
            let t = input!("Path of the claude program (Enter or s to continue without):");
            if t.eq_ignore_ascii_case("s") || t.is_empty() {
                answers.skip(Step::Claude);
                break;
            }
            match answers.check(Field::ClaudePath, &t, probe) {
                FieldCheck::Ok => {
                    answers.claude_bin = Some(t);
                    break;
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

    // Where sessions run.
    explain(w, "profiles.<p>.default_location")?;
    let cur = answers.location.unwrap_or_default();
    let mut skipped_location = false;
    loop {
        let t = input!(&format!(
            "Where do sessions run? 1) cloud  2) local, s to skip [{cur}]:"
        ));
        match t.as_str() {
            "" => break,
            "s" => {
                answers.skip(Step::Location);
                skipped_location = true;
                break;
            }
            "1" | "cloud" => {
                answers.location = Some(Location::Cloud);
                break;
            }
            "2" | "local" => {
                answers.location = Some(Location::Local);
                break;
            }
            _ => writeln!(w, "Answer cloud or local (or 1, 2).")?,
        }
    }
    if !skipped_location && answers.location == Some(Location::Local) {
        explain(w, "profiles.<p>.work_dirs")?;
        let offered = folder_choices(det, answers);
        writeln!(w, "Folders for local sessions")?;
        for (i, (p, d)) in offered.iter().enumerate() {
            writeln!(w, "  {}) {p:<28} {d}", i + 1)?;
        }
        loop {
            let dflt = answers.work_dirs.join(", ");
            let t = input!(&format!(
                "Numbers (1,2) or paths, comma separated, Enter for [{dflt}], s to skip:"
            ));
            if t == "s" {
                answers.skip(Step::Location);
                break;
            }
            if t.is_empty() {
                break;
            }
            let offered: Vec<String> = offered.iter().map(|(p, _)| p.clone()).collect();
            let dirs = by_number(&list(&t), &offered);
            match first_bad(answers, Field::WorkDir, &dirs, probe) {
                Some(m) => writeln!(w, "{m}")?,
                None => {
                    answers.work_dirs = dirs;
                    break;
                }
            }
        }
    }

    // Repositories.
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
        let t = input!(&format!(
            "Numbers or owner/name, comma separated, a for all local, s to skip [{dflt}]:"
        ));
        if t == "a" {
            answers.repos = offered[..local].to_vec();
            break;
        }
        if t == "s" {
            answers.skip(Step::Repos);
            break;
        }
        if t.is_empty() {
            break;
        }
        let repos = by_number(&list(&t), &offered);
        match first_bad(answers, Field::Repo, &repos, probe) {
            Some(m) => writeln!(w, "{m}")?,
            None => {
                answers.repos = repos;
                break;
            }
        }
    }

    // Notifications.
    explain(w, "notify.enabled")?;
    let cur = answers.notify.unwrap_or(true);
    loop {
        let t = input!(&format!(
            "Desktop notifications? y/n, s to skip [{}]:",
            if cur { "y" } else { "n" }
        ));
        match t.to_ascii_lowercase().as_str() {
            "" => break,
            "s" => {
                answers.skip(Step::Notify);
                break;
            }
            "y" | "yes" => {
                answers.notify = Some(true);
                break;
            }
            "n" | "no" => {
                answers.notify = Some(false);
                break;
            }
            _ => writeln!(w, "Answer y or n.")?,
        }
    }
    Ok(Outcome::Done)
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
}
