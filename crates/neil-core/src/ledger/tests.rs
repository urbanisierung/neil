use super::parse::{Accumulator, day_string, parse};
use super::paths;
use std::io::BufReader;
use std::path::Path;

const MAIN: &str = include_str!("fixtures/main.jsonl");
const AGENT: &str = include_str!("fixtures/agent-a.jsonl");

#[test]
fn repeated_message_id_counts_once_with_last_usage() {
    let p = parse(MAIN.as_bytes(), 0);
    let s = p
        .sums
        .iter()
        .find(|s| s.model == "claude-opus-5-5")
        .unwrap();
    assert_eq!(s.messages, 1);
    assert_eq!((s.tokens.input, s.tokens.output), (10, 7));
    assert_eq!((s.tokens.cache_write_5m, s.tokens.cache_write_1h), (30, 10));
    assert_eq!(p.cli_version.as_deref(), Some("2.0.1"));
}

#[test]
fn broken_line_skipped_missing_usage_zero_and_absent_breakdown_is_5m() {
    let p = parse(MAIN.as_bytes(), 0);
    assert_eq!(p.skipped, 1);
    let m2 = p
        .sums
        .iter()
        .find(|s| s.day == "2026-03-01" && s.model == "claude-sonnet-5-5")
        .unwrap();
    assert_eq!((m2.messages, m2.tokens.input, m2.tokens.output), (1, 0, 0));
    let m3 = p.sums.iter().find(|s| s.day == "2026-03-02").unwrap();
    assert_eq!(m3.tokens.cache_write_5m, 8);
    assert_eq!(m3.tokens.cache_write_1h, 0);
}

#[test]
fn subagent_file_is_sidechain_with_own_model_and_dedupes_across_files() {
    let mut a = Accumulator::new(0);
    a.read(BufReader::new(MAIN.as_bytes()), false);
    a.read(BufReader::new(AGENT.as_bytes()), true);
    let sums = a.finish();
    let side = sums
        .iter()
        .find(|s| s.sidechain && s.model == "claude-haiku-5-5")
        .unwrap();
    assert_eq!(side.tokens.input, 2);
    // msg_1 appears in both files: counted once (last read wins, as sidechain)
    let opus: u64 = sums
        .iter()
        .filter(|s| s.model == "claude-opus-5-5")
        .map(|s| s.messages)
        .sum();
    assert_eq!(opus, 1);
}

#[test]
fn local_day_uses_offset() {
    let p = parse(MAIN.as_bytes(), -11 * 3600);
    assert!(
        p.sums
            .iter()
            .any(|s| s.day == "2026-02-28" || s.day == "2026-03-01")
    );
    assert_eq!(day_string(0, 3600).as_deref(), Some("1970-01-01"));
    assert_eq!(day_string(0, -3600).as_deref(), Some("1969-12-31"));
}

#[test]
fn output_never_carries_content() {
    let dbg = format!("{:?}", parse(MAIN.as_bytes(), 0));
    assert!(!dbg.contains("SECRET"));
}

#[test]
fn paths_mangle_and_discover() {
    assert_eq!(paths::mangle("/home/u/my.repo"), "-home-u-my-repo");
    assert_eq!(
        paths::config_dir(None, Path::new("/h")),
        Path::new("/h/.claude")
    );
    assert_eq!(
        paths::config_dir(Some(Path::new("/c")), Path::new("/h")),
        Path::new("/c")
    );
    let d = tempfile::tempdir().unwrap();
    let sub = paths::subagent_dir(d.path(), "/a/b", "sid");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("agent-1.jsonl"), "").unwrap();
    std::fs::write(sub.join("other.txt"), "").unwrap();
    let f = paths::transcript_files(d.path(), "/a/b", "sid", Some("old"));
    assert_eq!(f.len(), 3);
    assert!(!f[0].sidechain && f[1].sidechain && !f[2].sidechain);
    assert!(f[2].path.ends_with("old.jsonl"));
    assert_eq!(
        paths::transcript_files(d.path(), "/a/b", "sid", Some("sid")).len(),
        2
    );
}
