//! Load and parse cfg-finder.toml; create template when missing.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

const TEMPLATE: &str = include_str!("resources/cfg-finder.example.toml");

/// Global config with OS overrides merged for current platform.
#[derive(Debug, Default, Clone)]
pub struct Config {
    pub editor: Option<String>,
    pub search_platform_defaults: bool,
    pub max_config_depth: u32,
    pub config_roots: Vec<String>,
    /// When false, ignore built-in tool mappings (only use cfg-finder.toml + resolution pipeline).
    pub builtins: bool,
    pub aliases: HashMap<String, String>,
    /// When true, use history entry instead of showing dropdown when multiple configs (default: false).
    pub prefer_history: bool,
    /// Tool name (normalized) -> tool entry with paths etc.
    pub tools: HashMap<String, ToolEntry>,
}

#[derive(Debug, Default, Clone)]
#[allow(dead_code)] // editor, search_platform_defaults used for per-tool override / future
pub struct ToolEntry {
    pub paths: Vec<String>,
    pub editor: Option<String>,
    pub primary_config: Option<String>,
    /// Other binary names that map to this tool (e.g. psql, pg_dump for postgres).
    pub bins: Vec<String>,
    pub search_platform_defaults: Option<bool>,
    /// When true, use history entry instead of dropdown when multiple configs (overrides global).
    pub prefer_history: Option<bool>,
}

/// Raw TOML layout: top-level and [linux]/[macos]/[windows].
#[derive(Debug, Deserialize)]
struct ConfigRaw {
    editor: Option<String>,
    #[serde(rename = "search_platform_defaults")]
    search_platform_defaults: Option<bool>,
    #[serde(rename = "max_config_depth")]
    max_config_depth: Option<u32>,
    #[serde(rename = "config_roots")]
    config_roots: Option<Vec<String>>,
    #[serde(rename = "prefer_history")]
    prefer_history: Option<bool>,
    #[serde(rename = "builtins")]
    builtins: Option<bool>,
    linux: Option<OsOverride>,
    macos: Option<OsOverride>,
    windows: Option<OsOverride>,
    aliases: Option<HashMap<String, String>>,
    tools: Option<HashMap<String, ToolEntryRaw>>,
}

#[derive(Debug, Deserialize)]
struct OsOverride {
    #[serde(rename = "config_roots")]
    config_roots: Option<Vec<String>>,
    #[serde(rename = "prefer_history")]
    prefer_history: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct ToolEntryRaw {
    paths: Option<Vec<String>>,
    editor: Option<String>,
    #[serde(rename = "primary_config")]
    primary_config: Option<String>,
    bins: Option<Vec<String>>,
    #[serde(rename = "search_platform_defaults")]
    search_platform_defaults: Option<bool>,
    #[serde(rename = "prefer_history")]
    prefer_history: Option<bool>,
    linux: Option<ToolOsOverride>,
    macos: Option<ToolOsOverride>,
    windows: Option<ToolOsOverride>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)] // bins used when merging OS overrides
struct ToolOsOverride {
    paths: Option<Vec<String>>,
    editor: Option<String>,
    #[serde(rename = "primary_config")]
    primary_config: Option<String>,
    bins: Option<Vec<String>>,
    #[serde(rename = "search_platform_defaults")]
    search_platform_defaults: Option<bool>,
    #[serde(rename = "prefer_history")]
    prefer_history: Option<bool>,
}

fn current_os_section() -> &'static str {
    match std::env::consts::OS {
        "linux" => "linux",
        "macos" => "macos",
        "windows" => "windows",
        _ => "linux",
    }
}

/// Ensure config file exists; create parent dir and write template if missing. Do not overwrite.
pub fn ensure_config_file() -> Result<PathBuf> {
    let path = crate::paths::config_file_path()?;
    if path.exists() {
        return Ok(path);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("could not create config directory {}", parent.display()))?;
    }
    fs::write(&path, TEMPLATE)
        .with_context(|| format!("could not write config template to {}", path.display()))?;
    Ok(path)
}

/// Load config from path. Returns default config if file missing or invalid.
pub fn load_config(path: &std::path::Path) -> Config {
    let contents = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(_) => return Config::default(),
    };
    let raw: ConfigRaw = match toml::from_str(&contents) {
        Ok(r) => r,
        Err(_) => return Config::default(),
    };
    raw.into_config()
}

