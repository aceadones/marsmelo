#!/bin/sh
# Copies the shared phone web UI (crates/mm-relay/web) into mobile/ui. Single source of truth: do not edit mobile/ui.
set -e
here="$(cd "$(dirname "$0")" && pwd)"
src="$here/../crates/mm-relay/web"
rm -rf "$here/ui" && mkdir -p "$here/ui"
for f in index.html phone.js phone.css mmcrypto.js icon.svg icon-192.png icon-512.png; do cp "$src/$f" "$here/ui/$f"; done
