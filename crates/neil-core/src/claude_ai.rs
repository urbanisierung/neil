//! The only place claude.ai URLs are built or read. Host is fixed to `claude.ai`; a
//! session id is `session_` or `cse_` + 8..=184 of `[A-Za-z0-9_-]` (claude's own id check
//! is `^(?:session_|cse_)[A-Za-z0-9_-]{1,184}$`), nothing else is accepted.

/// The only host Neil ever sends to the browser for claude.ai jump points.
pub const HOST: &str = "claude.ai";
/// The two spellings of a cloud session id (`cse_…` is the same session's code-session id;
/// claude puts either in a `claude.ai/code/<id>` URL).
const PREFIXES: [&str; 2] = ["session_", "cse_"];

/// A character of a session id after its prefix.
pub fn session_id_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// `session_` or `cse_`, then 8..=184 of `[A-Za-z0-9_-]`.
pub fn valid_session_id(s: &str) -> bool {
    PREFIXES.iter().any(|p| {
        s.strip_prefix(p).is_some_and(|rest| {
            (8..=184).contains(&rest.len()) && rest.chars().all(session_id_char)
        })
    })
}

/// `https://claude.ai/code/<session id>`, or `None` for anything that is not a valid id.
pub fn session_url(cloud_session_id: &str) -> Option<String> {
    valid_session_id(cloud_session_id).then(|| format!("https://{HOST}/code/{cloud_session_id}"))
}

/// `https://claude.ai/code` — the session list of whoever is signed in to the browser.
pub fn home_url() -> String {
    format!("https://{HOST}/code")
}

/// `https://claude.ai/code/routines/<trigger id>`, `None` for an id that is not valid
/// ([`crate::cloud_routines::valid_trigger_id`]).
pub fn routine_url(trigger_id: &str) -> Option<String> {
    crate::cloud_routines::valid_trigger_id(trigger_id)
        .then(|| format!("https://{HOST}/code/routines/{trigger_id}"))
}

/// Longest prompt a pre-filled link carries (bytes, before encoding).
pub const PROMPT_MAX: usize = 2_000;

fn pct(out: &mut String, s: &str) {
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
}

fn slug_ok(s: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && p != "."
            && p != ".."
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    };
    s.split_once('/').is_some_and(|(o, n)| part(o) && part(n))
}

fn env_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 100 && s.chars().all(session_id_char)
}

/// `https://claude.ai/code?prompt=…&repositories=a/b,c/d&environment=…` for a new session.
/// Carries only the prompt, the repository slugs and the environment id (all percent-encoded).
/// `None` for an empty or over-long prompt, no repository, a bad slug or a bad environment id.
pub fn new_session_url(prompt: &str, repos: &[&str], env: Option<&str>) -> Option<String> {
    if prompt.trim().is_empty() || prompt.len() > PROMPT_MAX || repos.is_empty() {
        return None;
    }
    if !repos.iter().all(|r| slug_ok(r)) || env.is_some_and(|e| !env_ok(e)) {
        return None;
    }
    let mut u = format!("https://{HOST}/code?prompt=");
    pct(&mut u, prompt);
    u.push_str("&repositories=");
    for (i, r) in repos.iter().enumerate() {
        if i > 0 {
            u.push_str("%2C");
        }
        pct(&mut u, r);
    }
    if let Some(e) = env {
        u.push_str("&environment=");
        pct(&mut u, e);
    }
    Some(u)
}

/// Longest project link accepted.
const PROJECT_URL_MAX: usize = 200;

/// A Claude Code project link the user declared (`[[project]] url`): exactly
/// `https://claude.ai/code/<segment>[/<segment>[/<segment>]]` with segments of
/// `[A-Za-z0-9_.-]` (never `.` or `..`). No user, port, query or fragment. Neil never reads
/// the page; the link is only handed to the browser. Returns the reason when it is not one.
pub fn check_project_url(u: &str) -> Result<(), String> {
    let prefix = format!("https://{HOST}/code/");
    let Some(path) = u.strip_prefix(&prefix) else {
        return Err(format!(
            "must be a https://{HOST}/code/... link (https and host {HOST} only)"
        ));
    };
    if u.len() > PROJECT_URL_MAX {
        return Err(format!("must be at most {PROJECT_URL_MAX} characters"));
    }
    let segs: Vec<&str> = path.split('/').collect();
    let seg_ok = |s: &&str| {
        !s.is_empty()
            && *s != "."
            && *s != ".."
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    };
    if segs.len() > 3 || !segs.iter().all(seg_ok) {
        return Err(
            "the part after /code/ must be 1-3 names of letters, digits, `_ - .` (no query, fragment, port or user)"
                .into(),
        );
    }
    Ok(())
}

/// The declared project link as it may be opened, `None` when [`check_project_url`] fails.
pub fn project_url(u: &str) -> Option<String> {
    let u = u.trim();
    check_project_url(u).ok().map(|()| u.to_string())
}

