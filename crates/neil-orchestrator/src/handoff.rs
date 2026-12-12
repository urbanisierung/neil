//! Cloud to local hand-off (docs/design/roadmap-next.md 4.2): a cloud session that waits asks
//! the user to run something on their machine. Pure parts only:
//!
//! * step 2 [`classify`]: is the last assistant entry a *local request*? A hint, the user decides.
//! * step 5 [`capture`]: the result text that may leave the machine (plain, redacted, cut).
//! * step 6 [`routes`]: which return routes the login allows, best first.
//! * step 7 [`record`]: events with lengths only, never the text.
//!
//! Neil never executes cloud text: a command is shown and pre-filled; the user presses Enter.
//! Nothing here writes a file to a repository, so other contributors see no change.

use neil_core::{NewEvent, SessionId, cloud_api::TranscriptPage};
use neil_runner::Redactor;
use serde_json::json;

/// The one sentence added to the task prompt of a cloud session Neil starts, so a request to run
/// something locally is easy to find. It asks for a block; it writes nothing anywhere.
pub const TASK_HINT: &str = "If you need the user to run a command on their own machine, put \
     it in one fenced code block with the info string `neil-run` and say what result you need.";

/// Most bytes of a command Neil pre-fills.
pub const MAX_COMMAND: usize = 4096;
/// Most characters of the question text shown on the card.
pub const MAX_QUESTION: usize = 500;
/// Default size limit of a captured result (bytes).
pub const MAX_CAPTURE: usize = 8 * 1024;

/// Words that mark a request to act on the user's machine.
const LOCAL_WORDS: &[&str] = &[
    "on your machine",
    "on your local machine",
    "on your computer",
    "on your laptop",
    "locally",
    "in your terminal",
    "in your local terminal",
    "your local checkout",
    "auf deinem rechner",
    "lokal ausführen",
];
/// Info strings of a fenced block that holds a shell command.
const SHELL_LANGS: &[&str] = &[
    "",
    "sh",
    "bash",
    "shell",
    "zsh",
    "console",
    "fish",
    "powershell",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalRequest {
    /// The entry's text outside the command block, one plain line, cut to [`MAX_QUESTION`].
    pub question: String,
    /// The command text, line breaks kept, a leading `$ ` prompt removed, cut to [`MAX_COMMAND`].
    pub command: String,
    /// True for a ` ```neil-run ` block; false for a shell block plus local words (a guess).
    pub explicit: bool,
}

/// Fenced blocks of `text`: `(info string, body)`. An unclosed fence is not a block.
fn fences(text: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut open: Option<(String, Vec<&str>)> = None;
    for line in text.lines() {
        let t = line.trim_start();
        match &mut open {
            None => {
                if let Some(info) = t.strip_prefix("```") {
                    open = Some((info.trim().to_ascii_lowercase(), vec![]));
                }
            }
            Some((info, body)) => {
                if t.starts_with("```") && t.trim_start_matches('`').trim().is_empty() {
                    out.push((std::mem::take(info), body.join("\n")));
                    open = None;
                } else {
                    body.push(line);
                }
            }
        }
    }
    out
}

/// Text with every fenced block removed, as one plain line.
fn prose(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            inside = !inside;
            continue;
        }
        if !inside {
            out.push_str(line);
            out.push(' ');
        }
    }
    neil_core::cloud_api::clean_text(&out, MAX_QUESTION)
}

fn command_of(body: &str) -> String {
    let lines: Vec<&str> = body
        .lines()
        .map(|l| l.strip_prefix("$ ").unwrap_or(l))
        .collect();
    let s = lines.join("\n");
    let s = s.trim_matches('\n');
    let mut cut = MAX_COMMAND.min(s.len());
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s[..cut].to_string()
}

/// Step 2. The local request in the last assistant entry of `page`, if it is one: a
/// ` ```neil-run ` block, or a shell block with words such as "on your machine". `None` for
/// everything else. A hint only.
pub fn classify(page: &TranscriptPage) -> Option<LocalRequest> {
    let e = page.last_assistant()?;
    // The earliest point: the whole entry is masked before the command or the question is
    // cut, so nothing downstream (event, feed, inbox, card, pre-fill) sees a raw secret.
    let text = Redactor::default().redact(&e.text);
    let blocks = fences(&text);
    if let Some((_, body)) = blocks.iter().find(|(i, _)| i == "neil-run") {
        let command = command_of(body);
        return (!command.trim().is_empty()).then(|| LocalRequest {
            question: prose(&text),
            command,
            explicit: true,
        });
    }
    let lower = text.to_lowercase();
    if !LOCAL_WORDS.iter().any(|w| lower.contains(w)) {
        return None;
    }
    let (_, body) = blocks
        .iter()
        .find(|(i, b)| SHELL_LANGS.contains(&i.as_str()) && !b.trim().is_empty())?;
    Some(LocalRequest {
        question: prose(&text),
        command: command_of(body),
        explicit: false,
    })
}

