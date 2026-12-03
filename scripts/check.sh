#!/bin/sh
# The checks CI runs, to run before a push: format, lints, tests, and the dependency policy when installed.
set -eu
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
if command -v cargo-deny >/dev/null 2>&1; then cargo deny check; fi
echo "All checks passed."