impl ConfigRaw {
    fn into_config(self) -> Config {
        let os = current_os_section();
        let os_override = match os {
            "linux" => self.linux.as_ref(),
            "macos" => self.macos.as_ref(),
            "windows" => self.windows.as_ref(),
            _ => None,
        };
        let config_roots = os_override
            .and_then(|o| o.config_roots.as_ref())
            .cloned()
            .or(self.config_roots)
            .unwrap_or_default();
        let tools = self
            .tools
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(k, v)| {
                let entry = v.into_tool_entry(os);
                if entry.paths.is_empty() && entry.bins.is_empty() {
                    None
                } else {
                    Some((k.to_lowercase(), entry))
                }
            })
            .collect();
        Config {
            editor: self.editor,
            search_platform_defaults: self.search_platform_defaults.unwrap_or(true),
            max_config_depth: self.max_config_depth.unwrap_or(2),
            config_roots,
            builtins: self.builtins.unwrap_or(true),
            aliases: self.aliases.unwrap_or_default(),
            prefer_history: os_override
                .and_then(|o| o.prefer_history)
                .or(self.prefer_history)
                .unwrap_or(false),
            tools,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_from_toml(toml: &str) -> Config {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg-finder.toml");
        std::fs::write(&path, toml).unwrap();
        load_config(&path)
    }

    #[test]
    fn merge_global_prefer_history_os_override() {
        let toml = r#"
prefer_history = false
[linux]
prefer_history = true
[macos]
prefer_history = true
[windows]
prefer_history = true
"#;
        let config = load_from_toml(toml);
        let os = std::env::consts::OS;
        if os == "linux" || os == "macos" || os == "windows" {
            assert!(config.prefer_history, "on {} prefer_history should be true", os);
        } else {
            assert!(!config.prefer_history);
        }
    }

    #[test]
    fn merge_global_config_roots_os_override() {
        let toml = r#"
config_roots = ["/a"]
[macos]
config_roots = ["/b"]
"#;
        let config = load_from_toml(toml);
        let os = std::env::consts::OS;
        if os == "macos" {
            assert_eq!(config.config_roots, ["/b"]);
        } else {
            assert_eq!(config.config_roots, ["/a"]);
        }
    }

    #[test]
    fn merge_tool_paths_os_override() {
        let toml = r#"
[tools.foo]
paths = ["/global"]
[tools.foo.windows]
paths = ["/win"]
"#;
        let config = load_from_toml(toml);
        let os = std::env::consts::OS;
        let paths = config.tools.get("foo").map(|t| t.paths.as_slice()).unwrap_or(&[]);
        if os == "windows" {
            assert_eq!(paths, ["/win"]);
        } else {
            assert_eq!(paths, ["/global"]);
        }
    }

    #[test]
    fn merge_tool_prefer_history_override() {
        let toml = r#"
prefer_history = false
[tools.bar]
paths = ["/x"]
prefer_history = true
"#;
        let config = load_from_toml(toml);
        assert_eq!(config.tools.get("bar").and_then(|t| t.prefer_history), Some(true));
    }

    #[test]
    fn tool_without_os_block_same_on_all_os() {
        let toml = r#"
[tools.baz]
paths = ["/x"]
"#;
        let config = load_from_toml(toml);
        assert_eq!(config.tools.get("baz").unwrap().paths, ["/x"]);
    }
}

impl ToolEntryRaw {
    fn into_tool_entry(self, os: &str) -> ToolEntry {
        let os_over = match os {
            "linux" => self.linux,
            "macos" => self.macos,
            "windows" => self.windows,
            _ => None,
        };
        let paths = os_over
            .as_ref()
            .and_then(|o| o.paths.as_ref())
            .cloned()
            .or_else(|| self.paths.clone())
            .unwrap_or_default();
        let editor = os_over
            .as_ref()
            .and_then(|o| o.editor.as_ref())
            .or(self.editor.as_ref())
            .cloned();
        let primary_config = os_over
            .as_ref()
            .and_then(|o| o.primary_config.as_ref())
            .or(self.primary_config.as_ref())
            .cloned();
        let bins = self.bins.unwrap_or_default();
        let search_platform_defaults = os_over
            .as_ref()
            .and_then(|o| o.search_platform_defaults)
            .or(self.search_platform_defaults);
        let prefer_history = os_over
            .as_ref()
            .and_then(|o| o.prefer_history)
            .or(self.prefer_history);
        ToolEntry {
            paths,
            editor,
            primary_config,
            bins,
            search_platform_defaults,
            prefer_history,
        }
    }
}
