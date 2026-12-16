# MarsMelo × Skydive: feature list for approval

Sources: `docs/research/skydive-official.md` (OpenAI docs, help centre, system card, press), `docs/research/skydive-clips.md` (your six clips), `docs/research/skydive-walkthroughs.md` (YouTube and reviews; still being written). Reply with the numbers you approve, cut or change. Nothing is built until you say so.

**Where we stand.** Skydive is GPT-6.1 Terra watching a live video of your screen, on a $100+/month plan with 5 to 25 hours a week, Mac only, cloud only. We cannot match a live-video model's raw reaction time. We can beat it on: no plan or hours limit, any model (including local), your data staying on your Mac, phone and Telegram control, scripted shortcuts instead of one click at a time, per-app rules, and memory you can see.

**What reviewers complain about most** (26 sources, `docs/research/skydive-walkthroughs.md`): the weekly allowance burns fast, even while it is just listening; it slows down after 20 to 30 minutes in a session; it never speaks back; and people worry about a continuous video stream of their screen going to the cloud. MarsMelo already answers three of these: listening is on-device and costs nothing, it talks back, and only text about the front window is sent (never video).

✅ = we already have it · 🆕 = to build · ⭐ = my top picks for tonight

---

## A. Presence: how it looks and feels (biggest "wow" gap)

1. ⭐🆕 **The Island.** One glass capsule at the top centre, under the menu bar, always on top: a breathing orb (it pulses with your voice), one state word (Listening, Thinking, Working, Waiting for you), the task title the model picks ("Draft email to Sam"), and a Stop button. Drag it to either top corner. It replaces today's scattered pills (cursor pill and call pill fold into it). *Design:* sky-blue glass, 34 px high, orb on the left, title in the clean sans, the countdown ring wraps the orb when something risky is waiting.
2. ⭐🆕 **Desktop overlay.** MarsMelo can draw on the screen: speech bubbles for short answers, circles, arrows, highlights and labels on anything. Each has a small × to clear it, and "clear the screen" removes all. Restyle by voice ("bigger", "make it red"). *Design:* hand-drawn feel strokes in the cursor's blue, bubbles in white glass with a soft tail.
3. ⭐🆕 **Show me / Do it.** "Show me where dark mode is" points and circles it without clicking. "Do it" acts. The Island shows which one it is doing.
4. 🆕 **Speed dial.** Deliberate, Balanced, Fast, set in Settings or by saying "faster" or "slow down". The Island shows the speed.
5. ✅ Own glowing cursor, separate from yours (Visual mode); Background mode never moves your pointer.
6. ✅ Voice and typing, call mode, mute. 🆕 Add **⌘D to switch voice/typing** inside the bar, and **type follow-ups while it works** (steer without stopping).

## B. Speed: make it feel instant

7. ⭐🆕 **Start while you're still talking.** Live speech partials go to the instant-command matcher and the planner, so "open Spotify and…" starts opening Spotify before you finish.
8. ⭐🆕 **App bridges, not 300 clicks.** For apps that allow it, act through AppleScript, Shortcuts and in-page JavaScript in Safari or Chrome instead of clicking one control at a time. Example from your clips: Skydive rotated a clock hand by reopening Illustrator's dialog over and over; MarsMelo would do it in one scripted step. Falls back to clicking. Every scripted step still goes through the countdown when it is risky.
9. 🆕 **Watch mode.** A light on-device screen watcher (low frame rate, only changed regions) so MarsMelo notices pop-ups, loading and finished downloads between steps without asking the model. Optional true live mode with Gemini Live (your own key) for games and video tasks.
10. 🆕 **Loops and repeats.** "Keep going until…" and "do this for every row", with a step counter in the Island and Stop always available.
11. ✅ Instant commands with no AI call (about 90). 🆕 Grow the list from what you actually say (suggest new shortcuts from your history).

## C. Trust: be the safe one

12. ⭐🆕 **Per-app rules.** For each app or website: Allowed, Ask first, or Never. Banking, password managers, System Settings and Terminal start on "Ask first". Password fields and macOS permission dialogs are never touched. Skydive has nothing like this.
13. ⭐🆕 **Activity timeline.** A local, scrollable record of every task: what it saw (as text), each step, and what it changed, with "undo where possible" links. Stays on your Mac.
14. 🆕 **"What leaves your Mac" screen.** Plain list per task of what was sent to which model. Local-only mode with Ollama or LM Studio sends nothing at all.
15. ✅ Countdown before risky steps, pause when you touch the mouse, Esc Esc, text on screen never treated as instructions. 🆕 Show a small "read as content" tag when it ignored an instruction found on screen.

## D. It knows you

16. 🆕 **Custom instructions** ("use Apple Mail for email", "sign off with Cheers") in Settings, plus **Reset memory**.
17. ✅ Memory, learned skills, routines (memory and skills live on the `additional-features` branch). 🆕 Merge them into main.
18. 🆕 **Usage and budget.** Cost per task, a daily cap you set, gentle notices at 50/80/100%. No weekly hours limit, ever.

## E. Reach: things Skydive cannot do

19. ⭐🆕 **Merge the phone remote, Telegram bridge and Android app** from `additional-features` into main (after removing the test key file). Skydive cannot be driven from a phone or while you're away.
20. ✅ Scheduled routines and hand-off to Codex or Claude Code. 🆕 **Away mode**: run a routine while you're away (screen stays locked to others is not possible on macOS, so this means "run while I'm not looking", with the timeline as the record).
21. 🆕 **Onboarding with a free demo model and a practice run**, so someone can try MarsMelo in one minute with no key (copied from what made Freefall spread).

## F. Not doing (honest)

- A model that hears audio tokens and watches live video with Terra's latency: only OpenAI has it. Our answer is instant commands, scripted bridges and starting while you talk.
- Pinch/zoom gestures, camera-based games (Photo Booth scoring): low value, high effort.
- Windows: after the Mac release, as planned.

## G. Launch video (HyperFrames)

22. ⭐🆕 **30 to 40 s launch film** in the craft of your reference (`docs/LAUNCH-VIDEO-NOTES.md`): kinetic words on cream, the camera diving through the cursor, real MarsMelo screens floating in 3D, "open Spotify" instant, the Mail email with the Sending in 3 · Cancel countdown, the Island and the phone remote, end card "MarsMelo by NextLayer Labs". 16:9 plus a 9:16 cut for reels. Music and soft UI sounds.

---

**Plan for tonight if you approve the ⭐ items:** 1, 2, 3, 7, 8, 12, 13, 19 and 22. I write the design spec for each, Sonnet helpers build them in separate branches, I review every diff and screenshot, merge to `beta` (not `main`) so you test in the morning before anything reaches Stable.