/// What leaves the machine when the user returns a result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capture {
    /// Plain text: no control sequence, secrets masked, at most the size limit.
    pub text: String,
    /// True when lines were left out in the middle.
    pub cut: bool,
}

/// Removes ANSI / VT escape sequences and every control but `\n` and `\t`; `\r\n` becomes `\n`.
pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\u{1b}' => match it.peek() {
                // CSI: parameters, then one final byte 0x40..=0x7e
                Some('[') => {
                    it.next();
                    for d in it.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&d) {
                            break;
                        }
                    }
                }
                // OSC / DCS / PM / APC: up to BEL or ST (ESC \)
                Some(']' | 'P' | '^' | '_') => {
                    it.next();
                    while let Some(d) = it.next() {
                        if d == '\u{7}' || (d == '\u{1b}' && it.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {
                    it.next();
                }
            },
            '\r' if it.peek() == Some(&'\n') => {}
            '\n' | '\t' => out.push(c),
            c if c.is_control() || is_format_char(c) => {}
            c => out.push(c),
        }
    }
    out
}

/// Invisible format characters that can reorder or hide text (bidi marks and overrides,
/// zero-width, soft hyphen, BOM, tags); same set as the runner's guard.
fn is_format_char(c: char) -> bool {
    neil_core::text::is_invisible(c)
}

/// Step 5. `screen` is the terminal output since the command started (plain text from the
/// terminal engine; escape sequences are removed again anyway). Redacted, then cut to `max`
/// bytes keeping the first and the last lines. Echo-off input never reaches the screen.
pub fn capture(screen: &str, redactor: &Redactor, max: usize) -> Capture {
    let text = redactor.redact_screen(plain(screen).trim_matches('\n'));
    if text.len() <= max {
        return Capture { text, cut: false };
    }
    let lines: Vec<&str> = text.lines().collect();
    let marker = "\n[… lines left out …]\n";
    let budget = max.saturating_sub(marker.len());
    let (mut head, mut tail) = (vec![], vec![]);
    let (mut used, mut i, mut j) = (0usize, 0usize, lines.len());
    // alternate: first lines, then last lines, while they fit
    while i < j {
        let take_head = head.len() <= tail.len();
        let l = if take_head { lines[i] } else { lines[j - 1] };
        if used + l.len() + 1 > budget {
            break;
        }
        used += l.len() + 1;
        if take_head {
            head.push(l);
            i += 1;
        } else {
            tail.push(l);
            j -= 1;
        }
    }
    tail.reverse();
    let mut text = head.join("\n");
    text.push_str(marker);
    text.push_str(&tail.join("\n"));
    if text.len() > max {
        // one huge line: a plain byte cut on a char boundary
        let mut cut = max;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
    }
    Capture { text, cut: true }
}

/// A way to bring the result back to the cloud session (4.2 step 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// R1: `claude remote-control` serves the checkout; the session runs the command itself.
    RemoteControl,
    /// R2: attach (`claude --cloud`) and paste the result with the guarded `SendCloud` verb.
    Attach,
    /// R3: copy the result and open the session on claude.ai. Always possible.
    Copy,
}

impl Route {
    pub fn key(self) -> &'static str {
        match self {
            Route::RemoteControl => "remote_control",
            Route::Attach => "attach",
            Route::Copy => "copy",
        }
    }
}

/// What this machine and login offer. Unknown means false.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RouteCaps {
    /// `claude remote-control` is available for the login (decision D3).
    pub remote_control: bool,
    /// A local checkout of the session's repository exists (needed to serve a folder).
    pub checkout: bool,
    /// `claude --cloud <id>` attach works for the account.
    pub attach: bool,
    /// The command needs a person at the keyboard (a login, a password): R1 cannot run it.
    pub needs_person: bool,
}

