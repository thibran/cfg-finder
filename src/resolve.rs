//! Resolution pipeline: env -> user toml -> tool env -> built-in -> config_roots -> platform (steps 5-6).

use crate::alias;
use crate::binary_filter;
use crate::builtin;
use crate::config::Config;
use crate::normalize;
use crate::paths;
use crate::platform;
use crate::search;
use anyhow::Result;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionSource {
    CfgFinderEnv,
    UserToml,
    ToolEnv,
    BuiltinMapping,
    ConfigRoots,
    PlatformDefaults,
}

/// Resolve config paths for normalized bin (full pipeline steps 1-6).
pub fn resolve(
    normalized_bin: &str,
    config: &Config,
    builtin_map: &std::collections::HashMap<String, builtin::ToolEntry>,
    verbose: bool,
) -> Result<Vec<(PathBuf, ResolutionSource)>> {
    let bin = normalized_bin;

    if verbose {
        eprintln!("resolve: bin = \"{}\"", bin);
    }
    if let Some((path, src)) = step1_cfg_finder_env(bin)? {
        if verbose {
            eprintln!("  step 1 (CFG_FINDER_*): hit -> {}", path.display());
        }
        return Ok(vec![(path, src)]);
    }
    if verbose {
        eprintln!("  step 1 (CFG_FINDER_*): skip (unset or path missing)");
    }
    if let Some(pairs) = step2_user_toml(bin, config) && !pairs.is_empty() {
        if verbose {
            eprintln!("  step 2 (user toml): hit {} path(s)", pairs.len());
        }
        return Ok(pairs);
    }
    if verbose {
        eprintln!("  step 2 (user toml): skip (no entry or paths missing)");
    }
    let search_name = if let Some(entry) = builtin_map.get(bin) {
        if let Some((path, src)) = step3_tool_env(entry)? {
            if verbose {
                eprintln!("  step 3 (tool env): hit -> {}", path.display());
            }
            return Ok(vec![(path, src)]);
        }
        if verbose {
            eprintln!("  step 3 (tool env): skip");
        }
        if let Some(pairs) = step4_builtin(entry) && !pairs.is_empty() {
            if verbose {
                eprintln!("  step 4 (built-in paths): hit {} path(s)", pairs.len());
            }
            return Ok(pairs);
        }
        if verbose {
            eprintln!("  step 4 (built-in paths): skip (none exist); search_name = \"{}\"", entry.name);
        }
        // Use canonical name for steps 5–6 so e.g. "nu" finds ~/.config/nushell/
        entry.name.as_str()
    } else {
        if verbose {
            eprintln!("  (no built-in entry); search_name = \"{}\"", bin);
        }
        bin
    };

    let mut out = step5_config_roots(search_name, config, verbose)?;
    if out.is_empty() {
        if verbose {
            eprintln!("  step 5 (config_roots): 0 paths; trying step 6 (platform + home)");
        }
        let platform_results = step6_platform_and_home(search_name, config, verbose)?;
        out = platform_results;
    } else if verbose {
        eprintln!("  step 5 (config_roots): {} path(s)", out.len());
    }
    // Exclude our own config dir so e.g. "cfg show fd" does not list cfg-finder.toml
    out.retain(|(p, _)| !paths::is_cfg_finder_config_path(p));
    // Exclude binary/data files; only show text/config files
    out.retain(|(p, _)| binary_filter::is_config_or_text_file(p));
    Ok(out)
}

/// Step 5: config_roots from config (expanded). Tag ConfigRoots.
fn step5_config_roots(
    bin: &str,
    config: &Config,
    verbose: bool,
) -> Result<Vec<(PathBuf, ResolutionSource)>> {
    let mut out = Vec::new();
    let max_depth = config.max_config_depth;
    for root_str in &config.config_roots {
        let root = paths::expand_path(root_str);
        if verbose {
            eprintln!("    config_root \"{}\" -> {} (is_dir: {})", root_str, root.display(), root.is_dir());
        }
        if !root.is_dir() {
            continue;
        }
        let found = search::search_config_root(&root, bin, max_depth, true, verbose);
        if verbose && !found.is_empty() {
            eprintln!("      found {} path(s)", found.len());
        }
        for (p, _) in &found {
            if !out.iter().any(|(q, _)| q == p) {
                out.push((p.clone(), ResolutionSource::ConfigRoots));
            }
        }
    }
    Ok(out)
}

