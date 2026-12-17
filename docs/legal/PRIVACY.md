# MarsMelo Privacy Policy

> **DRAFT. Not legal advice.** Written from what the app actually does, for the owner to check with a lawyer before launch. Items in [square brackets] must be filled in or confirmed.

**Last updated:** [date]  ·  **Who we are:** NextLayer Labs ([legal entity name and address]), contact: [privacy contact email]

## The short version

- MarsMelo is a Mac app that runs on your computer. **We do not run a server that receives your screen, voice, tasks or keys.** The free app has no accounts, no analytics and no tracking.
- When you give it a task, MarsMelo sends what it needs to **the AI provider you chose** (for example OpenRouter, OpenAI, DeepSeek or Google). That provider's policy covers what happens next.
- Choose a model on your own Mac (Ollama or LM Studio) and turn on **Local only**, and nothing is sent anywhere.
- Your API keys stay in the macOS Keychain on your Mac.

## What MarsMelo can see on your Mac

To work, MarsMelo asks for these macOS permissions. You can refuse or remove any of them in System Settings; some features stop working without them.

| Permission | Why |
| --- | --- |
| Accessibility | Read the on-screen controls of the app in front and click, type and press keys for you. |
| Screen Recording | Take screenshots when text alone is not enough to see the screen. |
| Microphone and Speech Recognition | Voice commands. By default speech is turned into text by macOS on your Mac. |

## What is sent, and to whom

| When | What leaves your Mac | Where it goes |
| --- | --- | --- |
| You run a task | Your request, a text description of the front window (names of controls and visible text), your relevant saved notes, and, when needed, a screenshot | The model provider you selected. This can include whatever is visible in that window, so close private windows first. |
| Live voice mode (if you turn it on) | Your microphone audio and periodic screen frames | The live-voice provider you selected (for example Google Gemini or OpenAI). |
| Local model (Ollama, LM Studio, local speech-to-text) | Nothing leaves your Mac | Your own computer |
| Update check | A request for the latest release | GitHub (github.com). GitHub sees your IP address, as any website would. |
| Phone remote (optional) | End-to-end encrypted messages (AES-256-GCM). The relay sees only encrypted data, its size and timing. | The relay address you set. MarsMelo has no built-in relay: you run one or choose one. |
| Google sign-in on the phone page (optional) | Google's sign-in token, checked by the relay to confirm it is the same account | Google, and the relay you set |
| Telegram bridge (optional) | The messages you send and the replies | Telegram |
| Connectors you add (MCP servers, Codex, Claude Code hand-off) | Whatever the task needs | Those tools, under their own terms |

MarsMelo logs each model request by **kind and destination, never its content**, so you can see what left your Mac (the app's Trust page, under "Where it goes").

We, NextLayer Labs, do not receive any of the above. If we later offer a hosted service (for example a paid model subscription), it will have its own terms and privacy notice, and you will opt in separately.

## What is stored on your Mac

In the MarsMelo data folder (`~/Library/Application Support/Marsmelo` by default): your settings, saved memory and notes, learned routines, schedules, run history and timeline, usage figures, and the request log described above. Your API keys and the phone pairing secret are in the macOS Keychain. Nothing is encrypted beyond what macOS provides for the Keychain and your disk (turn on FileVault).

**Retention:** until you delete it. Remove items in the app, or run `marsmelo uninstall --purge` to remove the app and all of its data.

## Sensitive screens

MarsMelo can see anything on your screen while it works: messages, banking pages, passwords shown in plain text. Per-app and per-site rules let you mark apps as ask first or never. Password fields are not read. Even so, you decide what is open when you run a task.

## Your choices and rights

You control everything: pick the provider, use local models, turn off voice, remove permissions, delete the data folder. Because we hold none of your data, we usually cannot access, correct or delete it for you; the places that hold it are your Mac and the providers you picked. Depending on where you live (for example under India's DPDP Act or the EU/UK GDPR) you may have rights against those providers; use their privacy contacts.

## Children

MarsMelo is not meant for children under 13 (or the age required where you live).

## Security

Keys are in the Keychain; phone messages are end-to-end encrypted; the app can run in Local only mode. No software is perfectly secure. Report a vulnerability as described in SECURITY.md.

## Changes

We will post changes in the repository and on the site, with a new date above.

## Contact

[privacy contact email] · NextLayer Labs, [address]
