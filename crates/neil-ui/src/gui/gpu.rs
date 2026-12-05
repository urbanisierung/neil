//! GPU backend choice for the window (docs/design/gui-memory.md).
//!
//! The renderer (`wgpu_context`) starts every wgpu backend the platform has, then picks one
//! adapter. On Linux that is Vulkan *and* GL: the GL backend loads and initialises the Mesa
//! EGL driver (radeonsi/iris, often with libLLVM) and keeps it for the whole run, although
//! the window renders with Vulkan. That costs about 20 MB RSS and 9 threads at idle. The
//! renderer reads the backends only from `WGPU_BACKEND`, so the app sets that variable
//! (by re-exec, the crates forbid `unsafe`) when a hardware Vulkan adapter exists. The answer
//! is cached, so the probe runs once per driver/GPU change, not per start.

/// The env var wgpu reads its backend list from.
pub const BACKEND_ENV: &str = "WGPU_BACKEND";

/// `Some("vulkan")` when the window should start only the Vulkan backend: Linux and the
/// BSDs, the user did not choose a backend (`WGPU_BACKEND` unset), and Vulkan has a
/// hardware adapter. A software-only Vulkan (lavapipe) keeps the default, so a machine
/// whose GPU only has GL still gets it.
///
/// The probe (one Vulkan instance, 30-60 ms) runs only when `cache` is missing or its
/// fingerprint of the installed Vulkan drivers and GPU devices changed; otherwise this reads
/// one small file. A cache that cannot be written just means probing next time too.
pub fn preferred_backend(cache: Option<&std::path::Path>) -> Option<&'static str> {
    if cfg!(any(target_os = "macos", target_os = "ios", windows)) {
        return None;
    }
    if std::env::var_os(BACKEND_ENV).is_some() {
        return None;
    }
    let print = fingerprint();
    if let Some(hit) = cache.and_then(|c| cached(c, &print)) {
        return hit.then_some("vulkan");
    }
    let vulkan = vulkan_hardware();
    if let Some(c) = cache {
        let _ = c.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(
            c,
            format!("{print}\n{}\n", if vulkan { "vulkan" } else { "default" }),
        );
    }
    vulkan.then_some("vulkan")
}

/// The cached answer when the file's fingerprint matches.
fn cached(path: &std::path::Path, print: &str) -> Option<bool> {
    let s = std::fs::read_to_string(path).ok()?;
    let mut lines = s.lines();
    (lines.next()? == print).then_some(())?;
    match lines.next()? {
        "vulkan" => Some(true),
        "default" => Some(false),
        _ => None,
    }
}

/// What the Vulkan answer depends on: the ICD manifests the loader would read (names, sizes,
/// mtimes; a driver install or update changes them) and the DRM devices (vendor/device ids).
fn fingerprint() -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for k in ["VK_ICD_FILENAMES", "VK_DRIVER_FILES", "VK_ADD_DRIVER_FILES"] {
        std::env::var_os(k).hash(&mut h);
    }
    let mut dirs: Vec<std::path::PathBuf> = ["/etc/vulkan/icd.d", "/usr/local/share/vulkan/icd.d"]
        .iter()
        .map(Into::into)
        .collect();
    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/share".into());
    dirs.extend(
        data.split(':')
            .map(|d| std::path::Path::new(d).join("vulkan/icd.d")),
    );
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(std::path::Path::new(&home).join(".local/share/vulkan/icd.d"));
    }
    for dir in dirs {
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                Some((e.file_name(), m.len(), m.modified().ok()))
            })
            .collect();
        files.sort();
        (dir, files).hash(&mut h);
    }
    let mut gpus: Vec<String> = std::fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("renderD"))
        .map(|e| {
            let dev = e.path().join("device");
            let id = |f: &str| std::fs::read_to_string(dev.join(f)).unwrap_or_default();
            format!("{}:{}", id("vendor").trim(), id("device").trim())
        })
        .collect();
    gpus.sort();
    gpus.hash(&mut h);
    format!("v1 {:016x}", h.finish())
}

fn vulkan_hardware() -> bool {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(desc);
    let adapters = ready(instance.enumerate_adapters(wgpu::Backends::VULKAN)).unwrap_or_default();
    adapters.iter().any(|a| hardware(a.get_info().device_type))
}

fn hardware(t: wgpu::DeviceType) -> bool {
    use wgpu::DeviceType;
    matches!(
        t,
        DeviceType::DiscreteGpu | DeviceType::IntegratedGpu | DeviceType::VirtualGpu
    )
}

/// The value of a future that is ready at once (native wgpu enumeration is synchronous);
/// `None` if it is not, instead of blocking.
fn ready<F: std::future::Future>(f: F) -> Option<F::Output> {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match f.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(v) => Some(v),
        std::task::Poll::Pending => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::DeviceType;

    #[test]
    fn only_real_gpus_count() {
        assert!(hardware(DeviceType::DiscreteGpu));
        assert!(hardware(DeviceType::IntegratedGpu));
        assert!(hardware(DeviceType::VirtualGpu));
        assert!(!hardware(DeviceType::Cpu));
        assert!(!hardware(DeviceType::Other));
    }

    #[test]
    fn cache_is_used_only_for_the_same_fingerprint() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("gpu-backend");
        assert_eq!(cached(&p, "v1 a"), None);
        std::fs::write(&p, "v1 a\nvulkan\n").unwrap();
        assert_eq!(cached(&p, "v1 a"), Some(true));
        assert_eq!(cached(&p, "v1 b"), None);
        std::fs::write(&p, "v1 a\ndefault\n").unwrap();
        assert_eq!(cached(&p, "v1 a"), Some(false));
        std::fs::write(&p, "v1 a\n").unwrap();
        assert_eq!(cached(&p, "v1 a"), None);
    }

    #[test]
    fn fingerprint_is_stable() {
        assert_eq!(fingerprint(), fingerprint());
    }

    #[test]
    fn ready_future_resolves() {
        assert_eq!(ready(async { 7 }), Some(7));
        assert_eq!(ready(std::future::pending::<u8>()), None);
    }
}
