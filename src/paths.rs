//! XDG-style paths for config and data (cfg-finder.toml, history.json).

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// Return path as display string, shortening home dir to "~" when possible.
pub fn display_short(path: &Path) -> String {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let home = match home {
        Some(h) => h,
        None => return path.display().to_string(),
    };
    if let Ok(rel) = path.strip_prefix(&home) {
        if rel.as_os_str().is_empty() {
            return "~".to_string();
        }
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

/// Returns the path to the cfg-finder.toml config file.
/// Linux/macOS: `$XDG_CONFIG_HOME/cfg-finder/` or `~/.config/cfg-finder/`.
/// Windows: `%APPDATA%/cfg-finder/`.
pub fn config_file_path() -> Result<PathBuf> {
    let path = match std::env::consts::OS {
        "linux" | "macos" => {
            let config_home = std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
                        .map(|h| PathBuf::from(h).join(".config"))
                })
                .context("HOME or XDG_CONFIG_HOME not set")?;
            config_home.join("cfg-finder").join("cfg-finder.toml")
        }
        "windows" => {
            let base = std::env::var_os("APPDATA")
                .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
                .context("APPDATA or XDG_CONFIG_HOME not set")?;
            PathBuf::from(base).join("cfg-finder").join("cfg-finder.toml")
        }
        _ => {
            let dirs = directories::ProjectDirs::from("", "", "cfg-finder")
                .context("could not determine config directory")?;
            dirs.config_dir().join("cfg-finder.toml")
        }
    };
    Ok(path)
}

/// Returns the data directory for cfg-finder. Uses `$XDG_DATA_HOME/cfg-finder/` (fallback `~/.local/share/cfg-finder/`).
#[allow(dead_code)]
pub fn data_dir() -> Result<PathBuf> {
    let dirs = directories::ProjectDirs::from("", "", "cfg-finder")
        .context("could not determine data directory")?;
    Ok(dirs.data_dir().to_path_buf())
}

/// True if path is inside the cfg-finder config directory (so we can exclude it when resolving other tools).
pub fn is_cfg_finder_config_path(path: &Path) -> bool {
    let cfg_dir = match config_file_path().ok().and_then(|p| p.parent().map(PathBuf::from)) {
        Some(d) => d,
        None => return false,
    };
    path.starts_with(&cfg_dir)
}

/// Returns the path to history.json (same directory as cfg-finder.toml).
pub fn history_path() -> Result<PathBuf> {
    let config_path = config_file_path()?;
    Ok(config_path
        .parent()
        .context("config path has no parent")?
        .join("history.json"))
}

/// Expand tilde and environment variables in a path string. Returns a PathBuf.
pub fn expand_path(s: &str) -> PathBuf {
    let s = expand_tilde(s);
    expand_env(&s)
}

fn expand_tilde(s: &str) -> String {
    if (s.starts_with("~/") || s == "~")
        && let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
    {
        return format!("{}{}", home.to_string_lossy(), &s[1..]);
    }
    s.to_string()
}

fn expand_env(s: &str) -> PathBuf {
    let mut out = String::new();
    let mut i = 0;
    let b = s.as_bytes();
    while i < b.len() {
        if b[i] == b'%' && i + 1 < b.len() {
            let start = i + 1;
            let end = b[start..].iter().position(|&c| c == b'%').map(|p| start + p).unwrap_or(start);
            if end > start {
                let var: String = s[start..end].into();
                if let Ok(v) = std::env::var(&var) {
                    out.push_str(&v);
                } else {
                    out.push_str(&s[i..=end]);
                }
                i = end + 1;
                continue;
            }
        }
        if b[i] == b'$' && i + 1 < b.len() {
            let start = i + 1;
            let (var, next) = if b.get(start) == Some(&b'{') {
                let end = b[start + 1..].iter().position(|&c| c == b'}').map(|p| start + 1 + p).unwrap_or(start + 1);
                (s[start + 1..end].to_string(), end + 1)
            } else {
                let end = (start..b.len()).find(|&j| !(b[j].is_ascii_alphanumeric() || b[j] == b'_')).unwrap_or(b.len());
                (s[start..end].to_string(), end)
            };
            if !var.is_empty() && let Ok(v) = std::env::var(&var) {
                out.push_str(&v);
                i = next;
                continue;
            }
        }
        if let Some(c) = s[i..].chars().next() {
            out.push(c);
            i += c.len_utf8();
        } else {
            break;
        }
    }
    PathBuf::from(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_cfg_finder_config_path_under_config_home() {
        let temp = tempfile::tempdir().unwrap();
        let config_home = temp.path().to_path_buf();
        let cfg_dir = config_home.join("cfg-finder");
        let path_inside = cfg_dir.join("cfg-finder.toml");
        let path_outside = temp.path().join("other").join("file.txt");

        let prev_xdg = std::env::var_os("XDG_CONFIG_HOME");
        let prev_appdata = std::env::var_os("APPDATA");
        unsafe { std::env::set_var("XDG_CONFIG_HOME", &config_home) };
        if std::env::consts::OS == "windows" {
            unsafe { std::env::set_var("APPDATA", &config_home) };
        }

        assert!(is_cfg_finder_config_path(&path_inside), "path under cfg-finder dir should be true");
        assert!(!is_cfg_finder_config_path(&path_outside), "path outside cfg-finder dir should be false");

        match prev_xdg {
            Some(v) => unsafe { std::env::set_var("XDG_CONFIG_HOME", v) },
            None => unsafe { std::env::remove_var("XDG_CONFIG_HOME") },
        }
        if std::env::consts::OS == "windows" {
            match prev_appdata {
                Some(v) => unsafe { std::env::set_var("APPDATA", v) },
                None => unsafe { std::env::remove_var("APPDATA") },
            }
        }
    }
}
