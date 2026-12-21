# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-21

### Added
- **Workspace & Core (`otuken-core`, `otuken-alaz`, `kayra-tui`, `kayra`):** Cross-platform Rust workspace with `unsafe_code = "forbid"`, `--json` output contract, embedded YAML catalogs, and `cargo-deny` CI enforcement.
- **`kayra setup`:** Declarative developer presets (`catalog/presets.yaml`), parallel Homebrew/`mise` inventory detection, dry-run diff plan, and idempotent `--apply`.
- **`kayra update`:** Parallel checks & interactive per-section upgrades across Homebrew (formulae & casks separated), `mise`, `npm`, `pnpm -g`, CocoaPods, VS Code extensions, and global Agent Skills, with `--only`/`--skip`/`--yes`/`--history` and automatic Starship cache refresh.
- **`kayra clean` (`otuken-alaz`):** Whitelist-protected disk bloat scanner & cleaner with `keep_latest` version retention (Android NDK & build-tools), pre-delete `--backup-to <dir>` with `manifest.json`, opt-in stale Rust `target/` discovery (`--rust-targets`), and volume-safe `--containers` pruning.
- **`kayra doctor`:** Environment diagnostics (CLI tools, macOS GUI shims, System Java, Starship cache, Podman `/Volumes` virtiofs check) with safe non-destructive `--fix`.
- **`kayra backup`:** Timestamped dotfiles & toolchain inventory snapshots with `symlinks.json` preservation and `SHA256SUMS` verification (`--verify`).
- **`kayra tweaks`:** Declarative, backup-first, reversible OS tweaks (`catalog/tweaks.yaml`) with lossless `--revert`, Full Disk Access detection, category/ID filtering, and opt-in macOS `--dock <layout.yaml>`.
- **`kayra` TUI:** Interactive 6-tab `ratatui` UI with background loading, multi-select (`Space`), master/detail inspector pane, confirmation modals, and raw-mode suspension for native output & `sudo` prompts.
