# Marsmelo — overnight report (16 Dec 2026)

Everything is local: branches `main` (= `overnight-build`) and `additional-features`
(worktree at `../MarsMelo-features`). Nothing was pushed, published or deployed.

## On `main`: the core app

- **Desktop app** (Tauri v2, 15 MB `.app`): grayscale chat window in the spirit of Claude Duet
  (sidebar, big centred composer, live run card with step timeline, countdown confirms,
  ask-user box, stop), plus the Routines, Memory, Connectors, Usage and Settings pages, and onboarding.
  It also has a menu-bar icon, an ⌥Space command bar from anywhere, and a click-through overlay
  where Marsmelo's own cursor glides, clicks and highlights.
  The icons are original (graphite marshmallow + cursor), with no Claude, Anthropic or OpenAI assets.
- **Agent loop** (Rust): Accessibility tree first, screenshot fallback; streamed tool calls
  run as they arrive; several steps per model turn.
  - Safety:
    - risky actions (send/delete/buy/post…) wait for a countdown you can cancel
    - the same risky action twice in one task always waits for a click
    - moving the mouse pauses the run; Esc Esc stops it
  - Learning: memories and learned routines, as in Hermes.
  - Routines: scheduled tasks, with Run now.
  - Connectors: MCP servers, OpenClaw-style, with 11 presets.
  - Hand-off: big jobs go to Codex CLI or Claude Code.
  - Usage page: reads Claude app, Claude Code, Codex and Cursor usage locally (Vorssaint-style,
    reimplemented; Vorssaint is GPL so no code was copied), plus OpenRouter credit.
- **Voice**: mic button and hold ⌥⇧Space push-to-talk, using Apple's on-device speech
  (SpeechAnalyzer, falling back to SFSpeechRecognizer) in a small Swift helper.
- **Notifications** when a task or routine finishes while you're away.
- **`marsmelo` CLI**: run, screen, doctor, usage, memory, skills, schedule, runs, models, and
  `mcp` (Marsmelo as an MCP server for Claude Code or Codex).
- **Speed pass:** element ids stay the same between looks, and after the first look the model
  gets only what changed on screen. A `marsmelo bench` command reruns the comparison
  (`docs/SPEED.md`). The practice email task now takes **3.7 s** with DeepSeek ($0.003) and 3.5 s
  with Gemma 4 26B ($0.0003), including a 1 s countdown. The diffs didn't speed up this short task;
  they should help long sessions in one window, but that isn't measured yet.
- **Model bake-off** with your test key (practice email task, about $0.02 spent in total):
  DeepSeek V4.1 Flash is the default, 8.9 s end to end (each model turn 0.5–1.5 s).
  Gemma 4 26B took 10.9 s and Qwen 3.5 9B 17 s. Free models were rate-limited, looped or slow.

## What Codex tested

- **Pass 1:** 60 tests, the CLI, MCP and safety. It found 2 high bugs: a raw click on Send skipped
  the countdown, and a routine could run twice. Both are fixed with tests.
  Report: `docs/codex-test-report.md`.
- **Pass 2:** re-checked those fixes, the voice helper and new features; 62 tests and clippy clean.
  Its findings are fixed: canonical shortcut checks, only advertised tools can run, voice
  session ids, run-slot reservation, stale routine recovery, CLI/MCP validation.
  Still open: on-screen text can still lead the model to save a memory (now marked "agent"
  with an Undo button), and MCP input tools have no approval gate (MCP clients have their own).
  Report: `docs/codex-test-report-2.md`.
- **Phone remote security review:** 2 high and 5 medium findings, all addressed on the features
  branch: join proofs, replay and sequence checks, controls bound to the run, limits, fail-closed
  port, CSP, and an http warning. 104 tests pass there.
  Report: `additional-features:docs/codex-relay-review.md`.

## On `additional-features`

- **Control your Mac from your phone:**
  - a small Rust relay with end-to-end AES-GCM encryption, so the relay can't read anything
  - QR pairing and a phone web app you can install to your home screen
  - optional Google sign-in on the relay side; the Mac side is not built yet
  - reachable from anywhere through Cloudflare Tunnel, Tailscale or your own server
    (Dockerfile included); see `docs/REMOTE.md`
- **Android app "Marsmelo Remote"** (Tauri 2, Rust): a debug APK at
  `../MarsMelo-features/dist/marsmelo-remote-debug.apk`. It runs in the emulator, pairs by
  pasting the link or scanning the QR; Play Store steps are in `docs/ANDROID.md`.
  It was rebuilt after the security changes. The debug build is large (unstripped); a release
  build will be far smaller. Building it installed Android platform 36 through sdkmanager.

- **Skill files** (as in Claude, Hermes and OpenClaw): `SKILL.md` packs in the data folder.
  The 2 most relevant are added to the prompt automatically; you can edit, import or export
  them, and 3 examples (Mail, Safari, Notes) are created on first run.
- **Memory dreaming** (Hermes-style): when idle (at most every 6 h), a cheap model call merges
  duplicate memories Marsmelo made itself. It never edits yours, only removes exact duplicates.
  "Tidy now" is on the Memory page.
- **Telegram bridge** (off by default): bot token in the Keychain; pair with a 6-digit code shown
  only on the Mac. Message the bot to run tasks; risky steps send Do it / Cancel buttons and
  never auto-proceed. Set up in `docs/TELEGRAM.md`. Tested against a mock Telegram server only.

- **Codex reviewed these 3 features:** 2 high and 5 medium findings, all addressed:
  - Imported skills are untrusted until you save them once in the editor, and are wrapped as
    lower-authority reference; symlinks are refused.
  - Forwarded Telegram messages are refused as tasks.
  - Telegram pairing is per chat, and controls only work from the chat that started the run.
  - Dreaming never rewrites your memories and reserves the run slot while it works.

  Report: `additional-features:docs/codex-features-review.md`.
- **Remote runs are locked down:**
  - Tasks from the phone or Telegram can't use connectors or hand off to Codex or Claude Code.
  - Every risky step waits for your tap; there's no countdown.
  - A Settings toggle can allow connectors for remote runs; hand-off stays blocked either way.
  - Still open from the review: forwarded text quoted inside a normal message still counts as your
    task (fully forwarded messages are refused), and a Telegram confirm button doesn't expire yet.

## Decisions for you

1. **Permissions:** grant Marsmelo Accessibility (and Screen Recording only if you want the
   screenshot fallback). Real-Mac runs were not possible tonight without them; everything was
   tested in practice mode.
2. **Colour:** the newest brief (grayscale, Claude Duet-like) won over the earlier light-blue
   glassy one. Say if you want the blue glass back, as a theme or instead.
3. **Signing:** builds are ad-hoc signed, so every rebuild loses the permission grants. An Apple
   Developer ID would fix this and allow notarised releases.
4. **Licence:** MIT is set; change it if you prefer Apache-2.0 or GPL.
5. **Google sign-in** needs an OAuth client id from you (console steps in `docs/REMOTE.md`).
   The Play Store needs your developer account and a release keystore.
6. **Merge `additional-features` into `main`?** Its features are tested but not on a real phone.

## Notes

- A phone alarm to wake you wasn't possible: nothing here can ring a phone.
- A macOS pop-up (probably the microphone prompt from the voice test) may still be open; it is
  safe to deny.
- Connector presets for github, brave-search, puppeteer and sqlite use package names that
  weren't verified online.
- Connector secrets (e.g. a GitHub token) are stored in the local SQLite file, not the Keychain yet.
