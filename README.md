# Kayra

[![CI](https://github.com/otuken-labs/kayra/actions/workflows/ci.yml/badge.svg)](https://github.com/otuken-labs/kayra/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/otuken-labs/kayra?sort=semver)](https://github.com/otuken-labs/kayra/releases)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.85%2B-orange.svg)](https://www.rust-lang.org)

> Cross-platform developer environment toolbox & maintenance hub in Rust — **setup, parallel updates, whitelist-protected disk cleanup, environment doctor, verified config snapshots, and reversible OS tweaks.**

Part of the **[Otuken Labs](https://github.com/otuken-labs)** open-source developer tools ecosystem.

## Highlights

- **6 integrated modules + 6-tab TUI (`ratatui`):** Manage your entire dev environment from a single fast static binary.
- **Safety by default:** `setup`, `clean`, `backup`, and `tweaks` default to `--dry-run`; mutations require explicit `--apply` and take automatic lossless backups where applicable.
- **Hard-whitelisted cleaner (`otuken-alaz`):** Protected paths (`~/.ssh`, `~/.gnupg`, `mise` installs, etc.) can never be deleted, even on `--apply`.
- **Automation-first (`--json`):** Every subcommand emits structured JSON for scripts, CI pipelines, and future native GPUI desktop clients.
- **Strict Rust hygiene:** `unsafe_code = "forbid"`, `clippy::pedantic` (`-D warnings`), and `cargo-deny` (`Apache-2.0` + `RUSTSEC` audit) enforced in CI across macOS, Linux, and Windows.

## Modules

| Module | Command | Purpose |
| :--- | :--- | :--- |
| **Setup** | `kayra setup --preset minimal --dry-run` | Idempotent developer presets (`catalog/presets.yaml`) for Homebrew formulae/casks and `mise` runtimes |
| **Update** | `kayra update --check` | Parallel checks & interactive upgrades across Homebrew (formulae & casks separated), `mise`, `npm`, `pnpm -g`, CocoaPods, VS Code extensions, and global Agent Skills, with Starship cache refresh & history logging |
| **Clean (Alaz)** | `kayra clean --profile safe` | Rule-driven (`catalog/clean-rules.yaml`), hard-whitelisted cache cleaner with `keep_latest` NDK/build-tools retention, `--backup-to <dir>`, opt-in `--rust-targets <dir>`, and volume-safe `--containers` pruning |
| **Doctor** | `kayra doctor` / `kayra doctor --fix` | Environment health checks (CLI tools, macOS GUI shims, System Java, Starship cache, Podman `/Volumes` virtiofs trap) with safe non-destructive auto-remediation |
| **Backup** | `kayra backup --output <dir> --apply` | Timestamped dotfiles & toolchain inventory snapshots with `symlinks.json` preservation and `SHA256SUMS` verification (`kayra backup --verify <dir>`) |
| **Tweaks** | `kayra tweaks` / `kayra tweaks --apply` | Declarative, backup-first, reversible OS tweaks (`catalog/tweaks.yaml`) with lossless `--revert <backup.json>`, Full Disk Access awareness, and opt-in macOS `--dock <layout.yaml>` |
| **TUI** | `kayra` | Interactive 6-tab terminal UI (`Setup \| Update \| Clean \| Doctor \| Backup \| Tweaks`) with async background loading, multi-select (`Space`), inspector pane, and raw-mode suspension for native `sudo` prompts |

## Installation

### Homebrew (macOS & Linux)

```bash
brew install otuken-labs/tap/kayra
```

### Prebuilt Binaries (GitHub Releases)

Download the archive for your platform (`aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`) from [GitHub Releases](https://github.com/otuken-labs/kayra/releases) and verify against `SHA256SUMS`.

### Build from Source

```bash
git clone https://github.com/otuken-labs/kayra.git
cd kayra
cargo install --path crates/kayra --locked
```

## Quick Start

```bash
# Launch the interactive 6-tab TUI
kayra

# Preview and apply a developer setup preset (idempotent)
kayra setup --list
kayra setup --preset minimal --dry-run
kayra setup --preset minimal --apply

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

# Declarative, reversible OS tweaks
kayra tweaks --only developer
kayra tweaks --only dock-autohide,finder-show-path-bar --apply
kayra tweaks --list-backups
kayra tweaks --revert ~/.local/state/kayra/tweaks-backup-<timestamp>.json
```

## Workspace Architecture

```text
kayra/
└── crates/
    ├── otuken-core/            # Shared models, platform adapters, YAML catalogs, backup, tweaks & history
    │   └── catalog/            # Community-extensible YAML catalogs (bundled into crate)
    │       ├── presets.yaml
    │       ├── clean-rules.yaml
    │       ├── doctor-rules.yaml
    │       └── tweaks.yaml
    ├── otuken-alaz/            # Whitelist-protected developer disk cleanup engine
    ├── kayra-tui/              # 6-tab ratatui interactive TUI
    └── kayra/                  # Main CLI & TUI binary
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). We use Trunk-Based Development (`main`) with **Conventional Commits** and squash-merged pull requests.

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
