#!/bin/bash
# Build the on-device speech sidecar and copy it where Tauri's externalBin expects it.
set -euo pipefail
cd "$(dirname "$0")/marsmelo-listen"
swift build -c release --arch arm64
BIN="$(swift build -c release --arch arm64 --show-bin-path)/marsmelo-listen"
DEST="$(cd .. && pwd)/../app/src-tauri/binaries"
mkdir -p "$DEST"
cp "$BIN" "$DEST/marsmelo-listen-aarch64-apple-darwin"
codesign --force --sign - "$DEST/marsmelo-listen-aarch64-apple-darwin" 2>/dev/null || true
echo "Built $DEST/marsmelo-listen-aarch64-apple-darwin"
