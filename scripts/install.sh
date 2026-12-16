#!/bin/bash
# Build Marsmelo from source and install it. One command, no Apple Developer account.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP_DEST="/Applications/Marsmelo.app"
CLI_DEST="$HOME/.local/bin"
CERT_NAME="Marsmelo Local"

say() { printf '\n==> %s\n' "$*"; }
die() { printf 'Error: %s\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = "Darwin" ] || die "Marsmelo is a macOS app."

say "Checking Xcode Command Line Tools"
if ! xcode-select -p >/dev/null 2>&1 || ! command -v swift >/dev/null 2>&1; then
  echo "Install them with:  xcode-select --install"
  echo "Then run this script again."
  exit 1
fi

say "Checking Rust"
if ! command -v cargo >/dev/null 2>&1; then
  echo "Rust is not installed. Install it yourself (review the script first if you like):"
  echo "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
  echo "Then open a new terminal and run this script again."
  exit 1
fi

say "Checking tauri-cli"
if ! cargo tauri --version >/dev/null 2>&1; then
  cargo install tauri-cli --version "^2" --locked
fi

cd "$ROOT"

say "Building the speech helper (Swift)"
./voice/build.sh

say "Building the app (a few minutes the first time)"
(cd app/src-tauri && cargo tauri build --bundles app)
BUILT="$ROOT/target/release/bundle/macos/Marsmelo.app"
[ -d "$BUILT" ] || die "Build finished but $BUILT is missing."

say "Building the marsmelo command-line tool"
cargo build --release -p mm-cli

say "Signing"
if security find-identity -p codesigning 2>/dev/null | grep -q "\"$CERT_NAME\""; then
  echo "Using local identity \"$CERT_NAME\" (permissions survive rebuilds)."
  codesign --force --deep --sign "$CERT_NAME" "$BUILT"
else
  echo "No \"$CERT_NAME\" identity found: ad-hoc signing."
  echo "Tip: ./scripts/make-signing-cert.sh makes one so macOS keeps your Accessibility grant across rebuilds."
  codesign --force --deep --sign - "$BUILT"
fi

say "Installing to $APP_DEST"
if [ -e "$APP_DEST" ]; then
  printf '%s already exists. Replace it? [y/N] ' "$APP_DEST"
  read -r answer
  case "$answer" in
    y|Y|yes|YES) ;;
    *) echo "Left the existing app alone. The new build is at: $BUILT"; exit 0 ;;
  esac
  osascript -e 'tell application "Marsmelo" to quit' >/dev/null 2>&1 || true
  rm -rf "$APP_DEST"
fi
cp -R "$BUILT" "$APP_DEST"

say "Installing the marsmelo CLI to $CLI_DEST"
mkdir -p "$CLI_DEST"
cp "$ROOT/target/release/marsmelo" "$CLI_DEST/marsmelo"
case ":$PATH:" in
  *":$CLI_DEST:"*) ;;
  *) echo "Add this to your shell profile so 'marsmelo' is found:  export PATH=\"$CLI_DEST:\$PATH\"" ;;
esac

say "Done. Next steps"
cat <<'MSG'
1. Open Marsmelo from Applications (no Gatekeeper prompt: you built it yourself).
2. System Settings > Privacy & Security, switch Marsmelo on under:
   - Accessibility    (needed to act in your apps)
   - Screen Recording (only for the screenshot fallback)
   - Microphone       (only for voice input)
3. Try it with no key:  marsmelo run "click New Message, then type hello" --practice --demo
MSG
