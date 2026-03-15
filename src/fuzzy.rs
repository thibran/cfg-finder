//! Fuzzy directory matching for config discovery. Abstract filesystem for tests.
//! Production uses the ignore crate so .gitignore is respected.

use std::path::Path;
use strsim::levenshtein;

/// Filesystem abstraction for testability (mock in tests).
#[allow(dead_code)] // is_file, read_to_string reserved for mocks / content scoring
pub trait FileSystem {
    fn read_dir(&self, path: &Path) -> Result<Vec<String>, ()>;
    fn is_file(&self, path: &Path) -> bool;
    fn read_to_string(&self, path: &Path, max_bytes: usize) -> Result<String, ()>;
}

/// List direct children of `path` that are not ignored by .gitignore / .ignore.
fn read_dir_respecting_ignore(path: &Path) -> Result<Vec<String>, ()> {
    let walker = ignore::WalkBuilder::new(path)
        .max_depth(Some(1))
        .build();
    let mut names = Vec::new();
    for result in walker {
        let entry = result.map_err(|_| ())?;
        if entry.depth() != 1 {
            continue;
        }
        let name = entry
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .map(String::from)
            .ok_or(())?;
        names.push(name);
    }
    Ok(names)
}

/// Real filesystem using std::fs (for unit tests; no ignore).
#[allow(dead_code)]
pub struct StdFs;

