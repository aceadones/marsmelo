<div align="center">

<img alt="MarsMelo. Say it. Your Mac does it. The MarsMelo cursor and command bar popping out of a dark stage." src="assets/readme/hero.png" width="100%">

**Install from the repository** (macOS 13+, Apple Silicon and Intel, opens with no security warning):

```bash
curl -fsSL https://raw.githubusercontent.com/aceadones/marsmelo/main/scripts/install.sh -o install.sh
printf '%s  install.sh\n' '9ff471d9513cccee5bd28bc8c4fa536c8382d0578fd3d121a7236f98215914d1' | shasum -a 256 -c - && sh install.sh
```

<sub>Prefer Homebrew: <code>brew install --cask aceadones/marsmelo/marsmelo</code> · or the <a href="#install">DMG and other ways</a></sub>

<h1>MarsMelo</h1>

**Say it. Your Mac does it.**

[![Licence: AGPL-3.0](https://img.shields.io/badge/licence-AGPL--3.0-3A3936?style=flat-square&labelColor=0E0E0D)](#licence)
[![macOS 13+](https://img.shields.io/badge/macOS-13%2B-3A3936?style=flat-square&labelColor=0E0E0D&logo=apple&logoColor=white)](#install)
[![Rust](https://img.shields.io/badge/Rust-first-3A3936?style=flat-square&labelColor=0E0E0D&logo=rust&logoColor=white)](crates)
[![Tauri 2](https://img.shields.io/badge/Tauri-2-3A3936?style=flat-square&labelColor=0E0E0D&logo=tauri&logoColor=white)](app)
[![Channels: Stable · Beta](https://img.shields.io/badge/channels-Stable%20%C2%B7%20Beta-3A3936?style=flat-square&labelColor=0E0E0D)](#install)

MarsMelo is a free, open-source, **Rust-first computer-use agent for macOS**.<br>
Tell it what you want, by voice or text. Everyday commands run instantly on your Mac with no AI call;<br>
everything else is read from the front window, planned by a fast model and done in your real apps.

<p>
<a href="https://github.com/aceadones/marsmelo/releases"><b>Download</b></a> &nbsp;&nbsp;·&nbsp;&nbsp;
<a href="#install"><b>Install in one line</b></a> &nbsp;&nbsp;·&nbsp;&nbsp;
<a href="#how-it-works"><b>How it works</b></a> &nbsp;&nbsp;·&nbsp;&nbsp;
<a href="docs"><b>Docs</b></a>
</p>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/typing-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/readme/typing-light.svg">
  <img alt="Command bar typing: Email Sam that I'm running 10 minutes late; open Spotify, an instant command with no AI call; Every morning at 9, summarise my unread mail" src="assets/readme/typing-light.svg" width="860">
</picture>

<br>

<img alt="MarsMelo writes an email in Mail, its cursor on the Send button, while a pill says Sending to Sam… with a 3 second countdown, Cancel and Now. One email out, and you get the last word: Esc Esc stops everything." src="assets/readme/demo.png" width="100%">

<img alt="" src="assets/readme/divider.svg" width="720">

</div>

## What you get

<table>
<tr>
<td width="33%" valign="top" align="center">
<img src="assets/readme/icon-instant.svg" width="52" alt=""><br>
<b>Instant commands</b><br>
<sub>About 90 everyday commands run locally in a blink, with no AI call: "open Spotify", "new tab", "scroll down", "volume up", "lock screen".</sub>
</td>
<td width="33%" valign="top" align="center">
<img src="assets/readme/icon-modes.svg" width="52" alt=""><br>
<b>Two ways to work</b><br>
<sub><b>Background</b> works inside the app and never moves your pointer. <b>Visual</b> shows its glowing cursor doing it. <b>Practice</b> is a dry run.</sub>
</td>
<td width="33%" valign="top" align="center">
<img src="assets/readme/icon-pill.svg" width="52" alt=""><br>
<b>Always says what it's doing</b><br>
<sub>A small pill rides next to the cursor: "Opening Spotify", "Typing…", "Sending in 3 · Cancel · Now".</sub>
</td>
</tr>
<tr>
<td valign="top" align="center">
<img src="assets/readme/icon-voice.svg" width="52" alt=""><br>
<b>Talk or type</b><br>
<sub>Click the mic or hold <kbd>⌥⇧Space</kbd> anywhere, or start a <b>call</b> and just keep talking. Speech is transcribed on your Mac; audio never leaves it.</sub>
</td>
<td valign="top" align="center">
<img src="assets/readme/icon-speak.svg" width="52" alt=""><br>
<b>Talks back</b><br>
<sub>Short spoken replies in the Mac's own on-device voice. On when you asked by voice; <kbd>Esc</kbd> silences it.</sub>
</td>
<td valign="top" align="center">
<img src="assets/readme/icon-shield.svg" width="52" alt=""><br>
<b>Safe by default</b><br>
<sub>Sending, deleting, buying and posting wait for a countdown you can cancel. Text on screen is never treated as instructions.</sub>
</td>
</tr>
<tr>
<td valign="top" align="center">
<img src="assets/readme/icon-learn.svg" width="52" alt=""><br>
<b>Learns as it goes</b><br>
<sub>Memories, learned routines and schedules ("every morning at 9…") live in a local SQLite store, with runs and spend tracked.</sub>
</td>
<td valign="top" align="center">
<img src="assets/readme/icon-plug.svg" width="52" alt=""><br>
<b>Connectors and hand-off</b><br>
<sub>MCP client for connectors, plus a server (<code>marsmelo mcp</code>, see <a href="docs/MCP.md">docs/MCP.md</a>). Hands big jobs to Codex CLI or Claude Code.</sub>
</td>
<td valign="top" align="center">
<img src="assets/readme/icon-update.svg" width="52" alt=""><br>
<b>Installs in one line, updates itself</b><br>
<sub>One-line install, <code>marsmelo update</code>, one-click updates in the app, and Stable and Beta channels.</sub>
</td>
</tr>
</table>

Your keys live in the macOS Keychain (or `OPENROUTER_API_KEY`), never in files. Free and open source under AGPL-3.0.

### Instant commands

Common requests never wait for a model. They are matched locally in about a millisecond, go through the
same safety checks, and only fall back to the model when nothing local fits.

| | Try saying |
|---|---|
| **Apps** | "open Spotify", "switch to Safari", "quit Spotify" (asks first), "hide this" |
| **Windows** | "minimize", "full screen", "close window", "next window", "show desktop", "Mission Control" |
| **Browser and tabs** | "new tab", "close tab", "reopen closed tab", "back", "reload", "go to github.com" |
| **Page** | "scroll down", "top", "page down", "a little more", "again", "zoom in" |
| **Editing** | "copy", "paste", "undo", "select all", "type hello", "press cmd+t" |
| **Media and system** | "play", "next track", "volume up", "mute", "brightness down", "screenshot", "lock screen" |

See the whole table with `marsmelo instant --list`, or how a sentence parses with `marsmelo instant "open spotify"`.

### Background, Visual and Practice

| Mode | What happens |
|---|---|
| **Background** (default) | Works inside the target app through Accessibility actions (press, focus, set text), and sends keys only to that app. Your pointer never moves, so you can keep working. |
| **Visual** | The glowing MarsMelo cursor glides, clicks and types with the real mouse and keyboard, so you can watch. Move your mouse to take over. |
| **Practice** | A dry run against a pretend Mail window: it shows what it would do and clicks nothing. |

Switch in the command bar or Settings, or with `marsmelo run "…" --mode background|visual|practice`.

## How it works

<div align="center">

<img alt="You ask, it looks, it acts, you stay in control." src="assets/readme/flow.png" width="100%">

</div>

The loop is **look → plan (streamed) → act on each step as it arrives → look again**. MarsMelo reads the
front window's Accessibility tree; screenshots are used only when the tree has nothing useful. Instant
commands skip the model entirely.

<details>
<summary><b>The full loop, as a diagram</b></summary>

```mermaid
flowchart LR
    A["You ask<br/>voice or text"] --> I{"Instant<br/>command?"}
    I -- "yes" --> D
    I -- "no" --> B["Accessibility tree<br/>of the front window"]
    B --> C["Model plans<br/>(streamed)"]
    C --> D["Actions<br/>press, type, click"]
    D --> E{"Check<br/>look again"}
    E -- "not done" --> B
    E -- "done" --> F["Done"]
    D -. "risky step" .-> G["Countdown<br/>Cancel · Now"]
    G -.-> D
```

</details>

### Speed and cost

<div align="center">

| | |
|:---:|:---:|
| **3.7 s** | **$0.003** |
| practice email task, default model | per run, mean of 3 |

</div>

Each model round takes 0.6–0.9 s with DeepSeek Flash. Instant commands take about a millisecond and cost nothing.
Measure your own with `marsmelo bench --models a,b --runs 3`. See [`docs/SPEED.md`](docs/SPEED.md).

<div align="center">
<img alt="" src="assets/readme/divider.svg" width="720">
</div>

## Install

MarsMelo is free and open source. It is **not** signed with a paid Apple Developer ID
(that costs money), so macOS treats apps downloaded in a browser as "unidentified". The code is
public, so you can read it, or build it yourself and skip the warning entirely.

**(a) Install in Terminal** (recommended: no sudo, no Gatekeeper prompt)

```bash
curl -fsSL https://raw.githubusercontent.com/aceadones/marsmelo/main/scripts/install.sh -o install.sh
printf '%s  install.sh\n' '9ff471d9513cccee5bd28bc8c4fa536c8382d0578fd3d121a7236f98215914d1' | shasum -a 256 -c - && sh install.sh
```

Before running either installer, verify its SHA-256 using the digests below. The release digest and fingerprint should also be published independently on the [project website](https://nextlayerlabs.pages.dev/marsmelo/). The release signing key fingerprint is `SHA256:TFrtZ87Qd9zqXIckrxe2QD8PpKIbaDS2YILsbERzTYw`. The installers pin this fingerprint and verify the Ed25519 signature on the checksum manifest before trusting any downloaded hash.

Installer SHA-256 digests for v0.1.3:

- `install.sh`: `9ff471d9513cccee5bd28bc8c4fa536c8382d0578fd3d121a7236f98215914d1`
- `install.ps1`: `7b9bfc404699201a361d90ecd5077d264cfaefd6a9117984766e6b37230873fa`

It picks the build for your Mac (Apple Silicon or Intel), checks the download's SHA-256 against the
release's `SHA256SUMS`, installs `Marsmelo.app` to `/Applications` (or `~/Applications` if that is not
writable) and the `marsmelo` command to `~/.local/bin`. Pass options to `sh install.sh`:
`--version v0.2.0` for a specific release, `--yes` to replace an existing app without asking,
`--dry-run` to download and verify without installing, `--from-source` to build it yourself.

**(b) Download from Releases**

1. Download the `.dmg` for your Mac (`arm64` = Apple Silicon, `x86_64` = Intel) from the [Releases page](https://github.com/aceadones/marsmelo/releases), and check it against `SHA256SUMS`.
2. Open the DMG and drag MarsMelo to Applications.
3. First launch: macOS will refuse it. Open System Settings → Privacy & Security, scroll down and click **Open Anyway** (macOS 15 and later removed the old right-click → Open trick for unsigned apps). Or run once in Terminal: `xattr -dr com.apple.quarantine /Applications/Marsmelo.app`

**(c) Build from source** (no Gatekeeper prompt, since you built it)

```bash
git clone https://github.com/aceadones/marsmelo.git && cd marsmelo && ./scripts/install.sh --from-source
```

Needs Xcode Command Line Tools and Rust. Optional: `./scripts/make-signing-cert.sh` creates a free local signing identity ("Marsmelo Local") so macOS keeps your permissions across rebuilds. Remove with `marsmelo uninstall` (or `./scripts/uninstall.sh`).

**(d) Android**: download the `.apk` from Releases and allow "Install unknown apps" for your browser or file manager when Android asks. A Play Store listing is optional later (one-time $25).

**Beta channel.** New features land on the Beta channel first, and may have rough edges. Switch in Settings → About (Stable · Beta), or run `marsmelo update --channel beta`; for a fresh install add `--channel beta` to `sh install.sh`. Stable stays the default, and switching back never downgrades you: you move over when a stable release passes your beta.

**Updating.** The app checks GitHub Releases when it opens and every 6 hours (switch it off in Settings → About). When there is a new version an "Update available" pill appears with the release notes; one click downloads, verifies, swaps the app and reopens it. It never updates in the middle of a task, and you can skip a version. From Terminal: `marsmelo update` (or `marsmelo update --check`); `marsmelo update --rollback` goes back to the previous version until the next one has launched. `marsmelo --version` shows what you have.

> [!NOTE]
> **Permissions after updates.** macOS ties Accessibility, Screen Recording and Microphone grants to the app's signature. Ad-hoc signed builds change signature every time, so you re-grant after each update. Builds signed with the same identity each time (see [`docs/RELEASING.md`](docs/RELEASING.md)) keep them.

### Windows (first draft, untested on a real PC)

```powershell
Invoke-WebRequest https://raw.githubusercontent.com/aceadones/marsmelo/main/scripts/install.ps1 -OutFile install.ps1
if ((Get-FileHash -Algorithm SHA256 .\install.ps1).Hash -eq '7B9BFC404699201A361D90ECD5077D264CFAEFD6A9117984766E6B37230873FA') { .\install.ps1 } else { throw 'Installer checksum mismatch' }
```

Unsigned, so a browser download shows SmartScreen: More info, then Run anyway. What works and what
does not is in [docs/WINDOWS.md](docs/WINDOWS.md).

## Build

```bash
cargo install tauri-cli --version "^2" --locked   # once
./voice/build.sh                                   # on-device speech helper (Swift)
cd app/src-tauri && cargo tauri build --bundles app
open ../../target/release/bundle/macos/Marsmelo.app
```

The command-line tool: `cargo run -p mm-cli -- help`. Try it with no key and no
permissions: `marsmelo run "click New Message, then type hello" --practice --demo`.

MarsMelo needs **Accessibility** permission to act (System Settings → Privacy & Security →
Accessibility) and **Screen Recording** only for screenshot fallback. Ad-hoc signed
builds lose these grants when rebuilt; re-grant after each rebuild until it is signed.

## Voice

Click the mic in the composer or command bar, or hold <kbd>⌥⇧Space</kbd> anywhere and talk.
Speech is transcribed on the Mac (Apple SpeechAnalyzer, falling back to on-device
SFSpeechRecognizer); audio never leaves the computer.

MarsMelo also **talks back**: short spoken replies in the Mac's own on-device voice, with no internet.
It is on when you asked by voice, and you can set it to always or never in Settings. <kbd>Esc</kbd> or the
talk shortcut silences it. Try a voice with `marsmelo say "hello" --voice <name>`.

### Call mode

Start a **call** (the call button, or <kbd>⌥⇧C</kbd>) and keep talking: MarsMelo listens, acts on each
sentence when you pause, and keeps listening while it works, so you can add something or say "stop".
It mutes itself while it speaks so it never hears itself, and "end call" hangs up. If you click away, the
bar shrinks to a small floating pill at the bottom right showing what it is doing, with **Mute** and
**End**; drag it by the six dots, click it to open the bar again. If Microphone or Speech Recognition is
off, the app tells you which System Settings page to open.

Everything you say, by voice, in the bar or in the window, continues **one conversation**. A new one starts
when you press New, or after 6 hours idle.

## Models

### Connect a model

Paste a key from OpenRouter, DeepSeek, OpenAI, Gemini or a local server (Settings → Connect a model, or
`marsmelo connect`). MarsMelo works out the provider, lists the models your key can use, recommends one
(OpenRouter is the suggested route), shows an estimated cost per task and per hour, and can run a quick
speed test (about $0.001, only when you click). If the model in your settings is not on your key, it
picks the best one for you and tells you. Anthropic keys are not supported directly; use OpenRouter.

### Measured speeds

Practice email task; `marsmelo bench`, 1 s safety countdown, mean of 3 runs, 16 Dec 2026.

| Model | Result | Time | Cost |
|---|---|---|---|
| `deepseek/deepseek-v4.1-flash-1214` (default) | 3/3 done, 4 rounds | 3.7 s | $0.003 |
| `google/gemma-4-26b-a4b-it` | 3/3 done, 3 rounds | 3.5 s | $0.0003 |
| `qwen/qwen3.5-9b` | done (older run, 3 s countdown) | 17 s | $0.0006 |
| `scaledown/toolcall-fast:free` | done (older run, 3 s countdown) | 27 s | free |
| `nvidia/nemotron-3.5-lightning:free` | looped (now guarded; older run) | – | free |

Models run through OpenRouter or any OpenAI-compatible endpoint. Measure your own with `marsmelo bench --models a,b --runs 3`.

## Safety

- Sending, deleting, buying, posting and similar actions wait for you. A task from the app window or the bar
  asks in a system box and does nothing until you press **Continue**. In a voice call the cursor pill counts
  down: **Cancel**, or **Now** to go ahead (or set it to always wait for a click). The same risky action twice
  in one task always waits for a click.
- **Background** mode never moves your pointer, and refuses global shortcuts that would reach other apps.
- In **Visual** mode, moving your mouse pauses MarsMelo until you stop. <kbd>Esc</kbd> <kbd>Esc</kbd> stops it in any mode.
- Text on screen is treated as content, never as instructions.
- **Practice** mode runs everything against a pretend Mail window.

## Phone remote & Telegram

<div align="center">

<img alt="A phone popping out of a dark stage shows the MarsMelo remote: a task, a reply, and a Send the email to Sam? card with Cancel and Approve, linked by an encrypted line to a Mac." src="assets/readme/phone.png" width="100%">

</div>

> [!NOTE]
> **Beta.** Everything in this section is new and ships on the **Beta** channel first. It is off by default, and
> remote runs are locked down: they get no connector tools, never hand work to coding agents, and every risky
> step waits for a tap.

### Phone remote (Beta)

Send a task from your phone, watch it run, approve or cancel risky steps, answer questions and stop a run.
Pairing uses a secret only your devices hold, and every message is encrypted end to end (AES-256-GCM): the
relay in between only sees ciphertext. Use the phone web page or the Android app (`mobile/`). The relay is the
small `mm-relay` crate; it can run inside the app or on your own server. Setup: [docs/REMOTE.md](docs/REMOTE.md),
Android: [docs/ANDROID.md](docs/ANDROID.md).

### Telegram (Beta)

Pair a bot, send tasks, tap to confirm risky steps, `/stop` to stop. Forwarded messages are refused.
Setup: [docs/TELEGRAM.md](docs/TELEGRAM.md).

### Skills (Beta)

Instruction files (`SKILL.md` folders, like Claude Agent Skills) that MarsMelo picks up for matching tasks.
Imported skills start untrusted until you approve them in **Memory**.

### Memory tidy (Beta)

While your Mac is idle, MarsMelo merges repeats and drops stale notes it made itself. Your own notes are never
deleted, and every change is written to a log with a **Tidy now** button in **Memory**.

## Bots, coming soon

Always-on helpers that work in the background: an inbox bot that triages your mail every morning, a
research bot that sends a daily brief, a social bot that drafts and queues your posts. They are not built yet;
the app shows a preview under **Bots**, and they will arrive first on the **Beta** channel.

## Project layout

<details open>
<summary><b>What's in the box</b></summary>

| Part | What it does |
|---|---|
| `app/` | Tauri v2 desktop app: grayscale chat window, menu-bar icon, ⌥Space command bar, click-through overlay with MarsMelo's cursor and pill |
| `crates/mm-core` | The agent loop: look → plan (streamed) → act on each step as it arrives → look again. Background and Visual modes, safety countdown, takeover pause, speech, learning, schedules |
| `crates/mm-instant` | Instant commands: about 90 local commands matched with no AI call |
| `crates/mm-ax` | Accessibility tree snapshots and actions (press, set value, focus) |
| `crates/mm-input` | Mouse glides, clicks, typing, shortcuts, media keys (CGEvent), takeover detection |
| `crates/mm-capture` | Screenshots (only when the tree has nothing useful) |
| `crates/mm-models` | OpenRouter / any OpenAI-compatible endpoint, streaming tool calls, offline demo brain |
| `crates/mm-store` | SQLite: chats, memories, learned routines, schedules, runs and spend, connectors |
| `crates/mm-mcp` | MCP client (connectors) and server (`marsmelo mcp`) |
| `crates/mm-agents` | Hands big jobs to Codex CLI or Claude Code |
| `crates/mm-update` | Updates from GitHub Releases: check, verify, swap, roll back; Stable and Beta channels |
| `crates/mm-usage` | Reads local Claude app, Claude Code, Codex and Cursor usage, plus OpenRouter credit |
| `crates/mm-cli` | `marsmelo` command-line tool |

</details>

See also [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) and [`docs/RELEASING.md`](docs/RELEASING.md).
The README art is generated from [`scripts/readme/`](scripts/readme): HTML scenes rendered to PNG (`render.py`) and small SVGs (`gen_svgs.py`).

## Contributing

Issues and pull requests are welcome. Build from source (see above), try changes with
`marsmelo run "..." --practice --demo` (no key, no permissions needed), and keep the UI grayscale.

## Licence

AGPL-3.0-or-later © 2026 NextLayer Labs. Free and open source. See [`LICENSE`](LICENSE).

<div align="center">

<img alt="" src="assets/readme/divider.svg" width="720">

<br>

<img src="app/ui/logo.png" width="72" alt="MarsMelo logo">

**MarsMelo** by **NextLayer Labs**

<sub>Say it. Your Mac does it.</sub>

</div>
