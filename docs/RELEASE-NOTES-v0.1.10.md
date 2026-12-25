# MarsMelo v0.1.10

**Faster**

- Pressing a button no longer waits for the pointer to travel there: both start together, and the next step begins as soon as the app has reacted. The Deliberate speed still shows one thing at a time.
- Items in an app's menu bar are chosen directly, without opening the menu on screen and without a macOS permission question. MarsMelo now knows what is in the menus of the app you are using.
- A whole form fits in one go, also when its window is not open yet.
- Reading the screen takes far fewer steps on a Mac, and switching to an app that is already open no longer has a fixed wait.

**Stop means stop**

- Stop, Esc Esc and hanging up a Live call end everything at once: the step that is running, an open question, a countdown that was about to send.
- A task cut off by a crash, a quit or a restart is closed and says so, instead of staying "running".

**Fewer questions, better placed**

- "Marsmelo wants to control <app>" no longer comes back on every step: macOS asks once per app. Setup asks for every permission together with **Allow everything**; Settings, Permissions has **Ask for all apps** for later.
- A clear command just runs. Sending, deleting, buying and posting still ask first: a task from the app window or the bar opens a macOS box that waits for **Continue**, a Live call shows a countdown.
- "Shut Down", "Restart", "Don't Save", "Discard" and "Replace" now ask first too, and asking for "all" can no longer press "Delete all" without a question. "Move to Bin" asks like "Move to Trash". The Format menu of a text editor no longer asks.

**Fixed**

- Privacy: when you spoke a task, the screen was read while you were still talking, and that early look skipped your "never" rules. An app or website set to Never is now left out there too.
- Text went into the words beside a box, or lost its first letters, in forms in Safari and other browsers. It now goes into the box, checked before the first letter is typed, and never into a password box.
- In a browser that was just opened, MarsMelo saw the tabs but not the page. It now waits for the page.
- Pressing a button by its name ("Brave" in the Dock, "Cancel" in a dialog) was refused with "could not tell what that control is".
- Resting a hand on the trackpad or bumping the mouse no longer pauses a run. Moving the mouse on purpose still does, and steps that do not depend on it are kept.
- Emoji and line breaks are typed correctly.
- The app window froze behind an open question; opening MarsMelo twice gave two copies; one unreadable setting reset all the others.
- Short network trouble no longer ends a task, and errors from a model say what to do about them.
- Background mode works in the app in front now, not in the one from the last task.
- Connectors and coding agents work when MarsMelo is opened from the Dock.
- "Every morning at 9, summarise my unread mail" adds a routine.
- Live calls: words typed in the main window arrive, and a call that cannot start says why, once.
- Windows: your data is kept in %APPDATA%, opening MarsMelo again shows the one that is running, and "quit Notes" no longer closes a browser tab with a similar name.

Update from the app or run `marsmelo update`. After updating, run **Allow everything** once if setup says anything is missing.
