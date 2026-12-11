use crate::secret::Secret;
use regex::Regex;
use serde_json::Value;
use std::sync::{LazyLock, RwLock};
use zeroize::Zeroizing;

const MASK: &str = "[REDACTED]";

static PATTERNS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    let p = |re: &str, rep: &'static str| (Regex::new(re).expect("static regex"), rep);
    vec![
        // A block cut by a clip has no END line: mask to the end of the input then.
        p(
            r"-----BEGIN [A-Z0-9 ]+-----[\s\S]*?(?:-----END [A-Z0-9 ]+-----|\z)",
            MASK,
        ),
        p(r"github_pat_[A-Za-z0-9_]{10,}", MASK),
        p(r"\bgh[pousr]_[A-Za-z0-9]{10,}", MASK),
        p(r"\b(?:xox[baprse]|xapp)-[A-Za-z0-9-]{6,}", MASK),
        // Slack browser session: `xoxc` token and `xoxd` cookie (URL-encoded).
        p(r"\bxox[cd]-[A-Za-z0-9%+/=_.-]{6,}", MASK),
        p(r"\bya29\.[A-Za-z0-9_-]{20,}", MASK),
        p(r"\bhf_[A-Za-z0-9]{20,}", MASK),
        p(r"\bSG\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}", MASK),
        p(r"\bnpm_[A-Za-z0-9]{36}\b", MASK),
        p(r"\bglpat-[A-Za-z0-9_-]{20,}", MASK),
        p(r"\bAIza[0-9A-Za-z_-]{35}", MASK),
        p(r"\b[spr]k_live_[A-Za-z0-9]{10,}", MASK),
        // JWT: three base64url parts, the first two start like `{"`.
        p(
            r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
            MASK,
        ),
        p(r"\bsk-ant-[A-Za-z0-9_-]{6,}", MASK),
        p(r"\bsk-[A-Za-z0-9_-]{12,}", MASK),
        p(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b", MASK),
        p(r"https?://hooks\.slack\.com/services/[A-Za-z0-9/_-]+", MASK),
        // Neil's web surface launch token (`/auth/<64 hex>`).
        p(r"(/auth/)[0-9a-fA-F]{64}\b", "${1}[REDACTED]"),
        p(r"(?i)\b(bearer)\s+[A-Za-z0-9._~+/=-]+", "${1} [REDACTED]"),
        // Only after `authorization`: "basic" alone is an ordinary word.
        p(
            r#"(?i)(authorization["']?\s*[=:]\s*["']?basic\s+)[A-Za-z0-9+/_=-]+"#,
            "${1}[REDACTED]",
        ),
        // `scheme://user:pass@host`; a bare `user@host` (ssh://git@...) is not a secret.
        p(
            r"(?i)\b([a-z][a-z0-9+.-]*://)[^\s/@:]+:[^\s/@]+@",
            "${1}[REDACTED]@",
        ),
        p(
            r#"(?i)([A-Za-z0-9_-]*(?:token|secret|password|passwd|api[_-]?key|private[_-]?key)[A-Za-z0-9_-]*"?\s*[=:]\s*["']?)(?:\[REDACTED\]|[^\s"'&,;}\]]+)"#,
            "${1}[REDACTED]",
        ),
        // A quoted value with spaces: the rule above masked its first word, so take the rest
        // up to the closing quote (keeps the quotes, JSON stays well-formed).
        p(
            r#"(?i)([A-Za-z0-9_-]*(?:token|secret|password|passwd|api[_-]?key|private[_-]?key)[A-Za-z0-9_-]*"?\s*[=:]\s*["'])\[REDACTED\][^"'\n]+(["'])"#,
            "${1}[REDACTED]${2}",
        ),
        // `Cookie:` / `Set-Cookie:` header or `cookie=`: the rest of the line is the value.
        p(
            r#"(?i)((?:^|[\s"'{,])(?:set-)?cookie["']?[ \t]*[=:][ \t]*["']?)[^\r\n"']+"#,
            "${1}[REDACTED]",
        ),
        // `session=…`, `sessionid=…`, `session_key=…`, `sid=…`.
        p(
            r#"(?i)(\b(?:[a-z0-9_-]*session(?:[_-]?(?:id|key|token|cookie))?|sid)["']?[ \t]*=[ \t]*["']?)[^\s"'&,;}\]]+"#,
            "${1}[REDACTED]",
        ),
        // A secret-like flag with its value after a space: `--token abc`, `--api-key "a b"`.
        // A value that starts with `-` is the next flag, so `--token-stdin --json` is left alone.
        p(
            r#"(?i)((?:^|\s)--?[A-Za-z0-9_-]*(?:token|secret|password|passwd|api[_-]?key|private[_-]?key)[A-Za-z0-9_-]*[ \t]+)(?:"[^"]*"|'[^']*'|[^\s"'-][^\s"']*)"#,
            "${1}[REDACTED]",
        ),
    ]
});