impl FileSystem for StdFs {
    fn read_dir(&self, path: &Path) -> Result<Vec<String>, ()> {
        let entries = std::fs::read_dir(path).map_err(|_| ())?;
        let names: Vec<String> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        Ok(names)
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn read_to_string(&self, path: &Path, max_bytes: usize) -> Result<String, ()> {
        let f = std::fs::File::open(path).map_err(|_| ())?;
        let mut buf = Vec::with_capacity(max_bytes.min(256 * 1024));
        use std::io::Read;
        let n = f.take(max_bytes as u64).read_to_end(&mut buf).map_err(|_| ())?;
        if n == 0 {
            return Ok(String::new());
        }
        String::from_utf8(buf).map_err(|_| ())
    }
}

/// Production filesystem: same as StdFs but read_dir respects .gitignore.
pub struct IgnoreFs;

impl FileSystem for IgnoreFs {
    fn read_dir(&self, path: &Path) -> Result<Vec<String>, ()> {
        read_dir_respecting_ignore(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn read_to_string(&self, path: &Path, max_bytes: usize) -> Result<String, ()> {
        let f = std::fs::File::open(path).map_err(|_| ())?;
        let mut buf = Vec::with_capacity(max_bytes.min(256 * 1024));
        use std::io::Read;
        let n = f.take(max_bytes as u64).read_to_end(&mut buf).map_err(|_| ())?;
        if n == 0 {
            return Ok(String::new());
        }
        String::from_utf8(buf).map_err(|_| ())
    }
}

/// Blacklist: on macOS, exclude dirs whose name starts with com.apple.
fn is_blacklisted(name: &str) -> bool {
    if std::env::consts::OS == "macos" && name.starts_with("com.apple.") {
        return true;
    }
    false
}

/// Subsequence: bin chars appear in order in dir_name (case-insensitive).
fn subsequence_match(bin: &str, dir_name: &str) -> bool {
    let bin = bin.to_lowercase();
    let dir = dir_name.to_lowercase();
    let mut j = 0;
    for c in bin.chars() {
        j = match dir[j..].find(c) {
            Some(i) => j + i + c.len_utf8(),
            None => return false,
        };
    }
    true
}

/// Normalized edit distance: 1 - lev(a,b) / max(len_a, len_b, 1).
fn normalized_similarity(a: &str, b: &str) -> f64 {
    let a = a.to_lowercase();
    let b = b.to_lowercase();
    let lev = levenshtein(&a, &b);
    let max_len = a.chars().count().max(b.chars().count()).max(1);
    1.0 - (lev as f64 / max_len as f64)
}

/// Extension weight for config-like files (higher = more likely config). Public for verbose logging.
pub fn extension_weight(name: &str) -> f64 {
    let lower = name.to_lowercase();
    if lower.ends_with(".toml") || lower.ends_with(".yaml") || lower.ends_with(".yml")
        || lower.ends_with(".json")
        || lower.ends_with(".cfg")
        || lower.ends_with(".conf")
        || lower.ends_with(".ini")
        || lower.ends_with(".rc")
    {
        0.2
    } else {
        0.0
    }
}

/// Score a name (dir or file) against the binary. With subsequence: similarity + bonus.
/// Without subsequence: Levenshtein is downgraded (sim * 0.7) to avoid weak matches like "Code" for "fd".
fn score_name_against_bin(bin: &str, name: &str) -> f64 {
    let sim = normalized_similarity(bin, name);
    if subsequence_match(bin, name) {
        (sim + 0.2).min(1.0)
    } else {
        (sim * 0.7).min(1.0)
    }
}

/// Score a candidate directory name against the binary name. Returns value in [0, 1].
pub fn score_dir_name(bin: &str, dir_name: &str) -> f64 {
    if is_blacklisted(dir_name) {
        return 0.0;
    }
    score_name_against_bin(bin, dir_name)
}

/// Score a filename against the binary (full name match: similarity + subsequence). Used as bonus when dir contains matching filenames.
fn score_filename(bin: &str, filename: &str) -> f64 {
    score_name_against_bin(bin, filename)
}

/// Score a candidate directory by name and optional best file extension in it.
pub fn score_candidate_dir<F: FileSystem>(
    fs: &F,
    bin: &str,
    dir_path: &Path,
    dir_name: &str,
) -> f64 {
    score_candidate_dir_verbose(fs, bin, dir_path, dir_name, false).0
}

/// Like score_candidate_dir but returns (score, names) when verbose for logging.
fn score_candidate_dir_verbose<F: FileSystem>(
    fs: &F,
    bin: &str,
    dir_path: &Path,
    dir_name: &str,
    verbose: bool,
) -> (f64, Vec<String>) {
    let base = score_dir_name(bin, dir_name);
    let names = match fs.read_dir(dir_path) {
        Ok(n) => n,
        Err(_) => return (base, vec![]),
    };
    if names.is_empty() {
        return (0.0, names);
    }
    let file_name_bonus = names
        .iter()
        .map(|n| score_filename(bin, n))
        .fold(0.0_f64, f64::max);
    let ext_bonus = names
        .iter()
        .map(|n| extension_weight(n))
        .fold(0.0_f64, f64::max);
    let score = (base + file_name_bonus + ext_bonus).min(1.0);
    if verbose && score >= 0.3 {
        eprintln!("        candidate \"{}\": name_score={:.3} file_name_bonus={:.3} ext_bonus={:.3} -> score={:.3}", dir_name, base, file_name_bonus, ext_bonus, score);
        for n in &names {
            let fscore = score_filename(bin, n);
            let w = extension_weight(n);
            eprintln!("          file \"{}\" filename_score={:.3} extension_weight={:.3}", n, fscore, w);
        }
    }
    (score, names)
}

/// Minimum name_score to run full scoring (read_dir for ext_bonus). Skips cheaply when below.
const NAME_SCORE_PREFILTER: f64 = 0.2;
const SCORE_THRESHOLD: f64 = 0.7;

/// Find best matching config directory under root (one level, then two levels). Uses ignore for walk.
/// Returns (dir_path, score) if score >= 0.7, else None.
pub fn find_best_fuzzy_dir(
    root: &Path,
    bin: &str,
    max_depth: u32,
    verbose: bool,
) -> Option<(std::path::PathBuf, f64)> {
    let fs = IgnoreFs;
    let mut best: Option<(std::path::PathBuf, f64)> = None;

    let one_level = match fs.read_dir(root) {
        Ok(names) => names,
        Err(_) => return None,
    };
    if verbose {
        eprintln!("      fuzzy: threshold={} dirs at depth 1: {:?}", SCORE_THRESHOLD, one_level);
    }

    for name in one_level {
        if is_blacklisted(&name) {
            continue;
        }
        if score_dir_name(bin, &name) < NAME_SCORE_PREFILTER {
            continue;
        }
        let dir_path = root.join(&name);
        if !dir_path.is_dir() {
            continue;
        }
        let score = if verbose {
            let (s, _) = score_candidate_dir_verbose(&fs, bin, &dir_path, &name, true);
            s
        } else {
            score_candidate_dir(&fs, bin, &dir_path, &name)
        };
        if score >= SCORE_THRESHOLD
            && best.as_ref().map(|(_, s)| *s).unwrap_or(0.0) < score
        {
            best = Some((dir_path.clone(), score));
        }
        if max_depth >= 2 {
            let sub_names = match fs.read_dir(&dir_path) {
                Ok(n) => n,
                Err(_) => continue,
            };
            for sub in sub_names {
                if is_blacklisted(&sub) {
                    continue;
                }
                if score_dir_name(bin, &sub) < NAME_SCORE_PREFILTER {
                    continue;
                }
                let sub_path = dir_path.join(&sub);
                if !sub_path.is_dir() {
                    continue;
                }
                let score = if verbose {
                    let (s, _) = score_candidate_dir_verbose(&fs, bin, &sub_path, &sub, true);
                    s
                } else {
                    score_candidate_dir(&fs, bin, &sub_path, &sub)
                };
                if score >= SCORE_THRESHOLD
                    && best.as_ref().map(|(_, s)| *s).unwrap_or(0.0) < score
                {
                    best = Some((sub_path.clone(), score));
                }
            }
        }
    }
    best
}

/// Collect existing config-like files (text files) from a directory. Respects .gitignore.
pub fn config_files_in_dir(dir: &Path, verbose: bool) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for result in ignore::WalkBuilder::new(dir).max_depth(Some(1)).build() {
        let entry = match result {
            Ok(e) => e,
            Err(_) => continue,
        };
        if entry.depth() != 1 {
            continue;
        }
        let path = entry.path().to_path_buf();
        if path.is_file() && crate::binary_filter::is_config_or_text_file(&path) {
            out.push(path);
        }
    }
    if verbose {
        let names: Vec<_> = out.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).collect();
        eprintln!("        config_files_in_dir \"{}\": {} file(s) {:?}", dir.display(), out.len(), names);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subsequence_hx_helix() {
        assert!(subsequence_match("hx", "helix"));
        assert!(subsequence_match("hx", "Helix"));
    }

    #[test]
    fn score_dir_name_blacklist() {
        if std::env::consts::OS == "macos" {
            assert_eq!(score_dir_name("foo", "com.apple.foo"), 0.0);
        } else {
            assert!(score_dir_name("foo", "com.apple.foo") > 0.0);
        }
    }

    #[test]
    fn normalized_similarity_identical() {
        assert!((normalized_similarity("git", "git") - 1.0).abs() < 1e-9);
    }

    #[test]
    fn score_fd_versus_code_below_threshold() {
        let score = score_dir_name("fd", "Code");
        assert!(score < 0.7, "fd vs Code should be below threshold (no subsequence); got {}", score);
    }

    #[test]
    fn score_fd_versus_finder_higher_than_code() {
        let score_finder = score_dir_name("fd", "finder");
        let score_code = score_dir_name("fd", "Code");
        assert!(score_finder > score_code, "fd vs finder (subsequence) should score higher than fd vs Code");
    }
}
