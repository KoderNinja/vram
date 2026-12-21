#!/usr/bin/env bash
# Build everything: Rust workspace (release) and the dashboard.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build --release --locked
(cd dashboard && npm ci && npm run build)
echo "Built target/release/vramd and dashboard/dist"
