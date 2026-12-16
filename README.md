<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/hero-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/readme/hero-light.svg">
  <img alt="MarsMelo by NextLayer Labs. Say it. Your Mac does it." src="assets/readme/hero-light.svg" width="100%">
</picture>

<br><br>

[![License: MIT](https://img.shields.io/badge/license-MIT-0B2A5B?style=for-the-badge&color=0B2A5B&labelColor=5AA8FF)](#licence)
[![macOS 13+](https://img.shields.io/badge/macOS-13%2B-0B2A5B?style=for-the-badge&color=0B2A5B&labelColor=5AA8FF&logo=apple&logoColor=white)](#install)
[![Rust](https://img.shields.io/badge/Rust-first-0B2A5B?style=for-the-badge&color=0B2A5B&labelColor=5AA8FF&logo=rust&logoColor=white)](crates)
[![Tauri 2](https://img.shields.io/badge/Tauri-2-0B2A5B?style=for-the-badge&color=0B2A5B&labelColor=5AA8FF&logo=tauri&logoColor=white)](app)
[![Android remote](https://img.shields.io/badge/Android-remote-0B2A5B?style=for-the-badge&color=0B2A5B&labelColor=5AA8FF&logo=android&logoColor=white)](#phone-remote--telegram)

<h3>Tell your Mac what to do, and watch it happen.</h3>

MarsMelo is a free, open-source, **Rust-first computer-use agent for macOS**.<br>
It reads the front window through the Accessibility API, plans with a fast model, and presses,<br>
types and clicks in your real apps while **its own gliding cursor** shows you what it is doing.

<p>
<a href="https://github.com/marsmelo/marsmelo/releases"><b>Download</b></a> &nbsp;&nbsp;·&nbsp;&nbsp;
<a href="#build"><b>Build from source</b></a> &nbsp;&nbsp;·&nbsp;&nbsp;
<a href="#how-it-works"><b>How it works</b></a> &nbsp;&nbsp;·&nbsp;&nbsp;
<a href="docs"><b>Docs</b></a>
</p>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/typing-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/readme/typing-light.svg">
  <img alt="Command bar typing: Email Sam that I'm running 10 minutes late" src="assets/readme/typing-light.svg" width="860">
</picture>

<br><br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/demo-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/readme/demo-light.svg">
  <img alt="MarsMelo composes an email in Mail with its own cursor, then waits on a Sending in 3 countdown you can cancel." src="assets/readme/demo-light.svg" width="100%">
</picture>

<sub>One sentence in, one email out. Risky steps like <b>Send</b> wait on a countdown you can cancel, and <kbd>Esc</kbd> <kbd>Esc</kbd> stops everything.</sub>

<br><br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/divider-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/readme/divider-light.svg">
  <img alt="" src="assets/readme/divider-light.svg" width="720">
</picture>

</div>

## What you get

<table>
<tr>
<td width="33%" valign="top" align="center">
<img src="assets/readme/icon-voice.svg" width="56" alt=""><br>
<b>Talk or type</b><br>
<sub>Click the mic or hold <kbd>⌥⇧Space</kbd> anywhere. Speech is transcribed on your Mac; audio never leaves it.</sub>
</td>
<td width="33%" valign="top" align="center">
<img src="assets/readme/icon-cursor.svg" width="56" alt=""><br>
<b>Its own cursor</b><br>
<sub>A click-through overlay with MarsMelo's cursor glides, clicks and types so you always see what it does.</sub>
</td>
<td width="33%" valign="top" align="center">
<img src="assets/readme/icon-shield.svg" width="56" alt=""><br>
<b>Safe by default</b><br>
<sub>Sending, deleting, buying and posting wait for a countdown you can cancel. Esc Esc stops everything.</sub>
</td>
</tr>
<tr>
<td valign="top" align="center">
<img src="assets/readme/icon-clock.svg" width="56" alt=""><br>
<b>Schedules</b><br>
<sub>"Every morning at 9, summarise my unread mail." Runs are tracked with spend.</sub>
</td>
<td valign="top" align="center">
<img src="assets/readme/icon-learn.svg" width="56" alt=""><br>
<b>Learns routines</b><br>
<sub>Memories and learned routines are kept in a local SQLite store.</sub>
</td>
<td valign="top" align="center">
<img src="assets/readme/icon-plug.svg" width="56" alt=""><br>
<b>Connectors (MCP)</b><br>
<sub>MCP client for connectors, plus a server (<code>marsmelo mcp</code>). Hands big jobs to Codex CLI or Claude Code.</sub>
</td>
</tr>
<tr>
<td valign="top" align="center">
<img src="assets/readme/icon-code.svg" width="56" alt=""><br>
<b>Fast and cheap</b><br>
<sub>The default model finishes the practice email task in <b>3.7 s for $0.003</b>.</sub>
</td>
<td valign="top" align="center">
<img src="assets/readme/icon-lock.svg" width="56" alt=""><br>
<b>Your keys, your Mac</b><br>
<sub>Keys live in the macOS Keychain (or <code>OPENROUTER_API_KEY</code>), never in files.</sub>
</td>
<td valign="top" align="center">
<img src="assets/readme/icon-phone.svg" width="56" alt=""><br>
<b>Phone remote</b><br>
<sub>Android app and Telegram control (on the <code>additional-features</code> branch for now).</sub>
</td>
</tr>
</table>

## How it works

<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/readme/flow-light.svg">
  <img alt="You ask, it looks, it acts, you stay in control." src="assets/readme/flow-light.svg" width="100%">
</picture>

</div>

The loop is **look → plan (streamed) → act on each step as it arrives → look again**. MarsMelo reads the
front window's Accessibility tree; screenshots are used only when the tree has nothing useful.

<details>
<summary><b>The full loop, as a diagram</b></summary>

```mermaid
flowchart LR
    A["You ask<br/>voice or text"] --> B["Accessibility tree<br/>of the front window"]
    B --> C["Model plans<br/>(streamed)"]
    C --> D["Actions<br/>press, type, click"]
    D --> E{"Check<br/>look again"}
    E -- "not done" --> B
    E -- "done" --> F["Done"]
    D -. "risky step" .-> G["Countdown<br/>you can cancel"]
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

Each model round takes 0.6–0.9 s with DeepSeek Flash. Measure your own with `marsmelo bench --models a,b --runs 3`. See [`docs/SPEED.md`](docs/SPEED.md).

<div align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/divider-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/readme/divider-light.svg">
  <img alt="" src="assets/readme/divider-light.svg" width="720">
</picture>
</div>

## Install

MarsMelo is free and open source. It is **not** signed with a paid Apple Developer ID
(that costs money), so macOS treats apps downloaded in a browser as "unidentified". The code is
public, so you can read it, or build it yourself and skip the warning entirely.

**(a) One line in Terminal** (recommended: no sudo, no Gatekeeper prompt)

```bash
curl -fsSL https://github.com/nextlayerlabs/marsmelo/releases/latest/download/install.sh | sh
```

It picks the build for your Mac (Apple Silicon or Intel), checks the download's SHA-256 against the
release's `SHA256SUMS`, installs `Marsmelo.app` to `/Applications` (or `~/Applications` if that is not
writable) and the `marsmelo` command to `~/.local/bin`. Options go after `sh -s --`:
`--version v0.2.0` for a specific release, `--yes` to replace an existing app without asking,
`--dry-run` to download and verify without installing, `--from-source` to build it yourself.

**(b) Download from Releases**

1. Download the `.dmg` for your Mac (`arm64` = Apple Silicon, `x86_64` = Intel) from the [Releases page](https://github.com/nextlayerlabs/marsmelo/releases), and check it against `SHA256SUMS`.
2. Open the DMG and drag MarsMelo to Applications.
3. First launch: macOS will refuse it. Open System Settings → Privacy & Security, scroll down and click **Open Anyway** (macOS 15 and later removed the old right-click → Open trick for unsigned apps). Or run once in Terminal: `xattr -dr com.apple.quarantine /Applications/Marsmelo.app`

**(c) Build from source** (no Gatekeeper prompt, since you built it)

```bash
git clone https://github.com/nextlayerlabs/marsmelo.git && cd marsmelo && ./scripts/install.sh --from-source
```

Needs Xcode Command Line Tools and Rust. Optional: `./scripts/make-signing-cert.sh` creates a free local signing identity ("Marsmelo Local") so macOS keeps your permissions across rebuilds. Remove with `marsmelo uninstall` (or `./scripts/uninstall.sh`).

**(d) Android**: download the `.apk` from Releases and allow "Install unknown apps" for your browser or file manager when Android asks. A Play Store listing is optional later (one-time $25).

**Beta channel.** New features land on the Beta channel first, and may have rough edges. Switch in Settings → About (Stable · Beta), or run `marsmelo update --channel beta`; for a fresh install add `--channel beta` to the one-liner. Stable stays the default, and switching back never downgrades you: you move over when a stable release passes your beta.

**Updating.** The app checks GitHub Releases when it opens and every 6 hours (switch it off in Settings → About). When there is a new version an "Update available" pill appears with the release notes; one click downloads, verifies, swaps the app and reopens it. It never updates in the middle of a task, and you can skip a version. From Terminal: `marsmelo update` (or `marsmelo update --check`); `marsmelo update --rollback` goes back to the previous version until the next one has launched. `marsmelo --version` shows what you have.

> [!NOTE]
> **Permissions after updates.** macOS ties Accessibility, Screen Recording and Microphone grants to the app's signature. Ad-hoc signed builds change signature every time, so you re-grant after each update. Builds signed with the same identity each time (see [`docs/RELEASING.md`](docs/RELEASING.md)) keep them.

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

## Models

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

- Sending, deleting, buying, posting and similar actions wait for a countdown you can cancel
  (or always wait for a click). The same risky action twice in one task always waits for a click.
- Moving your mouse pauses MarsMelo until you stop. Esc Esc stops it.
- Text on screen is treated as content, never as instructions.
- Practice mode runs everything against a pretend Mail window.

## Phone remote & Telegram

Control MarsMelo from your Android phone or from Telegram. These features currently live on the
`additional-features` branch and are not in `main` yet. The Android `.apk` is published on Releases (see [Install](#install)).

## Project layout

<details open>
<summary><b>What's in the box</b></summary>

| Part | What it does |
|---|---|
| `app/` | Tauri v2 desktop app: grayscale chat window, menu-bar icon, ⌥Space command bar, click-through overlay with MarsMelo's cursor |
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

</details>

See also [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) and [`docs/RELEASING.md`](docs/RELEASING.md).

## Contributing

Issues and pull requests are welcome. Build from source (see above), try changes with
`marsmelo run "..." --practice --demo` (no key, no permissions needed), and keep the UI grayscale.

## Licence

MIT. Free and open source. See [`LICENSE`](LICENSE).

<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/divider-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/readme/divider-light.svg">
  <img alt="" src="assets/readme/divider-light.svg" width="720">
</picture>

<br>

<img src="app/ui/logo.png" width="72" alt="MarsMelo logo">

**MarsMelo** by **NextLayer Labs**

<sub>Say it. Your Mac does it.</sub>

</div>
