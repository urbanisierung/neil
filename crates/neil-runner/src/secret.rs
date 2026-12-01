use std::io::{self, BufRead};
use zeroize::Zeroizing;

/// A secret value. Only obtainable from stdin or the OS keychain.
/// Deliberately has no `Debug`, `Display`, `Clone` or `Serialize`; zeroized on drop.
///
/// ```compile_fail
/// fn needs_ser<T: serde::Serialize>() {}
/// needs_ser::<neil_runner::Secret>();
/// ```
///
/// ```compile_fail
/// let s = neil_runner::Secret::from_reader_line(&mut &b"x\n"[..]).unwrap();
/// println!("{:?}", s);
/// ```
pub struct Secret(Zeroizing<String>);

impl Secret {
    /// Reads one line from stdin (trailing newline stripped; empty ⇒ error).
    pub fn from_stdin_line() -> io::Result<Self> {
        Self::from_reader_line(&mut io::stdin().lock())
    }

    /// Reads one line from any buffered reader (stdin in production).
    pub fn from_reader_line<R: BufRead>(r: &mut R) -> io::Result<Self> {
        let mut buf = Zeroizing::new(String::new());
        r.read_line(&mut buf)?;
        let t = buf.trim_end_matches(['\r', '\n']);
        if t.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty secret"));
        }
        Ok(Self(Zeroizing::new(t.to_string())))
    }

    #[cfg(feature = "keychain")]
    pub fn from_keychain(service: &str, user: &str) -> Result<Self, keyring::Error> {
        let e = keyring::Entry::new(service, user)?;
        Ok(Self(Zeroizing::new(e.get_password()?)))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}
