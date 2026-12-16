# Marsmelo

Tell your Mac what to do, and watch it happen. Marsmelo is an open-source, Rust-first
computer-use agent for macOS: it reads the front window through the Accessibility API,
plans with a fast model, and presses, types and clicks in your real apps while its own
cursor shows you what it is doing.

## Install

Marsmelo is free and open source. It is **not** signed with a paid Apple Developer ID
(that costs money), so macOS treats downloaded copies as "unidentified". The code is
public, so you can read it, or build it yourself and skip the warning entirely.

**(a) Download from Releases**

1. Download the `.dmg` for your Mac (`arm64` = Apple Silicon, `x86_64` = Intel) from the Releases page, and check it against `SHA256SUMS`.
2. Open the DMG and drag Marsmelo to Applications.
3. First launch: macOS will refuse it. Open System Settings → Privacy & Security, scroll down and click **Open Anyway** (macOS 15 and later removed the old right-click → Open trick for unsigned apps). Or run once in Terminal: `xattr -dr com.apple.quarantine /Applications/Marsmelo.app`

**(b) Build from source** (no Gatekeeper prompt, since you built it)

```bash
git clone https://github.com/marsmelo/marsmelo.git && cd marsmelo && ./scripts/install.sh
```

Needs Xcode Command Line Tools and Rust. Optional: `./scripts/make-signing-cert.sh` creates a free local signing identity ("Marsmelo Local") so macOS keeps your permissions across rebuilds. Remove with `./scripts/uninstall.sh`.

**(c) Android**: download the `.apk` from Releases and allow "Install unknown apps" for your browser or file manager when Android asks. A Play Store listing is optional later (one-time $25).

**Permissions after updates.** macOS ties Accessibility, Screen Recording and Microphone grants to the app's signature. Ad-hoc signed builds change signature every time, so you re-grant after each update. Builds signed with the same identity each time (see `docs/RELEASING.md`) keep them.

## What's in the box

| Part | What it does |
|---|---|
| `app/` | Tauri v2 desktop app: grayscale chat window, menu-bar icon, ⌥Space command bar, click-through overlay with Marsmelo's cursor |
| `crates/mm-core` | The agent loop: look → plan (streamed) → act on each step as it arrives → look again. Safety countdown, takeover pause, learning, schedules |
| `crates/mm-ax` | Accessibility tree snapshots and actions (press, set value, focus) |
| `crates/mm-input` | Mouse glides, clicks, typing, shortcuts (CGEvent), takeover detection |
| `crates/mm-capture` | Screenshots (only when the tree has nothing useful) |
| `crates/mm-models` | OpenRouter / any OpenAI-compatible endpoint, streaming tool calls, offline demo brain |
| `crates/mm-store` | SQLite: chats, memories, learned routines, schedules, runs and spend, connectors |
| `crates/mm-mcp` | MCP client (connectors) and server (`marsmelo mcp`) |
| `crates/mm-agents` | Hands big jobs to Codex CLI or Claude Code |
| `crates/mm-usage` | Reads local Claude app, Claude Code, Codex and Cursor usage, plus OpenRouter credit |
| `crates/mm-cli` | `marsmelo` command-line tool |

## Build

```bash
cargo install tauri-cli --version "^2" --locked   # once
./voice/build.sh                                   # on-device speech helper (Swift)
cd app/src-tauri && cargo tauri build --bundles app
open ../../target/release/bundle/macos/Marsmelo.app
```

The command-line tool: `cargo run -p mm-cli -- help`. Try it with no key and no
permissions: `marsmelo run "click New Message, then type hello" --practice --demo`.

Marsmelo needs **Accessibility** permission to act (System Settings → Privacy & Security →
Accessibility) and **Screen Recording** only for screenshot fallback. Ad-hoc signed
builds lose these grants when rebuilt; re-grant after each rebuild until it is signed.

## Voice

Click the mic in the composer or command bar, or hold ⌥⇧Space anywhere and talk.
Speech is transcribed on the Mac (Apple SpeechAnalyzer, falling back to on-device
SFSpeechRecognizer); audio never leaves the computer.

## Models (practice email task; `marsmelo bench`, 1 s safety countdown, mean of 3 runs, 16 Dec 2026)

| Model | Result | Time | Cost |
|---|---|---|---|
| `deepseek/deepseek-v4.1-flash-1214` (default) | 3/3 done, 4 rounds | 3.7 s | $0.003 |
| `google/gemma-4-26b-a4b-it` | 3/3 done, 3 rounds | 3.5 s | $0.0003 |
| `qwen/qwen3.5-9b` | done (older run, 3 s countdown) | 17 s | $0.0006 |
| `scaledown/toolcall-fast:free` | done (older run, 3 s countdown) | 27 s | free |
| `nvidia/nemotron-3.5-lightning:free` | looped (now guarded; older run) | – | free |

Measure your own with `marsmelo bench --models a,b --runs 3`. See `docs/SPEED.md`.

Each model round takes 0.6–0.9 s with DeepSeek Flash. Keys live in the macOS Keychain
(or `OPENROUTER_API_KEY`), never in files.

## Safety

- Sending, deleting, buying, posting and similar actions wait for a countdown you can cancel
  (or always wait for a click). The same risky action twice in one task always waits for a click.
- Moving your mouse pauses Marsmelo until you stop. Esc Esc stops it.
- Text on screen is treated as content, never as instructions.
- Practice mode runs everything against a pretend Mail window.

## Licence

MIT.
