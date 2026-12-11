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

/// The browser argv of `profile` (else the global one); `None` = the OS default.
pub fn browser_for<'a>(cfg: &'a Config, profile: Option<&'a Profile>) -> Option<&'a [String]> {
    let p = profile.and_then(|p| p.browser.as_deref());
    p.or(cfg.global.browser.as_deref())
        .filter(|b| !b.is_empty())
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
    let (prog, args) = match browser {
        Some(b) => build_argv(b, url)?,
        None => {
            if headless(Os::current(), |k| std::env::var(k).ok()) {
                return Err("no display (DISPLAY and WAYLAND_DISPLAY are unset)".into());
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
    #[cfg(unix)]
    #[test]
    fn an_opener_that_fails_fast_is_an_error() {
        assert!(open("https://a.b/c", Some(&v(&["false"]))).is_err());
        assert!(open("https://a.b/c", Some(&v(&["true"]))).is_ok());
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
}
