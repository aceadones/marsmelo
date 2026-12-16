#!/bin/sh
# Marsmelo installer.
#
#   curl -fsSL https://github.com/aceadones/marsmelo/releases/latest/download/install.sh | sh
#   curl -fsSL <url>/install.sh | sh -s -- --version v0.2.0
#   curl -fsSL <url>/install.sh | sh -s -- --channel beta     # the newest prerelease (or newer stable)
#
# No sudo. Downloads the latest GitHub release, checks its SHA-256 against SHA256SUMS, installs the
# app to /Applications (or ~/Applications when that is not writable) and the `marsmelo` command to
# ~/.local/bin. `--from-source` builds from the repository instead (needs Xcode tools and Rust).
#
# Options:
#   --version vX.Y.Z   install that release instead of the latest
#   --channel stable|beta  stable (default) = latest release; beta = newest by version, prereleases included
#   --from-source      build and install from source (the old flow)
#   --yes, -y          do not ask before replacing an existing app
#   --dry-run          download and verify into a temp folder, install nothing
#   --help             this text
#
# Environment (mostly for tests):
#   MARSMELO_REPO          owner/repo on GitHub            (default aceadones/marsmelo)
#   MARSMELO_DL_BASE       where release assets live       (default https://github.com/<repo>/releases/download)
#   MARSMELO_LATEST_URL    URL that redirects to the latest tag
#   MARSMELO_LIST_URL      GitHub "list releases" API URL, read by --channel beta
#                          (default https://api.github.com/repos/<repo>/releases?per_page=20)
#   MARSMELO_APP_DIR       where Marsmelo.app goes         (default /Applications, else ~/Applications)
#   MARSMELO_BIN_DIR       where the command goes          (default ~/.local/bin)
#   MARSMELO_NO_TTY=1      never ask on the terminal (answers "no" unless --yes)
#
# The whole script is inside main(), called on the last line, so a download that is cut short
# never runs half of it.

set -eu

REPO="${MARSMELO_REPO:-aceadones/marsmelo}"
DL_BASE="${MARSMELO_DL_BASE:-https://github.com/$REPO/releases/download}"
LATEST_URL="${MARSMELO_LATEST_URL:-https://github.com/$REPO/releases/latest}"
LIST_URL="${MARSMELO_LIST_URL:-https://api.github.com/repos/$REPO/releases?per_page=20}"
APP_NAME="Marsmelo.app"
CERT_NAME="Marsmelo Local"

say() { printf '\n==> %s\n' "$*"; }
note() { printf '    %s\n' "$*"; }
die() {
  printf 'Error: %s\n' "$*" >&2
  exit 1
}

usage() {
  cat <<'HELP'
Marsmelo installer: curl -fsSL <url>/install.sh | sh -s -- [options]

  --version vX.Y.Z   install that release instead of the latest
  --channel beta     install the newest release by version, prereleases included
                     (--channel stable is the default: the latest release)
  --from-source      build and install from source (needs Xcode tools and Rust)
  --yes, -y          do not ask before replacing an existing app
  --dry-run          download and verify into a temp folder, install nothing
  --help             this text

No sudo. Installs Marsmelo.app to /Applications (or ~/Applications) and the marsmelo
command to ~/.local/bin, after checking the download's SHA-256 against SHA256SUMS.
HELP
}

# Ask a yes/no question. --yes answers yes. When the script is piped (curl | sh) stdin is the
# script itself, so the answer is read from the terminal; with no terminal the answer is no.
ask() {
  [ "$YES" = 1 ] && return 0
  if [ "${MARSMELO_NO_TTY:-0}" != 1 ] && ( : </dev/tty ) 2>/dev/null; then
    printf '%s [y/N] ' "$1" >/dev/tty
    read -r answer </dev/tty || answer=n
    case "$answer" in y | Y | yes | YES) return 0 ;; esac
  else
    note "No terminal to ask on, so I will not replace anything. Run again with --yes to allow it."
  fi
  return 1
}

detect_arch() {
  m="$(uname -m)"
  case "$m" in
    arm64 | aarch64) echo arm64 ;;
    x86_64)
      # A shell running under Rosetta still reports x86_64 on an Apple Silicon Mac.
      if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ]; then echo arm64; else echo x86_64; fi
      ;;
    *) die "Unsupported architecture: $m" ;;
  esac
}

