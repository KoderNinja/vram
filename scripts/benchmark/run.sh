#!/usr/bin/env bash
# Run the full benchmark suite and keep a timestamped copy of the report.
set -euo pipefail
cd "$(dirname "$0")/../.."
out="benchmarks/results/$(date -u +%Y%m%dT%H%M%SZ)"
cargo run --release --locked -p vram-bench -- --out "$out" "$@"
echo "Report: $out/report.md"
