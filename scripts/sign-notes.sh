#!/bin/sh
# Sign the list of app notes on the website, so the app accepts them (see crates/mm-update/src/notes.rs).
# Run it after `node docs-src/build.mjs` in the site folder and before publishing:
#
#   RELEASE_SIGNING_KEY_FILE=~/.marsmelo-release-key/marsmelo-release scripts/sign-notes.sh <site>/ref/index.json
#
# Writes <file>.sig. The key stays where it is; without the signature the app keeps its built-in notes.
set -eu
[ $# -eq 1 ] && [ -f "$1" ] || { echo "usage: sign-notes.sh <site>/ref/index.json" >&2; exit 1; }
[ -f "${RELEASE_SIGNING_KEY_FILE:-}" ] || { echo "Set RELEASE_SIGNING_KEY_FILE to the release key." >&2; exit 1; }
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PUB="$(sed -n 's/^pub const RELEASE_PUBLIC_KEY: &str = "\(ssh-ed25519 [^" ]*\).*/\1/p' "$ROOT/crates/mm-update/src/sign.rs")"
[ "$(ssh-keygen -y -f "$RELEASE_SIGNING_KEY_FILE" | awk '{print $1 " " $2}')" = "$PUB" ] || { echo "This is not the key the app trusts." >&2; exit 1; }
rm -f "$1.sig"
ssh-keygen -Y sign -q -f "$RELEASE_SIGNING_KEY_FILE" -n marsmelo-notes "$1"
echo "Signed: $1.sig"
