# Morning report 2 (2026-12-17): the 22-feature overnight build

Everything is on branch `beta` (worktree `~/NLL/MarsMelo-wt/beta`). Nothing is pushed, `main` is untouched, licence and repo visibility unchanged. Tests: 502 pass, clippy clean, all UI scripts syntax-checked. NONE of it has been run by a person on a real Mac yet: check the list at the bottom.

## What was built (group, features)
| Group | Features | What it does |
|---|---|---|
| G0 | 17, 19 | Phone remote (E2E relay), Android app, Telegram, skills, memory dreaming, remote-run lockdown merged from `additional-features`. Test private key removed; 6 review findings fixed. |
| G1 | 1, 4, 6, 15 | The Island capsule (orb, state, task title, Stop, countdown ring), speed dial (deliberate/balanced/fast + voice commands), typed follow-ups while it works, ⌘D, "ignored an instruction on screen" notice. Old pills behind `legacy_pills`. |
| G2 | 2, 3 | Drawings on your screen (circle, arrow, bubble, label, highlight, each with ×), Show me vs Do it, voice restyle ("clear the screen", "make it red"). |
| G3 | 7, 11 | Start while you're still talking (safe instant steps run mid-sentence, screen read ahead), time-to-first-action metric, instant shortcuts learned from phrases the model had to handle. |
| G4 | 8, 10 | App bridges (Mail, Notes, Calendar, Reminders, Music, Spotify, Finder, Safari/Chrome/Brave, System Events, Shortcuts) with escaping tests, and loops (cap 200 passes / 15 min). |
| G5 | 12, 14, 16, 18 | Per-app rules (allowed/ask/never, password fields and permission dialogs always blocked), "what leaves your Mac" log, Local only switch, custom instructions + Reset memory, daily budget cap. |
| G6 | 13, 20, 21 | Timeline page (search, filter, export, Put back for trashed files), Away mode, new onboarding with practice-mode demo. |
| G7 | 22 | Launch video: `~/NLL/MarsMelo-video/marsmelo-launch-16x9.mp4` and `-9x16.mp4` (35 s each, synthesised music + sounds). |
Feature 5 (own cursor) and 9 (Watch mode) : 5 already existed; **9 Watch mode was not built** (marked "Next" in the plan).

## Choices I made on your behalf
- Show mode returns before the rules gate (it never clicks).
- Early-start never runs anything risky, quitting, typing, deleting or sending before the full sentence.
- The Timeline's "What it saw" is only app, window and element counts.
- Away mode only changes scheduled runs; it checks screen lock but not display sleep.
- Video end card says "Free for Mac." (no "open source" claim) because the licence is undecided.
- G2 uses one click-through overlay that turns on mouse events only over a ×.

## Needs a real-Mac check (most likely to need fixes)
1. Bridge scripts against real Mail/Notes/Music/Calendar/Reminders/Finder/browsers; Automation permission prompt; Chrome "Allow JavaScript from Apple Events".
2. Island stays glassy while other apps are in front, never steals focus, drag/snap works, Stop/Cancel/Now clicks.
3. Overlay drawings: × hover works, second display, blur renders.
4. Early start with a mic: "open spotify and scroll down" acts before you finish; the final does not repeat steps.
5. Rules: browser URL reading, password-field blocking, permission-dialog detection, Local only with Ollama, budget notice + Continue anyway.
6. Timeline Put back, Away chip when the screen locks, onboarding permission rows.
7. Phone remote, Telegram, Android APK build (CI only).
8. Video: listen to the audio sync; the vertical cut's cloud scene is cramped; about 0.3 s near-empty frames at a few cuts.

## Waiting on you
Licence (AGPL / FSL / stricter), making the repo public + first release, revoking the OpenRouter test key, promoting `beta` to `main`.
