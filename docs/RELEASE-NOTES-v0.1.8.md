# MarsMelo v0.1.8

- Live calls are quiet too: after doing something ("open Claude", "pause") the voice model says nothing unless a step failed. It answers questions, and drops filler ("Got it"), questions back ("What do you want to do there?") and "I didn't catch that". It stays silent when it hears noise or other people.
- One call button. Live is now a setting (Settings → Voice → Live calls, off by default); the call button otherwise starts the hands-free call that only speaks when you ask something.
- The Option+Space bar is one Spotlight-like row: Background or Visual, call, and one button that is the mic when the box is empty, Send once you type, and Stop while MarsMelo works.
- Hover the small pill at the bottom right and the bar opens right there, growing upwards. Move away without typing and it folds back.
- Stop on the status capsule now hangs up a call (a Live call always; a hands-free call when no task is running).
- Tasks no longer fail with "no focused app" on an empty desktop or right after switching Spaces: MarsMelo uses the app in front, or simply opens the one you asked for.

Update from the app or run `marsmelo update`.
