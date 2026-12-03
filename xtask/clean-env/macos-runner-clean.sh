#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BINARY="${1:-$ROOT/target/release/mdspdf}"
PANDOC_ARCHIVE="${2:-/tmp/mdspdf-pandoc-mac.zip}"
REPORT="${3:-$ROOT/target/m3/aarch64-apple-darwin-clean-env.json}"

python3 "$ROOT/xtask/m3_clean_env.py" \
    --binary "$BINARY" \
    --pandoc-archive "$PANDOC_ARCHIVE" \
    --sample-pdf "$ROOT/assets/probe.pdf" \
    --env-level "partial_runner_isolated" \
    --report "$REPORT"
