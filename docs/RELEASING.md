# Releasing

Everything is free: GitHub Actions, GitHub Releases, no Apple Developer ID, no notarization.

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
Release with `SHA256SUMS`. You can also run it by hand from the Actions tab (workflow_dispatch);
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
| `install.sh` | the one-liner: `curl -fsSL https://github.com/<owner>/<repo>/releases/latest/download/install.sh \| sh` |
| `SHA256SUMS` | verified by `install.sh`, the app and `marsmelo update` before anything is installed |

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
- The zip is downloaded, its SHA-256 compared with `SHA256SUMS`, unpacked, checked (it must be a
  Marsmelo app of the release's version), and swapped in: the old app is renamed to
  `.Marsmelo.app.mm-backup` next to it, the new one renamed into place, quarantine cleared on that app only.
- The backup is deleted when the new version has launched and shown its "What's new" card.
  Until then `marsmelo update --rollback` puts the old app back.
- Nothing is installed while a task is running, and a second update cannot start while one is.

## Optional secrets (Settings → Secrets and variables → Actions)

| Secret | Effect |
|---|---|
| `MACOS_CERT_P12`, `MACOS_CERT_PASSWORD`, `MACOS_CERT_NAME` | Sign the Mac app with your self-signed identity instead of ad-hoc, so users keep their privacy permissions across updates. |
| `ANDROID_KEYSTORE_B64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD` | Sign the APK with your key. Without them the APK is debug-signed and named `...-android-debug.apk`. |

None are required.

## Self-signed Mac certificate

```bash
./scripts/make-signing-cert.sh          # creates "Marsmelo Local" in your login keychain
```

Export it: open Keychain Access → login → My Certificates → right-click "Marsmelo Local" →
Export… → `.p12` with a password. Then:

```bash
base64 -i MarsmeloLocal.p12 | pbcopy    # paste as MACOS_CERT_P12
```

Set `MACOS_CERT_PASSWORD` to the password you chose and `MACOS_CERT_NAME` to `Marsmelo Local`.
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

The workflows have not been run, and no real GitHub release (stable or prerelease) has been read by the updater yet; the
channel logic is tested against a local mock of the API only. Expect to fix small things on the first tag (runner Xcode
version vs. the Swift sidecar's macOS 26 APIs, the Intel cross-build, Android build paths).

## Windows

`.github/workflows/release-windows.yml` runs on the same `v*` tag. It builds the NSIS installer,
an MSI and the `marsmelo.exe` command on `windows-latest`, writes `SHA256SUMS-windows.txt`, waits
for the release that `release.yml` creates, and uploads its files into it. It checks the tag
against the version in `app/src-tauri/tauri.conf.json`, like the Mac job. The builds are unsigned;
see `docs/WINDOWS.md`.
