//! Resolve and run editor: CLI -> config -> env -> probe.

use anyhow::{Context, Result};
use std::path::Path;
use std::process::Command;

const PROBE_BINS: &[&str] = &["hx", "kak", "vis", "nvim", "vim", "vi"];

/// Resolve editor command: CLI override, then config, then EDITOR (Unix) or VISUAL then EDITOR (Windows), then probe.
pub fn resolve_editor(cli_editor: Option<&str>, config_editor: Option<&str>) -> Result<String> {
    if let Some(cmd) = cli_editor.filter(|s| !s.is_empty()) {
        return Ok(cmd.to_string());
    }
    if let Some(cmd) = config_editor.filter(|s| !s.is_empty()) {
        return Ok(cmd.to_string());
    }
    if std::env::consts::OS == "windows"
        && let Ok(v) = std::env::var("VISUAL")
        && !v.trim().is_empty()
    {
        return Ok(v.trim().to_string());
    }
    if let Ok(v) = std::env::var("EDITOR") && !v.trim().is_empty() {
        return Ok(v.trim().to_string());
    }
    for bin in PROBE_BINS {
        if probe_available(bin) {
            return Ok((*bin).to_string());
        }
    }
    anyhow::bail!(
        "No editor found. Set EDITOR or use --editor, or add 'editor = \"...\"' in cfg config."
    )
}

fn probe_available(bin: &str) -> bool {
    Command::new(bin)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Run editor with path. Splits command line on whitespace (e.g. "code --wait" -> cmd "code", args ["--wait"]).
pub fn run_editor(editor_cmd: &str, path: &Path) -> Result<std::process::ExitStatus> {
    let parts: Vec<&str> = editor_cmd.split_ascii_whitespace().collect();
    let (cmd, args) = match parts.split_first() {
        Some((c, a)) => (*c, a),
        None => anyhow::bail!("editor command is empty"),
    };
    let status = Command::new(cmd)
        .args(args)
        .arg(path)
        .status()
        .with_context(|| format!("failed to run editor: {}", cmd))?;
    Ok(status)
}
