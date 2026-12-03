#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
IMAGE="${TART_BASE_IMAGE:-ghcr.io/cirruslabs/macos-sequoia-vanilla:latest}"
VM_NAME="mdspdf-clean-$$"
BINARY="${1:-$ROOT/target/release/mdspdf}"
PANDOC_ARCHIVE="${2:-$ROOT/target/downloads/pandoc-3.10-arm64-macOS.zip}"
REPORT="${3:-$ROOT/tests/m3/macos-clean-env.json}"

STAGE="$(mktemp -d)"
cleanup() {
    tart stop "$VM_NAME" >/dev/null 2>&1 || true
    tart delete "$VM_NAME" >/dev/null 2>&1 || true
    rm -rf "$STAGE"
}
trap cleanup EXIT

cp "$BINARY" "$STAGE/mdspdf"
cp "$PANDOC_ARCHIVE" "$STAGE/pandoc-3.10-arm64-macOS.zip"
cp "$ROOT/assets/probe.pdf" "$STAGE/probe.pdf"
cp "$ROOT/xtask/platforms.py" "$ROOT/xtask/m3_clean_env.py" "$STAGE/"

tart clone "$IMAGE" "$VM_NAME"
tart run "$VM_NAME" --no-graphics --net-none --dir="bundle:$STAGE" &
sleep 25
echo "请在 tart 虚拟机内执行："
echo "python3 /Volumes/My\ Shared\ Files/bundle/m3_clean_env.py --binary /Volumes/My\ Shared\ Files/bundle/mdspdf --pandoc-archive /Volumes/My\ Shared\ Files/bundle/pandoc-3.10-arm64-macOS.zip --sample-pdf /Volumes/My\ Shared\ Files/bundle/probe.pdf --env-level macos_tart_offline --report /Volumes/My\ Shared\ Files/bundle/macos-clean-env.json"
wait
mkdir -p "$(dirname "$REPORT")"
cp "$STAGE/macos-clean-env.json" "$REPORT"
