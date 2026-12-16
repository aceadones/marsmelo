#!/bin/bash
# Create a free, self-signed code-signing certificate named "Marsmelo Local" in your login keychain.
set -euo pipefail

CERT_NAME="Marsmelo Local"
KEYCHAIN="$HOME/Library/Keychains/login.keychain-db"

if security find-identity -p codesigning 2>/dev/null | grep -q "\"$CERT_NAME\""; then
  echo "\"$CERT_NAME\" already exists in your keychain. Nothing to do."
  exit 0
fi

cat <<MSG
This will:
  1. Generate a private key and a self-signed code-signing certificate named "$CERT_NAME"
     (valid 10 years, files kept in a temporary folder that is deleted afterwards).
  2. Import them into your login keychain and allow /usr/bin/codesign to use the key.
     macOS may ask for your login password once.

Why: macOS ties Accessibility / Screen Recording permission to the app's signature.
An ad-hoc signature changes on every build, so you re-grant after each rebuild. A
stable identity keeps the grant. It is only trusted by you, on this Mac; it is not
an Apple certificate and does not remove Gatekeeper prompts for downloaded copies.

MSG
printf 'Continue? [y/N] '
read -r answer
case "$answer" in y|Y|yes|YES) ;; *) echo "Cancelled."; exit 1 ;; esac

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
PASS="$(openssl rand -hex 16)"

cat > "$TMP/openssl.cnf" <<CNF
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = $CERT_NAME
[ext]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
CNF

openssl req -x509 -newkey rsa:2048 -nodes -days 3650 \
  -keyout "$TMP/key.pem" -out "$TMP/cert.pem" -config "$TMP/openssl.cnf"
# -legacy keeps the PKCS12 readable by macOS "security import" with OpenSSL 3
openssl pkcs12 -export -inkey "$TMP/key.pem" -in "$TMP/cert.pem" \
  -out "$TMP/cert.p12" -passout "pass:$PASS" -legacy 2>/dev/null \
  || openssl pkcs12 -export -inkey "$TMP/key.pem" -in "$TMP/cert.pem" \
       -out "$TMP/cert.p12" -passout "pass:$PASS"

security import "$TMP/cert.p12" -k "$KEYCHAIN" -P "$PASS" -T /usr/bin/codesign

echo
echo "Done. Check with:  security find-identity -p codesigning"
echo "If it shows as untrusted, that is fine for signing; ./scripts/install.sh will use it."
echo "To export it for GitHub Actions, see docs/RELEASING.md."