fetch() { # fetch <url> <file>
  curl -fsSL --retry 2 --connect-timeout 15 -o "$2" "$1" || die "Could not download $1"
}

# Newest tag by semantic version among the non-draft releases in the list API's JSON on stdin.
# 0.3.0-beta.2 < 0.3.0-beta.10 < 0.3.0, as in the app.
newest_tag() {
  tr -d '\n' | grep -oE '"(tag_name|draft)": *("[^"]*"|true|false)' | awk '
    function cmp(a, b,   pa, pb, na, nb, i, x, y, ia, ib) {
      # a and b look like 1.2.3 or 1.2.3-beta.4 (leading v already removed)
      ia = index(a, "-"); ib = index(b, "-")
      pa = ia ? substr(a, ia + 1) : ""; pb = ib ? substr(b, ib + 1) : ""
      a = ia ? substr(a, 1, ia - 1) : a; b = ib ? substr(b, 1, ib - 1) : b
      na = split(a, x, "."); nb = split(b, y, ".")
      for (i = 1; i <= 3; i++) { if (x[i] + 0 != y[i] + 0) return (x[i] + 0 > y[i] + 0) ? 1 : -1 }
      if (pa == pb) return 0
      if (pa == "") return 1
      if (pb == "") return -1
      na = split(pa, x, "."); nb = split(pb, y, ".")
      for (i = 1; i <= na && i <= nb; i++) {
        if (x[i] == y[i]) continue
        if (x[i] ~ /^[0-9]+$/ && y[i] ~ /^[0-9]+$/) return (x[i] + 0 > y[i] + 0) ? 1 : -1
        if (x[i] ~ /^[0-9]+$/) return -1
        if (y[i] ~ /^[0-9]+$/) return 1
        return (x[i] > y[i]) ? 1 : -1
      }
      return (na > nb) ? 1 : (na < nb) ? -1 : 0
    }
    /^"tag_name"/ { t = $0; sub(/^"tag_name": *"/, "", t); sub(/"$/, "", t); next }
    /^"draft"/ {
      if ($0 !~ /true/ && t ~ /^v?[0-9]+\.[0-9]+\.[0-9]+/) {
        v = t; sub(/^v/, "", v)
        if (best == "" || cmp(v, bestv) > 0) { best = t; bestv = v }
      }
      t = ""
    }
    END { if (best != "") print best }'
}

resolve_tag() {
  if [ -n "$WANT_VERSION" ]; then
    case "$WANT_VERSION" in v*) echo "$WANT_VERSION" ;; *) echo "v$WANT_VERSION" ;; esac
    return
  fi
  if [ "$CHANNEL" = beta ]; then
    json="$(curl -fsSL --connect-timeout 15 -H 'Accept: application/vnd.github+json' "$LIST_URL")" ||
      die "Could not read the release list at $LIST_URL (offline, rate limited, or no release has been published yet)."
    tag="$(printf '%s' "$json" | newest_tag)"
    [ -n "$tag" ] || die "No release found for the beta channel."
    echo "$tag"
    return
  fi
  # /releases/latest redirects to /releases/tag/<tag>; this needs no API call or rate limit.
  url="$(curl -fsSL --connect-timeout 15 -o /dev/null -w '%{url_effective}' "$LATEST_URL")" ||
    die "Could not reach $LATEST_URL (offline, or no release has been published yet)."
  tag="${url##*/}"
  case "$tag" in v[0-9]*) echo "$tag" ;; *) die "Could not tell which version is latest (got: $url)." ;; esac
}

sha_of() { shasum -a 256 "$1" | awk '{print $1}'; }

# verify <file> <name-in-SHA256SUMS> <SHA256SUMS file>
verify() {
  want="$(awk -v n="$2" '$2 == n || $2 == "*" n { print tolower($1); exit }' "$3")"
  [ -n "$want" ] || die "SHA256SUMS has no entry for $2, so I will not install it."
  got="$(sha_of "$1")"
  if [ "$want" != "$got" ]; then
    die "Checksum mismatch for $2 (expected $want, got $got). The download was discarded and nothing was installed."
  fi
  note "SHA-256 ok: $2"
}

