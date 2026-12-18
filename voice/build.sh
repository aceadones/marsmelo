#!/bin/bash
# Build the on-device speech sidecar and copy it where Tauri's externalBin expects it.
# Usage: ./voice/build.sh [arm64|x86_64]   (default: this machine's architecture)
set -euo pipefail
ARCH="${1:-$(uname -m)}"
case "$ARCH" in
  arm64|aarch64) ARCH=arm64; TRIPLE=aarch64-apple-darwin ;;
  x86_64) TRIPLE=x86_64-apple-darwin ;;
  *) echo "Unsupported architecture: $ARCH" >&2; exit 1 ;;
esac
HERE="$(cd "$(dirname "$0")" && pwd)"
cd "$HERE/marsmelo-listen"
swift build -c release --arch "$ARCH"
BIN="$(swift build -c release --arch "$ARCH" --show-bin-path)/marsmelo-listen"
DEST="$(cd .. && pwd)/../app/src-tauri/binaries"
mkdir -p "$DEST"
cp "$BIN" "$DEST/marsmelo-listen-$TRIPLE"
# Hardened runtime plus the microphone entitlement: without it macOS never asks for, or lists, microphone access.
ENT="$HERE/../app/src-tauri/entitlements.plist"
codesign --force --sign - --options runtime --entitlements "$ENT" "$DEST/marsmelo-listen-$TRIPLE" 2>/dev/null || true
echo "Built $DEST/marsmelo-listen-$TRIPLE"
