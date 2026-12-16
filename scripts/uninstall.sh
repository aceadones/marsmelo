#!/bin/bash
# Remove Marsmelo, its CLI, and (optionally) its data.
set -euo pipefail

APP="/Applications/Marsmelo.app"
CLI="$HOME/.local/bin/marsmelo"
DATA="$HOME/Library/Application Support/Marsmelo"

ask() { printf '%s [y/N] ' "$1"; read -r a; case "$a" in y|Y|yes|YES) return 0 ;; *) return 1 ;; esac; }

osascript -e 'tell application "Marsmelo" to quit' >/dev/null 2>&1 || true

if [ -e "$APP" ] && ask "Remove $APP?"; then rm -rf "$APP"; echo "Removed app."; fi
if [ -e "$CLI" ] && ask "Remove $CLI?"; then rm -f "$CLI"; echo "Removed CLI."; fi
if [ -e "$DATA" ] && ask "Delete chats, memories and settings in $DATA? This cannot be undone."; then
  rm -rf "$DATA"; echo "Removed data."
fi

echo "Permissions: remove Marsmelo from System Settings > Privacy & Security > Accessibility / Screen Recording / Microphone."
echo "API keys live in the macOS Keychain (Keychain Access, search \"marsmelo\")."
