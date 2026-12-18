#!/bin/sh
# Make the Ed25519 key that signs Marsmelo releases. Run this ONCE, on your own Mac.
#
#   scripts/signing-keygen.sh                 make the key in ~/.marsmelo-release-key/ and print what to do next
#   scripts/signing-keygen.sh --apply         also write the public key into the verifier files that need it
#   scripts/signing-keygen.sh --dir <folder>  keep the key somewhere else
#
# The PRIVATE key (marsmelo-release) never goes in the repository: this script refuses to write it
# inside a git checkout. Put it in the GitHub secret RELEASE_SIGNING_KEY and keep one offline copy
# (password manager). The PUBLIC key is safe to publish; it is what the app and install.sh trust.
# Losing the private key means shipping a new app with a new public key to everyone by hand.
#
# Needs /usr/bin/ssh-keygen (ships with macOS) and, for --apply, perl.

set -eu

die() { printf 'Error: %s\n' "$*" >&2; exit 1; }

DIR="$HOME/.marsmelo-release-key"
APPLY=0
while [ $# -gt 0 ]; do
  case "$1" in
    --apply) APPLY=1 ;;
    --dir) [ $# -ge 2 ] || die "--dir needs a folder"; DIR="$2"; shift ;;
    -h | --help) sed -n '2,15p' "$0"; exit 0 ;;
    *) die "Unknown option: $1" ;;
  esac
  shift
done

command -v ssh-keygen >/dev/null 2>&1 || die "ssh-keygen is needed."
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

# Never inside a git work tree, so the private key cannot be committed by accident.
MADE=0
[ -d "$DIR" ] || MADE=1
mkdir -p "$DIR"
DIR="$(cd "$DIR" && pwd)"
if git -C "$DIR" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  [ "$MADE" = 0 ] || rmdir "$DIR" 2>/dev/null || true
  die "$DIR is inside a git repository. Pick a folder outside it with --dir."
fi
KEY="$DIR/marsmelo-release"
[ ! -e "$KEY" ] && [ ! -e "$KEY.pub" ] || die "$KEY already exists. I will not overwrite a signing key. Move it away first if you really want a new one."

chmod 700 "$DIR"
# No passphrase: this key is meant to live in a CI secret, where nobody can type one.
ssh-keygen -q -t ed25519 -N "" -C "marsmelo-release" -f "$KEY"
chmod 600 "$KEY"
PUB="$(awk '{print $1 " " $2}' "$KEY.pub")"
FP="$(ssh-keygen -l -f "$KEY.pub" | awk '{print $2}')"

if [ "$APPLY" = 1 ]; then
  command -v perl >/dev/null 2>&1 || die "perl is needed for --apply."
  for f in crates/mm-update/src/sign.rs scripts/install.sh scripts/install.ps1; do
    grep -q 'ssh-ed25519 REPLACE_WITH_RELEASE_PUBLIC_KEY' "$ROOT/$f" || die "$f no longer has the placeholder; the public key is already set. Edit it by hand."
    PUB="$PUB" perl -pi -e 's/ssh-ed25519 REPLACE_WITH_RELEASE_PUBLIC_KEY/$ENV{PUB}/' "$ROOT/$f"
    echo "wrote the public key into $f"
  done
  FP="$FP" perl -pi -e 's/REPLACE_WITH_RELEASE_FINGERPRINT/$ENV{FP}/' "$ROOT/scripts/install.sh" "$ROOT/scripts/install.ps1"
fi

cat <<MSG

Release signing key made.

  private key (keep secret): $KEY
  public key:                $KEY.pub
  fingerprint:               $FP

Next steps
1. Public key line (this exact text goes in all three places below):

     $PUB

   - crates/mm-update/src/sign.rs   RELEASE_PUBLIC_KEY
   - scripts/install.sh             RELEASE_PUBKEY
   - scripts/install.ps1            ReleasePublicKey
   (--apply sets all three keys and both fingerprint pins.) Commit that change. It is what every build trusts.
2. Store the private key as the repository secret RELEASE_SIGNING_KEY:
     gh secret set RELEASE_SIGNING_KEY < "$KEY"
3. Keep one offline backup of $KEY (password manager). Then you can delete nothing else: the folder
   holds only the two key files.
4. Publish the fingerprint ($FP) on the project page/README so people can compare it with what
   install.sh prints on their first install.
MSG
