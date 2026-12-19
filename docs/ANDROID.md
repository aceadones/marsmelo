# MarsMelo for Android

A native Kotlin app in `android/`. One codebase, two builds (Gradle flavours):

| | **play** (`com.marsmelo.app`) | **full** (`com.marsmelo.full`) |
|---|---|---|
| Computers mode: send tasks to your Mac or PC through the relay | yes | yes |
| Phone shortcuts: alarms, timers, calls, opening apps, links | yes | yes |
| This-phone mode: works inside other apps (Accessibility) | no | yes |
| Stop pill, Stop notification, Quick Settings tile | no | yes |
| Where | Google Play | GitHub release APK |

Google Play does not allow AI agents that drive other apps through Accessibility, so the Play build's
manifest and code simply do not contain the agent (`app/src/full/` only). CI checks this on every push.
The Play build never downloads, installs or links to the APK.

The old Tauri remote in `mobile/` is replaced by Computers mode and can be removed once the new app
has been tested on phones.

## How this-phone mode works

Same design as the Mac: read the screen as a list, act on elements by number, screenshot never needed
for ordinary apps.

- `AgentService` (Accessibility service) turns the front app into a numbered list:
  `[4] button "Internet · AndroidWifi"`. A tappable row is named by the text inside it.
- `Agent` sends the task and that list to the person's own OpenAI-compatible model (OpenRouter,
  DeepSeek, OpenAI, Gemini, Ollama, LM Studio) with tools: press (by id, or by name after a screen
  change), type, scroll, key (back/home/recents/notifications), open_app, open_url, wait, say, ask, done.
  Several steps go in one model call; steps that need fresh ids are skipped after the screen changes.
  Each request carries only the current screen.
- Quiet: commands end silently. Only a question ("what's on my screen?") is answered out loud.
- Safety: no acting on the lock screen, the app installer or permission screens; never types into
  password fields; Send, Delete, Pay, Buy, Post and similar wait for a 3-second countdown with Cancel.
  Stop from the pill or the notification at any time.
- The API key is sealed with an Android Keystore key and stays on the phone.
- Shortcuts run first with no model (`Shortcuts.kt`).

## Build

Needs JDK 17 and the Android SDK (platform 36, build-tools 36).

```sh
export JAVA_HOME=/opt/homebrew/opt/openjdk@17
export ANDROID_HOME=/opt/homebrew/share/android-commandlinetools
cd android
./gradlew testFullDebugUnitTest testPlayDebugUnitTest assembleFullRelease assemblePlayRelease
```

APKs land in `app/build/outputs/apk/<flavour>/<type>/`. Without `MM_KEYSTORE` (+ `MM_KEYSTORE_PASSWORD`,
`MM_KEY_ALIAS`, `MM_KEY_PASSWORD`) release builds are signed with the debug key.

The release workflow attaches `Marsmelo-<tag>-android.apk` (full build). Set the repository secrets
`ANDROID_KEYSTORE_B64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD`
so every release is signed with the same key; without them each release has a throwaway key and
cannot update the previous install.

## Install the full APK

1. Open the APK on the phone and allow your browser or file manager to install apps.
2. Open MarsMelo, tap **This phone**, add your model address and key.
3. Android 13+: Settings > Apps > MarsMelo > ⋮ > **Allow restricted settings** (needed once for apps
   installed outside Play).
4. Settings > Accessibility > **MarsMelo phone agent** > on.

## Test on an emulator

```sh
adb install -r -g app/build/outputs/apk/full/debug/app-full-debug.apk
adb shell settings put secure enabled_accessibility_services com.marsmelo.full.debug/com.marsmelo.phone.AgentService
adb shell "am start -n com.marsmelo.full.debug/com.marsmelo.MainActivity --es task 'open settings'"
```

The `task` extra works in debug builds only.

## Play Store checklist

- Developer account (US$25). A personal account made after Nov 13, 2023 needs a 12-tester closed
  test for 14 days before going public.
- Upload key and `bundlePlayRelease` (.aab).
- Privacy policy page, Data safety form (tasks go to the person's own devices; the relay sees only
  sealed messages), content rating, listing, target API 36.

## Not done yet (Day 2 of the plan)

- Accounts with many devices, device approval by QR or code, the planner that splits one task across
  computers.
- The phone taking parts of a task from your computers.
- Voice wake and live voice on the phone; touch-to-pause.
