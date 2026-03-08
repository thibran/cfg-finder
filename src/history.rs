//! History of user's dropdown choices (bin or bin|substring -> path). Persisted in data dir.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;

const MAX_ENTRIES: usize = 1000;

fn history_key(bin: &str, substring: Option<&str>) -> String {
    match substring {
        Some(s) if !s.is_empty() => format!("{}|{}", bin, s),
        _ => bin.to_string(),
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct HistoryFile {
    #[serde(default)]
    entries: VecDeque<(String, String)>,
}

/// Get last chosen path for (bin, substring). Returns None if not in history.
pub fn get(bin: &str, substring: Option<&str>) -> Result<Option<PathBuf>> {
    let path = crate::paths::history_path()?;
    if !path.exists() {
        return Ok(None);
    }
    let content = std::fs::read_to_string(&path).context("read history")?;
    let file: HistoryFile = serde_json::from_str(&content).unwrap_or_default();
    let key = history_key(bin, substring);
    let found = file.entries.iter().find(|(k, _)| k == &key).map(|(_, v)| PathBuf::from(v));
    Ok(found)
}

/// Remove history entry for (bin, substring). Idempotent if missing.
pub fn remove(bin: &str, substring: Option<&str>) -> Result<()> {
    let path = crate::paths::history_path()?;
    if !path.exists() {
        return Ok(());
    }
    let content = std::fs::read_to_string(&path).context("read history")?;
    let mut file: HistoryFile = serde_json::from_str(&content).unwrap_or_default();
    let key = history_key(bin, substring);
    file.entries.retain(|(k, _)| k != &key);
    let content = serde_json::to_string_pretty(&file).context("serialize history")?;
    std::fs::write(&path, content).context("write history")?;
    Ok(())
}

/// Record choice for (bin, substring). Truncates to MAX_ENTRIES (keep recent).
pub fn set(bin: &str, substring: Option<&str>, chosen: &std::path::Path) -> Result<()> {
    let path = crate::paths::history_path()?;
    let dir = path.parent().context("history path has no parent")?;
    std::fs::create_dir_all(dir).context("create data dir")?;

    let key = history_key(bin, substring);
    let value = chosen.to_string_lossy().to_string();

    let mut file: HistoryFile = if path.exists() {
        let content = std::fs::read_to_string(&path).context("read history")?;
        serde_json::from_str(&content).unwrap_or_default()
    } else {
        HistoryFile::default()
    };

    file.entries.retain(|(k, _)| k != &key);
    file.entries.push_front((key, value));
    if file.entries.len() > MAX_ENTRIES {
        file.entries.truncate(MAX_ENTRIES);
    }

    let content = serde_json::to_string_pretty(&file).context("serialize history")?;
    std::fs::write(&path, content).context("write history")?;
    Ok(())
}

/// Return all history entries as (key, path). Key format is `bin` or `bin|substring`.
pub fn all() -> Result<Vec<(String, PathBuf)>> {
    let path = crate::paths::history_path()?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = std::fs::read_to_string(&path).context("read history")?;
    let file: HistoryFile = serde_json::from_str(&content).unwrap_or_default();
    Ok(file
        .entries
        .iter()
        .map(|(k, v)| (k.clone(), PathBuf::from(v)))
        .collect())
}
