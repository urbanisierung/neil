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

/// The OS default opener.
fn default_argv() -> Vec<String> {
    #[cfg(target_os = "macos")]
    return vec!["open".into()];
    #[cfg(windows)]
    return vec!["rundll32".into(), "url.dll,FileProtocolHandler".into()];
    #[cfg(all(unix, not(target_os = "macos")))]
    vec!["xdg-open".into()]
}

/// Start the browser for `url` and return at once; the child is reaped on a helper thread.
/// Errors name the program, never the URL (it may carry a session id).
pub fn open(url: &str, browser: Option<&[String]>) -> Result<(), String> {
    let (prog, args) = match browser {
        Some(b) => build_argv(b, url)?,
        None => build_argv(&default_argv(), url)?,
    };
    let mut child = Command::new(&prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("could not start {prog}: {e}"))?;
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
