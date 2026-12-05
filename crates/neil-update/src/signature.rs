//! Release signature check (minisign, Ed25519 over the BLAKE2b-512 prehash).
//!
//! Every release archive ships a `<archive>.minisig` made by the owner's minisign key in
//! the `sign` job of `release-build.yml` (see `docs/RELEASING.md`). The updater checks it
//! against the compiled-in key (`release-key.pub`) before anything is extracted, and fails
//! closed: no key, no signature, a bad signature or a signature for another file stops
//! the update.

use crate::{Error, Result};
use minisign_verify::{PublicKey, Signature};

/// Marker of the not-yet-configured key in `release-key.pub`. While the file holds it,
/// every install is refused with [`Error::SigningKeyNotConfigured`].
pub const PLACEHOLDER_PUBLIC_KEY: &str = "PLACEHOLDER-REPLACE-WITH-MINISIGN-PUBLIC-KEY";

/// `release-key.pub` as compiled in: the single place the release public key lives.
pub const RELEASE_KEY_FILE: &str = include_str!("../release-key.pub");

/// The base64 minisign public key from a `minisign.pub`-style text: the last line that is
/// neither empty, a `#` comment nor an `untrusted comment:` line.
pub fn key_line(text: &str) -> &str {
    text.lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("untrusted comment:"))
        .unwrap_or("")
}

/// The compiled-in public key (base64). It is the placeholder until the owner sets the
/// key (`docs/RELEASING.md`); until then `neil update` refuses to install.
pub fn release_public_key() -> &'static str {
    key_line(RELEASE_KEY_FILE)
}

/// Asset name of the signature for `archive`.
pub fn signature_name(archive: &str) -> String {
    format!("{archive}.minisig")
}

/// The compiled-in key, or [`Error::SigningKeyNotConfigured`] while it is the placeholder.
pub fn release_key() -> Result<PublicKey> {
    parse_public_key(release_public_key())
}

/// Parse a base64 minisign public key; the placeholder is refused.
pub fn parse_public_key(b64: &str) -> Result<PublicKey> {
    let b64 = b64.trim();
    if b64.is_empty() || b64 == PLACEHOLDER_PUBLIC_KEY {
        return Err(Error::SigningKeyNotConfigured);
    }
    PublicKey::from_base64(b64).map_err(|e| Error::BadSignature(format!("public key: {e}")))
}

/// Fail closed unless `sig_text` is a valid prehashed minisign signature by `key` over
/// `bytes` whose trusted comment names `file_name` (`file:<name>`), so a signature for
/// another archive, target or version is refused.
pub fn verify_signature(
    key: &PublicKey,
    bytes: &[u8],
    sig_text: &str,
    file_name: &str,
) -> Result<()> {
    let sig = Signature::decode(sig_text.trim())
        .map_err(|e| Error::BadSignature(format!("signature file: {e}")))?;
    // Legacy (non-prehashed) signatures are refused.
    key.verify(bytes, &sig, false)
        .map_err(|e| Error::BadSignature(e.to_string()))?;
    let want = format!("file:{file_name}");
    if !sig.trusted_comment().split_whitespace().any(|t| t == want) {
        return Err(Error::BadSignature(format!(
            "signature is for another file (trusted comment {:?})",
            sig.trusted_comment()
        )));
    }
    Ok(())
}
