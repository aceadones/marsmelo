# Marsmelo — architecture (draft 1, 2026-12-16)

An open-source, Skydive-style "talk to your Mac and watch it do the thing" app.

## 1. What Skydive actually does (and why it is fast)

From OpenAI's launch post and docs (Dec 14, 2026):

- Old computer use: ask for a screenshot → send it → model reasons → one action → new screenshot. Slow (about 11 min per OSWorld 2.1 task).
- Skydive: a **live video feed of the whole desktop** plus **raw mic audio tokens** stream into GPT‑6.1 Terra continuously, and actions run while the model keeps watching (about 2 min per task; 17× faster reaction on Default, 26× on Fastest).
- It starts acting while you are still talking, draws on an overlay (text, circles, arrows), lets you take over by moving the mouse, stops on Esc Esc, and pauses before send/delete.
- Hotkey ⌃Space, settings for custom instructions, model speed, mouse speed, memory.

**The key point:** the speed comes from a private streaming endpoint inside OpenAI, not from the Mac app. No third-party app can use that endpoint.

## 2. What we can reuse from a ChatGPT subscription

Hermes (`hermes_cli/auth_codex.py`, `auth_constants.py`) signs in with the **Codex CLI's OAuth client** (device-code login at `auth.openai.com`) and then calls `https://chatgpt.com/backend-api/codex` with the **Responses API**. OpenClaw does the same.

What that gives us:
- GPT‑6.x models on the user's ChatGPT/Codex limits, no API key.
- Text + images in, tool calls out, streamed. Turn-based, **not** live video or audio.
- A `service_tier` knob; Hermes notes "ultrafast" is published only for some models (Astra, Sol), so Terra may only get the normal/priority tier.

Risks:
- It reuses another app's OAuth client ID. OpenAI can block it or change it at any time, and it is a grey area under their terms. Treat it as one provider among several, never the only one.
- Hermes' licence shows as NOASSERTION on GitHub: read the licence before copying code; re-implementing the flow is safer.

## 3. So how fast can Marsmelo be?

Not Skydive-level with the subscription route, but **much faster than the screenshot loop**, because most of that loop's time is waste we can remove:

| Trick | Why it helps |
|---|---|
| **Accessibility tree first, pixels second** | Read buttons/fields by name from macOS AX (what open-computer-use does). Click by element, not by guessing coordinates. Smaller input, fewer mistakes, no "where do I click" vision step. |
| **Many actions per model turn** | Model returns a short plan ("click Compose, type To, tab, type subject…") and the Rust core executes it locally, only calling back on surprise. |
| **Low reasoning effort + small fast model** | Use the fastest tier for routine steps; escalate to a bigger model only when stuck. |
| **Diff frames, not full screenshots** | Send only the changed region, downscaled. |
| **Local grounding model (optional)** | A small on-device model (MLX) maps "the blue Send button" to coordinates in tens of ms when AX has no info (canvases, games, Electron). |
| **Start while the user talks** | Streaming speech-to-text; begin the first obvious step before the sentence ends. |
| **Prompt caching** | Keep the system prompt and tool list stable so each turn is cheap and quick. |

The real live-video path is available only with an **API key** (OpenAI Realtime API: audio + images over a WebSocket; or other realtime models). We design for it as a "turbo" provider so it can be switched on later.

## 4. App layout

```
Marsmelo.app
├── Shell (Swift / SwiftUI, thin)
│   ├── Menu-bar icon + global hotkey
│   ├── Command bar (type or talk, shows live transcript)
│   ├── Overlay window: transparent, click-through, all Spaces
│   │     ghost cursor, circles/arrows/labels, on-screen replies
│   ├── Stop button, Esc Esc, confirm sheet for send/delete/pay
│   └── Permissions onboarding (Screen Recording, Accessibility, Mic)
│
└── Core (Rust, linked through UniFFI)
    ├── perception/   ScreenCaptureKit stream, frame diff, downscale,
    │                 AX tree snapshot, Vision OCR fallback
    ├── actions/      CGEvent mouse/keys with human-like paths and speed setting,
    │                 AX actions (press, set value, focus), app launch
    ├── takeover/     CGEventTap: real user input always wins, agent pauses
    ├── agent/        streaming loop, interrupt/steer, action batching,
    │                 safety gate (pause before irreversible actions)
    ├── voice/        mic (cpal), VAD, streaming STT or realtime audio
    ├── providers/    one trait, many backends:
    │                   chatgpt-signin (Codex backend, Hermes-style)
    │                   openai-api (Responses + Realtime "turbo")
    │                   anthropic, openrouter, local (MLX / llama.cpp)
    ├── memory/       per-user notes + custom instructions (SQLite)
    └── mcp/          expose Marsmelo as an MCP server, so Claude Code,
                      Codex, Hermes, OpenClaw can drive it too
```

### Why Rust core + Swift shell (not all-Rust)

- Rust is great for the hot path: capture, diffing, input, the agent loop, provider streaming, low memory, no GC pauses.
- But the bottleneck is the **model round-trip** (hundreds of ms to seconds), not the app. Rust alone will not make it "light speed".
- macOS UI pieces (transparent overlay, menu bar, hotkeys, permission prompts, SwiftUI animations) are far easier and nicer in Swift. Rust UI toolkits on Mac are still rough. Tauri works but a web overlay above all apps is heavier and less smooth.

## 5. What to take from each open-source project

| Project | Take | Skip |
|---|---|---|
| **ifuryst/open-computer-use** (MIT, Swift) | AX-based clicking, permission flow, MCP tool shape, "locked use" ideas | Its MCP-server-only design (we need a live loop) |
| **NousResearch/hermes-agent** (Python) | ChatGPT/Codex device-code login, token refresh, model catalogue, service tiers | The rest of the agent; check licence |
| **OpenClaw** (MIT, TS) | Provider plumbing, skills/tools ideas | Its chat-gateway focus |
| **CopilotKit/OpenDots** (MIT, TS) | Visual ideas only | Unmaintained, merged into OpenBot; not a computer-use agent |

## 6. Build order

1. **Spike (1–2 weeks):** Rust core clicks and types via AX in Finder/Notes from a typed command; one provider (ChatGPT sign-in); measure time per action.
2. **Shell:** hotkey command bar, overlay with ghost cursor and annotations, Stop / Esc Esc, takeover.
3. **Speed pass:** action batching, diff frames, fast-tier routing, caching.
4. **Voice:** streaming STT, start-while-talking.
5. **Turbo:** Realtime API provider (API key) for live video + audio.
6. **Safety + polish:** confirm gates, custom instructions, memory, signed and notarised build.

## 7. Open questions for Amal

- Look and feel of command bar and overlay (next conversation).
- Licence for Marsmelo itself: decided, AGPL-3.0-or-later.
- Minimum macOS version (ScreenCaptureKit needs 12.3+; newest APIs want 14/15+).
