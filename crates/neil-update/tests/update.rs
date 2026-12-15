use neil_update::*;
use std::io::Write;

fn v(s: &str) -> Version {
    s.parse().unwrap()
}

#[test]
fn version_parse_and_compare() {
    assert_eq!(v("v1.2.3"), v("1.2.3"));
    assert_eq!(v("1.2.3+build.5").to_string(), "1.2.3");
    assert!(v("0.10.0") > v("0.9.9"));
    assert!(v("1.0.0") > v("1.0.0-rc.1"));
    assert!(v("1.0.0-rc.2") > v("1.0.0-rc.1"));
    assert!(v("1.0.0-rc.10") > v("1.0.0-rc.2"));
    assert!(v("1.0.0-beta") > v("1.0.0-alpha.1"));
    assert!(v("1.0.0-alpha.1") > v("1.0.0-alpha"));
    for bad in [
        "", "1", "1.2", "1.2.3.4", "x.1.2", "1.2.3-", "1..3", "-1.2.3",
    ] {
        assert!(bad.parse::<Version>().is_err(), "{bad:?}");
    }
}

#[test]
fn targets_and_asset_names() {
    assert_eq!(
        target_for("linux", "x86_64"),
        Some("x86_64-unknown-linux-gnu")
    );
    assert_eq!(target_for("macos", "aarch64"), Some("aarch64-apple-darwin"));
    assert_eq!(target_for("windows", "aarch64"), None);
    assert_eq!(
        asset_name(&v("1.2.3"), "aarch64-unknown-linux-gnu"),
        "neil-1.2.3-aarch64-unknown-linux-gnu.tar.gz"
    );
    assert_eq!(
        asset_name(&v("1.2.3"), "x86_64-pc-windows-msvc"),
        "neil-1.2.3-x86_64-pc-windows-msvc.zip"
    );
}

fn release(names: &[&str]) -> Release {
    let assets: Vec<_> = names
        .iter()
        .map(|n| serde_json::json!({"name": n, "browser_download_url": format!("https://github.com/x/{n}")}))
        .collect();
    serde_json::from_value(serde_json::json!({"tag_name": "v0.3.0", "assets": assets, "extra": 1}))
        .unwrap()
}

#[test]
fn asset_selection() {
    let t = "x86_64-unknown-linux-gnu";
    let r = release(&[
        "neil-0.3.0-aarch64-unknown-linux-gnu.tar.gz",
        "neil-0.3.0-x86_64-unknown-linux-gnu.tar.gz",
        "neil-0.3.0-x86_64-unknown-linux-gnu.tar.gz.sha256",
        "neil-0.3.0-x86_64-unknown-linux-gnu.tar.gz.minisig",
    ]);
    let s = select_asset(&r, t).unwrap();
    assert_eq!(s.archive.name, "neil-0.3.0-x86_64-unknown-linux-gnu.tar.gz");
    assert_eq!(
        s.sha256.name,
        "neil-0.3.0-x86_64-unknown-linux-gnu.tar.gz.sha256"
    );
    assert_eq!(
        s.signature.name,
        "neil-0.3.0-x86_64-unknown-linux-gnu.tar.gz.minisig"
    );
    // Missing checksum => refuse.
    let r = release(&[
        "neil-0.3.0-x86_64-unknown-linux-gnu.tar.gz",
        "neil-0.3.0-x86_64-unknown-linux-gnu.tar.gz.minisig",
    ]);
    assert!(matches!(
        select_asset(&r, t),
        Err(Error::MissingAsset { .. })
    ));
    // Missing signature => refuse (an unsigned release is never installed).
    let r = release(&[
        "neil-0.3.0-x86_64-unknown-linux-gnu.tar.gz",
        "neil-0.3.0-x86_64-unknown-linux-gnu.tar.gz.sha256",
    ]);
    assert!(matches!(
        select_asset(&r, t),
        Err(Error::MissingAsset { name, .. }) if name.ends_with(".minisig")
    ));
}

#[test]
fn checksum_file_and_verify() {
    let h = sha256_hex(b"hello");
    assert_eq!(
        parse_sha256_file(&format!("{h}  a.tar.gz\n"), "a.tar.gz").unwrap(),
        h
    );
    assert_eq!(
        parse_sha256_file(&format!("{h} *a.tar.gz"), "a.tar.gz").unwrap(),
        h
    );
    assert_eq!(parse_sha256_file(&h.to_uppercase(), "a.tar.gz").unwrap(), h);
    assert!(parse_sha256_file(&format!("{h}  b.tar.gz"), "a.tar.gz").is_err());
    assert!(parse_sha256_file("nothex  a.tar.gz", "a.tar.gz").is_err());
    verify_sha256(b"hello", &h).unwrap();
    assert!(matches!(
        verify_sha256(b"hellO", &h),
        Err(Error::ChecksumMismatch { .. })
    ));
}

fn tar_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut b = tar::Builder::new(gz);
    for (p, d) in entries {
        let mut h = tar::Header::new_gnu();
        h.set_size(d.len() as u64);
        h.set_mode(0o755);
        h.set_cksum();
        b.append_data(&mut h, p, *d).unwrap();
    }
    b.into_inner().unwrap().finish().unwrap()
}

