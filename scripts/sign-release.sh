#!/bin/sh
# Sign release checksum files: for each FILE writes FILE.sig (an OpenSSH SSHSIG Ed25519 signature,
# namespace "marsmelo-release"). The app and install.sh refuse a release without a valid .sig.
#
#   RELEASE_SIGNING_KEY="$(cat ~/.marsmelo-release-key/marsmelo-release)" scripts/sign-release.sh dist/SHA256SUMS
#   RELEASE_SIGNING_KEY_FILE=~/.marsmelo-release-key/marsmelo-release scripts/sign-release.sh dist/SHA256SUMS dist/SHA256SUMS-windows.txt
#
# The private key is read from the environment (RELEASE_SIGNING_KEY = the key text, as GitHub Actions
# secrets give it) or from a file path (RELEASE_SIGNING_KEY_FILE). It is never read from the repository,
# is copied only into a 0700 temp folder, and is deleted when the script ends.
#
# Before signing it checks that the key matches the public key built into the app
# (crates/mm-update/src/sign.rs) and install.sh, so you cannot ship a release nobody can verify.
# Afterwards it verifies each signature again with ssh-keygen.
#
# Needs ssh-keygen (OpenSSH 8.1 or newer: macOS 10.15+, GitHub's ubuntu and windows runners).

set -eu

die() { printf 'Error: %s\n' "$*" >&2; exit 1; }

[ $# -ge 1 ] || die "usage: sign-release.sh <SHA256SUMS> [more files...]"
command -v ssh-keygen >/dev/null 2>&1 || die "ssh-keygen is needed."
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

WORK="$(umask 077 && mktemp -d "${TMPDIR:-/tmp}/marsmelo-sign.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
trap 'exit 130' INT TERM

KEY="$WORK/key"
if [ -n "${RELEASE_SIGNING_KEY:-}" ]; then
  (umask 077 && printf '%s\n' "$RELEASE_SIGNING_KEY" >"$KEY")
elif [ -n "${RELEASE_SIGNING_KEY_FILE:-}" ]; then
  [ -f "$RELEASE_SIGNING_KEY_FILE" ] || die "RELEASE_SIGNING_KEY_FILE does not point to a file."
  (umask 077 && cp "$RELEASE_SIGNING_KEY_FILE" "$KEY")
else
  die "Set RELEASE_SIGNING_KEY (the key text) or RELEASE_SIGNING_KEY_FILE (a path). The key is never read from the repo."
fi
chmod 600 "$KEY"

# The public key must be real and the same in the app and in install.sh.
PLACEHOLDER=REPLACE_WITH_RELEASE_PUBLIC_KEY
APP_PUB="$(sed -n 's/^pub const RELEASE_PUBLIC_KEY: &str = "\(ssh-ed25519 [^" ]*\).*/\1/p' "$ROOT/crates/mm-update/src/sign.rs")"
SH_PUB="$(sed -n 's/^RELEASE_PUBKEY="\(ssh-ed25519 [^" ]*\).*/\1/p' "$ROOT/scripts/install.sh")"
[ -n "$APP_PUB" ] && [ -n "$SH_PUB" ] || die "Could not read the public key from sign.rs and install.sh."
case "$APP_PUB$SH_PUB" in *"$PLACEHOLDER"*) die "The public key in sign.rs / install.sh is still the placeholder. Run scripts/signing-keygen.sh --apply and commit it first." ;; esac
[ "$APP_PUB" = "$SH_PUB" ] || die "sign.rs and install.sh trust different public keys."
PS_PUB="$(awk -F "'" '$1 ~ /ReleasePublicKey = $/ {print $2}' "$ROOT/scripts/install.ps1")"
[ "$APP_PUB" = "$PS_PUB" ] || die "sign.rs and install.ps1 trust different public keys."
printf '%s\n' "$APP_PUB" >"$WORK/release.pub"
FP="$(ssh-keygen -l -E sha256 -f "$WORK/release.pub" | awk '{print $2}')"
grep -Fq "RELEASE_FINGERPRINT=\"$FP\"" "$ROOT/scripts/install.sh" || die "install.sh fingerprint differs."
grep -Fq "\$ReleaseFingerprint = '$FP'" "$ROOT/scripts/install.ps1" || die "install.ps1 fingerprint differs."

MINE="$(ssh-keygen -y -f "$KEY" 2>/dev/null | awk '{print $1 " " $2}')" || MINE=""
[ -n "$MINE" ] || die "Could not read the signing key (wrong format, or it has a passphrase; CI keys must not)."
[ "$MINE" = "$APP_PUB" ] || die "This signing key does not match the public key built into the app. A release signed with it could not be verified by anyone."

printf 'marsmelo-release namespaces="marsmelo-release" %s\n' "$APP_PUB" >"$WORK/allowed_signers"

for f in "$@"; do
  [ -f "$f" ] || die "$f does not exist."
  rm -f "$f.sig"
  ssh-keygen -Y sign -q -f "$KEY" -n marsmelo-release "$f" || die "Signing $f failed."
  [ -s "$f.sig" ] || die "No signature was written for $f."
  ssh-keygen -Y verify -f "$WORK/allowed_signers" -I marsmelo-release -n marsmelo-release -s "$f.sig" <"$f" >/dev/null ||
    die "The new signature on $f does not verify."
  echo "signed $f -> $f.sig"
done
