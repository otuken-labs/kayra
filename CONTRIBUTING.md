# Contributing to Kayra

Thank you for your interest in contributing to **Kayra** (`otuken-labs/kayra`)!

## Workflow (Trunk-Based + Conventional Commits)

1. Branch off `main` using a short-lived branch (`feat/...`, `fix/...`, `docs/...`).
2. Keep pull request titles in **Conventional Commits** format (used by `release-plz` for SemVer & changelogs):
   - `feat(catalog): add Bruno API client to utilities`
   - `fix(doctor): handle missing /opt/homebrew/bin directory`
   - `docs(catalog): document Android NDK keep-latest rule`
3. Pull requests are **squash-merged** into `main` once macOS CI + `cargo-deny` checks pass.

## Adding Apps or Presets (Zero-Conflict Modular Catalog)

Kayra's Ninite/WinUtil-style Setup catalog is split by category under `crates/otuken-core/catalog/apps/` so PRs touch only one small file:

- `editors-terminals.yaml`
- `runtimes.yaml`
- `utilities.yaml`
- `containers-cloud.yaml`
- `browsers.yaml`
- `communication-media.yaml`
- `presets.yaml` (curated preset bundles referencing app IDs)

### 1. Add an App Entry

Append a 7-line entry to the matching category file:

```yaml
  - id: bruno
    name: Bruno
    category: utilities
    description: Fast, Git-friendly open-source API client.
    kind: brew_cask          # brew_cask | brew_formula | mise
    package: bruno           # Homebrew cask/formula name or mise tool name
    # version: latest        # optional, used when kind: mise
    foss: true
```

### 2. Validate Automatically

Run the built-in catalog integrity test (checks YAML syntax, unique app IDs, and valid preset references):

```bash
cargo test -p otuken-core embedded_catalogs_parse_cleanly
```

### 3. Personal Custom Presets (No PR Needed)

Users can also save personal presets right inside `kayra-gui` (**Setup → `+ Save Preset`**) or edit `~/.config/kayra/custom-presets.yaml` directly.

## Extending Other Catalogs

Community additions to `crates/otuken-core/catalog/clean-rules.yaml`, `doctor-rules.yaml`, and `tweaks.yaml` are equally welcome. Any new cleanup rule must specify an accurate `risk` level (`zero`, `low`, `medium`, `high`) and must never target paths covered by the hard whitelist.

## Local Verification

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo clippy -p kayra-gui --all-targets -- -D warnings
cargo test
cargo test -p kayra-gui
```

## License

By contributing, you agree that your contributions will be licensed under the [Apache License, Version 2.0](LICENSE) (Section 5).
