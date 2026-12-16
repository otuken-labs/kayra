# Kayra

> Cross-platform developer environment toolbox & maintenance hub in Rust — **setup, parallel updates, whitelist-protected disk cleanup, environment doctor, and config snapshots.**

Part of the **[Otuken Labs](https://github.com/otuken-labs)** open-source developer tools ecosystem.

## Modules

| Module | Command | Purpose |
| :--- | :--- | :--- |
| **Setup** | `kayra setup --list` | Declarative developer presets (`catalog/presets.yaml`) for Homebrew, `mise`, and shell tooling |
| **Update** | `kayra update --check` | Parallel update checks & upgrades across Homebrew (formulae/casks), `mise`, `pnpm`, CocoaPods, VS Code, and Agent Skills |
| **Clean (Alaz)** | `kayra clean --profile safe` | Rule-driven (`catalog/clean-rules.yaml`), hard-whitelisted developer cache scanner & cleaner (dry-run by default) |
| **Doctor** | `kayra doctor` | Read-only environment health checks (CLI tools, macOS Xcode/GUI shims, System Java, Starship cache, containers) |
| **Backup** | `kayra backup` | Dry-run-first dotfiles & toolchain inventory snapshots with SHA-256 verification |
| **TUI** | `kayra` | Interactive 5-tab terminal UI powered by `ratatui` |

All CLI subcommands support `--json` for automation, CI pipelines, and future native GPUI desktop clients.

## Quick Start (Development)

```bash
cargo run -p kayra -- --help
cargo run -p kayra -- setup --list
cargo run -p kayra -- doctor --json
cargo run -p kayra -- clean --profile safe
cargo run -p kayra -- update --check
cargo run -p kayra -- backup
cargo run -p kayra              # launches interactive TUI
```

## Workspace Architecture

```text
kayra/
├── catalog/                    # Community-extensible YAML catalogs
│   ├── presets.yaml
│   ├── clean-rules.yaml
│   └── doctor-rules.yaml
└── crates/
    ├── otuken-core/            # Shared models, platform adapters, YAML & FS helpers
    ├── otuken-alaz/            # Whitelist-protected developer disk cleanup engine
    ├── kayra-tui/              # 5-tab ratatui interactive TUI
    └── kayra/                  # Main CLI & TUI binary
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). We use Trunk-Based Development (`main`) with **Conventional Commits** and squash-merged pull requests.

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