/// Routes in order of preference, each with the one line the card shows ("why this one").
/// [`Route::Copy`] is always last.
pub fn routes(c: RouteCaps) -> Vec<(Route, &'static str)> {
    let mut out = vec![];
    if c.remote_control && c.checkout && !c.needs_person {
        out.push((
            Route::RemoteControl,
            "Serve this folder to the session: it runs the command itself and you approve.",
        ));
    }
    if c.attach {
        out.push((
            Route::Attach,
            "Attached: Neil pastes the result you checked into the session.",
        ));
    }
    if c.remote_control && c.checkout && c.needs_person {
        out.push((
            Route::RemoteControl,
            "Serve this folder after you ran it: the session can then check the result.",
        ));
    }
    out.push((
        Route::Copy,
        "Copy the result and open the session on claude.ai.",
    ));
    out
}

/// A command a person must type: it asks for a login, a password or a one-time code.
pub fn needs_person(command: &str) -> bool {
    let c = command.to_ascii_lowercase();
    [
        "login", "auth", "passwd", "sudo ", "ssh-add", "gpg ", "2fa", "otp", "signin", "sign-in",
    ]
    .iter()
    .any(|w| c.contains(w))
}

/// Step 7 stages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Shown,
    Run,
    Returned(Route),
}

/// Step 7. The event of a stage: kinds `local_request.shown / run / returned`. Lengths and the
/// route only; no question, command or result text.
pub fn record(
    session_id: &SessionId,
    stage: Stage,
    req: &LocalRequest,
    result: Option<&Capture>,
) -> NewEvent {
    let (kind, route) = match stage {
        Stage::Shown => ("local_request.shown", None),
        Stage::Run => ("local_request.run", None),
        Stage::Returned(r) => ("local_request.returned", Some(r.key())),
    };
    NewEvent {
        session_id: session_id.clone(),
        kind: kind.into(),
        data: json!({
            "explicit": req.explicit,
            "question_len": req.question.chars().count(),
            "command_len": req.command.len(),
            "command_lines": req.command.lines().count(),
            "result_len": result.map(|c| c.text.len()),
            "result_cut": result.map(|c| c.cut),
            "route": route,
        }),
    }
}

// ---------------------------------------------------------------------------------------------
// Handoff both ways (docs/design/tui/11-strategy-r2.md S4).
//
// Local to cloud: read-only checks ([`to_cloud_checks`]), a brief assembled without a model
// ([`brief`]), then a cloud session on the pushed branch. Neil never pushes, commits, stashes
// or fetches here: when the branch is not pushed the session is asked to ([`ASK_PUSH`]).
// Cloud to local: [`crate::branch_here::local_route`] says in words where the work will land
// before the user presses one key.
// ---------------------------------------------------------------------------------------------

/// The read-only git argv shapes the checks run, in order (`<b>` is the branch). Every one runs
/// with `GIT_OPTIONAL_LOCKS=0` and `--no-optional-locks`: nothing in the repository or its
/// `.git` changes (H14; `tests/handoff.rs` hashes the tree before and after).
pub const READ_SHAPES: &[&[&str]] = &[
    &["symbolic-ref", "--quiet", "--short", "HEAD"],
    &["config", "--get", "remote.origin.url"],
    &["status", "--porcelain=v1", "--untracked-files=normal"],
    &[
        "rev-parse",
        "--verify",
        "--quiet",
        "refs/remotes/origin/<b>",
    ],
    &[
        "rev-list",
        "--left-right",
        "--count",
        "HEAD...refs/remotes/origin/<b>",
    ],
];

/// The prompt "ask the session to commit and push" sends to the local session. The user sees
/// it in the session's pane; the session does the write with its own tools and login.
pub const ASK_PUSH: &str = "Please commit your current work on this branch and push the \
     branch to origin, so a cloud session can continue from it. Do not force-push.";

/// Most characters of the last prompt quoted in a brief.
pub const MAX_BRIEF_PROMPT: usize = 600;

/// How a check stands. `Unknown`: git could not say (no git, timeout); the start is refused
/// like a failure, with a line that says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    Pass,
    Fail,
    Unknown,
}

/// What one check is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckKind {
    /// The repository is a GitHub one the session's profile may use in the cloud.
    Repo,
    /// No uncommitted change (tracked or untracked).
    Clean,
    /// The branch exists on origin and holds every local commit.
    Pushed,
    /// The local branch is not behind origin (as of the last fetch; Neil does not fetch).
    NotBehind,
}

