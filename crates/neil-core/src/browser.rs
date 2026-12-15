//! Which browser opens a link, per profile. `profiles.<p>.browser` (else `global.browser`)
//! is an argv list; unset means the OS default opener. No shell is ever involved, the URL
//! must be http(s) and is checked before anything starts, and the process is spawned
//! detached (stdio closed, reaped on a helper thread).
use crate::config::{Config, Profile};
use std::process::{Command, Stdio};

/// The placeholder replaced by the URL in any argument. Without one the URL is appended.
pub const PLACEHOLDER: &str = "{url}";

/// `http(s)://host…` with no whitespace or control characters.
pub fn validate_url(u: &str) -> Result<(), String> {
    let rest = u
        .strip_prefix("https://")
        .or_else(|| u.strip_prefix("http://"))
        .ok_or("refusing to open an address that is not http(s)://")?;
    if rest.is_empty() || u.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("refusing to open an address with spaces or control characters".into());
    }
    Ok(())
}

/// Shape of a configured browser argv: non-empty, a non-blank program, no NUL.
pub fn validate_argv(a: &[String]) -> Result<(), String> {
    match a.first() {
        None => Err("must not be empty (give the program first)".into()),
        Some(p) if p.trim().is_empty() => Err("the program must not be empty".into()),
        _ if a.iter().any(|s| s.contains('\0')) => Err("must not contain NUL".into()),
        _ => Ok(()),
    }
}

/// The program and arguments for `url`: `{url}` replaced in every argument, else the URL
/// appended as its own argument. The URL is validated first.
pub fn build_argv(template: &[String], url: &str) -> Result<(String, Vec<String>), String> {
    validate_url(url)?;
    validate_argv(template)?;
    let mut args: Vec<String> = template[1..].to_vec();
    if template.iter().any(|a| a.contains(PLACEHOLDER)) {
        if template[0].contains(PLACEHOLDER) {
            return Err("the program itself must not contain {url}".into());
        }
        for a in &mut args {
            *a = a.replace(PLACEHOLDER, url);
        }
    } else {
        args.push(url.to_string());
    }
    Ok((template[0].clone(), args))
}

/// The browser argv of `profile`, else `global.browser`, else `[open]` (`browser_cmd`, or
/// Chrome with `chrome_profile`); `None` = the OS default.
pub fn browser_for(cfg: &Config, profile: Option<&Profile>) -> Option<Vec<String>> {
    let p = profile.and_then(|p| p.browser.as_deref());
    let own = p
        .or(cfg.global.browser.as_deref())
        .filter(|b| !b.is_empty());
    own.map(<[String]>::to_vec)
        .or_else(|| open_argv(&cfg.open, Os::current()))
}

/// The argv `[open]` stands for on `os`: `browser_cmd`, else Chrome, else `None`.
pub fn open_argv(o: &crate::config::OpenCfg, os: Os) -> Option<Vec<String>> {
    if let Some(c) = o.browser_cmd.as_ref().filter(|c| !c.is_empty()) {
        return Some(c.clone());
    }
    (o.browser == "chrome").then(|| chrome_argv(os, o.chrome_profile.as_deref()))
}

/// A Chrome profile folder: `Default`, `Profile 2`, `Guest Profile`. Plain characters only,
/// so it is one safe argument.
pub fn valid_chrome_profile(d: &str) -> bool {
    !d.is_empty()
        && d.len() <= 64
        && !d.starts_with('-')
        && d.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-' | '.'))
}

/// The Chrome command (the URL is appended): macOS `open -na "Google Chrome" --args …`,
/// Linux `google-chrome …`, Windows `chrome.exe …` (the install folder when found).
pub fn chrome_argv(os: Os, profile: Option<&str>) -> Vec<String> {
    let mut v: Vec<String> = match os {
        Os::Mac => ["open", "-na", "Google Chrome", "--args"]
            .map(String::from)
            .to_vec(),
        Os::Windows => vec![windows_chrome()],
        Os::Unix => vec!["google-chrome".into()],
    };
    if let Some(d) = profile.filter(|d| valid_chrome_profile(d)) {
        v.push(format!("--profile-directory={d}"));
    }
    v
}

fn windows_chrome() -> String {
    for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(b) = std::env::var_os(var) {
            let p = std::path::Path::new(&b).join(r"Google\Chrome\Application\chrome.exe");
            if p.is_file() {
                return p.to_string_lossy().into_owned();
            }
        }
    }
    "chrome.exe".into()
}

/// One Chrome profile: its folder and the name shown in Chrome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChromeProfile {
    pub dir: String,
    pub name: String,
}

