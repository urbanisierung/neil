#![cfg(unix)]
//! A real bash in a PTY with Neil's history hooks: the OSC 633 records it sends.
use neil_backend::*;
use neil_core::ids::SessionId;
use std::path::Path;
use std::time::{Duration, Instant};

const PROMPT: &str = "READY> ";

/// The user's own start files: a PROMPT_COMMAND that shows the exit it sees, a DEBUG trap
/// that counts, and a prompt the test waits for.
fn user_home(home: &Path, histcontrol: &str) {
    std::fs::write(
        home.join(".bash_profile"),
        "[ -r ~/.bashrc ] && . ~/.bashrc\n",
    )
    .unwrap();
    std::fs::write(
        home.join(".bashrc"),
        format!(
            "PS1='{PROMPT}'\n\
             HISTCONTROL={histcontrol}\n\
             PROMPT_COMMAND='__u_last=$?; printf \"[upc:%s]\" \"$__u_last\"'\n\
             trap '__u_dbg=$((${{__u_dbg:-0}}+1))' DEBUG\n"
        ),
    )
    .unwrap();
}

struct Term {
    host: PtyHost,
    id: SessionId,
    s: SpawnedSession,
    out: String,
}

impl Term {
    /// Reads until `n` prompts have been shown in all (10 s at most).
    async fn prompts(&mut self, n: usize) {
        let end = Instant::now() + Duration::from_secs(10);
        while self.out.matches(PROMPT).count() < n {
            let left = end.saturating_duration_since(Instant::now());
            match tokio::time::timeout(left, self.s.output.recv()).await {
                Ok(Some(b)) => self.out.push_str(&String::from_utf8_lossy(&b)),
                Ok(None) => panic!("shell ended: {:?}", self.out),
                Err(_) => panic!("no prompt {n} in time: {:?}", self.out),
            }
        }
    }

    async fn line(&mut self, l: &str) {
        let n = self.out.matches(PROMPT).count();
        self.host
            .write(&self.id, format!("{l}\r").as_bytes())
            .unwrap();
        self.prompts(n + 1).await;
    }
}

/// `(kind, payload, nonce)` of every `ESC ] 633 ; <kind> ; <payload> ; <nonce> BEL`.
fn records(out: &str) -> Vec<(char, String, String)> {
    let mut v = vec![];
    let mut rest = out;
    while let Some(i) = rest.find("\x1b]633;") {
        let tail = &rest[i + 6..];
        let end = tail.find('\x07').expect("unterminated mark");
        let body = &tail[..end];
        let (head, nonce) = body.rsplit_once(';').unwrap();
        let (kind, payload) = head.split_once(';').unwrap();
        v.push((
            kind.chars().next().unwrap(),
            payload.to_string(),
            nonce.to_string(),
        ));
        rest = &tail[end..];
    }
    v
}

fn strip_marks(out: &str) -> String {
    let mut s = String::new();
    let mut rest = out;
    while let Some(i) = rest.find("\x1b]633;") {
        s.push_str(&rest[..i]);
        let tail = &rest[i..];
        rest = &tail[tail.find('\x07').unwrap() + 1..];
    }
    s.push_str(rest);
    s
}

