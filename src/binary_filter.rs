//! Filter binary vs text/config files. Whitelist known config extensions; for others, use content inspection.

use std::io::Read;
use std::path::Path;

/// Extensions that are known config (text) formats. Pass through without reading.
const CONFIG_EXTENSIONS: &[&str] = &["toml", "yaml", "yml", "json", "cfg", "conf", "ini", "rc"];

/// Extensions that indicate binary or data files. Exclude without reading.
const BINARY_EXTENSIONS: &[&str] = &[
    "db", "db-wal", "db-shm", "sqlite", "sqlite3", "journal", "bin", "dat", "so", "dylib", "dll",
    "pdf",
];

const INSPECT_LEN: usize = 1024;

/// Returns the file's extension in lowercase, or empty string if none.
fn extension_lower(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default()
}

/// True if the path should be shown as a config file: whitelisted extension, or content looks like text.
/// Non-files or unreadable files are treated as non-config (false).
pub fn is_config_or_text_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let ext = extension_lower(path);
    if CONFIG_EXTENSIONS.iter().any(|e| *e == ext) {
        return true;
    }
    if BINARY_EXTENSIONS.iter().any(|e| *e == ext) {
        return false;
    }
    // Unknown extension: read first bytes and use content_inspector.
    let mut buf = vec![0u8; INSPECT_LEN];
    let n = match std::fs::File::open(path) {
        Ok(mut f) => f.read(&mut buf).unwrap_or(0),
        Err(_) => return false,
    };
    let buf = &buf[..n];
    if buf.is_empty() {
        return true; // empty file treated as text
    }
    content_inspector::inspect(buf).is_text()
}