/// The profiles in the text of Chrome's `Local State` (`profile.info_cache`), by folder.
pub fn parse_chrome_profiles(json: &str) -> Vec<ChromeProfile> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return vec![];
    };
    let Some(m) = v.pointer("/profile/info_cache").and_then(|c| c.as_object()) else {
        return vec![];
    };
    let mut out: Vec<ChromeProfile> = m
        .iter()
        .filter(|(d, _)| valid_chrome_profile(d))
        .map(|(d, p)| ChromeProfile {
            dir: d.clone(),
            name: p
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or(d)
                .chars()
                .filter(|c| !c.is_control())
                .collect(),
        })
        .collect();
    out.sort_by(|a, b| (a.dir != "Default", &a.dir).cmp(&(b.dir != "Default", &b.dir)));
    out
}

/// Where Chrome keeps `Local State` on `os` (`var` reads an environment variable).
pub fn local_state_path(
    os: Os,
    var: impl Fn(&str) -> Option<String>,
) -> Option<std::path::PathBuf> {
    let p = std::path::PathBuf::from;
    match os {
        Os::Mac => {
            Some(p(var("HOME")?).join("Library/Application Support/Google/Chrome/Local State"))
        }
        Os::Windows => Some(p(var("LOCALAPPDATA")?).join(r"Google\Chrome\User Data\Local State")),
        Os::Unix => {
            let base = var("XDG_CONFIG_HOME")
                .filter(|x| !x.is_empty())
                .map(p)
                .or_else(|| var("HOME").map(|h| p(h).join(".config")))?;
            Some(base.join("google-chrome/Local State"))
        }
    }
}

/// Read this machine's Chrome profiles (a file read: a job thread, or [`chrome_profiles_cached`]).
pub fn chrome_profiles() -> Vec<ChromeProfile> {
    let Some(path) = local_state_path(Os::current(), |k| std::env::var(k).ok()) else {
        return vec![];
    };
    // Local State is a few hundred KB at most; refuse anything absurd.
    match std::fs::metadata(&path) {
        Ok(m) if m.len() <= 8 << 20 => std::fs::read_to_string(path)
            .map(|t| parse_chrome_profiles(&t))
            .unwrap_or_default(),
        _ => vec![],
    }
}

static PROFILES: std::sync::Mutex<Option<Vec<ChromeProfile>>> = std::sync::Mutex::new(None);
static PREFETCH: std::sync::Once = std::sync::Once::new();

/// Start reading the Chrome profiles once, on a helper thread (never blocks the caller).
pub fn chrome_profiles_prefetch() {
    PREFETCH.call_once(|| {
        std::thread::spawn(|| {
            let v = chrome_profiles();
            if let Ok(mut g) = PROFILES.lock() {
                *g = Some(v);
            }
        });
    });
}

/// The profiles read by [`chrome_profiles_prefetch`]; `None` while still reading.
pub fn chrome_profiles_cached() -> Option<Vec<ChromeProfile>> {
    chrome_profiles_prefetch();
    PROFILES.lock().ok()?.clone()
}

/// Separates a profile's folder from its shown name in a picker option.
pub const PICK_SEP: &str = " \u{2014} ";

/// The picker options for `list`: `folder — name` (the folder is what gets saved).
pub fn chrome_pick_options(list: &[ChromeProfile]) -> Vec<String> {
    (list.iter())
        .map(|p| format!("{}{PICK_SEP}{}", p.dir, p.name))
        .collect()
}

/// The folder of a picker option (`Profile 2 — Work` is `Profile 2`); other text as is.
pub fn chrome_dir_of(opt: &str) -> &str {
    opt.split_once(PICK_SEP).map_or(opt, |(d, _)| d)
}

/// The marker a failed configured browser leaves when the OS opener then worked.
pub const FELL_BACK: &str = "opened with the system browser instead";

/// True for the error [`open`] returns when the configured browser failed but the OS
/// opener showed the page.
pub fn fell_back(e: &str) -> bool {
    e.ends_with(FELL_BACK)
}

/// The platforms the default opener differs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    Unix,
}

impl Os {
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Unix
        }
    }
}

/// The OS default opener of `os`: `open`, `rundll32 url.dll,FileProtocolHandler` or `xdg-open`.
pub fn default_argv_for(os: Os) -> Vec<String> {
    match os {
        Os::Mac => vec!["open".into()],
        Os::Windows => vec!["rundll32".into(), "url.dll,FileProtocolHandler".into()],
        Os::Unix => vec!["xdg-open".into()],
    }
}

/// True where the default opener cannot show a page: Unix with neither `DISPLAY` nor
/// `WAYLAND_DISPLAY` set (`var` reads an environment variable; empty counts as unset).
pub fn headless(os: Os, var: impl Fn(&str) -> Option<String>) -> bool {
    let set = |k: &str| var(k).is_some_and(|v| !v.is_empty());
    os == Os::Unix && !set("DISPLAY") && !set("WAYLAND_DISPLAY")
}

