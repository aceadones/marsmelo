# Marsmelo v0.1.2: permissions that actually show up

This update fixes the permission steps that blocked first-time setup on a fresh Mac.

## What's fixed

- **Microphone now works and is listed.** The app and its voice helper are signed with the microphone entitlement. Before, macOS refused the microphone without asking and never listed Marsmelo under Privacy & Security, so there was no switch to turn on.
- **Screen Recording now appears in the list.** Pressing Grant makes macOS register Marsmelo first, so you only flip the switch instead of adding the app by hand.
- **"Show Marsmelo in Finder."** If Marsmelo is missing from Accessibility or Screen Recording, one button reveals the app so you can drag it into the list.
- **Clearer microphone step.** Grant asks for access, shows Granted when it works, and explains what to do if macOS did not ask.
- **`marsmelo doctor` checks signing.** It warns when the app is missing the microphone entitlement.

## Good to know

- After this update macOS may ask once more for the permissions, because the app's signature changed.
- Apple Silicon is what we test on. Windows is still a preview.
- Update from the app (the update pill) or run `marsmelo update`.
