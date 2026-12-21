#!/usr/bin/env bash
# Everything CI runs on Linux, locally.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings -A clippy::field_reassign_with_default
cargo test --workspace --locked
(cd dashboard && npm ci && npm run typecheck && npm test && npm run build)
