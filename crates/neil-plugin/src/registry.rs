//! Installed plugins on disk and the user's grants.
//!
//! Layout: `<root>/<name>/plugin.toml`, `<root>/<name>/plugin.wasm`, and one
//! `<root>/state.toml` with `enabled`, `granted` and the `sha256` the grant is bound to.
//! A plugin loads only if it is enabled, its component still hashes to that sha256,
//! and its grants are a subset of what its manifest asks for. Anything else fails
//! closed.
use crate::{
    capability::CapabilitySet,
    manifest::{MAX_TOML_BYTES, ManifestError, PluginManifest, valid_ident},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

/// Largest component accepted at install.
pub const MAX_COMPONENT_BYTES: u64 = 64 << 20;
const STATE: &str = "state.toml";

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("{0}")]
    Manifest(#[from] ManifestError),
    #[error("io: {0}")]
    Io(#[from] io::Error),
    #[error("plugin state: {0}")]
    State(String),
    #[error("no installed plugin named {0:?}")]
    Unknown(String),
    #[error("capability `{0}` was not requested by the plugin's manifest")]
    NotRequested(String),
    #[error("plugin {0:?}: component changed since it was granted; re-run `neil plugin enable`")]
    Tampered(String),
    #[error(
        "plugin {0:?}: its hosts, secrets, events, steps or rules changed since they were granted; re-run `neil plugin enable`"
    )]
    SurfaceChanged(String),
    #[error("component is larger than {MAX_COMPONENT_BYTES} bytes")]
    TooLarge,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    enabled: bool,
    granted: CapabilitySet,
    sha256: String,
    /// `PluginManifest::surface_digest` at grant time (hosts, POST, secrets). Empty for
    /// plugins without network access, and for state written before API v2.
    #[serde(default)]
    surface: String,
    /// `PluginManifest::decls_digest` at grant time (events, steps, rules). Empty for
    /// state written before it existed: such a grant keeps loading, but a reinstall
    /// resets it.
    #[serde(default)]
    decls: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    #[serde(default)]
    plugins: BTreeMap<String, Entry>,
}

#[derive(Clone, Debug)]
pub struct InstalledPlugin {
    pub manifest: PluginManifest,
    pub dir: PathBuf,
    pub sha256: String,
    pub enabled: bool,
    pub granted: CapabilitySet,
}

impl InstalledPlugin {
    pub fn component_path(&self) -> PathBuf {
        self.dir.join("plugin.wasm")
    }
}

pub struct Registry {
    root: PathBuf,
}

fn sha256_file(p: &Path) -> Result<String, RegistryError> {
    let len = fs::metadata(p)?.len();
    if len > MAX_COMPONENT_BYTES {
        return Err(RegistryError::TooLarge);
    }
    Ok(hex::encode(Sha256::digest(fs::read(p)?)))
}

/// Reads a TOML file of at most [`MAX_TOML_BYTES`].
fn read_toml(p: &Path) -> io::Result<String> {
    let mut s = String::new();
    fs::File::open(p)?
        .take(MAX_TOML_BYTES as u64 + 1)
        .read_to_string(&mut s)?;
    if s.len() > MAX_TOML_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is larger than {MAX_TOML_BYTES} bytes", p.display()),
        ));
    }
    Ok(s)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

