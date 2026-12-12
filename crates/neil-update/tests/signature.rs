//! SA-08: minisign release signatures. The test vector is the public one from the
//! `minisign-verify` crate (a prehashed signature over `b"test"`, trusted comment
//! `file:test`); no key material of this project is involved.
use neil_update::Error;
use neil_update::signature::*;

const KEY: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
const SIG: &str = "untrusted comment: signature from minisign secret key
RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=
trusted comment: timestamp:1556193335\tfile:test
y/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==
";
const LEGACY_SIG: &str = "untrusted comment: signature from minisign secret key
RWQf6LRCGA9i59SLOFxz6NxvASXDJeRtuZykwQepbDEGt87ig1BNpWaVWuNrm73YiIiJbq71Wi+dP9eKL8OC351vwIasSSbXxwA=
trusted comment: timestamp:1555779966\tfile:test
QtKMXWyYcwdpZAlPF7tE2ENJkRd1ujvKjlj1m9RtHTBnZPa5WKU5uWRs5GoP5M/VqE81QFuMKI5k/SfNQUaOAA==
";

fn bad(r: Result<(), Error>) -> bool {
    matches!(r, Err(Error::BadSignature(_)))
}

#[test]
fn embedded_key_parses_or_is_the_placeholder() {
    // The compiled-in key is either the documented placeholder (refused, fail closed) or a
    // real minisign key that parses.
    if release_public_key() == PLACEHOLDER_PUBLIC_KEY {
        assert!(matches!(release_key(), Err(Error::SigningKeyNotConfigured)));
    } else {
        release_key().expect("RELEASE_PUBLIC_KEY must be a valid minisign public key");
    }
}

#[test]
fn placeholder_fails_closed_with_a_clear_message() {
    let e = parse_public_key(PLACEHOLDER_PUBLIC_KEY).err().unwrap();
    assert!(matches!(e, Error::SigningKeyNotConfigured));
    let msg = e.to_string();
    assert!(msg.contains("signing key"), "{msg}");
    assert!(msg.contains("installer"), "{msg}");
    assert!(bad(parse_public_key("not a key").map(|_| ())));
}

#[test]
fn good_signature_verifies() {
    let k = parse_public_key(KEY).unwrap();
    verify_signature(&k, b"test", SIG, "test").unwrap();
}

#[test]
fn tampered_bytes_wrong_file_legacy_and_garbage_are_refused() {
    let k = parse_public_key(KEY).unwrap();
    assert!(bad(verify_signature(&k, b"Test", SIG, "test")));
    // A valid signature for another archive name (other target or version).
    assert!(bad(verify_signature(&k, b"test", SIG, "tes")));
    assert!(bad(verify_signature(&k, b"test", SIG, "other.tar.gz")));
    // Legacy (non-prehashed) signatures are not accepted.
    assert!(bad(verify_signature(&k, b"test", LEGACY_SIG, "test")));
    assert!(bad(verify_signature(&k, b"test", "", "test")));
    assert!(bad(verify_signature(&k, b"test", "garbage\nmore", "test")));
    // A different key (same signature) is refused.
    let other =
        parse_public_key("RWTAPRW2qy9FjsBiMVwG7Wo9XjQgjL6/S8JCeWqPj6ZJ1XKDqHqwvvYe").unwrap();
    assert!(bad(verify_signature(&other, b"test", SIG, "test")));
}

#[test]
fn key_line_reads_minisign_pub_format() {
    let pub_file =
        format!("# note\nuntrusted comment: minisign public key E7620F1842B4E81F\n{KEY}\n\n");
    assert_eq!(key_line(&pub_file), KEY);
    assert_eq!(key_line("# only comments\n"), "");
    assert!(matches!(
        parse_public_key(key_line("")),
        Err(Error::SigningKeyNotConfigured)
    ));
}

#[test]
fn signature_asset_name() {
    assert_eq!(
        signature_name("neil-1.0.0-x.tar.gz"),
        "neil-1.0.0-x.tar.gz.minisig"
    );
}
