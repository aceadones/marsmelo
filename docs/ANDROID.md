# Marsmelo Remote (Android)

A Tauri 2 shell (`mobile/`, crate `marsmelo-remote`, id `app.marsmelo.remote`) around the same phone web UI the relay serves (`crates/mm-relay/web`). `mobile/build-ui.sh` copies those files into `mobile/ui/` (git-ignored) at build time, so there is one copy of the UI. When the page is not served by the relay, `phone.js` keeps the relay address from the pairing link and connects to `wss://<relay>/ws` (`ws://` for http relays).

## Build

Needs JDK 17+, Android SDK (platform 36, build-tools, NDK 27), the rustup Android targets and `cargo tauri` 2.x. Use rustup's cargo, not a Homebrew one (it has no Android std).

```sh
export PATH=$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:/opt/homebrew/opt/openjdk@17/bin:$PATH
export JAVA_HOME=/opt/homebrew/opt/openjdk@17
export ANDROID_HOME=/opt/homebrew/share/android-commandlinetools
export NDK_HOME=$ANDROID_HOME/ndk/27.2.12479018
cd mobile && cargo tauri android build --apk --debug --target aarch64 --ci
cp src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk ../dist/marsmelo-remote-debug.apk
```

Debug APKs are large (about 130 MB, unstripped). For an x86_64 emulator add `--target x86_64`.

## Install

`adb install dist/marsmelo-remote-debug.apk`, or copy the file to the phone and open it (allow "install unknown apps" for your file manager).

## Pair

On the Mac: Settings, Phone, turn it on. In the app tap **Scan QR** (camera permission) or paste the pairing link (`<relay>/#r=<room>&k=<key>`) and tap **Pair**. The link is stored on the phone; "Forget this Mac" in the menu removes it.

## Cleartext (http) relays

Debug builds allow cleartext traffic so a LAN relay like `http://192.168.1.20:8787` works. Release builds set it to `false` (`manifestPlaceholders` in `mobile/src-tauri/gen/android/app/build.gradle.kts`), so a release app needs an https relay. Turning it on in release lets anyone on the Wi-Fi see relay metadata (the content stays end-to-end encrypted) and enables downgrade attacks, so prefer https.

## Play Store checklist

- A release keystore you create (`keytool -genkeypair ...`), kept private and backed up; configure signing in the Gradle project (`keystore.properties`) and build with `cargo tauri android build --aab`.
- A Google Play Console developer account (one-time fee).
- A privacy policy URL, the Data safety form (camera for QR only; messages are end-to-end encrypted) and content rating.
- Target SDK must meet Play's current requirement (now 35; raise `targetSdk` as Google requires) and 64-bit builds (aarch64 is included; add x86_64 if you want emulator or Chromebook support).
- Android App Bundle (.aab) upload, store listing, icon and screenshots.

## Not done

Deep link `marsmelo://pair#r=..&k=..&u=<relay>` is parsed by the UI but no Android intent filter / deep-link plugin is wired yet.
