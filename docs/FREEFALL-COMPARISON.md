# MarsMelo vs Freefall: honest comparison (16 Dec 2026)

Freefall: `github.com/walidboulanouar/freefall`, MIT, created 15 Dec 2026. In one day it reached 8,821 stars
and 1,544 forks. It is one squashed commit, v0.2.0. Code read: 12k lines of Python brain, a Swift menu-bar
app, 11k lines of Rust Windows/Linux clients, and 29k lines of tests. Nothing was run.

## Architecture

**Freefall**
```
ScreenCaptureKit, at most 4 fps, luma change gate -> 1280 px JPEG -> WebSocket -> Python brain
  -> each planner turn gets: the newest frame + an accessibility (AX) table (up to 4000 nodes) + the task
  -> planner streams text, one command per line ("click #3", "type #4 ...")
  -> each line is parsed -> safety gate (regex rules + "risk" decision model, run in parallel) -> dispatcher
  -> Swift executor: AX press/focus/insert -> CGEventPostToPid (Background) | HID events (Drive)
  -> settle -> new frame -> next turn (at most 6 turns, 120 s)
Running in parallel: a "step_done" decision model on the same frame, which can cancel the next turn
early, and a replan watcher.
```
- Default planner: Gemini 3.1 Flash Lite through OpenRouter. Default decider: OpenAI "Decisions" (gpt-6-luna),
  which needs a key for that vendor-specific endpoint.
- Voice: push-to-talk (⌃Space). Speech-to-text runs after release, as a batch, not streamed. Default is
  OpenAI mini-transcribe; local Whisper, Parakeet and Canary are options. Barge-in only exists in Live
  mode, which is a preview.

**MarsMelo**
```
AX snapshot (text) with stable ids + screen diff -> model with native tool calls, streamed
  -> each tool call runs as it arrives -> risk check / countdown -> mm-input (AX actions, else HID events
  after bringing the target app to the front) -> look again
A screenshot is used only by find_on_screen (UI-TARS or a Decisions call).
```

## Speed: who is really faster

- **Freefall's benchmarks are simulated.** The model is a stand-in fixed at 1.2 s to first token,
  speech-to-text at 300 ms and the decider at 400 ms. The tables measure orchestration overhead, not real use.
  The "736 ms" figure is one run of a yes/no endpoint, not an agent step.
- **"Live screen stream" is marketing.** Each turn sends one JPEG frame, like screenshot loops.
- **MarsMelo should be faster per turn in principle.** It sends AX text, not a JPEG plus a 4000-node table.
  Native tool calls stream, and screen diffs are sent instead of full screens. Our 3.7 s practice email
  run is a real API run. Neither project has a public real-app end-to-end benchmark. Whoever publishes
  one first wins the argument.
- **Freefall's genuine speed tricks:**
  - local "instant" commands with no model call (scroll, tabs, zoom, cmd+f, "open Safari", "again")
  - a warm model connection while you are still talking
  - early speech-to-text in the pause before you release the key
  - risk and done checks that overlap with the stream instead of blocking it

## Where Freefall is better (no sugar-coating)

1. **Distribution and momentum.** 8.8k stars in a day, reels, articles and SEO comparison pages already
   live. Ships a DMG, a one-line installer that checks SHA-256, Windows MSI and Linux AppImage previews.
   This is the biggest gap, and it isn't technical.
2. **Background mode.** Events go to the target app's process, so your pointer never moves and you can
   keep working in another app. It's the default. MarsMelo brings the target app to the front and uses
   the real mouse and keyboard.
3. **UX polish and trust building:**
   - Onboarding in 6 steps: permissions, then model and key into the Keychain, then a plain "what leaves
     your computer" screen, then a **dry run** before anything acts.
   - A Demo model that needs no key, so people try it before paying anything.
   - The companion cursor has 7 visible states (listening, thinking, working, paused, error, done).
   - The task panel shows each step with its timing, plus a countdown with Cancel and **Now**.
   - Modes are explained in plain words: Dry-run, Background, Drive, and **Guide**, which points and
     explains but never clicks.
4. **Breadth.** Any provider without SDKs: Ollama, LM Studio, vLLM, and the ChatGPT plan through the Codex
   CLI. Local speech-to-text. Per-app notes. A spoken-reply option. MCP server.
5. **Safety depth.**
   - An 819-line deny-rule gate.
   - Held keys and buttons are released on stop.
   - Clicks that would land on another app's window are refused.
   - Untrusted text is fenced off in the prompt.
6. **Tests:** 157 test files and a wire-protocol spec with parity tests.

## Where MarsMelo is better

- A **lighter and likely faster hot path**: native Rust, no Python runtime, AX text instead of JPEGs, stable
  ids and diffs, native streamed tool calls. Freefall hand-parses a line grammar.
- **Memory, learned skills and routines** that run on a schedule. Freefall has only per-app notes.
- **Hand-off to Codex and Claude Code** for big jobs.
- **Phone remote** with end-to-end encryption, an Android app and a Telegram bridge (on the features branch).
  Freefall has nothing like it.
- **Honest numbers** from real model runs (docs/SPEED.md).

## UX psychology: why people are choosing Freefall

- **A clear story and proof.** "Talk, it clicks" plus a GIF at the top of the README, then "#1
  open-source alternative" plus the star count. Social proof compounds.
- **Zero-risk first try.** The Demo model and a dry run let people see it work before they give it any
  power or pay for any key.
- **Feeling in control.** Background mode means "it won't hijack my mouse". Visible states and step
  timings make waiting feel shorter, because you can see progress. Cancel/Now keeps you the boss.
- **Speed is felt, not measured.** Instant commands and early feedback (the companion flies to the target
  while the model thinks) make it *feel* fast even when the model is slow.

## What MarsMelo should do next (ordered)

1. **Ship publicly now.** GitHub repo, a README GIF or video of a real run, the site live, release DMG.
   Every day of delay compounds their lead.
2. **Instant commands without a model** (scroll, tabs, zoom, browser shortcuts, "open X", "again").
   About half a day. Biggest felt speed win.
3. **Background mode**: events sent to the target app's process with AX first, so the pointer stays put,
   plus a check that Cmd+A selected the whole field. About 2–3 days in mm-input and desktop.rs. Make it
   the default.
4. **Feedback before action**: fly the cursor to the target and show the state (listening, thinking,
   working, paused, done) while the model and risk checks run. A step list with timings in the bar.
   A countdown with Cancel and **Now**.
5. **Overlap checks with streaming**: run risk and "is it done?" checks in parallel with the next model
   turn instead of blocking.
6. **Onboarding with a Demo model and a dry run first**, plus a plain "what leaves your Mac" screen.
7. **Local models** (Ollama or LM Studio through an OpenAI-compatible base URL) and local speech-to-text.
   This answers their "free on your laptop" pitch.
8. **A real public benchmark** with `marsmelo bench` on real apps and real models. Publish it next to their
   simulated numbers.
9. **Guide mode** (points, highlights, explains; never clicks). Cheap and very demo-able.

Don't copy their headline claims ("live stream", simulated ms). Copy the mechanics that are real.