/// Step 6: platform default dirs (if search_platform_defaults) and home dotfiles.
fn step6_platform_and_home(
    bin: &str,
    config: &Config,
    verbose: bool,
) -> Result<Vec<(PathBuf, ResolutionSource)>> {
    if !config.search_platform_defaults {
        if verbose {
            eprintln!("  step 6: search_platform_defaults = false, skip");
        }
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let max_depth = config.max_config_depth;

    let platform_dirs = platform::platform_default_dirs()?;
    if verbose {
        eprintln!("  step 6: platform_dirs = {:?}", platform_dirs.iter().map(|p| p.display().to_string()).collect::<Vec<_>>());
    }
    for root in platform_dirs {
        if !root.is_dir() {
            if verbose {
                eprintln!("    platform root {} (skip, not dir)", root.display());
            }
            continue;
        }
        if verbose {
            eprintln!("    platform root {}", root.display());
        }
        let found = search::search_config_root(&root, bin, max_depth, false, verbose);
        for (p, _) in &found {
            if !out.iter().any(|(q, _)| q == p) {
                out.push((p.clone(), ResolutionSource::PlatformDefaults));
            }
        }
    }

    if verbose {
        eprintln!("  step 6: home dotfiles for \"{}\"", bin);
    }
    let home_results = search::search_home(bin)?;
    for (p, _) in &home_results {
        if !out.iter().any(|(q, _)| q == p) {
            out.push((p.clone(), ResolutionSource::PlatformDefaults));
        }
    }
    Ok(out)
}

/// Step 1: CFG_FINDER_<BIN> env var (e.g. CFG_FINDER_ZSH).
fn step1_cfg_finder_env(bin: &str) -> Result<Option<(PathBuf, ResolutionSource)>> {
    let var_name = format!(
        "CFG_FINDER_{}",
        bin.to_uppercase().replace('-', "_")
    );
    let value = match std::env::var(&var_name) {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => return Ok(None),
    };
    let path = paths::expand_path(&value);
    if path.exists() {
        Ok(Some((path, ResolutionSource::CfgFinderEnv)))
    } else {
        Ok(None)
    }
}

/// Step 2: User toml [tools.<bin>] or [tools.X] with bins containing bin.
fn step2_user_toml(bin: &str, config: &Config) -> Option<Vec<(PathBuf, ResolutionSource)>> {
    let mut out = Vec::new();
    if let Some(entry) = config.tools.get(bin) {
        for s in &entry.paths {
            let path = paths::expand_path(s);
            if path.exists() {
                out.push((path, ResolutionSource::UserToml));
            }
        }
        if !out.is_empty() {
            return Some(out);
        }
    }
    for entry in config.tools.values() {
        if entry.bins.iter().any(|b| b.to_lowercase() == bin) {
            for s in &entry.paths {
                let path = paths::expand_path(s);
                if path.exists() {
                    out.push((path, ResolutionSource::UserToml));
                }
            }
            if !out.is_empty() {
                return Some(out);
            }
        }
    }
    None
}

/// Step 3: Tool env var from built-in (e.g. GIT_CONFIG).
fn step3_tool_env(entry: &builtin::ToolEntry) -> Result<Option<(PathBuf, ResolutionSource)>> {
    let var = match builtin::tool_env_var(entry) {
        Some(v) => v,
        None => return Ok(None),
    };
    let value = match std::env::var(var) {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => return Ok(None),
    };
    let path = paths::expand_path(&value);
    if path.exists() {
        Ok(Some((path, ResolutionSource::ToolEnv)))
    } else {
        Ok(None)
    }
}

/// Step 4: Built-in path list for current OS (location-check).
fn step4_builtin(entry: &builtin::ToolEntry) -> Option<Vec<(PathBuf, ResolutionSource)>> {
    let paths = builtin::resolve_paths(entry);
    if paths.is_empty() {
        return None;
    }
    Some(
        paths
            .into_iter()
            .map(|p| (p, ResolutionSource::BuiltinMapping))
            .collect(),
    )
}

/// Normalize bin, resolve alias, then run resolution pipeline. Returns (normalized_bin, paths_with_sources).
pub fn resolve_with_alias(
    input_bin: &str,
    config: &Config,
    builtin_map: &std::collections::HashMap<String, builtin::ToolEntry>,
    verbose: bool,
) -> Result<(String, Vec<(PathBuf, ResolutionSource)>)> {
    let normalized = normalize::normalize_bin(input_bin);
    let known = alias::known_binary_names(config, builtin_map);
    let bin = alias::resolve_alias(&normalized, config, &known).unwrap_or_else(|| normalized.clone());
    if verbose && normalized != bin {
        eprintln!("alias: \"{}\" -> \"{}\"", input_bin, bin);
    }
    let paths = resolve(&bin, config, builtin_map, verbose)?;
    Ok((bin, paths))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, ToolEntry};

    /// A config dir named "nushell" under config_roots must be found and yield config.nu / env.nu.
    /// Uses bin "nushell" so exact match applies (no dependency on builtin alias "nu").
    #[test]
    fn show_nu_finds_nushell_config_under_config_root() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        let nushell_dir = root.join("nushell");
        std::fs::create_dir_all(&nushell_dir).expect("create nushell dir");
        std::fs::write(nushell_dir.join("config.nu"), "").expect("write config.nu");
        std::fs::write(nushell_dir.join("env.nu"), "").expect("write env.nu");

        let mut config = Config::default();
        config.config_roots = vec![root.to_string_lossy().to_string()];
        config.max_config_depth = 2;

        let builtin_map = builtin::load_builtin();
        let (_bin, paths) = resolve_with_alias("nushell", &config, &builtin_map, false).expect("resolve");

        let has_config_nu = paths.iter().any(|(p, _)| p.file_name().map_or(false, |n| n == "config.nu"));
        let has_env_nu = paths.iter().any(|(p, _)| p.file_name().map_or(false, |n| n == "env.nu"));
        assert!(has_config_nu, "resolve nushell should find config.nu under config root; got paths: {:?}", paths);
        assert!(has_env_nu, "resolve nushell should find env.nu under config root; got paths: {:?}", paths);
    }

    /// Step 2 (user TOML) wins over step 5: config has config_roots with a matching dir and [tools.<bin>].paths with existing path.
    #[test]
    fn step2_user_toml_wins_over_step5() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let step5_dir = root.join("step2test");
        std::fs::create_dir_all(&step5_dir).unwrap();
        std::fs::write(step5_dir.join("config.toml"), "").unwrap();
        let step2_file = temp.path().join("user_toml_path");
        std::fs::write(&step2_file, "").unwrap();

        let mut config = Config::default();
        config.config_roots = vec![root.to_string_lossy().to_string()];
        config.max_config_depth = 2;
        config.tools.insert(
            "step2test".to_string(),
            ToolEntry {
                paths: vec![step2_file.to_string_lossy().to_string()],
                ..Default::default()
            },
        );

        let builtin_map = builtin::load_builtin();
        let paths = resolve("step2test", &config, &builtin_map, false).unwrap();
        assert!(!paths.is_empty());
        assert!(paths.iter().all(|(_, src)| *src == ResolutionSource::UserToml));
        assert!(paths.iter().any(|(p, _)| p == &step2_file));
    }

    /// Step 2 via bins: [tools.postgres] bins = ["psql"], paths = [existing]; resolve("psql") returns at least one path (UserToml when no builtin for psql).
    #[test]
    fn step2_via_bins() {
        let temp = tempfile::tempdir().unwrap();
        let config_path = temp.path().join("postgres.conf");
        std::fs::write(&config_path, "").unwrap();
        let path_str = config_path.to_string_lossy().to_string();
        assert!(std::path::Path::new(&path_str).exists(), "path must exist before config");
        assert!(paths::expand_path(&path_str).exists(), "expand_path(path_str) must exist");

        let mut config = Config::default();
        config.tools.insert(
            "postgres".to_string(),
            ToolEntry {
                paths: vec![path_str],
                bins: vec!["psql".to_string()],
                ..Default::default()
            },
        );

        let step2_only = step2_user_toml("psql", &config);
        assert!(step2_only.as_ref().map_or(false, |v| !v.is_empty()), "step2_user_toml(psql) must find path via bins");

        let builtin_map = builtin::load_builtin();
        let paths = resolve("psql", &config, &builtin_map, false).unwrap();
        assert!(!paths.is_empty(), "resolve(psql) should find path");
        if !builtin_map.contains_key("psql") {
            assert!(paths.iter().any(|(_, src)| *src == ResolutionSource::UserToml), "without builtin psql, path should come from step2");
        }
    }

    /// Step 2: nonexistent paths are skipped; fallthrough to step 5/6.
    #[test]
    fn step2_nonexistent_path_fallthrough() {
        let mut config = Config::default();
        config.tools.insert(
            "nonexistentfoo".to_string(),
            ToolEntry {
                paths: vec!["/nonexistent/path/for/cfg/finder".to_string()],
                ..Default::default()
            },
        );
        config.config_roots = vec![];
        let builtin_map = builtin::load_builtin();
        let paths = resolve("nonexistentfoo", &config, &builtin_map, false).unwrap();
        assert!(paths.iter().all(|(_, src)| *src != ResolutionSource::UserToml));
    }

    /// Result must not include paths under the cfg-finder config dir (is_cfg_finder_config_path).
    #[test]
    fn exclude_cfg_finder_config_paths() {
        let temp = tempfile::tempdir().unwrap();
        let config_home = temp.path().to_path_buf();
        let cfg_finder_dir = config_home.join("cfg-finder");
        std::fs::create_dir_all(&cfg_finder_dir).unwrap();
        std::fs::write(cfg_finder_dir.join("cfg-finder.toml"), "").unwrap();
        std::fs::write(cfg_finder_dir.join("other.toml"), "").unwrap();

        let prev_xdg = std::env::var_os("XDG_CONFIG_HOME");
        let prev_appdata = std::env::var_os("APPDATA");
        unsafe { std::env::set_var("XDG_CONFIG_HOME", &config_home) };
        if std::env::consts::OS == "windows" {
            unsafe { std::env::set_var("APPDATA", &config_home) };
        }

        let mut config = Config::default();
        config.config_roots = vec![config_home.to_string_lossy().to_string()];
        config.max_config_depth = 2;

        let builtin_map = builtin::load_builtin();
        let paths = resolve("cfg-finder", &config, &builtin_map, false).unwrap();

        for (p, _) in &paths {
            assert!(!paths::is_cfg_finder_config_path(p), "path must not be under cfg-finder config: {}", p.display());
        }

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
    
    /// Built-in Git mapping should resolve when ~/.config/git/config exists.
    #[test]
    fn builtin_git_resolves_from_builtin_mapping() {
        let temp = tempfile::tempdir().expect("temp dir");
        let home = temp.path();

        // Prepare a config file at ~/.config/git/config under this temporary HOME.
        let git_dir = home.join(".config").join("git");
        std::fs::create_dir_all(&git_dir).expect("create git dir");
        let cfg = git_dir.join("config");
        std::fs::write(&cfg, "").expect("write git config");

        // Save and override HOME/XDG_CONFIG_HOME for this test only.
        let prev_home = std::env::var_os("HOME");
        let prev_userprofile = std::env::var_os("USERPROFILE");
        let prev_xdg = std::env::var_os("XDG_CONFIG_HOME");
        unsafe {
            std::env::set_var("HOME", home);
            std::env::remove_var("XDG_CONFIG_HOME");
            // On Windows, builtin paths use %USERPROFILE%.
            if std::env::consts::OS == "windows" {
                std::env::set_var("USERPROFILE", home);
            }
        }

        let config = Config::default();
        let builtin_map = builtin::load_builtin();
        let (_bin, paths) =
            resolve_with_alias("git", &config, &builtin_map, false).expect("resolve");
        assert!(
            paths
                .iter()
                .any(|(p, src)| p == &cfg && *src == ResolutionSource::BuiltinMapping),
            "expected builtin git to resolve ~/.config/git/config via BuiltinMapping; got {:?}",
            paths
        );

        // Restore environment.
        match prev_home {
            Some(v) => unsafe { std::env::set_var("HOME", v) },
            None => unsafe { std::env::remove_var("HOME") },
        }
        match prev_userprofile {
            Some(v) => unsafe { std::env::set_var("USERPROFILE", v) },
            None => unsafe { std::env::remove_var("USERPROFILE") },
        }
        match prev_xdg {
            Some(v) => unsafe { std::env::set_var("XDG_CONFIG_HOME", v) },
            None => unsafe { std::env::remove_var("XDG_CONFIG_HOME") },
        }
    }
}
