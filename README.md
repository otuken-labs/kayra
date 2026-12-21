# Kayra

[![CI](https://github.com/otuken-labs/kayra/actions/workflows/ci.yml/badge.svg)](https://github.com/otuken-labs/kayra/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/otuken-labs/kayra?sort=semver)](https://github.com/otuken-labs/kayra/releases)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.85%2B-orange.svg)](https://www.rust-lang.org)

> Native **macOS** developer environment toolbox & maintenance hub in Rust — **Ninite/WinUtil-style app installer, parallel updates, whitelist-protected disk cleanup, environment doctor, verified config snapshots, and reversible macOS tweaks.**

Part of the **[Otuken Labs](https://github.com/otuken-labs)** open-source developer tools ecosystem.

## Highlights

- **CLI + 6-Tab TUI (`ratatui`) + Native 120 FPS Desktop App (`gpui`):** Share 100% of core logic across terminal workflows and a native macOS Metal desktop control center (`kayra-gui`).
- **Ninite & WinUtil-inspired Setup (`catalog/apps.yaml`):** Pick apps and `mise` runtimes by category or one-click presets, see live installed status, batch-install missing packages, and export/import your machine manifest (`--file` / `--export`).
- **Safety by default:** `setup`, `clean`, `backup`, and `tweaks` default to `--dry-run`; mutations require explicit `--apply` (or confirmation modal in GUI) and take automatic lossless backups where applicable.
- **Hard-whitelisted cleaner (`otuken-alaz`):** Protected paths (`~/.ssh`, `~/.gnupg`, `mise` installs, etc.) can never be deleted, even on `--apply`.
- **Automation-first (`--json`):** Every subcommand emits structured JSON for scripts and automation.
- **Strict Rust hygiene:** `unsafe_code = "forbid"`, `clippy::pedantic` (`-D warnings`), and `cargo-deny` (`Apache-2.0` + `RUSTSEC` audit) enforced in CI on `macos-latest`.

## Modules

| Module | Command | Purpose |
| :--- | :--- | :--- |
| **Setup** | `kayra setup --apps zed,ghostty --apply` | Ninite/WinUtil-style categorized app & `mise` runtime catalog (`catalog/apps.yaml`) with presets, `--apps`, `--file`, and `--export` |
| **Update** | `kayra update --check` | Parallel checks & interactive upgrades across Homebrew (formulae & casks separated), `mise`, `npm`, `pnpm -g`, CocoaPods, VS Code extensions, and global Agent Skills, with Starship cache refresh & history logging |
| **Clean (Alaz)** | `kayra clean --profile safe` | Rule-driven (`catalog/clean-rules.yaml`), hard-whitelisted cache cleaner with `keep_latest` NDK/build-tools retention, `--backup-to <dir>`, opt-in `--rust-targets <dir>`, and volume-safe `--containers` pruning |
| **Doctor** | `kayra doctor` / `kayra doctor --fix` | macOS environment health checks (CLI tools, GUI shims, System Java, Starship cache, Podman `/Volumes` virtiofs trap) with safe non-destructive auto-remediation |
| **Backup** | `kayra backup --output <dir> --apply` | Timestamped dotfiles & toolchain inventory snapshots with `symlinks.json` preservation and `SHA256SUMS` verification (`kayra backup --verify <dir>`) |
| **Tweaks** | `kayra tweaks` / `kayra tweaks --apply` | Declarative, backup-first, reversible macOS tweaks (`catalog/tweaks.yaml`) with lossless `--revert <backup.json>`, Full Disk Access awareness, and opt-in `--dock <layout.yaml>` |
| **TUI & GUI** | `kayra` / `cargo run -p kayra-gui` | Interactive 6-tab terminal UI (`ratatui`) and native macOS Metal desktop app (`gpui-kit`) with Overview dashboard and live streaming logs |

## Installation (macOS)

### Homebrew

```bash
brew install otuken-labs/tap/kayra
```

### Prebuilt Binaries (GitHub Releases)

Download the macOS archive (`aarch64-apple-darwin` for Apple Silicon or `x86_64-apple-darwin` for Intel) from [GitHub Releases](https://github.com/otuken-labs/kayra/releases) and verify against `SHA256SUMS`.

### Build from Source (CLI + Native Desktop App)

```bash
git clone https://github.com/otuken-labs/kayra.git
cd kayra

# Install CLI & TUI
cargo install --path crates/kayra --locked

# Launch native macOS GPUI desktop app
cargo run -p kayra-gui --release
```

## Quick Start

```bash
# Launch the interactive 6-tab TUI
kayra

# Ninite/WinUtil-style app & runtime setup
kayra setup --list
kayra setup --apps ghostty,zed,ripgrep,node --dry-run
kayra setup --apps ghostty,zed,ripgrep,node --apply
kayra setup --export ~/.config/kayra/setup-selection.yaml
kayra setup --file ~/.config/kayra/setup-selection.yaml --apply

# Parallel update checks, filtered upgrades, and history
kayra update --check --json
kayra update --apply --only brew,mise
kayra update --history

# Whitelist-protected cache scanning and cleanup (Alaz engine)
kayra clean --profile safe
kayra clean --profile developer --only android --json
kayra clean --only npm-cache --backup-to ~/Backups --apply
kayra clean --rust-targets ~/workspace --min-age-days 14

# Environment health checks & safe auto-fix
kayra doctor --json
kayra doctor --fix

# SHA-256 verified config snapshots
kayra backup --output ~/Backups --apply
kayra backup --verify ~/Backups/kayra-backup-<timestamp>

# Declarative, reversible macOS tweaks
kayra tweaks --only developer
kayra tweaks --only dock-autohide,finder-show-path-bar --apply
kayra tweaks --list-backups
kayra tweaks --revert ~/.local/state/kayra/tweaks-backup-<timestamp>.json
```

## Workspace Architecture

```text
kayra/
└── crates/
    ├── otuken-core/            # Shared models, YAML catalogs, setup, backup, tweaks & history
    │   └── catalog/            # Community-extensible YAML catalogs (bundled into crate)
    │       ├── apps.yaml       # Categorized macOS app & runtime catalog (Ninite/WinUtil style)
    │       ├── presets.yaml
    │       ├── clean-rules.yaml
    │       ├── doctor-rules.yaml
    │       └── tweaks.yaml
    ├── otuken-alaz/            # Whitelist-protected developer disk cleanup engine
    ├── kayra-tui/              # 6-tab ratatui interactive TUI
    ├── kayra-gui/              # Native 120 FPS macOS GPUI desktop application
    └── kayra/                  # Main CLI & TUI binary
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). We use Trunk-Based Development (`main`) with **Conventional Commits** and squash-merged pull requests.

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