/// True only for URLs this module builds (exact scheme + host, `/code`, `/code/<id>` or
/// `/code/routines/<trigger id>`). A declared project link is checked by
/// [`check_project_url`] instead.
pub fn is_claude_ai_url(u: &str) -> bool {
    u == home_url()
        || u.strip_prefix(&format!("https://{HOST}/code/routines/"))
            .is_some_and(crate::cloud_routines::valid_trigger_id)
        || u.strip_prefix(&format!("https://{HOST}/code/"))
            .is_some_and(valid_session_id)
}

/// First `claude.ai/code/session_…` (or `cse_…`) id in terminal text (what `claude --cloud` prints).
/// The scan is literal: `https://claude.ai/code/` (or without scheme) followed by an id;
/// a lookalike host (`claude.ai.evil`, `xclaude.ai`) does not match.
pub fn find_session_id(text: &str) -> Option<String> {
    find_session_ids(text).into_iter().next()
}

/// Every id [`find_session_id`] would accept, in screen order.
pub fn find_session_ids(text: &str) -> Vec<String> {
    let needle = "claude.ai/code/";
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = text[from..].find(needle) {
        let at = from + i;
        from = at + needle.len();
        let before = &text[..at];
        let host_ok = before.is_empty()
            || before.ends_with("https://")
            || before.ends_with(|c: char| c.is_whitespace() || "([<\"'".contains(c));
        if !host_ok {
            continue;
        }
        let id: String = text[from..]
            .chars()
            .take_while(|c| session_id_char(*c))
            .collect();
        if valid_session_id(&id) {
            out.push(id);
        }
    }
    out
}

/// The session ids named by whole `https://claude.ai/code/<session id>` links in pasted text,
/// first mention first, each once. Strict: the scheme is `https://` and the host is exactly
/// `claude.ai`; the id is a valid session id and ends the path (a `?query` or `#fragment` is
/// dropped, anything else after it, such as `/more`, rejects the link). A project link
/// (`/code/proj_…`), a routine link, a lookalike host and a link without a scheme give none.
pub fn session_links_in(text: &str) -> Vec<String> {
    let needle = format!("https://{HOST}/code/");
    let mut out: Vec<String> = vec![];
    let mut from = 0;
    while let Some(i) = text[from..].find(&needle) {
        let at = from + i;
        from = at + needle.len();
        // `xhttps://claude.ai/…` is not a link: the scheme starts at a word edge.
        if text[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '/'))
        {
            continue;
        }
        let rest = &text[from..];
        let id: String = rest.chars().take_while(|c| session_id_char(*c)).collect();
        if !valid_session_id(&id) {
            continue;
        }
        let ends = match rest[id.len()..].chars().next() {
            None => true,
            Some(c) => c.is_whitespace() || "?#.,;:!)]}>\"'".contains(c),
        };
        // `…/session_x.evil` is not the id `session_x`: a dot must end the sentence.
        let dot_ok = !rest[id.len()..].starts_with('.')
            || rest[id.len() + 1..]
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || "\"')]>".contains(c));
        if ends && dot_ok && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// The session's own id on `screen`: the first one that is not in `ignore` (ids the task
/// prompt itself contains — Claude Code echoes the prompt, so those are not this session's).
pub fn own_session_id(screen: &str, ignore: &[String]) -> Option<String> {
    find_session_ids(screen)
        .into_iter()
        .find(|id| !ignore.contains(id))
}

#[cfg(test)]
mod tests {

