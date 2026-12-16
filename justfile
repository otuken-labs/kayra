# Kayra developer task runner (https://github.com/casey/just)

default:
    @just --list

fmt:
    cargo fmt --all

fmt-check:
    cargo fmt --all -- --check

lint:
    cargo clippy --workspace --all-targets -- -D warnings

test:
    cargo test --workspace

check: fmt-check lint test

deny:
    cargo deny check

run *ARGS:
    cargo run -p kayra -- {{ARGS}}

doctor:
    cargo run -p kayra -- doctor

clean-scan:
    cargo run -p kayra -- clean --dry-run