impl Registry {
    pub fn open(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn state(&self) -> Result<State, RegistryError> {
        match read_toml(&self.root.join(STATE)) {
            Ok(s) => toml::from_str(&s).map_err(|e| RegistryError::State(e.to_string())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(e.into()),
        }
    }

    fn save(&self, st: &State) -> Result<(), RegistryError> {
        fs::create_dir_all(&self.root)?;
        let s = toml::to_string(st).map_err(|e| RegistryError::State(e.to_string()))?;
        Ok(write_atomic(&self.root.join(STATE), s.as_bytes())?)
    }

    fn dir(&self, name: &str) -> Result<PathBuf, RegistryError> {
        if !valid_ident(name) {
            return Err(RegistryError::Unknown(name.into()));
        }
        Ok(self.root.join(name))
    }

    fn read(&self, name: &str, e: &Entry) -> Result<InstalledPlugin, RegistryError> {
        let dir = self.dir(name)?;
        let manifest = PluginManifest::from_toml(&read_toml(&dir.join("plugin.toml"))?)?;
        Ok(InstalledPlugin {
            manifest,
            dir,
            sha256: e.sha256.clone(),
            enabled: e.enabled,
            granted: e.granted.clone(),
        })
    }

    /// Copies a plugin from `src` (a directory with `plugin.toml`, or the manifest
    /// itself) into the registry, disabled with no grants unless the same binary, with
    /// the same network surface and declarations, was installed and granted before.
    pub fn install(&self, src: &Path) -> Result<InstalledPlugin, RegistryError> {
        let (dir, toml_path) = if src.is_dir() {
            (src.to_path_buf(), src.join("plugin.toml"))
        } else {
            let parent = src.parent().map(Path::to_path_buf).unwrap_or_default();
            (parent, src.to_path_buf())
        };
        let text = read_toml(&toml_path)?;
        let m = PluginManifest::from_toml(&text)?;
        let comp = dir.join(&m.component);
        let sha = sha256_file(&comp)?;
        let dest = self.dir(&m.name)?;
        fs::create_dir_all(&dest)?;
        // Private to the user: the host trusts the compiled-code cache kept here only
        // if nobody else can write the directory.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dest, fs::Permissions::from_mode(0o700))?;
        }
        let wasm = fs::read(&comp)?;
        write_atomic(&dest.join("plugin.wasm"), &wasm)?;
        // The installed manifest always points at the copied component.
        let mut installed = m.clone();
        installed.component = "plugin.wasm".into();
        let s = toml::to_string(&installed).map_err(|e| RegistryError::State(e.to_string()))?;
        write_atomic(&dest.join("plugin.toml"), s.as_bytes())?;
        let _ = fs::remove_file(dest.join("plugin.cwasm"));
        let mut st = self.state()?;
        let e = st.plugins.entry(m.name.clone()).or_default();
        let (surface, decls) = (m.surface_digest(), m.decls_digest());
        if e.sha256 != sha
            || e.surface != surface
            || e.decls != decls
            || !e.granted.is_subset(&m.capabilities)
        {
            *e = Entry {
                enabled: false,
                granted: CapabilitySet::new(),
                sha256: sha,
                surface,
                decls,
            };
        }
        let e = e.clone();
        self.save(&st)?;
        self.read(&m.name, &e)
    }

    /// Every installed plugin (errors for unreadable manifests are skipped).
    pub fn list(&self) -> Result<Vec<InstalledPlugin>, RegistryError> {
        let st = self.state()?;
        Ok(st
            .plugins
            .iter()
            .filter_map(|(n, e)| self.read(n, e).ok())
            .collect())
    }

    pub fn get(&self, name: &str) -> Result<InstalledPlugin, RegistryError> {
        let st = self.state()?;
        let e = st
            .plugins
            .get(name)
            .ok_or_else(|| RegistryError::Unknown(name.into()))?;
        self.read(name, e)
    }

    /// Grants `caps` (a subset of the manifest's) and enables the plugin. The grant is
    /// bound to the component's current sha256 and to the manifest's network surface
    /// and declarations.
    pub fn enable(
        &self,
        name: &str,
        caps: &CapabilitySet,
    ) -> Result<InstalledPlugin, RegistryError> {
        let p = self.get(name)?;
        if let Some(c) = caps.difference(&p.manifest.capabilities).next() {
            return Err(RegistryError::NotRequested(c.to_string()));
        }
        let sha = sha256_file(&p.component_path())?;
        if sha != p.sha256 {
            return Err(RegistryError::Tampered(name.into()));
        }
        let mut st = self.state()?;
        let e = st
            .plugins
            .get_mut(name)
            .ok_or_else(|| RegistryError::Unknown(name.into()))?;
        e.enabled = true;
        e.granted = caps.clone();
        e.surface = p.manifest.surface_digest();
        e.decls = p.manifest.decls_digest();
        let e = e.clone();
        self.save(&st)?;
        self.read(name, &e)
    }

    pub fn disable(&self, name: &str) -> Result<(), RegistryError> {
        self.dir(name)?;
        let mut st = self.state()?;
        let e = st
            .plugins
            .get_mut(name)
            .ok_or_else(|| RegistryError::Unknown(name.into()))?;
        e.enabled = false;
        self.save(&st)
    }

    pub fn remove(&self, name: &str) -> Result<(), RegistryError> {
        let dir = self.dir(name)?;
        let mut st = self.state()?;
        if st.plugins.remove(name).is_none() {
            return Err(RegistryError::Unknown(name.into()));
        }
        self.save(&st)?;
        match fs::remove_dir_all(dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Enabled plugins that are safe to load, and why the others were skipped.
    pub fn loadable(&self) -> (Vec<InstalledPlugin>, Vec<RegistryError>) {
        let st = match self.state() {
            Ok(s) => s,
            Err(e) => return (vec![], vec![e]),
        };
        let (mut ok, mut errs) = (vec![], vec![]);
        for (n, e) in st.plugins.iter().filter(|(_, e)| e.enabled) {
            let r = self.read(n, e).and_then(|p| {
                if sha256_file(&p.component_path())? != e.sha256 {
                    return Err(RegistryError::Tampered(n.clone()));
                }
                if p.manifest.surface_digest() != e.surface
                    || (!e.decls.is_empty() && p.manifest.decls_digest() != e.decls)
                {
                    return Err(RegistryError::SurfaceChanged(n.clone()));
                }
                if !p.granted.is_subset(&p.manifest.capabilities) {
                    return Err(RegistryError::NotRequested(n.clone()));
                }
                Ok(p)
            });
            match r {
                Ok(p) => ok.push(p),
                Err(e) => errs.push(e),
            }
        }
        (ok, errs)
    }
}
