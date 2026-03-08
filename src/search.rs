//! Search for config: home dotfiles and config-style roots (exact then fuzzy).

use crate::fuzzy;
use crate::platform;
use crate::resolve::ResolutionSource;
use anyhow::Result;
use std::path::PathBuf;

/// Dotfile name patterns to try under home (no recursion).
fn home_dotfile_patterns(bin: &str) -> Vec<String> {
    vec![
        format!(".{}", bin),
        format!(".{}rc", bin),
        format!(".{}config", bin),
    ]
}

/// Search home root for dotfiles matching bin. Returns existing paths.
pub fn search_home(bin: &str) -> Result<Vec<(PathBuf, ResolutionSource)>> {
    let home = platform::home_root()?;
    let mut out = Vec::new();
    for name in home_dotfile_patterns(bin) {
        let p = home.join(&name);
        if p.is_file() {
            out.push((p, ResolutionSource::PlatformDefaults));
        }
    }
    Ok(out)
}

/// Exact match: root/<bin>/ exists; collect config-like files inside.
pub fn exact_match_in_root(
    root: &std::path::Path,
    bin: &str,
    source: ResolutionSource,
    verbose: bool,
) -> Vec<(PathBuf, ResolutionSource)> {
    let dir = root.join(bin);
    if verbose {
        eprintln!("      exact \"{}\"/\"{}\" -> {} (is_dir: {})", root.display(), bin, dir.display(), dir.is_dir());
    }
    if !dir.is_dir() {
        return vec![];
    }
    let files = fuzzy::config_files_in_dir(&dir, verbose);
    if verbose {
        eprintln!("        config_files_in_dir: {} file(s)", files.len());
    }
    files
        .into_iter()
        .map(|p| (p, source))
        .collect()
}

/// When exact match fails, try fuzzy. Tag with given source.
pub fn fuzzy_match_in_root(
    root: &std::path::Path,
    bin: &str,
    max_depth: u32,
    source: ResolutionSource,
    verbose: bool,
) -> Vec<(PathBuf, ResolutionSource)> {
    let Some((dir, score)) = fuzzy::find_best_fuzzy_dir(root, bin, max_depth, verbose) else {
        if verbose {
            eprintln!("      fuzzy: no candidate >= threshold");
        }
        return vec![];
    };
    if verbose {
        eprintln!("      fuzzy: best \"{}\" score {}", dir.display(), score);
    }
    let files = fuzzy::config_files_in_dir(&dir, verbose);
    files
        .into_iter()
        .map(|p| (p, source))
        .collect()
}

/// Search one config-style root: exact match first, then fuzzy. Returns (paths, source for exact vs platform).
pub fn search_config_root(
    root: &std::path::Path,
    bin: &str,
    max_depth: u32,
    use_config_roots_source: bool,
    verbose: bool,
) -> Vec<(PathBuf, ResolutionSource)> {
    let source = if use_config_roots_source {
        ResolutionSource::ConfigRoots
    } else {
        ResolutionSource::PlatformDefaults
    };
    let exact = exact_match_in_root(root, bin, source, verbose);
    if !exact.is_empty() {
        return exact;
    }
    fuzzy_match_in_root(root, bin, max_depth, source, verbose)
}
