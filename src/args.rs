use clap::builder::styling::{AnsiColor, Effects, Styles};
use clap::Parser;
use clap::Subcommand;
use clap::ValueEnum;
use std::sync::LazyLock;

/// Shell for --generate-completion
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum CompletionShell {
    Bash,
    Elvish,
    Fish,
    Nushell,
    PowerShell,
    Zsh,
}

fn get_styles() -> Styles {
    Styles::styled()
        .header(AnsiColor::Green.on_default() | Effects::BOLD)
        .usage(AnsiColor::Green.on_default() | Effects::BOLD)
        .literal(AnsiColor::Cyan.on_default() | Effects::BOLD)
        .placeholder(AnsiColor::Cyan.on_default())
}

static VERSION_STR: LazyLock<String> = LazyLock::new(|| {
    let version = env!("CARGO_PKG_VERSION");
    let sha = option_env!("VERGEN_GIT_SHA").unwrap_or("");
    if !sha.is_empty() && sha != "VERGEN_IDEMPOTENT_OUTPUT" {
        let short_sha = if sha.len() > 7 { &sha[..7] } else { sha };
        format!("{} ({})", version, short_sha)
    } else {
        version.to_string()
    }
});

#[derive(Parser, Debug)]
#[command(
    name = "cfg",
    author = env!("CARGO_PKG_AUTHORS"),
    version = VERSION_STR.as_str(),
    about = "Find and open config files of arbitrary programs.",
    styles = get_styles(),
    help_template = "{bin} {version}\n{author}\n\n{about}\n\n{usage-heading} {usage}\n\n{all-args}\n"
)]
pub struct Args {
    /// Explicit editor command (overrides config and $EDITOR)
    #[arg(long = "editor", value_name = "CMD")]
    pub editor: Option<String>,

    /// Generate shell completion script and print to stdout
    #[arg(long = "generate-completion", value_name = "SHELL")]
    pub generate_completion: Option<CompletionShell>,

    #[command(subcommand)]
    pub subcommand: Option<Sub>,

    /// Binary/tool name (default: open its config). Used when no subcommand.
    #[arg(value_name = "BIN")]
    pub bin: Option<String>,

    /// Substring to match config filename (e.g. "en" for env.nu). Used with BIN when no subcommand.
    #[arg(value_name = "SUBSTRING")]
    pub substring: Option<String>,

    /// Print config path only, do not open editor (with BIN or config subcommand)
    #[arg(short, long)]
    pub path: bool,

    /// Force dropdown to choose config (only when single BIN argument, e.g. cfg nu -i)
    #[arg(short, long)]
    pub interactive: bool,

    /// Log resolution steps, search roots, and scoring (to stderr)
    #[arg(long)]
    pub verbose: bool,
}

#[derive(Subcommand, Debug)]
pub enum Sub {
    /// Open cfg-finder.toml in editor (creates template if missing)
    Config {
        /// Print config file path only
        #[arg(short, long)]
        path: bool,
    },
    /// List config paths for a tool (with resolution source)
    Show {
        /// Binary/tool name (e.g. git, zsh)
        bin: Option<String>,
        /// Only show user config and history (no builtin catalog)
        #[arg(long)]
        user: bool,
        /// Only show builtin tool catalog
        #[arg(long)]
        builtin: bool,
        /// Only show history (no user config, no builtin catalog)
        #[arg(long)]
        history: bool,
        /// Output as JSON (machine-readable)
        #[arg(long)]
        json: bool,
    },
    /// Add a tool config path (appends to cfg-finder.toml)
    Add {
        /// Binary/tool name
        bin: String,
        /// Path to config file
        path: String,
    },
}
