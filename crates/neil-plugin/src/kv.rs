//! Per-plugin key-value storage (capability `kv`).
//!
//! One small JSON file per plugin (`<plugin dir>/kv.json`, mode 0600, written
//! atomically), or memory only. Hard limits keep a plugin from filling the disk:
//! keys up to 128 bytes, values up to 64 KiB, 256 keys, 1 MiB in total. A plugin
//! only ever gets its own store; the host never reads it for other purposes.
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

pub const MAX_KEY: usize = 128;
pub const MAX_VALUE: usize = 64 * 1024;
pub const MAX_KEYS: usize = 256;
pub const MAX_TOTAL: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KvError {
    /// Empty or malformed key.
    Invalid,
    /// A limit would be exceeded.
    Quota,
    /// The store could not be saved (the change is rolled back).
    Io,
}

#[derive(Debug, Default)]
pub struct KvStore {
    path: Option<PathBuf>,
    map: BTreeMap<String, String>,
    bytes: usize,
}

fn valid_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= MAX_KEY && k.chars().all(|c| !c.is_control())
}

impl KvStore {
    /// A store that is never written to disk.
    pub fn memory() -> Self {
        Self::default()
    }

    /// Opens (or starts) the store at `path`. An unreadable or oversized file starts
    /// empty rather than failing the plugin.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let map: BTreeMap<String, String> = fs::metadata(&path)
            .ok()
            .filter(|m| m.len() <= (MAX_TOTAL * 2) as u64)
            .and_then(|_| fs::read_to_string(&path).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let bytes = map.iter().map(|(k, v)| k.len() + v.len()).sum();
        Self {
            path: Some(path),
            map,
            bytes,
        }
    }

    pub fn get(&self, key: &str) -> Result<Option<String>, KvError> {
        if !valid_key(key) {
            return Err(KvError::Invalid);
        }
        Ok(self.map.get(key).cloned())
    }

    pub fn set(&mut self, key: &str, value: &str) -> Result<(), KvError> {
        if !valid_key(key) {
            return Err(KvError::Invalid);
        }
        if value.len() > MAX_VALUE {
            return Err(KvError::Quota);
        }
        let old = self.map.get(key).map(|v| key.len() + v.len());
        let new_bytes = self.bytes - old.unwrap_or(0) + key.len() + value.len();
        if new_bytes > MAX_TOTAL || (old.is_none() && self.map.len() >= MAX_KEYS) {
            return Err(KvError::Quota);
        }
        let prev = self.map.insert(key.to_string(), value.to_string());
        let prev_bytes = self.bytes;
        self.bytes = new_bytes;
        if self.save().is_err() {
            match prev {
                Some(p) => self.map.insert(key.to_string(), p),
                None => self.map.remove(key),
            };
            self.bytes = prev_bytes;
            return Err(KvError::Io);
        }
        Ok(())
    }

    pub fn delete(&mut self, key: &str) -> Result<(), KvError> {
        if !valid_key(key) {
            return Err(KvError::Invalid);
        }
        if let Some(v) = self.map.remove(key) {
            self.bytes -= key.len() + v.len();
            if self.save().is_err() {
                self.bytes += key.len() + v.len();
                self.map.insert(key.to_string(), v);
                return Err(KvError::Io);
            }
        }
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let json = serde_json::to_vec(&self.map).map_err(io::Error::other)?;
        write_private(path, &json)
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(&tmp)?.write_all(bytes)?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_persist() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("kv.json");
        let mut s = KvStore::open(&p);
        assert_eq!(s.get("a").unwrap(), None);
        s.set("a", "1").unwrap();
        s.set("a", "2").unwrap();
        drop(s);
        let mut s = KvStore::open(&p);
        assert_eq!(s.get("a").unwrap().as_deref(), Some("2"));
        s.delete("a").unwrap();
        assert!(KvStore::open(&p).is_empty());
    }

    #[test]
    fn limits() {
        let mut s = KvStore::memory();
        assert_eq!(s.set("", "x"), Err(KvError::Invalid));
        assert_eq!(s.set("k\n", "x"), Err(KvError::Invalid));
        assert_eq!(s.set("k", &"x".repeat(MAX_VALUE + 1)), Err(KvError::Quota));
        for i in 0..MAX_KEYS {
            s.set(&format!("k{i}"), "v").unwrap();
        }
        assert_eq!(s.set("one-more", "v"), Err(KvError::Quota));
        s.set("k0", "changed").unwrap(); // existing keys can still change
        let mut s = KvStore::memory();
        for i in 0..15 {
            s.set(&format!("big{i}"), &"x".repeat(MAX_VALUE - 1))
                .unwrap();
        }
        assert_eq!(s.set("over", &"x".repeat(MAX_VALUE)), Err(KvError::Quota));
    }

    #[test]
    fn failed_save_rolls_back() {
        let d = tempfile::tempdir().unwrap();
        let mut s = KvStore::open(d.path().join("missing-dir/kv.json"));
        assert_eq!(s.set("a", "1"), Err(KvError::Io));
        assert_eq!(s.get("a").unwrap(), None);
    }

    #[cfg(unix)]
    #[test]
    fn file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("kv.json");
        KvStore::open(&p).set("a", "1").unwrap();
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o077, 0);
    }
}
