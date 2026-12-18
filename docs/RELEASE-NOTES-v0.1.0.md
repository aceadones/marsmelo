# Marsmelo v0.1.0: first public release

Marsmelo is a free, open-source Mac agent that uses your Mac for you. Press ⌥Space (or hold to talk),
say what you want, and it does it in Mail, Safari or any app, with its own cursor.

## What you get

- **A command bar and push-to-talk voice.** ⌥Space opens it. Voice is turned into text on your Mac.
- **Instant commands.** "Open Spotify", "scroll down", "new tab", "full screen" run in about a hundredth of a second, with no AI call.
- **Reads the screen the way a screen reader does.** It uses the accessibility tree first and only takes a picture when it has to, so a typical email task takes a few seconds and costs a fraction of a cent.
- **You stay in control.** A countdown before risky steps (sending, deleting, paying, typing into a terminal), a pause button, and a list of every request it made.
- **Your model, your key.** OpenRouter, OpenAI, Gemini, DeepSeek, or a model running on your own Mac (Ollama, LM Studio).
- **Memory, learned routines and a schedule.**
- **Works with your other tools.** An MCP server for coding agents (Claude Code, Cursor, Codex, OpenCode), connectors, and hand-off to Codex or Claude Code.
- **Phone remote and Telegram** (optional, off by default).
- **Release channels.** Stable by default, Beta if you want new features early.

## Install

```
curl -fsSL https://github.com/aceadones/marsmelo/releases/latest/download/install.sh | sh
```

No sudo. It checks a signature and the file hashes before it installs anything. You can also download the `.dmg` by hand; macOS will show an "unverified developer" warning the first time because the app is not signed with an Apple Developer ID (see the README for the two clicks).

## Good to know (read this)

- **Apple Silicon is what we tested.** Intel Mac builds exist but are less tested.
- **Experimental:** live voice (Gemini Live, OpenAI Realtime), local-model mode, and the MCP server's on-screen confirmations. They are built and unit-tested, but have had little real-world use.
- **Windows** has a build, but it has not been run on a real PC yet. Treat it as a preview.
- **The first launch asks for two permissions:** Accessibility (to read and press things) and Screen Recording (for screenshots). Marsmelo cannot work without them, and it only uses them for the tasks you give it.
- It is software that clicks and types for you. Keep an eye on it for important things, and keep the confirmation countdown on.

Everything is AGPL-3.0. Source, issues and the security policy are in the repository.
