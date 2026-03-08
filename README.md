# cfg-finder

Find and open config files of arbitrary programs.

`cfg` knows common config locations (builtins), your own overrides in
`cfg-finder.toml`, environment variables and history. It prints or opens the
best matching config file in your `$EDITOR`.

## Quickstart

```bash
# Open zsh config in $EDITOR
cfg zsh

# Only print the resolved path, do not open an editor
cfg nu --path

# Show all known configs for a tool (with resolution sources)
cfg show git

# Overview: user config, history, built-in catalog
cfg show
cfg show --user             # only cfg-finder.toml + history
cfg show --history          # only history
cfg show --builtin          # only built-in catalog (for this OS)
cfg show --builtin --json   # machine-readable overview
```

## How resolution works

When you run `cfg <bin>`, `cfg-finder` combines several sources:

1. **Environment**
   - `CFG_FINDER_*` variables (e.g. to override config roots)
   - tool-specific variables such as `GIT_CONFIG`, `SSH_CONFIG`, `AWS_CONFIG_FILE`, …
2. **User config (`cfg-finder.toml`)**
   - per-tool `paths`, `primary_config`, `bins`, `editor`, `prefer_history`
3. **Built-in tool database**
   - curated OS-specific config locations from `src/resources/builtin_*.toml`
4. **History**
   - paths you previously picked for a tool
5. **Platform defaults**
   - e.g. `~/.gitconfig` on Unix, `%USERPROFILE%\.gitconfig` on Windows

The exact resolution order is implemented in `src/resolve.rs`. Use `--verbose`
to log resolution steps to stderr.

`cfg show <bin>` prints all candidates with a source label so you can see _why_
a path appears.

## User configuration (`cfg-finder.toml`)

The user config is a TOML file:

- **Linux:** `$XDG_CONFIG_HOME/cfg-finder/cfg-finder.toml`
  or `~/.config/cfg-finder/cfg-finder.toml`
- **macOS:** `~/Library/Application Support/cfg-finder/cfg-finder.toml`
- **Windows:** `%APPDATA%\cfg-finder\cfg-finder.toml`

Minimal example:

```toml
editor = "hx"
builtins = true        # include built-in tool database (default: true)
prefer_history = true  # prefer paths you picked before

[tools.zsh]
paths = ["~/.zshrc", "~/.zshenv"]
primary_config = "~/.zshrc"
bins = ["zsh", "zshell"]
```

Inspect or edit the config:

```bash
cfg config           # print path and current config (set keys only)
cfg config --edit    # open config in $EDITOR
cfg config --path    # print config file path only
```

Important keys (see `src/config.rs` for full schema):

- `editor` – default editor if `$EDITOR` is not set
- `builtins` – enable/disable the built-in tool catalog (default: true)
- `prefer_history` – whether history wins over other sources by default
- `[tools.<name>]` – per-tool overrides:
  - `paths` – explicit config paths for this tool
  - `primary_config` – path that should be shown/used first
  - `bins` – additional binary names that map to this tool
  - `editor` – editor override just for this tool

## Built-in tools

`cfg-finder` knows, for many common tools (shells, editors, terminals,
dev tools, file managers, window managers, …), the usual config paths
for each operating system.

```bash
cfg show --builtin          # all known tools (for this OS)
cfg show mpv                # only mpv
```

## History

`cfg-finder` remembers chosen paths per tool and prefers them on later runs.
You can inspect the entries with:

```bash
cfg show --history
```

## Shell completion

`cfg` can generate completion scripts for several shells.

### Nushell

Generate the completion script:

```nushell
cfg --generate-completion nushell | save ($nu.config-path | path dirname | path join cfg-completions.nu)
```

Enable completions by adding this line to your Nushell config (`config nu`):

```nushell
source ($nu.config-path | path dirname | path join cfg-completions.nu)
```

### Other shells

Supported values for `--generate-completion`:

- `bash`
- `elvish`
- `fish`
- `nushell`
- `power-shell`
- `zsh`
