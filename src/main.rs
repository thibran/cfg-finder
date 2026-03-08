mod alias;
mod args;
mod builtin;
mod config;
mod editor;
mod fuzzy;
mod history;
mod normalize;
mod paths;
mod platform;
mod resolve;
mod search;
mod tui;

use anyhow::{Context, Result};
use clap::CommandFactory;
use clap::Parser;
use std::io::IsTerminal;
use std::sync::LazyLock;

use crate::args::{Args, Sub};

static BUILTIN_MAP: LazyLock<std::collections::HashMap<String, builtin::ToolEntry>> =
    LazyLock::new(builtin::load_builtin);

/// Clear from `start_row` (or current cursor line) to end of screen after editor exits.
/// Pass the row saved before run_editor so we clear the "Running ..." line and any blank
/// area the editor left; otherwise only the area below the current cursor is cleared.
///
/// Made robust: disables raw mode first (editor may leave it on), then uses a single
/// locked stdout, flushes after each step, and falls back to full-screen clear when
/// position/size is unavailable.
fn clear_terminal_after_editor(start_row: Option<u16>) {
    if !std::io::stdout().is_terminal() {
        return;
    }
    let _ = crossterm::terminal::disable_raw_mode();
    let (clear_from, cursor_after) = match start_row {
        Some(row) => (row, row),
        None => match crossterm::cursor::position() {
            Ok((_, row)) => (row.saturating_add(1), row),
            Err(_) => {
                do_full_clear();
                return;
            }
        },
    };
    let (_, height) = match crossterm::terminal::size() {
        Ok(sz) => sz,
        Err(_) => {
            do_full_clear();
            return;
        }
    };
    if clear_from >= height {
        do_full_clear();
        return;
    }
    let mut stdout = std::io::stdout().lock();
    let _ = crossterm::execute!(
        stdout,
        crossterm::terminal::LeaveAlternateScreen,
        crossterm::cursor::MoveTo(0, clear_from),
        crossterm::terminal::Clear(crossterm::terminal::ClearType::FromCursorDown),
    );
    let _ = std::io::Write::flush(&mut stdout);
    let _ = crossterm::execute!(stdout, crossterm::cursor::MoveTo(0, cursor_after));
    let _ = std::io::Write::flush(&mut stdout);
}

/// Full-screen clear and cursor to (0,0). Used when partial clear is not possible.
/// Call this after TUI cancel or when partial clear cannot be done. Disables raw mode first.
fn do_full_clear() {
    if !std::io::stdout().is_terminal() {
        return;
    }
    let _ = crossterm::terminal::disable_raw_mode();
    let mut stdout = std::io::stdout().lock();
    let _ = crossterm::execute!(
        stdout,
        crossterm::terminal::LeaveAlternateScreen,
        crossterm::terminal::Clear(crossterm::terminal::ClearType::All),
        crossterm::cursor::MoveTo(0, 0),
    );
    let _ = std::io::Write::flush(&mut stdout);
}

fn main() -> Result<()> {
    let args = Args::parse();

    if let Some(shell) = args.generate_completion {
        return generate_completion(shell);
    }

    match &args.subcommand {
        Some(Sub::Config { path }) => run_config(*path, args.editor.as_deref()),
        Some(Sub::Show {
            bin,
            user,
            builtin,
            history,
            json,
        }) => run_show(bin.as_deref(), *user, *builtin, *history, *json, args.verbose),
        Some(Sub::Add { bin, path }) => run_add(bin, path),
        None => run_open(
            args.bin.as_deref(),
            args.substring.as_deref(),
            args.path,
            args.editor.as_deref(),
            args.verbose,
            args.interactive,
        ),
    }
}

fn generate_completion(shell: args::CompletionShell) -> Result<()> {
    use clap::CommandFactory;
    let mut cmd = Args::command();
    let bin = cmd.get_name().to_string();
    match shell {
        args::CompletionShell::Bash => {
            clap_complete::generate(
                clap_complete::Shell::Bash,
                &mut cmd,
                &bin,
                &mut std::io::stdout(),
            );
        }
        args::CompletionShell::Elvish => {
            clap_complete::generate(
                clap_complete::Shell::Elvish,
                &mut cmd,
                &bin,
                &mut std::io::stdout(),
            );
        }
        args::CompletionShell::Fish => {
            clap_complete::generate(
                clap_complete::Shell::Fish,
                &mut cmd,
                &bin,
                &mut std::io::stdout(),
            );
        }
        args::CompletionShell::PowerShell => {
            clap_complete::generate(
                clap_complete::Shell::PowerShell,
                &mut cmd,
                &bin,
                &mut std::io::stdout(),
            );
        }
        args::CompletionShell::Zsh => {
            clap_complete::generate(
                clap_complete::Shell::Zsh,
                &mut cmd,
                &bin,
                &mut std::io::stdout(),
            );
        }
        args::CompletionShell::Nushell => {
            clap_complete::generate(
                clap_complete_nushell::Nushell,
                &mut cmd,
                &bin,
                &mut std::io::stdout(),
            );
        }
    }
    Ok(())
}