/// The fix a failing check offers on the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixAction {
    /// Send [`ASK_PUSH`] to the local session.
    AskPush,
    /// Copy the brief (the user starts the cloud session by hand).
    CopyBrief,
    /// Nothing Neil can do: the line says what the user does.
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub kind: CheckKind,
    pub state: CheckState,
    /// What was checked, in words ("Tree clean", "2 changed files").
    pub line: String,
    /// What to do when it fails (empty when it passes).
    pub fix: String,
    pub action: FixAction,
}

impl Check {
    pub fn ok(&self) -> bool {
        self.state == CheckState::Pass
    }
    /// `✓`, `✗` or `?` (never colour alone).
    pub fn glyph(&self) -> &'static str {
        match self.state {
            CheckState::Pass => "✓",
            CheckState::Fail => "✗",
            CheckState::Unknown => "?",
        }
    }
}

/// What the read-only git reads found in a folder. `None`: git could not say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitFacts {
    pub branch: Option<String>,
    /// `owner/name` of origin when it is a GitHub remote.
    pub repo: Option<String>,
    /// Changed or untracked files.
    pub changed: Option<usize>,
    /// `refs/remotes/origin/<branch>` exists (as of the last fetch).
    pub on_origin: Option<bool>,
    /// Commits only here / only on origin.
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
}

/// Deadline of one read.
const READ_T: std::time::Duration = std::time::Duration::from_secs(10);

/// `git -C dir <args>` read-only: optional locks off, no prompt, a deadline. BLOCKS.
fn read_git(dir: &std::path::Path, args: &[&str]) -> Result<String, String> {
    let mut child = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .arg("--no-optional-locks")
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("git: {e}"))?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(st) => {
                let mut s = String::new();
                if let Some(o) = child.stdout.as_mut() {
                    let _ = std::io::Read::read_to_string(o, &mut s);
                }
                return if st.success() { Ok(s) } else { Err(s) };
            }
            None if start.elapsed() > READ_T => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("git took too long".into());
            }
            None => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    }
}

/// Fills `<b>` of a [`READ_SHAPES`] entry.
fn shape(i: usize, branch: &str) -> Vec<String> {
    READ_SHAPES[i]
        .iter()
        .map(|a| a.replace("<b>", branch))
        .collect()
}

fn run_shape(dir: &std::path::Path, i: usize, branch: &str) -> Result<String, String> {
    let argv = shape(i, branch);
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    read_git(dir, &refs)
}

/// Reads [`GitFacts`] of `dir` with [`READ_SHAPES`] only. BLOCKS: a job thread.
pub fn read_facts(dir: &std::path::Path) -> GitFacts {
    let mut f = GitFacts::default();
    let Ok(b) = run_shape(dir, 0, "") else {
        // Detached or not a repository: still say whether the tree is clean.
        f.changed = run_shape(dir, 2, "").ok().map(|s| s.lines().count());
        return f;
    };
    let b = b.trim().to_string();
    if !crate::cloud_follow::branch_ok(&b) {
        return f;
    }
    f.repo = run_shape(dir, 1, "")
        .ok()
        .and_then(|u| neil_core::checkout::parse_remote(&u))
        .map(|(_, o, n)| format!("{o}/{n}"));
    f.changed = run_shape(dir, 2, &b).ok().map(|s| s.lines().count());
    // `rev-parse --verify --quiet` exits 1 (no output) for a missing ref: that is an answer.
    f.on_origin = match run_shape(dir, 3, &b) {
        Ok(_) => Some(true),
        Err(out) if out.trim().is_empty() => Some(false),
        Err(_) => None,
    };
    if f.on_origin == Some(true)
        && let Ok(c) = run_shape(dir, 4, &b)
    {
        let mut it = c.split_whitespace().map(|n| n.parse::<u32>().ok());
        f.ahead = it.next().flatten();
        f.behind = it.next().flatten();
    }
    f.branch = Some(b);
    f
}

