# MarsMelo v0.1.10

- Fixed: "Marsmelo wants to control <app>" no longer comes back on every step. The app was missing the macOS declaration that lets it remember your "Allow", so macOS asked again each time. It asks once per app now.
- Setup asks for every permission together: Accessibility, Screen Recording, Microphone and speech, and control of the apps Marsmelo drives (Mail, Safari, Music and the rest). **Allow everything** starts all of them in one go, so nothing pops up in the middle of a task. Settings, Permissions has an **Ask for all apps** button for the same thing later.
- Fixed: pressing a button by its name (for example "Brave" in the Dock, "Cancel" in a dialog or "Apple menu") was refused with "could not tell what that control is". Marsmelo now finds the button first, checks that exact one against your rules and password-field protection, and presses it.
- A clear command just runs: Marsmelo no longer stops to ask what you meant or to confirm something you already said. Sending, deleting, buying and posting still pause with a countdown.
- Resting your hand on the trackpad or bumping the mouse no longer pauses a run in Visual mode. Moving the mouse on purpose still does.

Update from the app or run `marsmelo update`. After updating, run **Allow everything** once if setup says anything is missing.
