//! Slack now comes through Claude's own connector. Old `[bridges.slack*]` sections still load
//! (ignored) and are never written back.
use neil_core::config::*;

#[test]
fn old_slack_sections_load_and_are_ignored() {
    let c = load_str(
        "[bridges.slack]\nenabled = true\nchannel = \"#x\"\n\
         [bridges.slack_threads]\nenabled = true\nchannels = [\"C1\"]\n",
    )
    .unwrap();
    let out = toml::to_string(&c).unwrap();
    assert!(!out.contains("slack"), "{out}");
}

#[test]
fn token_key_is_still_refused() {
    assert!(load_str("[bridges.slack_threads]\ntoken = \"xoxp-1\"\n").is_err());
}