    #[test]
    fn new_session_url_encodes_and_limits() {
        let u = new_session_url(
            "fix #1 & más",
            &["acme/widgets", "acme/shared"],
            Some("env_demo"),
        );
        assert_eq!(
            u.as_deref(),
            Some(
                "https://claude.ai/code?prompt=fix%20%231%20%26%20m%C3%A1s&repositories=acme%2Fwidgets%2Cacme%2Fshared&environment=env_demo"
            )
        );
        let u = new_session_url("x", &["acme/widgets"], None).unwrap();
        assert!(!u.contains("environment"));
        assert!(new_session_url("", &["acme/widgets"], None).is_none());
        assert!(new_session_url("x", &[], None).is_none());
        assert!(new_session_url("x", &["acme"], None).is_none());
        assert!(new_session_url("x", &["a/b?c"], None).is_none());
        assert!(new_session_url("x", &["../b"], None).is_none());
        assert!(new_session_url("x", &["acme/widgets"], Some("e&x=1")).is_none());
        assert!(new_session_url(&"a".repeat(PROMPT_MAX + 1), &["acme/widgets"], None).is_none());
        // nothing but the three keys can appear
        let u = new_session_url("a=b&c=d", &["acme/widgets"], Some("env_demo")).unwrap();
        assert_eq!(u.matches('&').count(), 2);
    }
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(
            session_url("session_01SsFUkfhNRaQmag9QMe76EK").as_deref(),
            Some("https://claude.ai/code/session_01SsFUkfhNRaQmag9QMe76EK")
        );
        for bad in [
            "",
            "session_",
            "session_short",
            "session_abc/../../x",
            "session_abcdefgh?x=1",
            "session_abcdefgh#f",
            "x_abcdefghij",
            "session_abcdefgh@evil.com",
            "session_abcdéfghij",
        ] {
            assert_eq!(session_url(bad), None, "{bad}");
        }
        assert!(session_url(&format!("session_{}", "a".repeat(185))).is_none());
        assert!(session_url(&format!("session_{}", "a".repeat(184))).is_some());
        // claude's ids: `(session_|cse_)[A-Za-z0-9_-]+`
        for good in [
            "session_01Ab-Cd_Ef",
            "cse_01SsFUkeNETUMDN2RFu9u6YA",
            "cse_01Ab-Cd_Ef",
        ] {
            assert_eq!(
                session_url(good),
                Some(format!("https://claude.ai/code/{good}")),
                "{good}"
            );
            assert!(is_claude_ai_url(&format!("https://claude.ai/code/{good}")));
        }
        for bad in [
            "cse_short",
            "cse_abc.defghij",
            "csex_abcdefgh",
            "cse_abcdefg h",
        ] {
            assert_eq!(session_url(bad), None, "{bad}");
        }
        assert_eq!(home_url(), "https://claude.ai/code");
        assert!(is_claude_ai_url(&home_url()));
        assert!(is_claude_ai_url("https://claude.ai/code/session_abcdefgh"));
        assert!(!is_claude_ai_url(
            "https://claude.ai.evil/code/session_abcdefgh"
        ));
        assert!(!is_claude_ai_url("http://claude.ai/code"));
        assert!(!is_claude_ai_url(
            "https://claude.ai/code/session_abcdefgh/x"
        ));
    }

    #[test]
    fn finds_ids_in_terminal_text() {
        let t = "  View at: https://claude.ai/code/session_01AbCdEfGh123  \n";
        assert_eq!(find_session_id(t).as_deref(), Some("session_01AbCdEfGh123"));
        assert_eq!(
            find_session_id("open claude.ai/code/session_abcdefgh.").as_deref(),
            Some("session_abcdefgh")
        );
        assert_eq!(
            find_session_id("https://xclaude.ai/code/session_abcdefgh"),
            None
        );
        assert_eq!(
            find_session_id("https://evil.com/claude.ai/code/session_abcdefgh"),
            None
        );
        assert_eq!(find_session_id("claude.ai/code/session_ab"), None);
        assert_eq!(
            find_session_id("at https://claude.ai/code/session_01Ab-Cd_Ef.").as_deref(),
            Some("session_01Ab-Cd_Ef")
        );
        assert_eq!(
            find_session_id("(claude.ai/code/cse_01AbCdEfGh)").as_deref(),
            Some("cse_01AbCdEfGh")
        );
        assert_eq!(
            find_session_id(
                "evil.claude.ai/code/session_aaaaaaaa https://claude.ai/code/session_bbbbbbbb"
            )
            .as_deref(),
            Some("session_bbbbbbbb")
        );
        let ignore = vec!["session_aaaaaaaa".to_string()];
        assert_eq!(
            own_session_id(
                "> continue https://claude.ai/code/session_aaaaaaaa\nhttps://claude.ai/code/session_bbbbbbbb",
                &ignore
            )
            .as_deref(),
            Some("session_bbbbbbbb")
        );
        assert_eq!(
            own_session_id("claude.ai/code/session_aaaaaaaa", &ignore),
            None
        );
    }

    #[test]
    fn pasted_session_links_are_strict() {
        let a = "session_01SsFUkfhNRaQmag9QMe76EK";
        let b = "cse_0123456789abcdef";
        let ok = |t: &str| session_links_in(t);
        assert_eq!(ok(&format!("see https://claude.ai/code/{a}")), [a]);
        assert_eq!(
            ok(&format!("(https://claude.ai/code/{a}?from=cli&m=0)")),
            [a]
        );
        assert_eq!(ok(&format!("https://claude.ai/code/{a}#top, and {a}")), [a]);
        assert_eq!(
            ok(&format!(
                "https://claude.ai/code/{a}.\nhttps://claude.ai/code/{b}\n"
            )),
            [a, b]
        );
        assert_eq!(
            ok(&format!(
                "https://claude.ai/code/{a} https://claude.ai/code/{a}"
            )),
            [a]
        );
        for bad in [
            format!("claude.ai/code/{a}"),
            format!("http://claude.ai/code/{a}"),
            format!("https://claude.ai.evil.com/code/{a}"),
            format!("https://xclaude.ai/code/{a}"),
            format!("xhttps://claude.ai/code/{a}"),
            format!("https://user@claude.ai/code/{a}"),
            format!("https://claude.ai:8443/code/{a}"),
            format!("https://claude.ai/code/{a}/extra"),
            format!("https://claude.ai/code/{a}.evil"),
            "https://claude.ai/code/proj_acme_widgets".to_string(),
            "https://claude.ai/code/routines/trig_01abcdefgh".to_string(),
            "https://claude.ai/code/session_short".to_string(),
            "https://claude.ai/code/".to_string(),
            String::new(),
        ] {
            assert!(ok(&bad).is_empty(), "{bad:?}");
        }
    }
}
