//! The `config` and `log` rows shown by `neil` at start and by `neil doctor`.

use std::path::{Path, PathBuf};

/// The config file in effect: the highest-precedence layer that exists.
pub fn config_file(paths: &[PathBuf]) -> Option<PathBuf> {
    paths.iter().rev().find(|p| p.is_file()).cloned()
}

/// `<data dir>/neil.log`: where a headless or background run is expected to log.
pub fn log_file(data_dir: &Path) -> PathBuf {
    data_dir.join("neil.log")
}

/// `config` and `log` rows for the start block and `neil doctor`.
pub fn path_rows(config: Option<&Path>, log: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "config",
            config.map_or_else(
                || "none, using defaults".to_string(),
                |p| p.display().to_string(),
            ),
        ),
        ("log", log.to_string()),
    ]
}

/// Aligned `label  value` lines; labels dimmed on a terminal.
pub fn render_rows(rows: &[(&str, String)], tty: bool) -> String {
    let w = rows.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
    rows.iter()
        .map(|(k, v)| {
            let label = format!("{k:<w$}");
            if tty {
                format!("  \x1b[2m{label}\x1b[0m  {v}\n")
            } else {
                format!("  {label}  {v}\n")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_align_and_dim_only_on_tty() {
        let rows = path_rows(None, "this terminal");
        let plain = render_rows(&rows, false);
        assert!(plain.contains("config  none, using defaults"));
        assert!(plain.contains("log     this terminal"));
        assert!(!plain.contains('\x1b'));
        assert!(render_rows(&rows, true).contains("\x1b[2m"));
    }

    #[test]
    fn config_file_is_the_strongest_existing_layer() {
        let d = std::env::temp_dir().join(format!("neil-paths-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (a, b, c) = (d.join("a.toml"), d.join("b.toml"), d.join("missing.toml"));
        std::fs::write(&a, "").unwrap();
        std::fs::write(&b, "").unwrap();
        let got = config_file(&[a, b.clone(), c]);
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(got, Some(b));
    }
}