fn run_config(path_flag: bool, cli_editor: Option<&str>) -> Result<()> {
    let config_path = paths::config_file_path()?;
    if path_flag {
        println!("{}", config_path.display());
        return Ok(());
    }
    let path = config::ensure_config_file()?;
    let cfg = config::load_config(&path);
    let editor_cmd = editor::resolve_editor(cli_editor, cfg.editor.as_deref())?;
    let row_before_editor = std::io::stdout()
        .is_terminal()
        .then(|| crossterm::cursor::position().ok().map(|(_, r)| r))
        .flatten();
    let status = editor::run_editor(&editor_cmd, &path)?;
    clear_terminal_after_editor(row_before_editor);
    std::process::exit(if status.success() { 0 } else { 2 });
}

/// Resolve prefer_history: per-tool overrides global, default false.
fn tool_prefer_history(config: &config::Config, resolved_bin: &str) -> bool {
    config
        .tools
        .get(resolved_bin)
        .and_then(|e| e.prefer_history)
        .unwrap_or(config.prefer_history)
}

fn run_open(
    bin: Option<&str>,
    substring: Option<&str>,
    path_only: bool,
    cli_editor: Option<&str>,
    verbose: bool,
    interactive: bool,
) -> Result<()> {
    let bin = match bin {
        Some(b) => b,
        None => {
            Args::command().print_help()?;
            std::process::exit(0);
        }
    };
    if bin.trim().is_empty() {
        eprintln!("error: BIN must not be empty or only whitespace.");
        std::process::exit(1);
    }
    if let Some(sub) = substring
        && sub.trim().is_empty()
    {
        eprintln!("error: SUBSTRING must not be empty or only whitespace.");
        std::process::exit(1);
    }

    let config_path = paths::config_file_path()?;
    let config = if config_path.exists() {
        config::load_config(&config_path)
    } else {
        config::Config::default()
    };
    let empty_builtin: std::collections::HashMap<String, builtin::ToolEntry> =
        std::collections::HashMap::new();
    let active_builtin: &std::collections::HashMap<String, builtin::ToolEntry> = if config.builtins
    {
        &BUILTIN_MAP
    } else {
        &empty_builtin
    };
    warn_alias_collisions(&config, active_builtin);

    let (resolved_bin, paths) = resolve::resolve_with_alias(bin, &config, active_builtin, verbose)?;

    if paths.is_empty() {
        print_no_config_message(bin);
        std::process::exit(1);
    }

    let paths = sort_config_list(&config, &resolved_bin, paths);
    let path_list: Vec<std::path::PathBuf> = paths.iter().map(|(p, _)| p.clone()).collect();
    let default_path = default_config_path(&config, &resolved_bin, &path_list);

    if let Some(sub) = substring.filter(|s| !s.is_empty()) {
        let non_default: Vec<_> = path_list
            .iter()
            .filter(|p| Some(p.as_path()) != default_path.as_deref())
            .cloned()
            .collect();
        let matching: Vec<_> = non_default
            .iter()
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().contains(sub))
            })
            .cloned()
            .collect();
        if matching.is_empty() {
            eprintln!(
                "No config filename contains '{}'. Available configs for '{}':",
                sub, resolved_bin
            );
            for p in &path_list {
                eprintln!("  {}", p.display());
            }
            std::process::exit(1);
        }
        if matching.len() == 1 {
            let chosen = &matching[0];
            if path_only {
                println!("{}", chosen.display());
            } else {
                let editor_cmd = editor::resolve_editor(cli_editor, config.editor.as_deref())?;
                let row_before_editor = std::io::stdout()
                    .is_terminal()
                    .then(|| crossterm::cursor::position().ok().map(|(_, r)| r))
                    .flatten();
                let status = editor::run_editor(&editor_cmd, chosen)
                    .with_context(|| format!("failed to open {}", chosen.display()))?;
                clear_terminal_after_editor(row_before_editor);
                std::process::exit(if status.success() { 0 } else { 2 });
            }
            return Ok(());
        }
        // Multiple matching: -i is ignored (two args). Prefer history if configured and valid.
        let use_history = tool_prefer_history(&config, &resolved_bin);
        let history_path = use_history
            .then(|| history::get(&resolved_bin, Some(sub)).ok().flatten())
            .flatten();
        let valid_history = history_path.as_ref().and_then(|p| {
            if p.exists() && matching.iter().any(|m| m == p) {
                Some(p.clone())
            } else {
                None
            }
        });
        if history_path.is_some() && valid_history.is_none() {
            let _ = history::remove(&resolved_bin, Some(sub));
        }
        if let Some(chosen) = valid_history {
            if path_only {
                println!("{}", chosen.display());
            } else {
                let editor_cmd = editor::resolve_editor(cli_editor, config.editor.as_deref())?;
                let row_before_editor = std::io::stdout()
                    .is_terminal()
                    .then(|| crossterm::cursor::position().ok().map(|(_, r)| r))
                    .flatten();
                let status = editor::run_editor(&editor_cmd, &chosen)
                    .with_context(|| format!("failed to open {}", chosen.display()))?;
                clear_terminal_after_editor(row_before_editor);
                std::process::exit(if status.success() { 0 } else { 2 });
            }
            return Ok(());
        }
        let mut tui_list = matching;
        if let Some(ref d) = default_path
            && !tui_list.contains(d)
        {
            tui_list.insert(0, d.clone());
        }
        let preselected = history::get(&resolved_bin, Some(sub)).ok().flatten();
        let preselected_ref = preselected.as_deref();
        let chosen = match tui::run_dropdown(&tui_list, preselected_ref) {
            Ok(tui::DropdownOutcome::Chosen(c)) => c,
            Ok(tui::DropdownOutcome::Cancelled {
                viewport_start_row,
                viewport_height,
            }) => {
                tui::collapse_dropdown_lines(viewport_start_row, viewport_height);
                std::process::exit(0);
            }
            Err(e) => anyhow::bail!("TUI error: {}", e),
        };
        let _ = history::set(&resolved_bin, Some(sub), &chosen);
        if path_only {
            println!("{}", chosen.display());
        } else {
            let editor_cmd = editor::resolve_editor(cli_editor, config.editor.as_deref())?;
            let row_before_editor = std::io::stdout()
                .is_terminal()
                .then(|| crossterm::cursor::position().ok().map(|(_, r)| r))
                .flatten();
            let status = editor::run_editor(&editor_cmd, &chosen)
                .with_context(|| format!("failed to open {}", chosen.display()))?;
            clear_terminal_after_editor(row_before_editor);
            std::process::exit(if status.success() { 0 } else { 2 });
        }
        return Ok(());
    }

    if path_list.len() == 1 {
        let chosen = &path_list[0];
        if path_only {
            println!("{}", chosen.display());
        } else {
            let editor_cmd = editor::resolve_editor(cli_editor, config.editor.as_deref())?;
            let row_before_editor = std::io::stdout()
                .is_terminal()
                .then(|| crossterm::cursor::position().ok().map(|(_, r)| r))
                .flatten();
            let status = editor::run_editor(&editor_cmd, chosen)
                .with_context(|| format!("failed to open {}", chosen.display()))?;
            clear_terminal_after_editor(row_before_editor);
            std::process::exit(if status.success() { 0 } else { 2 });
        }
        return Ok(());
    }

    // Multiple configs, single arg (no substring). -i forces dropdown; else prefer_history + valid history → open directly.
    let force_dropdown = interactive;
    if !force_dropdown && tool_prefer_history(&config, &resolved_bin) {
        let history_path = history::get(&resolved_bin, None).ok().flatten();
        let valid_history = history_path.as_ref().and_then(|p| {
            if p.exists() && path_list.iter().any(|x| x == p) {
                Some(p.clone())
            } else {
                None
            }
        });
        if history_path.is_some() && valid_history.is_none() {
            let _ = history::remove(&resolved_bin, None);
        }
        if let Some(chosen) = valid_history {
            if path_only {
                println!("{}", chosen.display());
            } else {
                let editor_cmd = editor::resolve_editor(cli_editor, config.editor.as_deref())?;
                let row_before_editor = std::io::stdout()
                    .is_terminal()
                    .then(|| crossterm::cursor::position().ok().map(|(_, r)| r))
                    .flatten();
                let status = editor::run_editor(&editor_cmd, &chosen)
                    .with_context(|| format!("failed to open {}", chosen.display()))?;
                clear_terminal_after_editor(row_before_editor);
                std::process::exit(if status.success() { 0 } else { 2 });
            }
            return Ok(());
        }
    }

    let preselected = primary_config_path(&config, &resolved_bin, &path_list)
        .or_else(|| {
            history::get(&resolved_bin, None)
                .ok()
                .flatten()
                .filter(|p| path_list.iter().any(|x| x == p))
        })
        .or_else(|| path_list.first().cloned());
    let preselected_ref = preselected.as_deref();
    let chosen = match tui::run_dropdown(&path_list, preselected_ref) {
        Ok(tui::DropdownOutcome::Chosen(c)) => c,
        Ok(tui::DropdownOutcome::Cancelled {
            viewport_start_row,
            viewport_height,
        }) => {
            tui::collapse_dropdown_lines(viewport_start_row, viewport_height);
            std::process::exit(0);
        }
        Err(e) => anyhow::bail!("TUI error: {}", e),
    };
    let _ = history::set(&resolved_bin, None, &chosen);
    if path_only {
        println!("{}", chosen.display());
    } else {
        let editor_cmd = editor::resolve_editor(cli_editor, config.editor.as_deref())?;
        let row_before_editor = std::io::stdout()
            .is_terminal()
            .then(|| crossterm::cursor::position().ok().map(|(_, r)| r))
            .flatten();
        let status = editor::run_editor(&editor_cmd, &chosen)
            .with_context(|| format!("failed to open {}", chosen.display()))?;
        clear_terminal_after_editor(row_before_editor);
        std::process::exit(if status.success() { 0 } else { 2 });
    }
    Ok(())
}