/// The checks of [`GitFacts`]. `allowed`: may the session's profile use `repo` in the cloud.
/// Pure.
pub fn checks_of(f: &GitFacts, allowed: &dyn Fn(&str) -> bool) -> Vec<Check> {
    use CheckState::*;
    let c = |kind, state, line: String, fix: &str, action| Check {
        kind,
        state,
        line,
        fix: if state == Pass {
            String::new()
        } else {
            fix.to_string()
        },
        action: if state == Pass {
            FixAction::None
        } else {
            action
        },
    };
    let mut v = vec![];
    v.push(match &f.repo {
        Some(r) if allowed(r) => c(
            CheckKind::Repo,
            Pass,
            format!("Repository {r} allowed in the cloud"),
            "",
            FixAction::None,
        ),
        Some(r) => c(
            CheckKind::Repo,
            Fail,
            format!("Repository {r} is not in this profile's cloud scope"),
            "Add it to the profile's cloud_scope in Settings, or copy the brief",
            FixAction::CopyBrief,
        ),
        None => c(
            CheckKind::Repo,
            Unknown,
            "No GitHub remote named origin".into(),
            "A cloud session needs the repository on GitHub; copy the brief",
            FixAction::CopyBrief,
        ),
    });
    v.push(match f.changed {
        Some(0) => c(
            CheckKind::Clean,
            Pass,
            "Tree clean".into(),
            "",
            FixAction::None,
        ),
        Some(n) => c(
            CheckKind::Clean,
            Fail,
            format!(
                "{n} changed file{} not committed",
                if n == 1 { "" } else { "s" }
            ),
            "Ask the session to commit and push",
            FixAction::AskPush,
        ),
        None => c(
            CheckKind::Clean,
            Unknown,
            "Git could not read the tree".into(),
            "Check the folder in a terminal",
            FixAction::None,
        ),
    });
    let branch = f.branch.as_deref().unwrap_or("");
    v.push(match (f.branch.is_some(), f.on_origin, f.ahead) {
        (false, ..) => c(
            CheckKind::Pushed,
            Unknown,
            "Not on a branch (detached HEAD)".into(),
            "Ask the session to create a branch, commit and push",
            FixAction::AskPush,
        ),
        (true, Some(true), Some(0)) => c(
            CheckKind::Pushed,
            Pass,
            format!("Branch {branch} pushed"),
            "",
            FixAction::None,
        ),
        (true, Some(true), Some(n)) => c(
            CheckKind::Pushed,
            Fail,
            format!("Branch {branch}: {n} commit{} not pushed", plural(n)),
            "Ask the session to push",
            FixAction::AskPush,
        ),
        (true, Some(false), _) => c(
            CheckKind::Pushed,
            Fail,
            format!("Branch {branch} is not on origin"),
            "Ask the session to push the branch",
            FixAction::AskPush,
        ),
        _ => c(
            CheckKind::Pushed,
            Unknown,
            format!("Git could not compare {branch} with origin"),
            "Check the branch in a terminal",
            FixAction::None,
        ),
    });
    v.push(match (f.on_origin, f.behind) {
        (Some(true), Some(0)) => c(
            CheckKind::NotBehind,
            Pass,
            "Not behind origin (as of the last fetch)".into(),
            "",
            FixAction::None,
        ),
        (Some(true), Some(n)) => c(
            CheckKind::NotBehind,
            Fail,
            format!("{n} commit{} on origin not here", plural(n)),
            "Ask the session to pull and push, or copy the brief",
            FixAction::AskPush,
        ),
        _ => c(
            CheckKind::NotBehind,
            Unknown,
            "Behind origin: not known until the branch is on origin".into(),
            "Ask the session to push the branch",
            FixAction::AskPush,
        ),
    });
    v
}

fn plural(n: u32) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// The local-to-cloud checks of `dir` (read-only, BLOCKS: a job thread).
pub fn to_cloud_checks(dir: &std::path::Path, allowed: &dyn Fn(&str) -> bool) -> Vec<Check> {
    checks_of(&read_facts(dir), allowed)
}

/// All checks pass: the brief form opens.
pub fn all_pass(checks: &[Check]) -> bool {
    !checks.is_empty() && checks.iter().all(Check::ok)
}

/// What a brief is made of. No model is called (H15).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BriefInput {
    pub title: String,
    pub repo: Option<String>,
    pub branch: Option<String>,
    /// The last prompt the user typed in the session (redacted by [`brief`]).
    pub last_prompt: Option<String>,
    /// One line per check (`✓ Tree clean`).
    pub status: Vec<String>,
}

