# MarsMelo v0.1.9

- Fixed: in Background mode MarsMelo froze on its first click. The task stayed "running", Stop did nothing and later commands were ignored. Clicks work again, and any single step that an app leaves hanging now gives up after 60 seconds instead of blocking everything.
- The small pill at the bottom right opens the bar when you rest the pointer on it, even while you work in another app, and folds back when you move away without typing. It no longer flickers open and shut.
- The pill sits on real macOS glass, also when idle.
- Calls stay quiet when you are quiet: the hands-free call no longer asks "What should I do in …?" after you open an app.
- Live calls may give one short "Mm-hm" as they start on what you asked, so you know you were heard; nothing else is said unless you ask a question or something fails.
- Windows: the call button starts a Live call (Windows has no hands-free call yet).
- Setup shows the two ways to get models: your own key (free, available now) and Marsmelo Plus, a subscription with models included (coming soon).

Update from the app or run `marsmelo update`.
