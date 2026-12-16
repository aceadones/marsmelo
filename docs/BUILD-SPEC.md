# Overnight build: specs and state (written 2026-12-16 by the design lead)

Amal approved building ALL 22 features from the plan page (https://claude.ai/artifact/8qojEBgGXBvaiC6wi9qffr, source docs/plan/index.html) plus the launch video, overnight. Work lands on branch **`beta`** only (never `main`, never pushed to a public place). Licence and "make repo public" are NOT decided: do not touch them. The OpenRouter test key lives only in the scratchpad `or.env`; never commit it.

## Roles
- Design lead (Opus 5.5 session): writes this spec, reviews every diff and screenshot, merges into `beta`, resolves conflicts, runs the full test suite, rebuilds the app.
- Builders (Sonnet 5.5, medium): one worktree + one branch per group, built from `beta`. They follow this spec literally, add tests, run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `node --check app/ui/*.js`, screenshot UI via the dev-mock in headless Brave, and commit to their branch with a message ending `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`. They never push, never merge, never touch `main`.

## Design language (all UI)
Mac app window stays grayscale. Overlay UI that floats over other apps (Island, overlay drawings, pills) uses the sky-blue glass look: translucent white `rgba(255,255,255,.78)` with native vibrancy where possible (see `native_glass()` in app/src-tauri/src/main.rs), 1px inner white edge, soft shadow `0 10px 30px -10px rgba(11,35,80,.35)`, text deep navy `#0b2350`, accent `#1f63e0`, orb gradient `radial-gradient(circle at 35% 30%, #fff, #7fb0ff 45%, #2c5fd8)`. Font: system sans (SF), never monospace. Radius 999px for capsules, 14px for cards. Motion: spring-like ease `cubic-bezier(.2,.9,.2,1)`, 160-280 ms, respects reduced motion. The MarsMelo cursor is the navy tailless arrowhead with a diffuse blue-violet aura (no cloud shape). Transparent windows need 36px padding so shadows are not clipped.

## Groups (each = one worktree branch off `beta`)
Order matters: **G0 first**, then G1-G6 in parallel, then I merge.

### G0: merge the features branch (features 17, 19)
Merge `additional-features` (phone remote, E2E relay `mm-relay`, Android app, Telegram, skills, memory dreaming, remote-run lockdown) into `beta`. First: delete the test-only private key file and anything secret; check `git log -p` of that branch for key material and rewrite or drop those commits if any real key is there. Fix the 5 findings in docs/codex-final-check.md (approval accepted before prompt appears; phone shows Mac online before it answered; etc.). Update README "Coming in the next release" to say these are in Beta. All tests green. Extra: `beta` must first be fast-forwarded to current `main`.

### G1: Island, speed dial, "read as content" tag (features 1, 4, 15b, 6b)
- New always-on-top window `island` (app/ui/island.html/js/css), top-centre under the menu bar, never takes focus, transparent with 36px padding, native glass.
- Content: breathing orb (scale follows mic level during listening via the existing call level events; idle breathing 2.4s), one state word (Listening, Thinking, Working, Waiting for you, Paused, Done), a task title (2-4 words, set by the model in the plan as `title`; fallback = first 3 words of the request), a Stop button (stops the run like Esc Esc). While a risky step waits, a countdown ring wraps the orb and "Cancel" / "Now" appear (move today's pillctl behaviour here).
- Visible only while a run, a call, or a pending confirmation exists; fades out 1.2s after finishing, showing "Done" with a tick. Drag to either top corner or any x along the top; position in setting `island_pos`; double-click grip resets.
- It replaces the cursor pill and the minimised call pill: keep those code paths behind a setting `legacy_pills` (default false) so nothing is lost.
- Speed dial: setting `action_speed` = deliberate | balanced (default) | fast; controls cursor glide ms (700/450/220), pause between steps (400/180/0), countdown seconds (5/3/2). Instant commands `faster`, `slow down`, `speed fast` change it. Island shows a small speed chip.
- "Read as content" tag: when the agent drops an instruction found on screen (prompt-injection guard in prompt.rs/tools.rs), emit an event and the Island shows `Ignored an instruction on screen` for 3s.
- Typed follow-ups while working (feature 6b): the bar input stays active while a run is going; submitting sends a steer message through the same queue the call uses (`call.rs` classify/queue). ⌘D inside the bar toggles voice/typing.

### G2: Desktop overlay and Show me (features 2, 3)
- Extend the existing click-through overlay window with a drawing layer (SVG/canvas, `overlay.js` new file): shapes `bubble`, `circle`, `arrow`, `label`, `highlight`; each has id, coordinates in screen points, text, colour (default accent), optional ttl. Every shape has a small × (the only click-capturing region: use per-shape hit regions via `set_ignore_cursor_events` toggled on hover, or small separate windows if that is not reliable).
- New agent tools in mm-core/tools.rs: `draw_circle{target}`, `draw_arrow{target}`, `say_bubble{text}`, `label{target,text}`, `clear_drawings`. `target` is an Accessibility element id from the snapshot so the shape lands on a real control.
- Show/Do: each task has `mode_intent` = show | do, chosen from the words ("show me", "where is", "how do I") with an instant rule, else the model. In show mode, click/type tool calls are converted into draw_circle + a bubble, and nothing is clicked. The Island shows `Showing` vs `Doing`.
- Voice commands: "clear the screen", "bigger" / "make it red" restyle bubbles (instant commands).
- Short answers (under 140 chars) appear as a bubble near the cursor in addition to the chat reply.

### G3: Start while you're talking, steer, instant learning (features 7, 6, 11b)
- Read voice/ Swift sidecar and `speech.rs`/`call.rs`; if partial transcripts are not already emitted, add them (`--partials`, line JSON `{"type":"partial","text":...,"stable":bool}`).
- Early-start engine (new `mm-core/src/early.rs`): watches partials; when a partial matches an instant command and stays unchanged ≥300ms (or is followed by "and"/"then"/pause ≥250ms), run it immediately. Only commands with risk level `safe` may run early (open app, scroll, tab, volume, show/hide). Later words can cancel nothing already run; they add steps.
- For model tasks: after ~600ms of stable partial text and ≥3 words, start a speculative planning call with the stable prefix (read-only: just take the AX snapshot and warm the model request); when the final transcript arrives, if the prefix is unchanged send only the delta, else discard. Never act on speculative plans before the final transcript, except the safe instant commands above.
- Metrics: log time-to-first-action to the run record so the Island can show it and the benchmark can compare.
- Instant learning: log phrases that fell through to the model but later resolved to one simple action; Settings → Instant lists suggestions with a "Save as shortcut" button (stored in settings as user shortcuts, matched before the model).

### G4: App bridges and loops (features 8, 10)
- New crate `crates/mm-bridge` (or module in mm-input): ready-made actions through `osascript`/JXA and Shortcuts: Mail (compose with to/subject/body, never send without the confirm step), Notes (create), Calendar (create event), Reminders, Music/Spotify (play/pause/search/play playlist), Finder (open path, reveal, move to Trash), Safari/Chrome (open URL, run JavaScript in the front tab and return text, get page title/URL, list tabs), System Events (menu click by path), Shortcuts (run named shortcut). Each action declares `risk` (safe/confirm) used by the existing countdown. Need Automation permission: show a friendly explainer and use `open_privacy` for the Automation pane; fall back to click-based control on denial.
- Expose to the agent as a single tool `bridge{app, action, args}` plus a short catalogue in the prompt. Prefer bridge over clicking when an action exists. In Background mode bridges are preferred.
- Loops: tool `repeat{times|until, body}`; hard cap 200 iterations and 15 minutes; after each iteration run an end check; Island shows `Step 3 of 12`; Stop always works.
- Unit-test the AppleScript builders (string escaping) heavily: user text goes into scripts, so escape quotes, backslashes and newlines; never interpolate unescaped.

### G5: Control and trust (features 12, 14, 16, 18)
- Per-app rules: table `app_rules(bundle_id or domain, level)` with level allowed | ask | never. Checked before every action (click, type, key, bridge, JS) in one place in mm-core (`rules.rs`); `never` aborts the step and tells the user; `ask` forces the countdown/confirmation. Defaults: banking sites, password managers (1Password, Bitwarden, Keychain Access), System Settings, Terminal/iTerm start on ask. Always blocked regardless: secure text fields (AXSecureTextField / password roles) and macOS permission/authorization dialogs.
- Settings → Apps page: list with search, level picker per app, "Add app", "Add website", reset to defaults.
- "What leaves your Mac": record each model request (provider, model, bytes, kinds: text/ax-tree/screenshot) per run; Settings → Privacy page lists them; a `local_only` switch allows only localhost endpoints (Ollama/LM Studio) and blocks everything else with a clear message.
- Custom instructions: Settings text box (max 2000 chars) injected into every plan prompt; "Reset memory" button wipes memories after a confirm.
- Usage and budget: per-task and per-day cost already tracked; add `daily_cap_usd` setting, notices at 50/80/100%, and a hard pause at 100% with "Continue anyway". Show in Settings → Usage and the Island chip.

### G6: Timeline, away mode, onboarding (features 13, 20, 21)
- Timeline page: runs and steps already live in SQLite. New sidebar page "Timeline": list by day, expand a run to see what it saw (text), each step with result and time, cost, model, and undo links where reversible (file moved to Trash → put back; typed text → select-and-delete only if the app is still frontmost; otherwise no undo). Export a run as markdown.
- Away mode: setting `away` + a toggle in the menu bar and Island. While on, routines still run on schedule but any step that needs a visible UI the user must watch is skipped and queued as a question; results go to the Timeline and a notification. Requires the Mac awake and unlocked (say so in the UI).
- Onboarding: first launch flow: Welcome → permissions (Grant opens Settings when needed) → "Try it in practice mode" (a pretend Mail window, no key) → Connect a model (existing connect flow) → done. Skippable at every step. Show once; re-open from Settings → About.

### G7: Launch video (feature 22)
Separate folder `~/NLL/MarsMelo-video` (not in the app repo). HyperFrames (HTML + GSAP) project. Storyboard in `docs/LAUNCH-VIDEO-NOTES.md` is the craft reference (the cursor is the hero, cuts on actions, one idea per beat, real UI). 16:9 1920x1080 30fps ~35s plus 9:16 1080x1920 cut; synthesised music bed + UI sounds (or licence-free); render MP4; review frames; iterate. Details below in "Video storyboard".

## Video storyboard (35 s)
0-3s Cream wash. Words appear one at a time, big sans: "Your Mac." (pause) "Can do things." The MarsMelo cursor drifts in with its aura and taps the second word, which turns gradient.
3-7s Kinetic: "Say it." The cursor shrinks into the Island capsule at the top; waveform pulses; the typed/spoken line "Open Spotify and play my liked songs" fills as captions. Cut on the word "songs": Spotify window opens instantly, a tick, caption `Instant. No AI call.`
7-14s Dark scene, 3D tilt: a real Mail window; "Email Sam that I'm running 10 minutes late". The cursor glides, fills To/Subject/body; the Island says `Working: Draft email to Sam`; the pill `Sending to Sam… 3 · Cancel · Now` with the ring; the cursor hovers; a beat; sent tick.
14-20s Camera pulls back through the cursor tip into a 3D cloud of floating MarsMelo UI cards: Island, overlay bubble "Dark mode is here", per-app rules list, timeline, Connect a model. Slow orbit.
20-26s Light scene: phone appears at the right, linked to the Mac by an animated encrypted line; a task typed on the phone; the Mac cursor acts. Text: "From your pocket."
26-31s Terminal command types: `curl -fsSL …/install.sh | sh` with a copy flash; text: "Free. Open. Yours." (use "Free to use" if the licence changes).
31-35s Logo cloud on black, glow bottom-right: `MarsMelo` / `by NextLayer Labs`, small `nextlayerlabs.pages.dev/marsmelo`.

## State log (update as work lands)
- [x] G0 features merged into beta (done 2026-12-17)
- [x] G1 Island (merged)
- [x] G2 Overlay / Show me (merged)
- [ ] G3 Early start
- [x] G4 Bridges / loops (merged)
- [ ] G5 Control and trust
- [ ] G6 Timeline / away / onboarding
- [x] G7 Launch video (rendered, /Users/xo/NLL/MarsMelo-video)
- [ ] Beta rebuilt (signed "Marsmelo Local"), tests green, morning report written (docs/MORNING-REPORT-2.md)