fn warn_alias_collisions(
    config: &config::Config,
    builtin_map: &std::collections::HashMap<String, builtin::ToolEntry>,
) {
    let known = alias::known_binary_names(config, builtin_map);
    for key in config.aliases.keys() {
        if known.contains(key) {
            eprintln!(
                "warning: alias '{}' ignored (conflicts with tool name)",
                key
            );
        }
    }
}

fn run_show(
    bin: Option<&str>,
    user_flag: bool,
    builtin_flag: bool,
    history_flag: bool,
    json_flag: bool,
    verbose: bool,
) -> Result<()> {
    let config_path = paths::config_file_path()?;
    let config = if config_path.exists() {
        config::load_config(&config_path)
    } else {
        config::Config::default()
    };
    let empty_builtin: std::collections::HashMap<String, builtin::ToolEntry> =
        std::collections::HashMap::new();
    let active_builtin: &std::collections::HashMap<String, builtin::ToolEntry> = if config.builtins
    {
        &BUILTIN_MAP
    } else {
        &empty_builtin
    };
    warn_alias_collisions(&config, active_builtin);

    // Coloring for section headings (same magenta tone as TUI selection, bold), respects NO_COLOR.
    let headings_color_enabled = std::env::var_os("NO_COLOR").is_none();
    let headings_prefix = if headings_color_enabled {
        "\x1b[35;1m"
    } else {
        ""
    };
    let headings_suffix = if headings_color_enabled {
        "\x1b[0m"
    } else {
        ""
    };

    if let Some(bin) = bin {
        // Per-tool show (existing behavior), optionally as JSON.
        let (resolved_bin, paths) =
            resolve::resolve_with_alias(bin, &config, active_builtin, verbose)?;
        let paths = sort_config_list(&config, &resolved_bin, paths);
        if json_flag {
            #[derive(serde::Serialize)]
            struct ShowPath {
                path: String,
                source: &'static str,
            }
            #[derive(serde::Serialize)]
            struct ShowResult {
                input_bin: String,
                resolved_bin: String,
                results: Vec<ShowPath>,
            }
            let results = paths
                .iter()
                .map(|(p, src)| ShowPath {
                    path: p.display().to_string(),
                    source: resolution_source_label(*src),
                })
                .collect();
            let out = ShowResult {
                input_bin: bin.to_string(),
                resolved_bin,
                results,
            };
            println!("{}", serde_json::to_string_pretty(&out)?);
        } else {
            let use_color = std::env::var_os("NO_COLOR").is_none();
            for (path, src) in &paths {
                let label = resolution_source_label(*src);
                let short = paths::display_short(path);
                let filename = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let dir_part = if filename.is_empty() {
                    short.clone()
                } else {
                    short
                        .strip_suffix(&filename)
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| short.clone())
                };
                if use_color {
                    const YELLOW: &str = "\x1b[33m";
                    const GRAY: &str = "\x1b[90m";
                    const RESET: &str = "\x1b[0m";
                    println!(
                        "{}{}  {}{}{}{}{}",
                        GRAY, label, RESET, dir_part, YELLOW, filename, RESET
                    );
                } else {
                    println!("({}) {}", label, short);
                }
            }
        }
        return Ok(());
    }

    // Overview mode: show user config, history, and builtin catalog.
    let any_filter = user_flag || builtin_flag || history_flag;
    let include_user = !any_filter || user_flag;
    let include_history = !any_filter || user_flag || history_flag;
    let include_builtin = !any_filter || builtin_flag;

    #[derive(serde::Serialize)]
    struct UserToolEntry {
        name: String,
        paths: Vec<String>,
        primary_config: Option<String>,
        prefer_history: Option<bool>,
        bins: Vec<String>,
        editor: Option<String>,
    }

    #[derive(serde::Serialize)]
    struct HistoryEntry {
        bin: String,
        substring: Option<String>,
        path: String,
    }

    #[derive(serde::Serialize)]
    struct BuiltinToolEntry {
        name: String,
        display_name: String,
        short: Option<String>,
        aliases: Vec<String>,
        env_var: Option<String>,
        paths_linux: Vec<String>,
        paths_macos: Vec<String>,
        paths_windows: Vec<String>,
    }

    #[derive(serde::Serialize)]
    struct ShowOverview {
        user_tools: Vec<UserToolEntry>,
        history: Vec<HistoryEntry>,
        builtin_tools: Vec<BuiltinToolEntry>,
    }

    let mut user_tools: Vec<UserToolEntry> = Vec::new();
    if include_user {
        let mut names: Vec<_> = config.tools.keys().cloned().collect();
        names.sort();
        for name in names {
            if let Some(entry) = config.tools.get(&name) {
                user_tools.push(UserToolEntry {
                    name: name.clone(),
                    paths: entry.paths.clone(),
                    primary_config: entry.primary_config.clone(),
                    prefer_history: entry.prefer_history,
                    bins: entry.bins.clone(),
                    editor: entry.editor.clone(),
                });
            }
        }
    }

    let mut history_entries: Vec<HistoryEntry> = Vec::new();
    if include_history {
        let all = history::all().unwrap_or_default();
        for (key, path) in all {
            if !path.exists() {
                // Remove dead entry.
                if let Some((bin, sub_opt)) = key.split_once('|') {
                    let _ = history::remove(bin, Some(sub_opt));
                } else {
                    let _ = history::remove(&key, None);
                }
                continue;
            }
            let (bin, substring) = match key.split_once('|') {
                Some((b, s)) => (b.to_string(), Some(s.to_string())),
                None => (key.clone(), None),
            };
            history_entries.push(HistoryEntry {
                bin,
                substring,
                path: path.display().to_string(),
            });
        }
        history_entries.sort_by(|a, b| match a.bin.cmp(&b.bin) {
            std::cmp::Ordering::Equal => a.substring.cmp(&b.substring),
            other => other,
        });
    }

    let mut builtin_tools: Vec<BuiltinToolEntry> = Vec::new();
    if include_builtin && config.builtins {
        use std::collections::BTreeMap;
        let mut by_name: BTreeMap<String, &builtin::ToolEntry> = BTreeMap::new();
        for entry in active_builtin.values() {
            by_name.entry(entry.name.clone()).or_insert(entry);
        }
        for (name, entry) in by_name {
            builtin_tools.push(BuiltinToolEntry {
                name,
                display_name: entry.display_name.clone(),
                short: entry.short.clone(),
                aliases: entry.alias_list.clone(),
                env_var: entry.env_var.clone(),
                paths_linux: entry.paths_linux.clone(),
                paths_macos: entry.paths_macos.clone(),
                paths_windows: entry.paths_windows.clone(),
            });
        }
    }

    if json_flag {
        let overview = ShowOverview {
            user_tools,
            history: history_entries,
            builtin_tools,
        };
        println!("{}", serde_json::to_string_pretty(&overview)?);
        return Ok(());
    }

    if include_user {
        println!("{}cfg-finder.toml{}", headings_prefix, headings_suffix);
        if user_tools.is_empty() {
            println!("  (none)");
        } else {
            for t in &user_tools {
                println!("  {}", t.name);
                if !t.paths.is_empty() {
                    for p in &t.paths {
                        let short = paths::display_short(std::path::Path::new(p));
                        println!("    path: {}", short);
                    }
                }
                if let Some(ref primary) = t.primary_config {
                    let short = paths::display_short(std::path::Path::new(primary));
                    println!("    primary_config: {}", short);
                }
                if let Some(pref) = t.prefer_history {
                    println!("    prefer_history: {}", pref);
                }
                if !t.bins.is_empty() {
                    println!("    bins: {}", t.bins.join(", "));
                }
                if let Some(ref ed) = t.editor {
                    println!("    editor: {}", ed);
                }
            }
        }
        println!();
    }

    if include_history {
        println!("{}History{}", headings_prefix, headings_suffix);
        if history_entries.is_empty() {
            println!("  (none)");
        } else {
            // Align arrows by padding the label column to the longest entry.
            let mut labels: Vec<String> = Vec::with_capacity(history_entries.len());
            let mut max_label_width: usize = 0;
            for h in &history_entries {
                let label = match &h.substring {
                    Some(sub) => format!("{} {}", h.bin, sub),
                    None => h.bin.clone(),
                };
                max_label_width = std::cmp::max(max_label_width, label.chars().count());
                labels.push(label);
            }
            for (h, label) in history_entries.iter().zip(labels.iter()) {
                let padded = format!("{:width$}", label, width = max_label_width);
                let short = paths::display_short(std::path::Path::new(&h.path));
                println!("  {} -> {}", padded, short);
            }
        }
        println!();
    }

    if include_builtin {
        println!(
            "{}Builtin tools (known config locations; may or may not exist){}",
            headings_prefix, headings_suffix
        );
        let current_os = std::env::consts::OS;
        let has_any_for_os = builtin_tools.iter().any(|b| match current_os {
            "linux" => !b.paths_linux.is_empty(),
            "macos" => !b.paths_macos.is_empty(),
            "windows" => !b.paths_windows.is_empty(),
            _ => !b.paths_linux.is_empty(),
        });
        if !has_any_for_os {
            println!("  (none)");
        } else {
            let use_color = std::env::var_os("NO_COLOR").is_none();
            const YELLOW: &str = "\x1b[33m";
            const GRAY: &str = "\x1b[90m";
            const RESET: &str = "\x1b[0m";
            for b in &builtin_tools {
                let has_paths_for_os = match current_os {
                    "linux" => !b.paths_linux.is_empty(),
                    "macos" => !b.paths_macos.is_empty(),
                    "windows" => !b.paths_windows.is_empty(),
                    _ => !b.paths_linux.is_empty(),
                };
                if !has_paths_for_os {
                    continue;
                }

                let mut suffix = String::new();
                if !b.display_name.is_empty() && b.display_name != b.name {
                    suffix.push_str(&format!(" ({})", b.display_name));
                }
                if let Some(ref s) = b.short {
                    suffix.push_str(&format!(" [short: {}]", s));
                }
                if !b.aliases.is_empty() {
                    suffix.push_str(&format!(" [aliases: {}]", b.aliases.join(", ")));
                }
                if use_color {
                    // Name in gelb, optionale ENV-Variable in grau.
                    match &b.env_var {
                        Some(env) if !env.is_empty() => {
                            println!(
                                "  {}{}{}{} {}${}{}",
                                YELLOW, b.name, RESET, suffix, GRAY, env, RESET
                            );
                        }
                        _ => {
                            println!("  {}{}{}{}", YELLOW, b.name, RESET, suffix);
                        }
                    }
                } else {
                    match &b.env_var {
                        Some(env) if !env.is_empty() => {
                            println!("  {}{} ${}", b.name, suffix, env);
                        }
                        _ => {
                            println!("  {}{}", b.name, suffix);
                        }
                    }
                }

                match current_os {
                    "linux" => {
                        if !b.paths_linux.is_empty() {
                            println!("    {}", b.paths_linux.join(", "));
                        }
                    }
                    "macos" => {
                        if !b.paths_macos.is_empty() {
                            println!("    {}", b.paths_macos.join(", "));
                        }
                    }
                    "windows" => {
                        if !b.paths_windows.is_empty() {
                            println!("    {}", b.paths_windows.join(", "));
                        }
                    }
                    _ => {
                        if !b.paths_linux.is_empty() {
                            println!("    {}", b.paths_linux.join(", "));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Priority for display order: higher = show first. Prefer typical config names, then shorter names.
fn config_priority_score(path: &std::path::Path) -> (u32, usize) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let stem = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| {
            s.rfind('.')
                .map(|i| s[..i].to_lowercase())
                .unwrap_or_else(|| s.to_lowercase())
        })
        .unwrap_or_default();
    let score = if stem == "config" {
        100
    } else if stem == "settings" || stem == "preferences" {
        80
    } else if name.contains("config") {
        50
    } else if name.contains("settings") || name.contains("preferences") {
        30
    } else {
        0
    };
    let len = name.len();
    (score, len)
}

/// Sort paths for display: primary_config first (if set), then by config_priority (typical names, shorter first).
fn sort_config_list(
    config: &config::Config,
    resolved_bin: &str,
    paths: Vec<(std::path::PathBuf, resolve::ResolutionSource)>,
) -> Vec<(std::path::PathBuf, resolve::ResolutionSource)> {
    let path_list: Vec<_> = paths.iter().map(|(p, _)| p.clone()).collect();
    let primary = primary_config_path(config, resolved_bin, &path_list);
    let (mut first, rest): (Vec<_>, Vec<_>) = paths
        .into_iter()
        .partition(|(p, _)| primary.as_ref() == Some(p));
    let mut rest = rest;
    rest.sort_by_key(|(p, _)| {
        let (score, len) = config_priority_score(p);
        (std::cmp::Reverse(score), len)
    });
    first.extend(rest);
    first
}

const fn resolution_source_label(src: resolve::ResolutionSource) -> &'static str {
    use resolve::ResolutionSource;
    match src {
        ResolutionSource::CfgFinderEnv => "environment (CFG_FINDER_*)",
        ResolutionSource::UserToml => "user config",
        ResolutionSource::ToolEnv => "tool env",
        ResolutionSource::BuiltinMapping => "built-in",
        ResolutionSource::ConfigRoots => "config roots",
        ResolutionSource::PlatformDefaults => "platform defaults",
    }
}

fn run_add(bin: &str, path: &str) -> Result<()> {
    if bin.trim().is_empty() {
        eprintln!("error: BIN must not be empty or only whitespace.");
        std::process::exit(1);
    }
    if path.trim().is_empty() {
        eprintln!("error: PATH must not be empty or only whitespace.");
        std::process::exit(1);
    }
    let expanded = paths::expand_path(path);
    if !expanded.exists() {
        eprintln!("error: path does not exist: {}", expanded.display());
        std::process::exit(1);
    }
    let normalized = normalize::normalize_bin(bin);
    let config_path = config::ensure_config_file()?;
    let config = config::load_config(&config_path);
    if config.tools.contains_key(&normalized) {
        eprintln!("warning: [tools.{}] already exists in config.", normalized);
        if let Some(entry) = config.tools.get(&normalized) {
            eprintln!("  paths = {:?}", entry.paths);
        }
        eprintln!("Use 'cfg config' to edit.");
        std::process::exit(1);
    }
    let path_escaped = path.replace('\\', "\\\\").replace('"', "\\\"");
    let appendix = format!("\n[tools.{}]\npaths = [\"{}\"]\n", normalized, path_escaped);
    let mut content = std::fs::read_to_string(&config_path).context("read config")?;
    content.push_str(&appendix);
    std::fs::write(&config_path, content).context("write config")?;
    println!("Added [tools.{}] paths = [\"{}\"]", normalized, path);
    Ok(())
}

fn print_no_config_message(bin: &str) {
    eprintln!("No configuration found for: '{}'", bin);
    eprintln!();
    eprintln!("Tried:");
    eprintln!(
        "- Environment variable (CFG_FINDER_{})",
        bin.to_uppercase().replace('-', "_")
    );
    eprintln!("- User config (cfg-finder.toml)");
    eprintln!("- Built-in mappings");
    eprintln!("- Search in config roots (~/.config, ~/.local/share, …)");
    eprintln!();
    eprintln!("If you know where the config is:");
    eprintln!("  cfg add {} /path/to/config", bin);
    eprintln!();
    eprintln!("or open the config and add an entry:");
    eprintln!("  cfg config");
    eprintln!();
    eprintln!("  [tools.{}]", bin);
    eprintln!("  paths = [\"/path/to/config\"]");
}

/// Primary config from [tools.*].primary_config if set and in path_list; else None.
fn primary_config_path(
    config: &config::Config,
    resolved_bin: &str,
    path_list: &[std::path::PathBuf],
) -> Option<std::path::PathBuf> {
    let entry = config.tools.get(resolved_bin)?;
    let primary = entry.primary_config.as_ref()?;
    let expanded = paths::expand_path(primary);
    if path_list.iter().any(|p| p == &expanded) {
        Some(expanded)
    } else {
        None
    }
}

fn default_config_path(
    config: &config::Config,
    resolved_bin: &str,
    path_list: &[std::path::PathBuf],
) -> Option<std::path::PathBuf> {
    primary_config_path(config, resolved_bin, path_list).or_else(|| path_list.first().cloned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use resolve::ResolutionSource;
    use std::path::Path;

    #[test]
    fn config_priority_score_stem_config() {
        assert_eq!(
            config_priority_score(Path::new("/any/dir/config.toml")),
            (100, 11)
        );
        assert_eq!(config_priority_score(Path::new("config.json")), (100, 11));
    }

    #[test]
    fn config_priority_score_stem_settings_preferences() {
        assert_eq!(config_priority_score(Path::new("settings.json")), (80, 13));
        assert_eq!(
            config_priority_score(Path::new("preferences.xml")),
            (80, 15)
        );
    }

    #[test]
    fn config_priority_score_name_contains_config() {
        assert_eq!(config_priority_score(Path::new("myconfig.toml")), (50, 13));
        assert_eq!(
            config_priority_score(Path::new("config.backup.toml")),
            (50, 18)
        );
    }

    #[test]
    fn config_priority_score_other() {
        assert_eq!(config_priority_score(Path::new("languages.toml")), (0, 14));
        assert_eq!(config_priority_score(Path::new("keymap.toml")), (0, 11));
    }

    #[test]
    fn config_priority_score_shorter_has_smaller_len() {
        let (_, len_short) = config_priority_score(Path::new("config.toml"));
        let (_, len_long) = config_priority_score(Path::new("myconfig.toml"));
        assert!(len_short < len_long);
    }

    #[test]
    fn sort_config_list_orders_by_priority_then_length() {
        let config = config::Config::default();
        let paths: Vec<(std::path::PathBuf, ResolutionSource)> = vec![
            (
                std::path::PathBuf::from("/dir/languages.toml"),
                ResolutionSource::ConfigRoots,
            ),
            (
                std::path::PathBuf::from("/dir/config.toml"),
                ResolutionSource::UserToml,
            ),
            (
                std::path::PathBuf::from("/dir/keymap.toml"),
                ResolutionSource::ConfigRoots,
            ),
        ];
        let sorted = sort_config_list(&config, "hx", paths);
        let names: Vec<_> = sorted
            .iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, ["config.toml", "keymap.toml", "languages.toml"]);
    }

    #[test]
    fn sort_config_list_primary_config_first() {
        let mut config = config::Config::default();
        config.tools.insert(
            "hx".to_string(),
            config::ToolEntry {
                primary_config: Some("/dir/languages.toml".to_string()),
                ..Default::default()
            },
        );
        let paths: Vec<(std::path::PathBuf, ResolutionSource)> = vec![
            (
                std::path::PathBuf::from("/dir/config.toml"),
                ResolutionSource::UserToml,
            ),
            (
                std::path::PathBuf::from("/dir/languages.toml"),
                ResolutionSource::ConfigRoots,
            ),
        ];
        let sorted = sort_config_list(&config, "hx", paths);
        let names: Vec<_> = sorted
            .iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, ["languages.toml", "config.toml"]);
    }

    #[test]
    fn sort_config_list_primary_not_in_list_ignored() {
        let mut config = config::Config::default();
        config.tools.insert(
            "hx".to_string(),
            config::ToolEntry {
                primary_config: Some("/other/nowhere.toml".to_string()),
                ..Default::default()
            },
        );
        let paths: Vec<(std::path::PathBuf, ResolutionSource)> = vec![
            (
                std::path::PathBuf::from("/dir/languages.toml"),
                ResolutionSource::ConfigRoots,
            ),
            (
                std::path::PathBuf::from("/dir/config.toml"),
                ResolutionSource::UserToml,
            ),
        ];
        let sorted = sort_config_list(&config, "hx", paths);
        let names: Vec<_> = sorted
            .iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, ["config.toml", "languages.toml"]);
    }
}