/// The brief of a local session for its cloud continuation: title, branch, last prompt and the
/// check lines. Secrets are masked. The user edits it before the start.
pub fn brief(b: &BriefInput) -> String {
    let r = Redactor::default();
    let mut s = format!("Continue the work of the local session \"{}\".\n", b.title);
    if let Some(repo) = &b.repo {
        s.push_str(&format!("Repository: {repo}\n"));
    }
    if let Some(br) = &b.branch {
        s.push_str(&format!(
            "Branch: {br} (check it out and continue there; it holds the pushed work)\n"
        ));
    }
    if let Some(p) = b.last_prompt.as_deref().filter(|p| !p.trim().is_empty()) {
        let p = neil_core::cloud_api::clean_text(&r.redact(p), MAX_BRIEF_PROMPT);
        s.push_str(&format!("Last request: {p}\n"));
    }
    if !b.status.is_empty() {
        s.push_str("State at handoff:\n");
        for l in &b.status {
            s.push_str(&format!("- {l}\n"));
        }
    }
    s
}

/// The text of the last real user prompt of a claude transcript (JSONL), unredacted, cut to
/// [`MAX_BRIEF_PROMPT`] characters. Tool results, meta, sub-agent and wrapper lines are skipped.
pub fn last_prompt(r: impl std::io::BufRead) -> Option<String> {
    let mut last = None;
    for line in r.split(b'\n').map_while(Result::ok) {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&line) else {
            continue;
        };
        if v.get("type").and_then(|t| t.as_str()) != Some("user")
            || v.get("isMeta").and_then(|t| t.as_bool()) == Some(true)
            || v.get("isSidechain").and_then(|t| t.as_bool()) == Some(true)
        {
            continue;
        }
        let text = match v.pointer("/message/content") {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(serde_json::Value::Array(a)) => a
                .iter()
                .find_map(|p| {
                    (p.get("type")?.as_str()? == "text")
                        .then(|| p.get("text")?.as_str().map(String::from))?
                })
                .unwrap_or_default(),
            _ => continue,
        };
        let t = text.trim();
        if t.is_empty() || t.starts_with('<') || t.starts_with("Caveat:") {
            continue;
        }
        last = Some(t.chars().take(MAX_BRIEF_PROMPT).collect());
    }
    last
}

/// The link kind of a handoff (`links` row: the cloud session is the child of the local one).
pub const LINK_KIND: &str = "handoff";

/// One handoff link as the lanes show it: the local and the cloud session (Neil ids).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub local: SessionId,
    pub cloud: SessionId,
}

/// The handoff links among `rows` (`links` rows: child first).
pub fn links_of(rows: &[neil_storage::LinkRow]) -> Vec<Link> {
    rows.iter()
        .filter(|l| l.kind == LINK_KIND)
        .filter_map(|l| {
            Some(Link {
                cloud: l.local_session_id.parse().ok()?,
                local: l.other_id.parse().ok()?,
            })
        })
        .collect()
}

impl crate::Orchestrator {
    /// Starts a cloud session that continues local session `local` on its pushed branch with
    /// `brief` as the task, and links both rows. The checks run again first (read-only): a
    /// branch that is not pushed is refused, Neil never pushes. Returns the new session.
    pub async fn handoff_to_cloud(
        &self,
        local: &SessionId,
        brief: &str,
        allowed: Box<dyn Fn(&str) -> bool + Send>,
    ) -> Result<SessionId, crate::OrchError> {
        use crate::OrchError;
        let row = self.d.db.get_session(local)?;
        if row.location != neil_core::Location::Local.as_str() {
            return Err(OrchError::NotResumable(
                "only a local session continues in the cloud".into(),
            ));
        }
        let dir = row
            .work_dir
            .clone()
            .map(std::path::PathBuf::from)
            .ok_or_else(|| OrchError::NotResumable("the session has no folder".into()))?;
        let d2 = dir.clone();
        let facts = tokio::task::spawn_blocking(move || read_facts(&d2))
            .await
            .map_err(|e| OrchError::NotResumable(e.to_string()))?;
        if let Some(c) = checks_of(&facts, &*allowed).into_iter().find(|c| !c.ok()) {
            return Err(OrchError::NotResumable(format!("{}: {}", c.line, c.fix)));
        }
        let repo = facts.repo.as_deref().and_then(|r| r.parse().ok());
        let req = crate::SpawnRequest {
            repo,
            task: brief.trim().to_string(),
            title: Some(format!("{} (cloud)", row.title)),
            profile: Some(row.profile.clone()),
            location: Some(neil_core::Location::Cloud),
            dir: Some(dir),
            ..Default::default()
        };
        let new = self.spawn(req).await?;
        let now = self.d.clock.now();
        let _ = self
            .d
            .db
            .add_link(new.as_str(), local.as_str(), LINK_KIND, now);
        self.emit(
            local,
            "session.handoff_cloud",
            json!({"cloud": new.as_str(), "brief_len": brief.len()}),
        )
        .await;
        Ok(new)
    }

