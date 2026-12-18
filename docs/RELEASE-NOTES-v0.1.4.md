# MarsMelo v0.1.4

- Hands-free voice: something you add a few seconds after a task starts ("open Spotify" … "go to my liked playlist") now joins that task straight away instead of waiting to run as a new one.
- Say "let me finish" or "I'm not done" at the start and MarsMelo waits through pauses until you say "go ahead", "I'm done" or "that's it". Plain "wait" and "hold on" still correct the running task.
- Mac: when Stage Manager leaves no app with keyboard focus, MarsMelo now uses the front-most window instead of failing with "no focused app".

Apple Silicon and Windows x64 builds are provided; Windows remains a preview. The Mac certificate is self-signed and is not an Apple Developer ID certificate.

Update from the app or run `marsmelo update`. To remove the app and all saved local data, run `marsmelo uninstall --purge`.