/// Extra patterns for free text of the user's (a prompt snippet): e-mail addresses and
/// credentials inside a URL (`scheme://user:pass@host`).
static PRIVATE: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    let p = |re: &str, rep: &'static str| (Regex::new(re).expect("static regex"), rep);
    vec![
        p(
            r"(?i)\b([a-z][a-z0-9+.-]*://)[^\s/@:]+(?::[^\s/@]*)?@",
            "${1}[REDACTED]@",
        ),
        p(r"(?i)\b[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}\b", "[email]"),
    ]
});

static SECRET_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)token|secret|password|passwd|api[_-]?key|private[_-]?key")
        .expect("static regex")
});

/// Shortest value [`register_secret`] keeps: shorter ones would mask ordinary words.
pub const MIN_REGISTERED_LEN: usize = 8;

/// Every secret value this process has resolved (keychain, env, stdin), longest first.
/// Shared by all [`Redactor`]s, so a log line, event or web reply that echoes a secret
/// with no known prefix is still masked.
static REGISTERED: LazyLock<RwLock<Vec<Zeroizing<String>>>> =
    LazyLock::new(|| RwLock::new(Vec::new()));

/// Adds a resolved secret value to the process-wide set every [`Redactor`] masks.
/// Values shorter than [`MIN_REGISTERED_LEN`] (after trimming) are ignored.
pub fn register_secret(v: &str) {
    let v = v.trim();
    if v.chars().count() < MIN_REGISTERED_LEN {
        return;
    }
    let mut set = REGISTERED.write().unwrap_or_else(|p| p.into_inner());
    if set.iter().any(|e| e.as_str() == v) {
        return;
    }
    set.push(Zeroizing::new(v.to_string()));
    neil_core::sort::by_key(&mut *set, |s| std::cmp::Reverse(s.len()));
}

/// Registers the value of every variable whose name looks secret (`token`, `secret`,
/// `password`, `api_key`), e.g. `GH_TOKEN` or `ANTHROPIC_API_KEY` from the process env.
pub fn register_env_secrets(vars: impl IntoIterator<Item = (String, String)>) {
    for (k, v) in vars {
        if SECRET_KEY.is_match(&k) {
            register_secret(&v);
        }
    }
}

/// Redacts known secret patterns, exact secrets given to it and every registered secret.
/// Not `Debug`/`Clone`: it holds copies of registered secrets.
pub struct Redactor {
    exact: Vec<Zeroizing<String>>,
}

impl Default for Redactor {
    fn default() -> Self {
        Self::new(&[])
    }
}

impl Redactor {
    pub fn new(extra: &[&Secret]) -> Self {
        let mut exact: Vec<Zeroizing<String>> = extra
            .iter()
            .map(|s| s.expose())
            .filter(|s| !s.is_empty())
            .map(|s| Zeroizing::new(s.to_string()))
            .collect();
        neil_core::sort::by_key(&mut *exact, |s| std::cmp::Reverse(s.len()));
        Self { exact }
    }

    pub fn redact(&self, s: &str) -> String {
        let mut out = s.to_string();
        for e in &self.exact {
            if out.contains(e.as_str()) {
                out = out.replace(e.as_str(), MASK);
            }
        }
        for e in REGISTERED.read().unwrap_or_else(|p| p.into_inner()).iter() {
            if out.contains(e.as_str()) {
                out = out.replace(e.as_str(), MASK);
            }
        }
        for (re, rep) in PATTERNS.iter() {
            if re.is_match(&out) {
                out = re.replace_all(&out, *rep).into_owned();
            }
        }
        out
    }