choose_app_dir() {
  if [ -n "${MARSMELO_APP_DIR:-}" ]; then
    mkdir -p "$MARSMELO_APP_DIR" 2>/dev/null || die "Cannot create $MARSMELO_APP_DIR"
    echo "$MARSMELO_APP_DIR"
  elif [ -w /Applications ]; then
    echo /Applications
  else
    mkdir -p "$HOME/Applications"
    echo "$HOME/Applications"
  fi
}

install_release() {
  [ "$(uname -s)" = Darwin ] || die "Marsmelo is a Mac app for now (Apple Silicon and Intel). Windows is planned after the Mac release."
  command -v curl >/dev/null 2>&1 || die "curl is needed."
  command -v shasum >/dev/null 2>&1 || die "shasum is needed (it ships with macOS)."
  ARCH="$(detect_arch)"
  TAG="$(resolve_tag)"
  APP_ASSET="Marsmelo-$TAG-macos-$ARCH.app.zip"
  CLI_ASSET="marsmelo-cli-$TAG-macos-$ARCH.tar.gz"
  BIN_DIR="${MARSMELO_BIN_DIR:-$HOME/.local/bin}"
  APP_DIR="$(choose_app_dir)"
  DEST="$APP_DIR/$APP_NAME"

  say "Marsmelo $TAG for $ARCH"
  note "from $DL_BASE/$TAG"
  note "app     -> $DEST"
  note "command -> $BIN_DIR/marsmelo"

  TMP="$(mktemp -d "${TMPDIR:-/tmp}/marsmelo-install.XXXXXX")"
  STAGE=""
  trap 'rm -rf "$TMP"; [ -z "$STAGE" ] || rm -rf "$STAGE"' EXIT
  trap 'exit 130' INT TERM

  say "Downloading"
  fetch "$DL_BASE/$TAG/SHA256SUMS" "$TMP/SHA256SUMS"
  fetch "$DL_BASE/$TAG/$APP_ASSET" "$TMP/$APP_ASSET"
  fetch "$DL_BASE/$TAG/$CLI_ASSET" "$TMP/$CLI_ASSET"

  say "Checking SHA-256"
  verify "$TMP/$APP_ASSET" "$APP_ASSET" "$TMP/SHA256SUMS"
  verify "$TMP/$CLI_ASSET" "$CLI_ASSET" "$TMP/SHA256SUMS"

  if [ "$DRY_RUN" = 1 ]; then
    say "Dry run: nothing installed"
    note "would install $APP_ASSET to $DEST"
    note "would install the marsmelo command to $BIN_DIR/marsmelo"
    return 0
  fi

  if [ -e "$DEST" ]; then
    ask "$DEST already exists. Replace it?" || {
      note "Left the existing app alone."
      return 0
    }
    osascript -e 'tell application "Marsmelo" to quit' >/dev/null 2>&1 || true
  fi

  say "Installing the app"
  # Unpack next to the final place so the last step is a rename, never a slow copy.
  STAGE="$APP_DIR/.$APP_NAME.mm-staging"
  rm -rf "$STAGE"
  mkdir -p "$STAGE"
  ditto -x -k "$TMP/$APP_ASSET" "$STAGE" || die "Could not unpack $APP_ASSET"
  [ -d "$STAGE/$APP_NAME" ] || die "$APP_ASSET does not contain $APP_NAME"
  BACKUP="$APP_DIR/.$APP_NAME.mm-backup"
  rm -rf "$BACKUP"
  if [ -e "$DEST" ]; then mv "$DEST" "$BACKUP" || die "Could not move the old app aside. Is $APP_DIR writable?"; fi
  if ! mv "$STAGE/$APP_NAME" "$DEST"; then
    [ ! -e "$BACKUP" ] || mv "$BACKUP" "$DEST"
    die "Could not move the new app into place; the old one was put back."
  fi
  rm -rf "$STAGE" "$BACKUP"
  STAGE=""
  # Only this app, never anything else.
  xattr -dr com.apple.quarantine "$DEST" 2>/dev/null || true

  say "Installing the marsmelo command"
  mkdir -p "$BIN_DIR" || die "Cannot create $BIN_DIR"
  mkdir -p "$TMP/cli"
  tar -xzf "$TMP/$CLI_ASSET" -C "$TMP/cli" || die "Could not unpack $CLI_ASSET"
  [ -f "$TMP/cli/marsmelo" ] || die "$CLI_ASSET does not contain marsmelo"
  cp "$TMP/cli/marsmelo" "$BIN_DIR/.marsmelo.new"
  chmod 755 "$BIN_DIR/.marsmelo.new"
  mv -f "$BIN_DIR/.marsmelo.new" "$BIN_DIR/marsmelo"

  say "Done: Marsmelo $TAG"
  case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *)
      note "To use the command, add it to your PATH:"
      note "  echo 'export PATH=\"$BIN_DIR:\$PATH\"' >> ~/.zshrc && source ~/.zshrc"
      ;;
  esac
  cat <<MSG

