# Releasing

Everything is free: GitHub Actions, GitHub Releases, no Apple Developer ID, no notarization.

## One-time setup: the release signing key

Every release must be signed, or the app and `install.sh` refuse it (this is what stops a stolen
GitHub token or a swapped release file from putting a fake app on people's Macs). Do this once,
before the first tag. Details and limits are in [Signing releases](#signing-releases).

```bash
scripts/signing-keygen.sh --apply                    # key goes to ~/.marsmelo-release-key/ (never inside the repo)
git diff                                             # sign.rs and install.sh now hold your PUBLIC key; commit it
gh secret set RELEASE_SIGNING_KEY < ~/.marsmelo-release-key/marsmelo-release
```

Keep one offline copy of the private key. Until the placeholder public key is replaced, a tag build
fails on purpose, and builds made from the repo refuse every update.

## Cut a release

```bash
# bump version in app/src-tauri/tauri.conf.json and Cargo.toml first, commit, then:
git tag v0.1.0
git push origin v0.1.0
```

The tag must equal the app version (`v0.2.0` for `"version": "0.2.0"` in `tauri.conf.json`); the
workflow fails early if they differ, because the in-app updater refuses an app whose version is not
its release's.

The `Release` workflow builds macOS (Apple Silicon and Intel), the `marsmelo` CLI, and the
Android APK when `mobile/src-tauri` exists on the tagged commit, then publishes a GitHub
Release with `SHA256SUMS` and its signature `SHA256SUMS.sig` (the build fails if the secret
`RELEASE_SIGNING_KEY` is missing). You can also run it by hand from the Actions tab (workflow_dispatch);
that builds artifacts but does not publish a release.

The Android app lives in `mobile/` and is part of the main tree; the release workflow builds the APK
when `mobile/src-tauri` exists on the tagged commit.

## Channels and branches

Marsmelo has two release channels. **Stable** is what everyone gets by default; **Beta** gets new
features first, so they can be tested by real use before they reach everyone.

```
feature branch  ->  beta  ->  (after testing)  ->  main
                    |                               |
                 v0.3.0-beta.N                    v0.3.0
                 (prerelease)                  (latest release)
```

- `main` is stable. Only tested work lands here, and only `main` is tagged without a hyphen.
- `beta` holds features under test. Merge feature branches into `beta`; CI runs on every branch.
- **Tagging.** On `beta`, bump the version to `0.3.0-beta.1` in `app/src-tauri/tauri.conf.json` and
  `Cargo.toml`, commit, then `git tag v0.3.0-beta.1 && git push origin v0.3.0-beta.1`. The workflow sees the
  hyphen and publishes a GitHub **prerelease** (never marked "latest"). A tag without a hyphen (`v0.3.0`)
  publishes a normal release and becomes "latest". The tag must still equal the app version, suffix included.
  Use `-beta.1`, `-beta.2`, ... so ordering works (`beta.2 < beta.10 < 0.3.0`).
- **How users switch.** Settings -> About -> Release channel -> Beta (or `marsmelo update --channel beta`;
  `scripts/install.sh --channel beta` for a fresh install). The choice is saved. `marsmelo --version` shows it.
- **What each channel offers.** Stable: the latest non-prerelease release. Beta: the newest release by
  version among all non-draft releases, prereleases included, so a stable release newer than every beta is
  offered to Beta users too, and `0.3.0` outranks `0.3.0-beta.N`.
- **Switching back never downgrades.** A Beta user who switches to Stable stays on their beta (the app says so)
  and moves over when a stable release passes their version.
- **Promoting beta to main.** When a beta has had enough testing: merge `beta` into `main` (fast-forward or
  merge commit), set the version to the final `0.3.0` (drop the suffix) in `tauri.conf.json` and `Cargo.toml`,
  commit, and tag `v0.3.0`. Everyone on Stable, and everyone on Beta, is offered it. Then merge `main` back
  into `beta` so the branches do not drift.
- A hotfix for stable goes on a branch from `main`, is tagged `v0.2.1`, and is merged into `beta` as well.

## What a release contains

| Asset | Used by |
|---|---|
| `Marsmelo-<tag>-macos-<arch>.app.zip` | `install.sh` and the in-app updater (made with `ditto`) |
| `Marsmelo-<tag>-macos-<arch>.dmg` | people who download in a browser |
| `marsmelo-cli-<tag>-macos-<arch>.tar.gz` | `install.sh` and `marsmelo update` (contains the `marsmelo` binary) |
| `install.sh` | independently distribute the installer and publish its checksum on the project website and README |
| `SHA256SUMS` | verified by `install.sh`, the app and `marsmelo update` before anything is installed |
| `SHA256SUMS.sig` | the owner's Ed25519 signature over `SHA256SUMS`; checked first, before any hash is believed |

`<arch>` is `arm64` or `x86_64`. Do not rename assets: `crates/mm-update/src/release.rs`
(`select_assets`) and `scripts/install.sh` look them up by these names. The release body is what the
update sheet and the "What's new" card show, so write it for users (markdown; raw HTML is never rendered).

Where the repository lives is set in two places: `REPO` in `crates/mm-update/src/lib.rs` and `REPO` in
`scripts/install.sh` (also the URLs in the README). Both default to `aceadones/marsmelo`.

## How updating works

- On Stable, the app and `marsmelo update` read `https://api.github.com/repos/<repo>/releases/latest`
  (override with `MARSMELO_UPDATE_URL`); drafts and prereleases are never offered. On Beta they read
  `https://api.github.com/repos/<repo>/releases?per_page=20` (override with `MARSMELO_UPDATE_LIST_URL`), skip
  drafts and take the highest version. See [Channels and branches](#channels-and-branches).
- Checks run at launch and every 6 hours (15 minutes after a failure), use an ETag (kept per channel), and stay quiet offline.
  State lives in `<data folder>/update.json` (skipped version, last check, last result).
- `SHA256SUMS` and `SHA256SUMS.sig` are downloaded first and the signature is checked against the
  public key compiled into the app. No signature, a signature by another key, or a changed
  `SHA256SUMS` means nothing else is downloaded. Asset names must belong to the release's tag (an
  old signed file cannot be replayed under a new tag), and a release older than the running app is
  never installed, not even with `--force`.
- Then the zip is downloaded, its SHA-256 compared with the (now trusted) `SHA256SUMS`, unpacked, checked (it must be a
  Marsmelo app of the release's version, and the version must be readable), and swapped in: the old app is renamed to
  `.Marsmelo.app.mm-backup` next to it, the new one renamed into place, quarantine cleared on that app only.
- The backup is deleted when the new version has launched and shown its "What's new" card.
  Until then `marsmelo update --rollback` puts the old app back.
- Nothing is installed while a task is running, and a second update cannot start while one is.

## Signing releases

**What is signed.** `SHA256SUMS` (and `SHA256SUMS-windows.txt`) with an Ed25519 key, in the OpenSSH
signature format (`ssh-keygen -Y sign -n marsmelo-release`). The files are `SHA256SUMS.sig` and
`SHA256SUMS-windows.txt.sig`. Because the checksums list every file's SHA-256, one signature covers
the whole release.

**Where the keys live.**

| Key | Where | Purpose |
|---|---|---|
| Private key | the repository secret `RELEASE_SIGNING_KEY` and one offline copy. Never in git (`signing-keygen.sh` refuses to write inside a repo) | signs the release in CI |
| Public key | `RELEASE_PUBLIC_KEY` in `crates/mm-update/src/sign.rs` and `RELEASE_PUBKEY` in `scripts/install.sh` (both set by `signing-keygen.sh --apply`, they must be identical) | what the app and installer trust |

Both public-key constants are a marked placeholder in the repository. A build or installer that still
has the placeholder refuses every update, and the release workflow fails on a tag until it is replaced.
Tests use a separate key that appears only in test code.

**Steps CI runs.** `scripts/sign-release.sh dist/SHA256SUMS` reads the key from `RELEASE_SIGNING_KEY`
(or a file named in `RELEASE_SIGNING_KEY_FILE` when you sign by hand), checks it matches the public key in
the source, signs, and verifies the result with `ssh-keygen -Y verify`.

**Check a release yourself.**

```bash
# the fingerprint of the trusted key (print it on your site/README so people can compare)
ssh-keygen -l -f <(echo "ssh-ed25519 AAAA...your public key...")
# verify a downloaded release
echo 'marsmelo-release namespaces="marsmelo-release" ssh-ed25519 AAAA...your public key...' > allowed_signers
ssh-keygen -Y verify -f allowed_signers -I marsmelo-release -n marsmelo-release -s SHA256SUMS.sig < SHA256SUMS
shasum -a 256 -c SHA256SUMS --ignore-missing
marsmelo verify-release SHA256SUMS SHA256SUMS.sig      # same check, with the key inside the installed marsmelo
```

**What `install.sh` can and cannot verify.**

- It checks `SHA256SUMS.sig` with macOS's own `/usr/bin/ssh-keygen -Y verify` (OpenSSH 8.1+, macOS 10.15
  and later), using the public key written in the script, before it trusts any hash. The checking tool is
  not part of the download. It also refuses non-https URLs (`--proto =https --tlsv1.2`).
- After the hashes pass, it unpacks the command-line tool into a temp folder and runs
  `marsmelo verify-release` there, before anything is moved into place. That second check only shows that
  the release and the build's own compiled-in key agree (so the installed app will be able to update). It
  is not independent: a replaced binary could answer yes. The ssh-keygen check is the independent one.
- It cannot protect you if the script itself is replaced. The key is inside `install.sh`, so an attacker who
  can swap `install.sh` on the release can swap the key. The first install therefore rests on fetching
  `install.sh` from the separate repository branch or project website, checking its SHA-256 before running it, and comparing the fingerprint it prints with the
  one you published. After that, every update is checked against the key compiled into the app.
- Shell and LibreSSL limits: macOS's `openssl` is LibreSSL and cannot verify Ed25519 files from the
  command line, so `install.sh` relies on `ssh-keygen`. On a Mac older than 10.15 it stops with an error
  instead of installing without a check.
- A signature says "the key owner published this", not "this source is honest". Notarization is still not
  done (the app is ad-hoc or self-signed), so the first-launch "Open Anyway" step remains.
- `install.ps1` (Windows) does not check the signature yet; the in-app updater on Windows does.

**If the private key leaks or is lost.** Every build trusts only that key, so a leaked key lets an attacker
sign fakes until users install a build with a new key, and a lost key means nobody can ship updates the
installed apps accept. Generate a new key, ship a release signed with the OLD key whose app carries the NEW
public key, then switch signing to the new key. If the old key is already stolen, announce a manual
re-install from the website.

## Publishing newer app notes

The app carries its notes on other apps (`crates/mm-know/data`) and looks once a day for newer ones at
`https://nextlayerlabs.pages.dev/marsmelo/ref/`. It accepts them only with a signature by the release key.

1. Change the notes, set `DATED` in `crates/mm-know/src/lib.rs` to today, and run `node crates/mm-know/check.mjs`.
2. In the site folder: `node docs-src/build.mjs <this repository>/crates/mm-know/data`.
3. `RELEASE_SIGNING_KEY_FILE=~/.marsmelo-release-key/marsmelo-release scripts/sign-notes.sh <site>/ref/index.json`
4. Publish the site.

Without step 3 the apps keep the notes they have.

## Optional secrets (Settings → Secrets and variables → Actions)

| Secret | Effect |
|---|---|
| `RELEASE_SIGNING_KEY` (required, not optional) | The private key text from `scripts/signing-keygen.sh`. Without it a tag build stops before publishing. |
| `MACOS_CERT_P12`, `MACOS_CERT_PASSWORD`, `MACOS_CERT_NAME` | Sign the Mac app with your self-signed identity instead of ad-hoc, so users keep their privacy permissions across updates. |
| `ANDROID_KEYSTORE_B64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD` | Sign the APK with your key. Without them the APK is debug-signed and named `...-android-debug.apk`. |

Tagged releases require `RELEASE_SIGNING_KEY` and all three `MACOS_CERT_*` secrets. Android signing secrets are optional.

## Self-signed Mac certificate

```bash
./scripts/make-signing-cert.sh          # creates "Marsmelo Local" in your login keychain
```

Export it: open Keychain Access → login → My Certificates → right-click "Marsmelo Local" →
Export… → `.p12` with a password. Then:

```bash
base64 -i MarsmeloLocal.p12 | pbcopy    # paste as MACOS_CERT_P12
```

Set `MACOS_CERT_PASSWORD` to the password you chose and `MACOS_CERT_NAME` to the signing identity (certificate SHA-1 fingerprint or unique common name). Release builds use a dedicated `MarsMelo Release` certificate, separate from the local development identity.
Keep the `.p12` private (it is gitignored); losing it means a new identity and one more re-grant for users.
This does not remove the "Open Anyway" step on first install; only Apple's paid program does.

## Android notes

- `mobile/ui` is generated from `crates/mm-relay/web` by `mobile/build-ui.sh` (git-ignored). Run it once after a fresh
  checkout, before `cargo build --workspace` or `cargo test --workspace`, because the mobile crate embeds that folder.
  The release and CI workflows run it first.
- The APK cannot be built on every Mac (it needs the Android SDK/NDK and `cargo tauri android build`); CI does it.
- Never commit a keystore or key files. `.gitignore` already blocks `*.jks`, `*.keystore`, `*.p12` and `*.pem`.

## Android keystore (free)

```bash
keytool -genkeypair -v -keystore marsmelo-release.keystore -alias marsmelo \
  -keyalg RSA -keysize 2048 -validity 10000
base64 -i marsmelo-release.keystore | pbcopy    # paste as ANDROID_KEYSTORE_B64
```

`ANDROID_KEY_ALIAS` is `marsmelo`; the two passwords are what you typed. Back the keystore up:
Android refuses updates signed with a different key.

## Not verified

The signing steps in both workflows have not been run on GitHub (the scripts were tested locally with a
throwaway key; the Windows job signs with `ssh-keygen` from the Windows runner's OpenSSH, which is untested).
The workflows have not been run, and no real GitHub release (stable or prerelease) has been read by the updater yet; the
channel logic is tested against a local mock of the API only. Expect to fix small things on the first tag (runner Xcode
version vs. the Swift sidecar's macOS 26 APIs, the Intel cross-build, Android build paths).

## Windows

`.github/workflows/release-windows.yml` runs on the same `v*` tag. It builds the NSIS installer,
an MSI and the `marsmelo.exe` command on `windows-latest`, writes `SHA256SUMS-windows.txt`, waits
for the release that `release.yml` creates, and uploads its files into it. It checks the tag
against the version in `app/src-tauri/tauri.conf.json`, like the Mac job. The builds are unsigned;
see `docs/WINDOWS.md`.
