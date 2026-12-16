# Releasing

Everything is free: GitHub Actions, GitHub Releases, no Apple Developer ID, no notarization.

## Cut a release

```bash
# bump version in app/src-tauri/tauri.conf.json and Cargo.toml first, commit, then:
git tag v0.1.0
git push origin v0.1.0
```

The `Release` workflow builds macOS (Apple Silicon and Intel), the `marsmelo` CLI, and the
Android APK when `mobile/src-tauri` exists on the tagged commit, then publishes a GitHub
Release with `SHA256SUMS`. You can also run it by hand from the Actions tab (workflow_dispatch);
that builds artifacts but does not publish a release.

The Android app lives on branch `additional-features`; merge it before tagging if you want
the APK in the release.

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

## Android keystore (free)

```bash
keytool -genkeypair -v -keystore marsmelo-release.keystore -alias marsmelo \
  -keyalg RSA -keysize 2048 -validity 10000
base64 -i marsmelo-release.keystore | pbcopy    # paste as ANDROID_KEYSTORE_B64
```

`ANDROID_KEY_ALIAS` is `marsmelo`; the two passwords are what you typed. Back the keystore up:
Android refuses updates signed with a different key.

## Not verified

The workflows have not been run. Expect to fix small things on the first tag (runner Xcode
version vs. the Swift sidecar's macOS 26 APIs, the Intel cross-build, Android build paths).
