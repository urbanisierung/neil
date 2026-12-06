//! `neil-site build [OUT]` writes the site (default `site/dist`).
//! `neil-site serve [PORT]` builds, then serves it on 127.0.0.1 (default 4321).

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn site_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn build(out: &Path) -> Result<(), String> {
    let r = neil_site::build(&site_dir(), out)?;
    for m in &r.missing {
        eprintln!("warn: screenshot not found, left as is: {m}");
    }
    println!(
        "built {} pages ({} docs), {} screenshots -> {}",
        r.pages.len(),
        r.docs.len(),
        r.screenshots.len(),
        out.display()
    );
    Ok(())
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "xml" => "application/xml",
        _ => "text/plain; charset=utf-8",
    }
}

/// Host header value is loopback (with or without a port): blocks DNS rebinding.
fn host_ok(v: &str) -> bool {
    let v = v.trim();
    let name = if let Some(rest) = v.strip_prefix('[') {
        match rest.split_once(']') {
            Some((n, "")) => n,
            Some((n, p)) if p.strip_prefix(':').is_some_and(valid_port) => n,
            _ => return false,
        }
    } else {
        match v.split_once(':') {
            Some((n, p)) if valid_port(p) => n,
            Some(_) => return false,
            None => v,
        }
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    )
}

fn valid_port(p: &str) -> bool {
    !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit())
}

/// Map a request path to a file under `root`: `None` unless the canonical file stays inside
/// the canonical root. Backslashes, `..` in any form and dot-files are refused (Windows
/// treats `\` as a separator), and symlinks are resolved before the check.
fn resolve(root: &Path, req: &str) -> Option<PathBuf> {
    if req.contains(['\\', '\0']) || req.contains(':') {
        return None;
    }
    let rel = req.trim_start_matches('/');
    if rel.split('/').any(|s| s == ".." || s.starts_with('.')) {
        return None;
    }
    let root = root.canonicalize().ok()?;
    let mut file = root.join(rel);
    if file.is_dir() {
        file = file.join("index.html");
    }
    let file = file.canonicalize().ok()?;
    (file.starts_with(&root) && file.is_file()).then_some(file)
}

/// A tiny static server for local previews only. Loopback, GET, no directory listing.
fn serve(out: &Path, port: u16) -> Result<(), String> {
    let l = TcpListener::bind(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    println!("serving {} at http://127.0.0.1:{port}", out.display());
    for stream in l.incoming().flatten() {
        let mut stream = stream;
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
        let mut rd = BufReader::new(&stream);
        let mut line = String::new();
        if rd.read_line(&mut line).is_err() {
            continue;
        }
        let mut host = None;
        for _ in 0..64 {
            let mut h = String::new();
            if rd.read_line(&mut h).is_err() || h.trim().is_empty() {
                break;
            }
            if let Some((k, v)) = h.split_once(':')
                && k.eq_ignore_ascii_case("host")
            {
                host = Some(v.trim().to_string());
            }
        }
        let host_good = host.as_deref().is_some_and(host_ok);
        let path = line.split_whitespace().nth(1).unwrap_or("/");
        let path = path.split(['?', '#']).next().unwrap_or("/");
        let found = if host_good { resolve(out, path) } else { None };
        let (status, file) = match found {
            Some(f) => ("200 OK", f),
            None if !host_good => ("403 Forbidden", out.join("404.html")),
            None => ("404 Not Found", out.join("404.html")),
        };
        let body = if status.starts_with("403") {
            b"forbidden".to_vec()
        } else {
            std::fs::read(&file).unwrap_or_default()
        };
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            content_type(&file),
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&body);
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dist = site_dir().join("dist");
    let res = match args.first().map(String::as_str) {
        Some("build") | None => build(&args.get(1).map_or(dist, PathBuf::from)),
        Some("serve") => {
            let port = args.get(1).and_then(|p| p.parse().ok()).unwrap_or(4321);
            build(&dist).and_then(|()| serve(&dist, port))
        }
        Some(other) => Err(format!(
            "unknown command `{other}`; use `build [OUT]` or `serve [PORT]`"
        )),
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_header() {
        for ok in [
            "localhost",
            "localhost:4321",
            "127.0.0.1:80",
            "[::1]:4321",
            "[::1]",
            "LocalHost",
        ] {
            assert!(host_ok(ok), "{ok}");
        }
        for bad in [
            "evil.com",
            "evil.com:4321",
            "127.0.0.1.evil.com",
            "localhost.evil.com",
            "localhost:",
            "localhost:x",
            "[::1]x",
            "",
            "127.0.0.1:80:80",
        ] {
            assert!(!host_ok(bad), "{bad}");
        }
    }

    #[test]
    fn paths_stay_under_root() {
        let d = std::env::temp_dir().join(format!("neil-site-test-{}", std::process::id()));
        let root = d.join("dist");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("index.html"), "i").unwrap();
        std::fs::write(root.join("sub/a.css"), "a").unwrap();
        std::fs::write(d.join("secret.txt"), "s").unwrap();
        assert!(resolve(&root, "/").is_some());
        assert!(resolve(&root, "/sub/a.css").is_some());
        for bad in [
            "/../secret.txt",
            "/sub/..\\..\\secret.txt",
            "/..\\secret.txt",
            "/sub/../../secret.txt",
            "/%2e%2e/secret.txt",
            "/C:/Windows/win.ini",
            "/nope",
        ] {
            assert!(resolve(&root, bad).is_none(), "{bad}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(d.join("secret.txt"), root.join("link.txt")).unwrap();
            assert!(resolve(&root, "/link.txt").is_none());
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
