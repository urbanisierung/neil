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
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

/// Step 5. `screen` is the terminal output since the command started (plain text from the
/// terminal engine; escape sequences are removed again anyway). Redacted, then cut to `max`
/// bytes keeping the first and the last lines. Echo-off input never reaches the screen.
pub fn capture(screen: &str, redactor: &Redactor, max: usize) -> Capture {
    let text = redactor.redact(plain(screen).trim_matches('\n'));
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