    /// Sends [`ASK_PUSH`] to local session `id` as a line the user sees in its pane.
    pub async fn handoff_ask_push(&self, id: &SessionId) -> Result<(), crate::OrchError> {
        let g = self.issue_guard(id).ok_or(crate::OrchError::NotRunning)?;
        self.send_line(g, ASK_PUSH, neil_board::Surface::Local)
            .await
    }

    /// The handoff links Neil recorded (its own database only).
    pub fn handoff_links(&self) -> Vec<Link> {
        links_of(&self.d.db.links_all().unwrap_or_default())
    }

    /// Continues cloud session `id` on this machine: `teleport` (the conversation comes here;
    /// [`crate::branch_here`] picks this folder or a worktree), else a new local session
    /// alongside on its own branch. Returns the session that now runs here.
    pub async fn handoff_to_local(
        &self,
        id: &SessionId,
        teleport: bool,
    ) -> Result<SessionId, crate::OrchError> {
        if teleport {
            self.follow_cloud(id, crate::CloudFollow::Teleport).await?;
            return Ok(id.clone());
        }
        let branch = self.session_branch(id).ok_or_else(|| {
            crate::OrchError::NotResumable(
                "Neil has not seen the branch of this cloud session yet".into(),
            )
        })?;
        self.alongside(id, &branch).await
    }