async fn run(histcontrol: &str) {
    if !Path::new("/bin/bash").exists() {
        eprintln!("no /bin/bash: skipped");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let data = tmp.path().join("data");
    let work = tmp.path().join("work");
    for d in [&home, &work] {
        std::fs::create_dir(d).unwrap();
    }
    user_home(&home, histcontrol);
    let bashrc = std::fs::read(home.join(".bashrc")).unwrap();
    let nonce = new_nonce();
    let inherited = vec![
        ("HOME".to_string(), home.to_str().unwrap().to_string()),
        (
            "PATH".to_string(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
        ),
        ("GH_TOKEN".to_string(), "ghp_not_for_the_shell".to_string()),
    ];
    let m = manual_shell(
        Some("/bin/bash"),
        inherited,
        Some(&data),
        "sess-1",
        &nonce,
        true,
    )
    .unwrap();
    assert!(m.history);
    let host = PtyHost::new();
    let id = SessionId::new();
    let s = host
        .spawn_command(
            &id,
            shell_builder(&m.line, &work),
            PtySize {
                rows: 24,
                cols: 200,
            },
        )
        .unwrap();
    let mut t = Term {
        host,
        id,
        s,
        out: String::new(),
    };
    t.prompts(1).await;
    t.line("echo hi").await;
    t.line(" echo secret").await;
    t.line("").await;
    t.line("false").await;
    t.line("cd /tmp").await;
    t.line("echo a\\;b | cat").await;
    t.line("env").await;
    t.line("echo \"dbg=${__u_dbg:-0}\"").await;
    let _ = t.host.terminate(&t.id);

    let cwd = std::fs::canonicalize(&work).unwrap();
    let cwd = format!("Cwd={}", cwd.display());
    let got: Vec<(char, String)> = records(&t.out)
        .into_iter()
        .map(|(k, p, n)| {
            assert_eq!(n, nonce, "{k} {p}");
            (k, p)
        })
        .collect();
    let want: Vec<(char, String)> = [
        ('P', cwd.as_str()),
        ('E', "echo hi"),
        ('D', "0"),
        ('P', &cwd),
        ('E', "false"),
        ('D', "1"),
        ('P', &cwd),
        ('E', "cd /tmp"),
        ('D', "0"),
        ('P', "Cwd=/tmp"),
        ('E', r"echo a\\\x3bb | cat"),
        ('D', "0"),
        ('P', "Cwd=/tmp"),
        ('E', "env"),
        ('D', "0"),
        ('P', "Cwd=/tmp"),
        ('E', "echo \"dbg=${__u_dbg:-0}\""),
        ('D', "0"),
    ]
    .into_iter()
    .map(|(k, p)| (k, p.to_string()))
    .collect();
    assert_eq!(got, want, "HISTCONTROL={histcontrol}: {:?}", t.out);

    let plain = strip_marks(&t.out);
    // The user's PROMPT_COMMAND ran with the command's own exit, and their DEBUG trap too.
    assert!(plain.contains("[upc:1]"), "{plain:?}");
    assert!(plain.contains("[upc:0]"), "{plain:?}");
    let dbg = plain
        .rsplit("dbg=")
        .next()
        .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap();
    assert!(dbg > 0, "{plain:?}");
    // The nonce reached no command; the env is the allowlist plus the session id.
    assert!(!plain.contains(&nonce), "{plain:?}");
    assert!(!plain.contains("NEIL_SHELL_NONCE"), "{plain:?}");
    assert!(plain.contains("NEIL_SESSION_ID=sess-1"), "{plain:?}");
    assert!(!plain.contains("ghp_not_for_the_shell"), "{plain:?}");
    // The user's files are untouched; Neil wrote only its own directory.
    assert_eq!(std::fs::read(home.join(".bashrc")).unwrap(), bashrc);
    assert_eq!(
        std::fs::read_dir(&data)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect::<Vec<_>>(),
        ["shell"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn bash_records_commands_default_histcontrol() {
    run("").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bash_records_commands_ignoreboth() {
    run("ignoreboth").await;
}

/// Starts `program` with the hooks in a fresh home prepared by `setup`; returns the
/// terminal and the nonce. `None` when the shell is not installed.
async fn start(
    program: &str,
    setup: impl FnOnce(&Path),
) -> Option<(Term, String, tempfile::TempDir)> {
    if !Path::new(program).exists() {
        eprintln!("no {program}: skipped");
        return None;
    }
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    std::fs::create_dir(&home).unwrap();
    setup(&home);
    let nonce = new_nonce();
    let inherited = vec![
        ("HOME".to_string(), home.to_str().unwrap().to_string()),
        (
            "PATH".to_string(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
        ),
    ];
    let data = tmp.path().join("data");
    let m = manual_shell(Some(program), inherited, Some(&data), "s", &nonce, true).unwrap();
    assert!(m.history, "{program}");
    let host = PtyHost::new();
    let id = SessionId::new();
    let s = host
        .spawn_command(
            &id,
            shell_builder(&m.line, &home),
            PtySize {
                rows: 24,
                cols: 200,
            },
        )
        .unwrap();
    let mut t = Term {
        host,
        id,
        s,
        out: String::new(),
    };
    t.prompts(1).await;
    Some((t, nonce, tmp))
}

fn commands(out: &str) -> Vec<String> {
    records(out)
        .into_iter()
        .filter(|(k, _, _)| *k == 'E')
        .map(|(_, p, _)| p)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn bash_xtrace_never_prints_the_nonce() {
    let Some((mut t, nonce, _tmp)) = start("/bin/bash", |h| user_home(h, "")).await else {
        return;
    };
    t.line("set -x").await;
    t.line("echo traced").await;
    t.line("set +x").await;
    let _ = t.host.terminate(&t.id);
    assert_eq!(
        commands(&t.out),
        ["set -x", "echo traced", "set +x"],
        "{:?}",
        t.out
    );
    assert!(!strip_marks(&t.out).contains(&nonce), "{:?}", t.out);
}

#[tokio::test(flavor = "multi_thread")]
async fn zsh_keeps_history_ignore_lines_out() {
    let Some((mut t, nonce, _tmp)) = start("/usr/bin/zsh", |h| {
        std::fs::write(
            h.join(".zshrc"),
            format!("PS1='{PROMPT}'\nHISTSIZE=100\nHISTORY_IGNORE='(*tok*|ls)'\n"),
        )
        .unwrap();
    })
    .await
    else {
        return;
    };
    t.line("echo kept").await;
    t.line("echo tok=1").await;
    t.line("ls").await;
    t.line("setopt xtrace").await;
    t.line("echo traced").await;
    t.line("unsetopt xtrace").await;
    let _ = t.host.terminate(&t.id);
    assert_eq!(
        commands(&t.out),
        [
            "echo kept",
            "setopt xtrace",
            "echo traced",
            "unsetopt xtrace"
        ],
        "{:?}",
        t.out
    );
    assert!(!strip_marks(&t.out).contains(&nonce), "{:?}", t.out);
}

#[tokio::test(flavor = "multi_thread")]
async fn fish_honours_should_add_to_history() {
    let Some((mut t, _nonce, _tmp)) = start("/usr/bin/fish", |h| {
        let c = h.join(".config/fish");
        std::fs::create_dir_all(&c).unwrap();
        std::fs::write(
            c.join("config.fish"),
            format!(
                "function fish_prompt; printf '{PROMPT}'; end\n\
                 function fish_should_add_to_history; not string match -q -- '*tok*' $argv; end\n"
            ),
        )
        .unwrap();
    })
    .await
    else {
        return;
    };
    t.line("echo kept").await;
    t.line("echo tok=1").await;
    let _ = t.host.terminate(&t.id);
    assert_eq!(commands(&t.out), ["echo kept"], "{:?}", t.out);
}
