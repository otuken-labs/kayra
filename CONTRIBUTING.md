# Contributing to Kayra

Thank you for your interest in contributing to **Kayra** (`otuken-labs/kayra`)!

## Workflow (Trunk-Based + Conventional Commits)

1. Branch off `main` using a short-lived branch (`feat/...`, `fix/...`, `docs/...`).
2. Keep pull request titles in **Conventional Commits** format (used by `release-plz` for SemVer & changelogs):
   - `feat(clean): add Rust target directory scanner`
   - `fix(doctor): handle missing /opt/homebrew/bin directory`
   - `docs(catalog): document Android NDK keep-latest rule`
3. Pull requests are **squash-merged** into `main` once CI checks pass.

## Local Verification

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

If you have [`just`](https://github.com/casey/just) installed, run `just check`.

## Extending Catalogs

Community additions to `catalog/presets.yaml`, `catalog/clean-rules.yaml`, and `catalog/doctor-rules.yaml` are especially welcome. Any new cleanup rule must specify an accurate `risk` level (`zero`, `low`, `medium`, `high`) and must never target paths covered by the hard whitelist.

## License

By contributing, you agree that your contributions will be licensed under the [Apache License, Version 2.0](LICENSE) (Section 5).