    /// [`Redactor::redact`] for terminal screen text, where the terminal hard-wraps a long
    /// token over rows. Rows that look wrapped (a full-width row ending in token characters,
    /// the next starting with one) are joined before matching. When the joined text hides
    /// something the row-wise pass missed, the joined, masked text is returned (rows lost,
    /// nothing leaked); otherwise the row-wise result.
    pub fn redact_screen(&self, s: &str) -> String {
        let rowwise = self.redact(s);
        let joined = join_wrapped(s);
        if joined == s {
            return rowwise;
        }
        let masked = self.redact(&joined);
        let squash = |t: &str| t.split_whitespace().collect::<String>();
        if squash(&masked) == squash(&rowwise) {
            rowwise
        } else {
            masked
        }
    }

    /// [`Redactor::redact`] plus e-mail addresses and URL credentials: for free text of the
    /// user's that is stored (a prompt snippet), not only logged.
    pub fn redact_private(&self, s: &str) -> String {
        let mut out = self.redact(s);
        for (re, rep) in PRIVATE.iter() {
            if re.is_match(&out) {
                out = re.replace_all(&out, *rep).into_owned();
            }
        }
        out
    }

    /// Output of `gh api -i` (status line, headers, blank line, body). A JSON body is
    /// redacted value by value, so it stays valid JSON: the text patterns can cut a quote
    /// or a brace (`"secret_scanning": {` or `token: \"x\"` in a commit message) and leave
    /// a body no parser reads. Anything else is redacted as text.
    pub fn redact_http(&self, raw: &str) -> String {
        let split = [("\r\n\r\n", 4), ("\n\n", 2)]
            .iter()
            .filter_map(|(sep, n)| raw.find(sep).map(|i| i + n))
            .min();
        if let Some(at) = split.filter(|_| raw.starts_with("HTTP/"))
            && let Ok(mut v) = serde_json::from_str::<Value>(&raw[at..])
        {
            self.redact_json(&mut v);
            return format!("{}{v}", self.redact(&raw[..at]));
        }
        self.redact(raw)
    }

    pub fn redact_json(&self, v: &mut Value) {
        match v {
            Value::String(s) => *s = self.redact(s),
            Value::Array(a) => a.iter_mut().for_each(|x| self.redact_json(x)),
            Value::Object(m) => {
                let old = std::mem::take(m);
                for (k, mut val) in old {
                    if SECRET_KEY.is_match(&k) {
                        val = Value::String(MASK.into());
                    } else {
                        self.redact_json(&mut val);
                    }
                    m.insert(self.redact(&k), val);
                }
            }
            _ => {}
        }
    }
}

/// Shortest row end that can be the first half of a wrapped token.
const MIN_WRAP_RUN: usize = 16;

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_-.+/=%~:".contains(c)
}

