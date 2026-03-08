//! Alias expansion: [aliases] shorthand -> canonical tool name. Collision with tool names skips alias.

use crate::builtin;
use crate::config::Config;
use std::collections::HashSet;

/// Build the set of known binary names (from config tools + bins, and built-in name/short/alias_list).
pub fn known_binary_names(config: &Config, builtin_map: &std::collections::HashMap<String, builtin::ToolEntry>) -> HashSet<String> {
    let mut set = HashSet::new();
    for (name, entry) in &config.tools {
        set.insert(name.clone());
        for b in &entry.bins {
            set.insert(b.to_lowercase());
        }
    }
    for name in builtin_map.keys() {
        set.insert(name.clone());
    }
    set
}

/// If `bin` is in [aliases] and value is a tool (not another alias) and key does not collide with known tool names, return Some(target).
pub fn resolve_alias(
    normalized_bin: &str,
    config: &Config,
    known_binaries: &HashSet<String>,
) -> Option<String> {
    let target = config.aliases.get(normalized_bin)?;
    let target = target.trim().to_lowercase();
    if target.is_empty() {
        return None;
    }
    if known_binaries.contains(normalized_bin) {
        return None;
    }
    if config.aliases.contains_key(&target) {
        return None;
    }
    Some(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ToolEntry;

    #[test]
    fn resolve_alias_resolves() {
        let mut config = Config::default();
        config.aliases.insert("g".to_string(), "git".to_string());
        let mut known = HashSet::new();
        known.insert("git".to_string());
        assert_eq!(resolve_alias("g", &config, &known), Some("git".to_string()));
    }

    #[test]
    fn resolve_alias_collision_with_tool_name() {
        let mut config = Config::default();
        config.tools.insert(
            "g".to_string(),
            ToolEntry { paths: vec!["/x".to_string()], ..Default::default() },
        );
        config.aliases.insert("g".to_string(), "git".to_string());
        let mut known = HashSet::new();
        known.insert("g".to_string());
        assert_eq!(resolve_alias("g", &config, &known), None);
    }

    #[test]
    fn resolve_alias_no_chaining() {
        let mut config = Config::default();
        config.aliases.insert("g".to_string(), "git".to_string());
        config.aliases.insert("git".to_string(), "other".to_string());
        let mut known = HashSet::new();
        known.insert("git".to_string());
        assert_eq!(resolve_alias("g", &config, &known), None);
    }

    #[test]
    fn known_binary_names_includes_tools_and_bins_and_builtin() {
        let mut config = Config::default();
        config.tools.insert(
            "postgres".to_string(),
            ToolEntry {
                paths: vec![],
                bins: vec!["psql".to_string()],
                ..Default::default()
            },
        );
        let builtin_map = builtin::load_builtin();
        let known = known_binary_names(&config, &builtin_map);
        assert!(known.contains("postgres"));
        assert!(known.contains("psql"));
        assert!(!known.is_empty(), "builtin + config should yield at least one name");
    }
}