/// How long [`open`] waits for the opener to fail. A browser still running after that is
/// a success (one that stays in the foreground).
const SETTLE: std::time::Duration = std::time::Duration::from_millis(1500);

/// Start the browser for `url`. BLOCKS up to [`SETTLE`] (a job thread only): an opener
/// that exits with an error in that time (`xdg-open` without a browser) is an `Err`, else
/// the child is reaped on a helper thread. Without a display the default opener is not
/// started. Errors name the program, never the URL (it may carry a session id).
pub fn open(url: &str, browser: Option<&[String]>) -> Result<(), String> {
    let Some(b) = browser else {
        return open_with(url, None);
    };
    match open_with(url, Some(b)) {
        Err(e) if !e.starts_with("refusing") => match open_with(url, None) {
            Ok(()) => Err(format!("{e} · {FELL_BACK}")),
            Err(e2) => Err(format!("{e}; the system opener also failed: {e2}")),
        },
        r => r,
    }
}

fn open_with(url: &str, browser: Option<&[String]>) -> Result<(), String> {
    let (prog, args) = match browser {
        Some(b) => build_argv(b, url)?,
        None => {
            if headless(Os::current(), |k| std::env::var(k).ok()) {
                return Err("no display".into());
            }
            build_argv(&default_argv_for(Os::current()), url)?
        }
    };
    let mut child = Command::new(&prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("could not start {prog}: {e}"))?;
    let t0 = std::time::Instant::now();
    while t0.elapsed() < SETTLE {
        match child.try_wait() {
            Ok(Some(st)) if st.success() => return Ok(()),
            Ok(Some(st)) => return Err(format!("{prog} failed ({st})")),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
            Err(e) => return Err(format!("{prog}: {e}")),
        }
    }
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Whether `prog` can be found: an existing path (with a separator) or a name on `PATH`.
pub fn program_found(prog: &str) -> bool {
    let p = std::path::Path::new(prog);
    if p.components().count() > 1 || p.is_absolute() {
        return p.is_file();
    }
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|d| {
        let f = d.join(prog);
        f.is_file() || (cfg!(windows) && f.with_extension("exe").is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }
    #[test]
    fn url_must_be_http_s_and_clean() {
        assert!(validate_url("https://claude.ai/code/x").is_ok());
        assert!(validate_url("http://localhost:3000/").is_ok());
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "--new-window",
            "ftp://x",
            "https://",
            "https://a b",
            "https://a\nb",
            "",
        ] {
            assert!(validate_url(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn url_is_appended_without_placeholder() {
        let (p, a) = build_argv(
            &v(&["chrome", "--profile-directory=Profile 2"]),
            "https://a.b/c",
        )
        .unwrap();
        assert_eq!(p, "chrome");
        assert_eq!(a, ["--profile-directory=Profile 2", "https://a.b/c"]);
    }
    #[test]
    fn placeholder_is_replaced_in_place_and_not_appended() {
        let (_, a) = build_argv(&v(&["x", "--open={url}", "--new-tab"]), "https://a.b/").unwrap();
        assert_eq!(a, ["--open=https://a.b/", "--new-tab"]);
    }
    #[test]
    fn url_stays_one_argument_whatever_it_holds() {
        let (_, a) = build_argv(&v(&["x"]), "https://a.b/?q=1&r=$(id);`x`").unwrap();
        assert_eq!(a, ["https://a.b/?q=1&r=$(id);`x`"]);
    }
    #[test]
    fn bad_input_is_refused_before_launch() {
        assert!(build_argv(&[], "https://a.b").is_err());
        assert!(build_argv(&v(&[" "]), "https://a.b").is_err());
        assert!(build_argv(&v(&["x"]), "file:///x").is_err());
        assert!(build_argv(&v(&["{url}"]), "https://a.b").is_err());
        assert!(open("file:///x", Some(&v(&["true"]))).is_err());
    }
    #[test]
    fn default_opener_per_os() {
        assert_eq!(default_argv_for(Os::Mac), ["open"]);
        assert_eq!(default_argv_for(Os::Unix), ["xdg-open"]);
        assert_eq!(
            default_argv_for(Os::Windows),
            ["rundll32", "url.dll,FileProtocolHandler"]
        );
        let (p, a) = build_argv(&default_argv_for(Os::Unix), "https://claude.ai/code/x").unwrap();
        assert_eq!(p, "xdg-open");
        assert_eq!(a, ["https://claude.ai/code/x"]);
    }
    #[test]
    fn headless_is_unix_without_a_display() {
        let none = |_: &str| None;
        let wl = |k: &str| (k == "WAYLAND_DISPLAY").then(|| "wayland-0".to_string());
        let empty = |_: &str| Some(String::new());
        assert!(headless(Os::Unix, none));
        assert!(headless(Os::Unix, empty));
        assert!(!headless(Os::Unix, wl));
        assert!(!headless(Os::Mac, none));
        assert!(!headless(Os::Windows, none));
    }
    #[test]
    fn profile_beats_global_beats_default() {
        let mut c = Config::default();
        assert!(browser_for(&c, None).is_none());
        c.global.browser = Some(v(&["g"]));
        let mut p = Profile::default();
        assert_eq!(browser_for(&c, Some(&p)).unwrap(), ["g"]);
        p.browser = Some(v(&["p"]));
        assert_eq!(browser_for(&c, Some(&p)).unwrap(), ["p"]);
    }
    #[test]
    fn missing_program_is_an_error_naming_the_program_only() {
        let e = open(
            "https://a.b/secret-id",
            Some(&v(&["/nonexistent/neil-browser"])),
        )
        .unwrap_err();
        assert!(e.contains("neil-browser") && !e.contains("secret-id"));
        assert!(!program_found("/nonexistent/neil-browser"));
        #[cfg(unix)]
        assert!(program_found("sh"));
    }
    #[test]
    fn chrome_command_per_os() {
        assert_eq!(
            chrome_argv(Os::Mac, Some("Profile 2")),
            [
                "open",
                "-na",
                "Google Chrome",
                "--args",
                "--profile-directory=Profile 2"
            ]
        );
        assert_eq!(
            chrome_argv(Os::Unix, Some("Default")),
            ["google-chrome", "--profile-directory=Default"]
        );
        assert_eq!(chrome_argv(Os::Unix, None), ["google-chrome"]);
        assert!(
            chrome_argv(Os::Windows, Some("Profile 1"))
                .last()
                .unwrap()
                .ends_with("Profile 1")
        );
        // A hostile folder name never becomes an argument.
        assert_eq!(chrome_argv(Os::Unix, Some("--evil")), ["google-chrome"]);
        let (p, a) = build_argv(&chrome_argv(Os::Mac, Some("Profile 2")), "https://a.b/c").unwrap();
        assert_eq!(p, "open");
        assert_eq!(a.last().unwrap(), "https://a.b/c");
    }
    #[test]
    fn open_section_picks_chrome_or_own_command() {
        let mut o = crate::config::OpenCfg::default();
        assert!(open_argv(&o, Os::Unix).is_none());
        o.browser = "chrome".into();
        o.chrome_profile = Some("Profile 2".into());
        assert_eq!(
            open_argv(&o, Os::Unix).unwrap()[1],
            "--profile-directory=Profile 2"
        );
        o.browser_cmd = Some(v(&["mybrowser", "{url}"]));
        assert_eq!(open_argv(&o, Os::Unix).unwrap(), ["mybrowser", "{url}"]);
        // `global.browser` still wins over `[open]`.
        let mut c = Config {
            open: o,
            ..Config::default()
        };
        c.global.browser = Some(v(&["g"]));
        assert_eq!(browser_for(&c, None).unwrap(), ["g"]);
    }
    #[test]
    fn chrome_profiles_come_from_local_state() {
        let j = r#"{"profile":{"info_cache":{"Profile 2":{"name":"Work"},"Default":{"name":"Person 1"},"../x":{"name":"bad"}}}}"#;
        let l = parse_chrome_profiles(j);
        assert_eq!(
            l,
            [
                ChromeProfile {
                    dir: "Default".into(),
                    name: "Person 1".into()
                },
                ChromeProfile {
                    dir: "Profile 2".into(),
                    name: "Work".into()
                },
            ]
        );
        assert!(parse_chrome_profiles("nope").is_empty());
        let env = |k: &str| Some(format!("/h/{k}"));
        assert!(
            local_state_path(Os::Mac, env)
                .unwrap()
                .ends_with("Chrome/Local State")
        );
        assert!(
            local_state_path(Os::Unix, |k| (k == "HOME").then(|| "/h".into()))
                .unwrap()
                .ends_with(".config/google-chrome/Local State")
        );
        assert!(local_state_path(Os::Windows, env).is_some());
    }
    #[cfg(unix)]
    #[test]
    fn a_failing_browser_falls_back_and_says_so() {
        // `false` exits 1; the OS opener may be absent here, so only the message shape is fixed.
        let e = open("https://a.b/", Some(&v(&["false"]))).unwrap_err();
        assert!(e.contains("false failed"), "{e}");
        assert!(fell_back(&e) || e.contains("also failed"), "{e}");
    }
    #[test]
    fn picker_options_map_back_to_the_folder() {
        let l = vec![ChromeProfile {
            dir: "Profile 2".into(),
            name: "Work".into(),
        }];
        let o = chrome_pick_options(&l);
        assert_eq!(chrome_dir_of(&o[0]), "Profile 2");
        assert_eq!(chrome_dir_of("Default"), "Default");
    }
}
