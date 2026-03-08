//! Built-in tool mapping: embed and lookup config paths per OS.

use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;

// Built-in tool definitions are split across multiple TOML files by category.
// Each file contains a `[[tools]]` array with per-OS `paths`.
static BUILTIN_TOMLS: &[&str] = &[
    include_str!("resources/builtin_shells.toml"),
    include_str!("resources/builtin_vcs.toml"),
    include_str!("resources/builtin_terminal.toml"),
    include_str!("resources/builtin_editors.toml"),
    include_str!("resources/builtin_devtools.toml"),
    include_str!("resources/builtin_misc.toml"),
];

#[derive(Debug, Clone)]
#[allow(dead_code)] // display_name, name, short, alias_list used for cfg show / future
pub struct ToolEntry {
    pub display_name: String,
    pub name: String,
    pub short: Option<String>,
    pub alias_list: Vec<String>,
    pub env_var: Option<String>,
    pub paths_linux: Vec<String>,
    pub paths_macos: Vec<String>,
    pub paths_windows: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct BuiltinRaw {
    #[serde(default)]
    tools: Vec<ToolEntryRaw>,
}

#[derive(Debug, Deserialize)]
struct ToolEntryRaw {
    display_name: String,
    name: String,
    short: Option<String>,
    #[serde(rename = "alias_list", default)]
    alias_list: Vec<String>,
    #[serde(rename = "env_var")]
    env_var: Option<String>,
    paths: PathsPerOs,
}

#[derive(Debug, Deserialize)]
struct PathsPerOs {
    linux: Option<Vec<String>>,
    macos: Option<Vec<String>>,
    windows: Option<Vec<String>>,
}

/// All built-in tools: normalized bin name -> entry. Includes name, short, and alias_list.
pub fn load_builtin() -> HashMap<String, ToolEntry> {
    let mut map = HashMap::new();
    for toml_src in BUILTIN_TOMLS {
        let raw: BuiltinRaw =
            toml::from_str(toml_src).expect("builtin_* TOML files must be valid");
        for t in raw.tools {
            let entry = ToolEntry {
                display_name: t.display_name,
                name: t.name.clone(),
                short: t.short.clone(),
                alias_list: t.alias_list.clone(),
                env_var: t.env_var,
                paths_linux: t.paths.linux.unwrap_or_default(),
                paths_macos: t.paths.macos.unwrap_or_default(),
                paths_windows: t.paths.windows.unwrap_or_default(),
            };
            let normalized_name = t.name.to_lowercase();
            map.insert(normalized_name.clone(), entry.clone());
            if let Some(ref s) = t.short {
                map.insert(s.to_lowercase(), entry.clone());
            }
            for a in &t.alias_list {
                map.insert(a.to_lowercase(), entry.clone());
            }
        }
    }
    map
}

fn current_os() -> &'static str {
    match std::env::consts::OS {
        "linux" => "linux",
        "macos" => "macos",
        "windows" => "windows",
        _ => "linux",
    }
}

/// Path list for current OS for this entry.
fn path_strings(entry: &ToolEntry) -> &[String] {
    match current_os() {
        "linux" => &entry.paths_linux,
        "macos" => &entry.paths_macos,
        "windows" => &entry.paths_windows,
        _ => &entry.paths_linux,
    }
}

/// Resolve paths using location-check: first existing file confirms dir D; only add paths in same dir, then stop.
pub fn resolve_paths(entry: &ToolEntry) -> Vec<PathBuf> {
    let path_strs = path_strings(entry);
    let mut result = Vec::new();
    let mut confirmed_dir: Option<PathBuf> = None;
    for s in path_strs {
        let path = crate::paths::expand_path(s);
        if !path.exists() {
            continue;
        }
        let dir = path.parent().map(|p| p.to_path_buf());
        match &confirmed_dir {
            None => {
                confirmed_dir = dir;
                result.push(path);
            }
            Some(d) => {
                if dir.as_ref() == Some(d) {
                    result.push(path);
                } else {
                    break;
                }
            }
        }
    }
    result
}

/// Env var name for this tool if set (e.g. GIT_CONFIG).
pub fn tool_env_var(entry: &ToolEntry) -> Option<&str> {
    entry.env_var.as_deref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_builtin_includes_some_core_tools() {
        let map = load_builtin();
        // We expect at least these canonical tool names to be present.
        for name in ["git", "nushell", "helix", "zsh", "alacritty", "starship"] {
            assert!(
                map.contains_key(name),
                "builtin map should contain {}",
                name
            );
        }
    }
}