Next steps
1. Open Marsmelo from $APP_DIR.
2. System Settings > Privacy & Security, switch Marsmelo on under:
   - Accessibility    (needed to act in your apps)
   - Screen Recording (only for the screenshot fallback)
   - Microphone       (only for voice input)
3. Try it with no key:  marsmelo run "click New Message, then type hello" --practice --demo
Update later with:  marsmelo update      Remove with:  marsmelo uninstall
MSG
}

# The old flow: build from a checkout. Piped from curl there is no checkout, so clone one.
from_source() {
  [ "$(uname -s)" = Darwin ] || die "Marsmelo is a Mac app for now (Apple Silicon and Intel). Windows is planned after the Mac release."
  CLI_DEST="${MARSMELO_BIN_DIR:-$HOME/.local/bin}"
  here="$(cd "$(dirname "$0")" 2>/dev/null && pwd || true)"
  if [ -n "$here" ] && [ -f "$here/../Cargo.toml" ] && [ -d "$here/../crates" ]; then
    ROOT="$(cd "$here/.." && pwd)"
  else
    command -v git >/dev/null 2>&1 || die "git is needed for --from-source."
    ROOT="${TMPDIR:-/tmp}/marsmelo-src"
    say "Fetching the source into $ROOT"
    rm -rf "$ROOT"
    if [ -n "$WANT_VERSION" ]; then
      git clone --depth 1 --branch "$(resolve_tag)" "https://github.com/$REPO.git" "$ROOT"
    elif [ "$CHANNEL" = beta ]; then
      git clone --depth 1 --branch beta "https://github.com/$REPO.git" "$ROOT"
    else
      git clone --depth 1 "https://github.com/$REPO.git" "$ROOT"
    fi
  fi
  APP_DIR="$(choose_app_dir)"
  APP_DEST="$APP_DIR/$APP_NAME"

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
    ask "$APP_DEST already exists. Replace it?" || {
      echo "Left the existing app alone. The new build is at: $BUILT"
      exit 0
    }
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
}

main() {
  YES=0
  DRY_RUN=0
  FROM_SOURCE=0
  WANT_VERSION=""
  CHANNEL=stable
  while [ $# -gt 0 ]; do
    case "$1" in
      --yes | -y) YES=1 ;;
      --dry-run) DRY_RUN=1 ;;
      --from-source) FROM_SOURCE=1 ;;
      --version)
        [ $# -ge 2 ] || die "--version needs a value, e.g. --version v0.2.0"
        WANT_VERSION="$2"
        shift
        ;;
      --version=*) WANT_VERSION="${1#--version=}" ;;
      --channel)
        [ $# -ge 2 ] || die "--channel needs a value: stable or beta"
        CHANNEL="$2"
        shift
        ;;
      --channel=*) CHANNEL="${1#--channel=}" ;;
      --help | -h)
        usage
        exit 0
        ;;
      *) die "Unknown option: $1 (try --help)" ;;
    esac
    shift
  done
  case "$CHANNEL" in stable | beta) ;; *) die "Unknown channel: $CHANNEL (use stable or beta)" ;; esac
  if [ "$FROM_SOURCE" = 1 ]; then from_source; else install_release; fi
}

main "$@"