#[test]
fn extract_from_fixture_archives() {
    let t = "x86_64-unknown-linux-gnu";
    let a = tar_gz(&[
        ("neil-0.3.0-x/README.md", b"readme"),
        ("neil-0.3.0-x/neil", b"\x7fELF-bin"),
    ]);
    assert_eq!(extract_binary(&a, t).unwrap(), b"\x7fELF-bin");
    let a = tar_gz(&[("neil-0.3.0-x/neilx", b"no")]);
    assert!(matches!(extract_binary(&a, t), Err(Error::NoBinary(_))));

    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("neil-0.3.0-w/neil.exe", o).unwrap();
    z.write_all(b"MZ-bin").unwrap();
    let a = z.finish().unwrap().into_inner();
    assert_eq!(
        extract_binary(&a, "x86_64-pc-windows-msvc").unwrap(),
        b"MZ-bin"
    );
}

#[test]
fn url_allowlist() {
    let ok = |s: &str| check_url(&reqwest::Url::parse(s).unwrap()).is_ok();
    assert!(ok(
        "https://api.github.com/repos/urbanisierung/neil/releases/latest"
    ));
    assert!(ok(
        "https://github.com/urbanisierung/neil/releases/download/v1.0.0/x.tar.gz"
    ));
    // SA-32: on GitHub's own hosts only this repository's paths.
    assert!(!ok("https://api.github.com/repos/a/b/releases/latest"));
    assert!(!ok("https://github.com/evil/neil/releases/download/v1/x"));
    assert!(!ok("https://github.com/urbanisierung/neil-evil/x"));
    assert!(!ok("https://github.com/urbanisierung/neil/../evil/x"));
    assert!(ok("https://objects.githubusercontent.com/x"));
    assert!(ok("https://release-assets.githubusercontent.com/x"));
    assert!(!ok("http://github.com/x"));
    assert!(!ok("https://github.com.evil.com/x"));
    assert!(!ok("https://evil.com/github.com"));
    assert!(!ok("https://github.com:8443/x"));
    assert!(!ok("https://user@github.com/x"));
}

#[test]
fn startup_gating_and_cache() {
    let none = |_: &str| None;
    // Tests run as debug builds: never allowed here.
    assert!(!auto_check_allowed(true, none));
    assert!(!auto_check_allowed(false, none));
    let ci = |k: &str| (k == "CI").then(|| "true".to_string());
    assert!(!auto_check_allowed(true, ci));

    let c = CheckCache {
        checked_at: 1_000,
        latest: Some("0.2.0".into()),
    };
    assert!(!check_due(&c, 1_000 + CHECK_INTERVAL_SECS - 1));
    assert!(check_due(&c, 1_000 + CHECK_INTERVAL_SECS));
    assert!(check_due(&c, 10)); // clock went backwards
    assert!(check_due(&CheckCache::default(), CHECK_INTERVAL_SECS));

    let d = tempfile::tempdir().unwrap();
    let p = cache_path(d.path());
    assert_eq!(read_cache(&p), CheckCache::default());
    std::fs::write(&p, serde_json::to_vec(&c).unwrap()).unwrap();
    assert_eq!(read_cache(&p), c);
    std::fs::write(&p, b"garbage").unwrap();
    assert_eq!(read_cache(&p), CheckCache::default());

    assert!(notice("0.1.0", Some("0.2.0")).unwrap().contains("0.2.0"));
    assert_eq!(notice("0.2.0", Some("0.2.0")), None);
    assert_eq!(notice("0.2.0", None), None);
    assert_eq!(notice("0.2.0", Some("junk")), None);
}

#[test]
fn extract_caps_the_entry_size() {
    let t = "x86_64-unknown-linux-gnu";
    let big = vec![0u8; 4096];
    let a = tar_gz(&[("neil-0.3.0-x/neil", &big)]);
    assert_eq!(extract_binary_capped(&a, t, 4096).unwrap().len(), 4096);
    assert!(matches!(
        extract_binary_capped(&a, t, 4095),
        Err(Error::EntryTooLarge(4095))
    ));

    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("neil.exe", o).unwrap();
    z.write_all(&big).unwrap();
    let a = z.finish().unwrap().into_inner();
    let w = "x86_64-pc-windows-msvc";
    assert!(extract_binary_capped(&a, w, 4096).is_ok());
    assert!(matches!(
        extract_binary_capped(&a, w, 100),
        Err(Error::EntryTooLarge(100))
    ));
    assert_eq!(MAX_BINARY, 512 * 1024 * 1024);
}

#[test]
fn install_mode_never_widens() {
    assert_eq!(install_mode(None), 0o755);
    assert_eq!(install_mode(Some(0o100755)), 0o755);
    assert_eq!(install_mode(Some(0o100700)), 0o700);
    assert_eq!(install_mode(Some(0o100750)), 0o750);
    // group/world write and setuid/setgid/sticky are dropped.
    assert_eq!(install_mode(Some(0o100777)), 0o755);
    assert_eq!(install_mode(Some(0o106775)), 0o755);
    // owner execute is always kept so the new binary runs.
    assert_eq!(install_mode(Some(0o100600)), 0o700);
}