    /// Where cloud session `id` would land on this machine, read-only (`None`: no checkout or
    /// no branch known; the line says why). BLOCKS: a job thread.
    pub fn handoff_local_route(
        &self,
        id: &SessionId,
    ) -> Result<crate::branch_here::LocalRoute, String> {
        let row = self.d.db.get_session(id).map_err(|e| e.to_string())?;
        crate::cloud_follow::followable_id(&row)?;
        let branch = self
            .session_branch(id)
            .ok_or("Neil has not seen the branch of this cloud session yet")?;
        let dir = self
            .checkout_ctx()
            .row(&row)
            .ok_or_else(|| crate::cloud_follow::no_checkout_why(&row))?;
        Ok(crate::branch_here::local_route(&dir, &branch))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::cloud_api::TranscriptEntry;

    #[test]
    fn plain_drops_bidi_and_zero_width_characters() {
        assert_eq!(
            plain("a\u{202E}b\u{200B}c\u{FEFF}d\u{2066}e\u{E0041}"),
            "abcde"
        );
    }

    fn page(text: &str) -> TranscriptPage {
        TranscriptPage {
            entries: vec![
                TranscriptEntry {
                    kind: "user".into(),
                    text: "```neil-run\nnot me\n```".into(),
                    ..Default::default()
                },
                TranscriptEntry {
                    kind: "assistant".into(),
                    text: text.into(),
                    ..Default::default()
                },
            ],
            next_cursor: None,
        }
    }

    #[test]
    fn explicit_block() {
        let r = classify(&page(
            "I need your npm token state.\n```neil-run\n$ npm login\nnpm whoami\n```\nTell me the output.",
        ))
        .unwrap();
        assert!(r.explicit);
        assert_eq!(r.command, "npm login\nnpm whoami");
        assert_eq!(
            r.question,
            "I need your npm token state. Tell me the output."
        );
    }

    #[test]
    fn shell_block_needs_local_words() {
        let r = classify(&page(
            "Please run this on your machine:\n```bash\nnpm login\n```",
        ))
        .unwrap();
        assert!(!r.explicit);
        assert_eq!(r.command, "npm login");
        // a code block with no local words is just an answer
        assert!(classify(&page("Here is the fix:\n```sh\ncargo test\n```")).is_none());
        // local words, but only a rust block
        assert!(classify(&page("Run it locally:\n```rust\nfn main(){}\n```")).is_none());
        // unclosed fence
        assert!(classify(&page("Run it locally:\n```sh\nnpm login")).is_none());
        assert!(classify(&page("```neil-run\n\n```")).is_none());
        assert!(classify(&TranscriptPage::default()).is_none());
    }

    #[test]
    fn command_text_is_redacted_at_ingestion() {
        neil_runner::register_secret("hunter2-registered-value");
        let r = classify(&page(
            "Run on your machine, token=abc123def456:\n```neil-run\n$ curl -H 'Authorization: Bearer abcDEF123' \
             https://x --token=s3cr3tvalue && gh auth login ghp_abcdefghijklmnop1234 hunter2-registered-value\n```",
        ))
        .unwrap();
        for raw in [
            "abcDEF123",
            "s3cr3tvalue",
            "ghp_abcdefghij",
            "hunter2-registered",
            "abc123def456",
        ] {
            assert!(
                !r.command.contains(raw) && !r.question.contains(raw),
                "{raw}"
            );
        }
        assert!(r.command.contains("[REDACTED]"));
        let e = record(&SessionId::new(), Stage::Shown, &r, None);
        assert!(!e.data.to_string().contains("s3cr3t"));
    }

    #[test]
    fn command_is_cut_on_a_char_boundary() {
        let body = "é".repeat(MAX_COMMAND);
        let r = classify(&page(&format!("```neil-run\n{body}\n```"))).unwrap();
        assert!(r.command.len() <= MAX_COMMAND && r.command.len() >= MAX_COMMAND - 1);
    }

    #[test]
    fn plain_strips_sequences() {
        assert_eq!(
            plain(
                "\u{1b}[1;31mred\u{1b}[0m\r\n\u{1b}]0;title\u{7}ok\u{1b}]8;;http://x\u{1b}\\l\u{8}\tz"
            ),
            "red\nokl\tz"
        );
    }

    #[test]
    fn capture_redacts_and_keeps_head_and_tail() {
        let r = Redactor::default();
        let c = capture(
            "token ghp_0123456789abcdefghijABCDEFGHIJ012345\n",
            &r,
            MAX_CAPTURE,
        );
        assert!(!c.cut && !c.text.contains("ghp_0123456789"));
        let long: String = (0..2000).map(|i| format!("line {i}\n")).collect();
        let c = capture(&long, &r, 400);
        assert!(c.cut && c.text.len() <= 400);
        assert!(c.text.starts_with("line 0\nline 1"));
        assert!(c.text.ends_with("line 1999"));
        assert!(c.text.contains("lines left out"));
        let c = capture(&"x".repeat(1000), &r, 100);
        assert!(c.cut && c.text.len() <= 100);
    }

    #[test]
    fn route_order() {
        let all = RouteCaps {
            remote_control: true,
            checkout: true,
            attach: true,
            needs_person: false,
        };
        let keys = |c| routes(c).into_iter().map(|(r, _)| r).collect::<Vec<_>>();
        assert_eq!(
            keys(all),
            [Route::RemoteControl, Route::Attach, Route::Copy]
        );
        let person = RouteCaps {
            needs_person: true,
            ..all
        };
        assert_eq!(
            keys(person),
            [Route::Attach, Route::RemoteControl, Route::Copy]
        );
        assert_eq!(keys(RouteCaps::default()), [Route::Copy]);
        let no_checkout = RouteCaps {
            checkout: false,
            attach: false,
            ..all
        };
        assert_eq!(keys(no_checkout), [Route::Copy]);
        assert!(needs_person("npm login") && !needs_person("cargo test"));
    }

    #[test]
    fn record_has_lengths_only() {
        let id = SessionId::new();
        let req = LocalRequest {
            question: "SECRET QUESTION".into(),
            command: "npm login --token SECRET".into(),
            explicit: true,
        };
        let cap = Capture {
            text: "SECRET RESULT".into(),
            cut: false,
        };
        let e = record(&id, Stage::Returned(Route::Copy), &req, Some(&cap));
        assert_eq!(e.kind, "local_request.returned");
        let j = e.data.to_string();
        assert!(!j.contains("SECRET"), "{j}");
        assert_eq!(e.data["route"], "copy");
        assert_eq!(e.data["result_len"], 13);
        let e = record(&id, Stage::Shown, &req, None);
        assert_eq!(e.kind, "local_request.shown");
        assert!(e.data["result_len"].is_null());
        assert_eq!(
            record(&id, Stage::Run, &req, None).kind,
            "local_request.run"
        );
    }
}
