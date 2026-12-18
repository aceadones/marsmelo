# Marsmelo v0.1.1: opens itself, a proper first run, and a real reset

A small update that fixes the first minutes with Marsmelo.

## What's new

- **The installer opens the app when it finishes.** Before, the install ended with a line telling you to open Marsmelo yourself, and nothing appeared. Now Marsmelo opens straight into setup. (`--no-open` turns it off.)
- **A clearer first run.** Four short steps: welcome, permissions, a model, and a practice try-out. Each permission has a Grant button that opens the right System Settings pane and tells you which switch to flip. The rows update by themselves when you come back. Only Accessibility is required; Screen Recording and Microphone are optional.
- **Try it before you add a key.** On the model step you can skip and use practice mode, which works offline in a pretend Mail window. OpenRouter is the recommended provider, with a link to get a key.
- **Delete all my data.** Settings, at the bottom, under Danger zone. It shows what will be deleted, and the button only turns on after you type `delete`. It removes your chats, memory, routines, schedules, settings, saved keys and tokens, and the app's browser data, then restarts Marsmelo into first-run. The app itself and your macOS permissions stay.
- **`marsmelo uninstall --purge` now removes saved keys too**, not only the files.
- **Release notes show in the update view.** What you are reading now is what the in-app update screen displays.

## Good to know

- Apple Silicon is what we test on. Intel builds exist but are less tested.
- Windows is still a preview: it builds, but it has not been run on a real PC yet.
- Update from the app (the update pill) or run `marsmelo update`.
