//! The only place claude.ai URLs are built or read. Host is fixed to `claude.ai`; a
//! session id is `session_` + 8..=64 ASCII alphanumerics, nothing else is accepted.

/// The only host Neil ever sends to the browser for claude.ai jump points.
pub const HOST: &str = "claude.ai";
const PREFIX: &str = "session_";

/// `session_<alnum 8..=64>`.
pub fn valid_session_id(s: &str) -> bool {
    s.strip_prefix(PREFIX).is_some_and(|rest| {
        (8..=64).contains(&rest.len()) && rest.bytes().all(|b| b.is_ascii_alphanumeric())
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

/// True only for URLs this module builds (exact scheme + host, `/code` or `/code/<id>`).
pub fn is_claude_ai_url(u: &str) -> bool {
    u == home_url()
        || u.strip_prefix(&format!("https://{HOST}/code/"))
            .is_some_and(valid_session_id)
}

/// First `claude.ai/code/session_…` id in terminal text (what `claude --cloud` prints).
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
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if valid_session_id(&id) {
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
        assert!(session_url(&format!("session_{}", "a".repeat(65))).is_none());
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
}