/// Removes the line break after a row that is as wide as the widest row, ends in a run of
/// at least [`MIN_WRAP_RUN`] token characters, when the next row starts with a token character.
fn join_wrapped(s: &str) -> String {
    let rows: Vec<&str> = s.split('\n').collect();
    let width = rows
        .iter()
        .map(|r| r.trim_end_matches('\r').chars().count())
        .max()
        .unwrap_or(0);
    let mut out = String::with_capacity(s.len());
    for (i, row) in rows.iter().enumerate() {
        out.push_str(row);
        let Some(next) = rows.get(i + 1) else { break };
        let r = row.trim_end_matches('\r');
        let run = r.chars().rev().take_while(|c| token_char(*c)).count();
        let wrapped = r.chars().count() == width
            && run >= MIN_WRAP_RUN.min(width)
            && next.chars().next().is_some_and(token_char);
        if !wrapped {
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod private_tests {
    use super::Redactor;

    #[test]
    fn masks_emails_and_url_credentials() {
        let r = Redactor::default();
        let o = r.redact_private(
            "mail a.b+c@example.com, clone https://bob:hunter2@git.host/x.git or ssh://deploy@h/x; token=abc123 ghp_abcdefghijklmnopqrstuvwxyz0123456789",
        );
        for bad in [
            "a.b+c@example.com",
            "bob",
            "hunter2",
            "deploy",
            "abc123",
            "ghp_",
        ] {
            assert!(!o.contains(bad), "{bad} in {o}");
        }
        assert!(o.contains("git.host/x.git") && o.contains("[email]"), "{o}");
    }
}

/// Redacts one shell command line (the text a shell hook reports, see
/// docs/design/session-terminals-eval.md "Secret leakage controls"): [`Redactor::redact`],
/// then command-line forms. Returns the text and whether anything was masked.
pub fn redact_command(r: &Redactor, cmd: &str) -> (String, bool) {
    // Command forms first, on the raw text: the generic rules would cut a word at a `\`
    // (line continuation) or a quote and leave the rest of the value behind.
    let mut out = cmd.to_string();
    let name_ok = |c: &regex::Captures<'_>| {
        SECRET_KEY.is_match(&c["name"]) || SECRET_NAME.is_match(&c["name"])
    };
    // Headers first: their value is the rest of the quoted argument.
    out = replace_if(&HEADER, &out, |_| true);
    // `NAME=value` (also after `export`, `env`, `declare -x`) with a secret-like NAME.
    out = replace_if(&ASSIGN, &out, name_ok);
    // fish `set -x NAME v…` / csh `setenv NAME v…`: every value word up to the next command.
    out = replace_if(&SET_VAR, &out, name_ok);
    // `--token=v` / `--token v`; a value that starts with `-` is the next flag.
    out = replace_if(&FLAG, &out, |c| {
        c["sep"].starts_with('=') || !c["val"].starts_with('-')
    });
    if MYSQL_LIKE.is_match(&out) {
        out = replace_if(&ATTACHED_P, &out, |_| true);
    }
    // `-p v` / `-a v` on programs whose short flag takes a password.
    if SPACED_P_LIKE.is_match(&out) {
        out = replace_if(&SPACED_P, &out, |c| !c["val"].starts_with('-'));
    }
    // `curl -u user:pass`, `--user`, `--proxy-user`: the part after the first `:`.
    out = replace_if(&USER_PASS, &out, |_| true);
    // openssl `pass:v`, `-b`/`--cookie name=v`.
    out = replace_if(&PASS_ARG, &out, |_| true);
    if CURL_LIKE.is_match(&out) {
        out = replace_if(&COOKIE_FLAG, &out, |c| !c["val"].starts_with('-'));
    }
    let out = r.redact(&out);
    let changed = out != cmd;
    (out, changed)
}

/// One shell word: quoted parts (whole, also when the closing quote is missing), escapes and
/// plain characters, up to whitespace or a command separator.
const WORD: &str = r#"(?:"(?:[^"\\]|\\[\s\S])*"?|'[^']*'?|\\[\s\S]|[^\s;&|<>()"'\\])+"#;

fn command_re(re: &str) -> Regex {
    Regex::new(&re.replace("WORD", WORD)).expect("static regex")
}

static ASSIGN: LazyLock<Regex> = LazyLock::new(|| {
    command_re(r"(?P<pre>(?:^|[\s;&|('\x22])(?P<name>[A-Za-z_][A-Za-z0-9_]*)\+?=)(?P<val>WORD)")
});
/// Variable names that hold credentials but miss [`SECRET_KEY`]: `PGPASS`, `DB_PWD`,
/// `PRIVATE_KEY`, `AWS_ACCESS_KEY`, `AUTH`, `NPM_AUTH`, `CREDENTIALS`, `COOKIE`, `SESSION`.
/// `AUTHOR`/`MONKEY` stay: `auth` and `key` count only as whole `_` parts.
static SECRET_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)pass|pwd|credential|cookie|session|(?:^|_)(?:auth|key|private)(?:$|_)|(?:private|access|signing|master)_?key")
        .expect("static regex")
});
static SET_VAR: LazyLock<Regex> = LazyLock::new(|| {
    command_re(
        r"(?P<pre>(?:^|[;&|(])\s*(?:set(?:\s+-[A-Za-z-]+)*|setenv)\s+(?P<name>[A-Za-z_][A-Za-z0-9_]*)[ \t]+)(?P<val>WORD(?:[ \t]+WORD)*)",
    )
});
static HEADER: LazyLock<Regex> = LazyLock::new(|| {
    command_re(
        r#"(?i)(?P<pre>(?:^|[\s"'])(?:(?:proxy-)?authorization|cookie|x-[a-z0-9-]*(?:token|key|auth|secret|session)[a-z0-9-]*)\s*:[ \t]*)(?P<val>[^"'\n]+)"#,
    )
});
static FLAG: LazyLock<Regex> = LazyLock::new(|| {
    command_re(
        r"(?i)(?P<pre>(?:^|\s)--?[A-Za-z0-9_-]*(?:token|secret|pass|pwd|pw|auth|credentials?|api[_-]?key|private[_-]?key|private[_-]?key|access[_-]?key)[A-Za-z0-9_-]*(?P<sep>=|[ \t]+))(?P<val>WORD)",
    )
});
/// Programs that take `-p<password>` (attached): only on their lines, so `mkdir -pv` or
/// `ssh -p22` are left alone.
static MYSQL_LIKE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[\s;&|(/])(?:mysql[a-z]*|mariadb[a-z-]*|sshpass)(?:\s|$)")
        .expect("static regex")
});
static ATTACHED_P: LazyLock<Regex> =
    LazyLock::new(|| command_re(r"(?P<pre>(?:^|\s)-p)(?P<val>WORD)"));
