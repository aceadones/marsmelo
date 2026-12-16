# MarsMelo phase 2 plan (16 Dec 2026)

Goal: feel faster than anything else, stay out of your way, and be easy to install and keep updated.
Design stays as it is (sky-blue glass brand, grayscale app window). Marketing and the launch video are
handled outside this plan.

## 1. Instant commands (no AI call, about a millisecond)
Common requests run locally, through the same safety checks, and only go to the model when the
local commands can't handle them.
- **Apps:** "open / go to / switch to Spotify", "quit Spotify" (asks first), "hide this".
  - Matching uses fuzzy names against the installed apps, plus aliases ("chrome" → Google Chrome,
    "vs code" → Visual Studio Code).
  - It opens or brings the app forward directly, with no clicking through Launchpad.
- **Windows:** minimize, full screen, close window, zoom window, next window, show desktop, Mission Control.
- **Browser and tabs:** new tab, close tab, reopen closed tab, next/previous tab, back, forward, reload, find,
  go to <site>.
- **Page:** scroll up/down, top/bottom, page up/down, "a little more", "again", zoom in/out/reset.
- **Editing:** copy, paste, cut, undo, redo, select all, "type …", "press cmd+t".
- **Media and system:** play/pause, next/previous track, volume up/down/mute, brightness, screenshot,
  lock screen.
- The full list comes from researching the most-used Mac actions and shortcuts, and is kept in one
  table (easy to extend).

## 2. Two modes
- **Background (default):** it works inside the target app and your pointer never moves.
  - It uses Accessibility actions (press, focus, set text) first, then sends keys and clicks only to that
    app's process.
  - Before replacing text, it checks that Cmd+A really selected the whole field.
  - Global shortcuts are refused in this mode.
- **Visual:** the current behaviour. The glowing cursor visibly glides and acts with the real mouse and
  keyboard. Moving your mouse takes over.
- **Practice** (dry run) stays: it shows what it would do and clicks nothing.
- You can switch modes in the command bar, in Settings, and with `marsmelo run --mode background|visual`.

## 3. Cursor pill and talking back
- A small glass pill rides next to the cursor, with a live label: "Opening Spotify", "Typing…",
  "Sending in 3 · Cancel · Now".
- It has quick states: listening, thinking (only shown if a step takes longer than about 300 ms),
  working, paused, done, error.
- **Talks back:** short spoken replies with the Mac's own on-device voice, no internet. On by default
  when you asked by voice, and switchable in Settings. Esc or the talk shortcut silences it.
- The countdown gets a **Now** button next to Cancel.

## 4. Install from the command line, and updates
- **One-line install:** `curl -fsSL <site>/install.sh | sh`.
  - It downloads the latest GitHub release and checks its SHA-256 against `SHA256SUMS`.
  - It installs the app to /Applications, clears the quarantine flag, and puts the `marsmelo` command on
    your PATH. No sudo.
- `marsmelo update` updates from the terminal, and `marsmelo --version` shows the version.
- **Updates in the app, modelled on how Hermes does it:**
  - The app checks GitHub Releases on launch and every 6 hours.
  - When a new version exists, it shows an "Update available · v0.x" pill with the changelog.
  - One click downloads, verifies, swaps the app and relaunches, with progress and a clear "what's new"
    screen afterwards.
  - Skipping a version is possible, and updates never install in the middle of a task.

## How the work runs
Four helpers each build one part in its own copy of the repo. I merge them, run all the tests, and
report. Each part ships with tests. Nothing is pushed or published.
