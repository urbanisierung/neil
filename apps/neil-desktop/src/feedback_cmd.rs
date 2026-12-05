//! `neil feedback [bug|feature|idea] [--print]` and the environment facts the GUI dialog
//! uses. Neil sends nothing: it builds a prefilled GitHub issue link (docs/FEEDBACK.md); the
//! user reviews and submits the issue in the browser.
use crate::{connect, wire};
use neil_runner::feedback::{Draft, EnvFacts, Kind, build};
use std::{
    io::{IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

/// Cargo features of this build that matter in a bug report.
pub fn build_features() -> Vec<&'static str> {
    [
        ("web", cfg!(feature = "web")),
        ("os-notify", cfg!(feature = "os-notify")),
        ("gui", cfg!(feature = "gui")),
        ("ghostty", cfg!(feature = "ghostty")),
        ("keychain", cfg!(feature = "keychain")),
        ("plugins", cfg!(feature = "plugins")),
    ]
    .into_iter()
    .filter_map(|(n, on)| on.then_some(n))
    .collect()
}

/// The only environment facts that may go into an issue. Runs `claude --version` (blocking,
/// at most a few seconds): call it off the UI thread. Only the version number survives.
pub fn env_facts(claude_bin: &str, gui: bool) -> EnvFacts {
    let out = connect::run_capture(
        Path::new(claude_bin),
        &["--version"],
        Duration::from_secs(5),
    )
    .filter(|(code, _)| *code == 0)
    .map(|(_, o)| o);
    EnvFacts::new(&build_features(), gui, out.as_deref())
}

fn home() -> Option<String> {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok()
}

/// What `neil feedback` was asked.
pub struct Args {
    pub kind: Option<String>,
    pub title: Option<String>,
    pub text: Option<String>,
    pub no_env: bool,
    pub print: bool,
}

fn prompt(label: &str) -> String {
    eprint!("{label}");
    let _ = std::io::stderr().flush();
    let mut s = String::new();
    let _ = std::io::stdin().read_line(&mut s);
    s.trim_end().to_string()
}

pub fn run(a: Args, paths: &[PathBuf]) -> ExitCode {
    let kind = match a.kind.as_deref() {
        None => Kind::Bug,
        Some(k) => match Kind::parse(k) {
            Some(k) => k,
            None => {
                eprintln!("neil feedback: unknown kind `{k}` (bug, feature or idea)");
                return ExitCode::from(2);
            }
        },
    };
    let tty = std::io::stdin().is_terminal();
    let (mut title, mut text) = (a.title.unwrap_or_default(), a.text.unwrap_or_default());
    if title.is_empty() && text.is_empty() && !tty {
        // Piped: the first line is the title, the rest the text.
        let mut all = String::new();
        let _ = std::io::stdin().read_to_string(&mut all);
        let (t, rest) = all.split_once('\n').unwrap_or((all.as_str(), ""));
        title = t.trim().to_string();
        text = rest.trim().to_string();
    } else if tty {
        if title.is_empty() {
            title = prompt(&format!("{} - title: ", kind.label()));
        }
        if text.is_empty() {
            eprintln!("Details (finish with an empty line):");
            loop {
                let l = prompt("");
                if l.is_empty() {
                    break;
                }
                text.push_str(&l);
                text.push('\n');
            }
        }
    }
    if title.trim().is_empty() {
        eprintln!("neil feedback: a title is needed (--title or the first line on stdin)");
        return ExitCode::from(2);
    }
    if text.trim().is_empty() {
        text = title.clone();
    }
    let cfg = match wire::startup(paths) {
        wire::Startup::Ready(c, _) => c,
        wire::Startup::Safe(_) => neil_core::config::Config::default(),
    };
    let env = env_facts(&cfg.global.claude_bin, cfg!(feature = "gui"));
    let built = build(
        &Draft {
            kind,
            title,
            text,
            include_env: !a.no_env,
        },
        &env,
        home().as_deref(),
    );
    eprintln!("This is exactly what the issue will contain:\n");
    eprintln!("{}\n", built.preview());
    let hidden = built.scrubbed.summary();
    if !hidden.is_empty() {
        eprintln!("hidden before sending: {hidden}");
    }
    if built.truncated {
        eprintln!("the text was cut to fit the link");
    }
    if a.print {
        println!("{}", built.url);
        return ExitCode::SUCCESS;
    }
    match connect::open_url(&built.url) {
        Ok(()) => {
            eprintln!("Opened GitHub: review the issue and press Submit there. Neil sent nothing.");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Could not open a browser ({e}). Open this link yourself:");
            println!("{}", built.url);
            ExitCode::from(1)
        }
    }
}