/// Programs whose `-p v` (docker/podman/helm/sshpass login) or `-a v` (redis-cli) is a password.
static SPACED_P_LIKE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[\s;&|(/])(?:(?:docker|podman|nerdctl|buildah|skopeo|helm|oras)\s+(?:\S+\s+)*login|sshpass|redis-cli|keydb-cli)(?:\s|$)")
        .expect("static regex")
});
static SPACED_P: LazyLock<Regex> =
    LazyLock::new(|| command_re(r"(?P<pre>(?:^|\s)-[pa][ \t]+)(?P<val>WORD)"));
static USER_PASS: LazyLock<Regex> = LazyLock::new(|| {
    command_re(
        r#"(?P<pre>(?:^|\s)(?:-u|--user|--proxy-user|-U)(?:=|[ \t]+|)["']?[^\s:"'@/]+:)(?P<val>WORD)"#,
    )
});
static PASS_ARG: LazyLock<Regex> =
    LazyLock::new(|| command_re(r"(?P<pre>(?:^|[\s=])pass:)(?P<val>WORD)"));
static CURL_LIKE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[\s;&|(/])curl(?:\s|$)").expect("static regex"));
static COOKIE_FLAG: LazyLock<Regex> =
    LazyLock::new(|| command_re(r"(?P<pre>(?:^|\s)(?:-b|--cookie)(?:=|[ \t]+))(?P<val>WORD)"));

/// Replaces group `val` of every match of `re` by [`MASK`] (keeping `pre`) where `keep`
/// says the match is a secret.
fn replace_if(re: &Regex, s: &str, keep: impl Fn(&regex::Captures<'_>) -> bool) -> String {
    if !re.is_match(s) {
        return s.to_string();
    }
    re.replace_all(s, |c: &regex::Captures<'_>| {
        if keep(c) {
            format!("{}{MASK}", &c["pre"])
        } else {
            c[0].to_string()
        }
    })
    .into_owned()
}

#[cfg(test)]
mod command_tests {
    use super::{Redactor, redact_command};
    use crate::secret::Secret;

    fn red(cmd: &str) -> String {
        let (out, changed) = redact_command(&Redactor::default(), cmd);
        assert_eq!(changed, out != cmd);
        out
    }

    fn masked(cmd: &str, gone: &[&str], kept: &[&str]) {
        let out = red(cmd);
        assert!(out.contains("[REDACTED]"), "{cmd} -> {out}");
        for g in gone {
            assert!(!out.contains(g), "{g:?} left in {out:?} (from {cmd:?})");
        }
        for k in kept {
            assert!(out.contains(k), "{k:?} lost in {out:?} (from {cmd:?})");
        }
    }

    #[test]
    fn exports_and_assignments() {
        masked(
            "export GITHUB_TOKEN=abc123",
            &["abc123"],
            &["export GITHUB_TOKEN="],
        );
        masked(
            "export DB_PASSWORD='a b;c'",
            &["a b", ";c", "'"],
            &["DB_PASSWORD="],
        );
        masked("export API_KEY=\"x y\" && ls", &["x y"], &["&& ls"]);
        masked(
            "MY_SECRET=s3cr,et ./run --fast",
            &["s3cr", ",et"],
            &["./run --fast"],
        );
        masked(
            "env OPENAI_API_KEY=k1 PATH=/bin cmd",
            &["k1"],
            &["PATH=/bin cmd"],
        );
        masked(
            "set -x API_KEY k-1 k-2; echo",
            &["k-1", "k-2"],
            &["set -x API_KEY", "; echo"],
        );
        masked("set -gx GH_TOKEN 'a b'", &["a b"], &["set -gx GH_TOKEN"]);
        masked("setenv PASSWD hunter2", &["hunter2"], &["setenv PASSWD"]);
        masked(
            "ls; export TOKEN=\"unterminated",
            &["unterminated"],
            &["ls; export TOKEN="],
        );
    }

