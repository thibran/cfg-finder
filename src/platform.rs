//! Platform default config directories and home root for dotfile search.

use crate::paths;
use anyhow::Result;
use std::path::PathBuf;

/// Platform default config roots for current OS. Expanded (tilde and env).
/// Linux: ~/.config, ~/.local/share
/// macOS: ~/Library/Application Support, ~/.config
/// Windows: %APPDATA%, %LOCALAPPDATA%
pub fn platform_default_dirs() -> Result<Vec<PathBuf>> {
    let dirs: Vec<&str> = match std::env::consts::OS {
        "linux" => vec!["~/.config", "~/.local/share"],
        "macos" => vec!["~/Library/Application Support", "~/.config"],
        "windows" => vec!["%APPDATA%", "%LOCALAPPDATA%"],
        _ => vec!["~/.config", "~/.local/share"],
    };
    Ok(dirs
        .into_iter()
        .map(paths::expand_path)
        .collect())
}

/// Home directory as a single root for dotfile search (no recursion).
pub fn home_root() -> Result<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("HOME/USERPROFILE not set"))?;
    Ok(home)
}
