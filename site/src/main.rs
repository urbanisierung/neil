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

/// A tiny static server for local previews only. Loopback, GET, no directory listing.
fn serve(out: &Path, port: u16) -> Result<(), String> {
    let l = TcpListener::bind(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    println!("serving {} at http://127.0.0.1:{port}", out.display());
    for stream in l.incoming().flatten() {
        let mut stream = stream;
        let mut line = String::new();
        if BufReader::new(&stream).read_line(&mut line).is_err() {
            continue;
        }
        let path = line.split_whitespace().nth(1).unwrap_or("/");
        let path = path.split(['?', '#']).next().unwrap_or("/");
        let rel = path.trim_start_matches('/');
        let safe = !rel.split('/').any(|s| s == ".." || s.starts_with('.'));
        let mut file = out.join(rel);
        if file.is_dir() {
            file = file.join("index.html");
        }
        let (status, file) = if safe && file.is_file() {
            ("200 OK", file)
        } else {
            ("404 Not Found", out.join("404.html"))
        };
        let body = std::fs::read(&file).unwrap_or_default();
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