    #[test]
    fn headers() {
        masked(
            "curl -H 'Authorization: token abcdef' https://x.io/a",
            &["abcdef", "token abc"],
            &["https://x.io/a", "Authorization:"],
        );
        masked(
            "curl -H \"Authorization: Bearer xyz.987\" x",
            &["xyz.987"],
            &["Authorization:"],
        );
        masked("http x Bearer qwerty", &["qwerty"], &["http x"]);
    }

    #[test]
    fn flags() {
        masked("tool --password hunter2 --v", &["hunter2"], &["--v"]);
        masked("tool --token=abc.def x", &["abc.def"], &[" x"]);
        masked("tool --secret \"a b c\" x", &["a b c"], &[" x"]);
        masked("tool --api-key 'q r' x", &["q r"], &[" x"]);
        masked(
            "mysql -u root -phunter2 db",
            &["hunter2"],
            &["-u root", "db"],
        );
        masked("mysqldump -p'a b' db", &["a b"], &["db"]);
        assert_eq!(
            red("tool --token-stdin --json"),
            "tool --token-stdin --json"
        );
    }

    #[test]
    fn review_bypasses() {
        masked("export TOKEN=\\\nabc", &["abc"], &["export TOKEN="]);
        masked("export TOKEN+=abc", &["abc"], &["TOKEN+="]);
        masked("export 'TOKEN=abc'", &["abc"], &["export '"]);
        for (c, gone) in [
            ("AUTH=abcdef1234 x", "abcdef1234"),
            ("PRIVATE_KEY=pk1 x", "pk1"),
            ("AWS_ACCESS_KEY=ak1 x", "ak1"),
            ("CREDENTIALS=c1 x", "c1"),
            ("OP_SESSION=s1 x", "s1"),
            ("PGPASS=p1 psql", "p1"),
            ("DB_PWD=p2 x", "p2"),
            ("tool --pass p3", "p3"),
            ("tool --pw=p4", "p4"),
            ("tool --auth p5", "p5"),
            ("tool --credentials=p6", "p6"),
            ("tool --private-key=p7", "p7"),
            ("curl -u admin:p8 https://x", "p8"),
            ("curl --user=admin:p9 https://x", "p9"),
            ("curl -b 'sid=c2' https://x", "c2"),
            ("curl -H 'Cookie: sid=c3' x", "c3"),
            ("curl -H 'X-Auth-Token: c4' x", "c4"),
            ("docker login -u me -p p10 reg.io", "p10"),
            ("sshpass -p p11 ssh h", "p11"),
            ("redis-cli -a p12", "p12"),
            ("openssl rsa -passin pass:p13", "p13"),
        ] {
            masked(c, &[gone], &[]);
        }
        // Headers keep the rest of the line; URLs keep their host.
        masked("curl -H 'Cookie: sid=c3' x", &["c3"], &["' x"]);
        masked(
            "git clone https://x-access-token:ghs_abcdefghijkl@github.com/a/b",
            &["ghs_"],
            &["@github.com/a/b"],
        );
    }

    #[test]
    fn urls_and_known_values() {
        masked(
            "git clone https://bob:pa55w0rd@git.host/x.git",
            &["pa55w0rd"],
            &["git.host/x.git"],
        );
        let s = Secret::from_reader_line(&mut &b"zq-unique-value-9\n"[..]).unwrap();
        let (out, changed) = redact_command(&Redactor::new(&[&s]), "echo zq-unique-value-9");
        assert!(changed);
        assert_eq!(out, "echo [REDACTED]");
    }

    #[test]
    fn no_false_positives() {
        for c in [
            "ls -p",
            "ls -pla /tmp",
            "mkdir -pv a/b",
            "ssh -p22 host",
            "mysql -u root -p --port=3306 db",
            "git push",
            "git push origin main --force-with-lease",
            "export PATH=/usr/bin:$PATH",
            "FOO=bar make",
            "cargo test -p neil-runner",
            "echo hello world",
            "ssh git@github.com",
            "GIT_AUTHOR_NAME=me git commit",
            "HOTKEY=1 app",
            "htpasswd -b f user",
            "docker run -p 80:80 img",
            "cut -d: -f1 /etc/passwd",
            "ssh -u x",
            "",
        ] {
            let (out, changed) = redact_command(&Redactor::default(), c);
            assert_eq!(out, c);
            assert!(!changed, "{c}");
        }
    }
}
