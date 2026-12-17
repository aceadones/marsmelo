# Report: local models (feat/localmodels)

## Built
- `crates/mm-models/src/local.rs` (new): finds Ollama (11434), LM Studio (1234) and a custom address; lists models with
  "accepts pictures" / "calls tools" from each server's own API (Ollama `/api/show`, LM Studio `/api/v1/models` then `/api/v0/models`;
  name guess only for older servers, marked as guessed); loaded context warning (<8k); recommends the best installed
  vision+tools model that fits the Mac's memory; otherwise plain advice naming a model to pull (qwen3-vl 4b/8b/30b by RAM).
  Also `profile_for` (small-model profile) and `explain_chat_error` (server down, model missing, no tools, no vision, context too short).
- `OpenAiCompat`: local servers get 900 s request timeout, 3 s connect, plain error messages.
- `transcribe.rs` (new): `/v1/audio/transcriptions` client, WAV helpers, presets (LM Studio, whisper.cpp, faster-whisper, LocalAI).
- mm-core: settings `stt_provider/stt_base_url/stt_model`; `stt.rs` (privacy-checked upload, logged as kind "audio");
  small local models get a shorter screen list (70 elements / 6k chars), core tools only, compact prompt, 700 max tokens;
  Ollama/LM Studio never get the saved cloud key; `find_on_screen` can use a local vision model (checks vision first).
- CLI: `marsmelo connect --local [--base-url] [--model] [--save] [--local-only]`, `marsmelo models --local [filter]`, `marsmelo stt [--url] [--model] [--save|--mac]`.
- App: Tauri `local_scan`, `local_use`, `stt_find`, `stt_test`; Settings "Local models" card (`app/ui/local.js`) with servers, models, Use this, copyable pull command, Local only switch; Voice settings "Speech to text" (Mac dictation or speech server, test, presets).
- Voice helper: new `--record` mode (`Record.swift`) writes a 16 kHz WAV; the app sends it to the server.

## Tested
- `cargo test -p mm-models -p mm-core -p mm-cli -p marsmelo-app`, `cargo clippy ... --all-targets -D warnings`: see the final report for results.
- Unit tests with fake local HTTP servers: detect, list, vision/tools flags, old-server fallback, errors, chat errors, transcription.
- Real `marsmelo` binary against a fake Ollama (python): `models --local`, `connect --local --save --local-only`, `run --practice` end to end, audit log shows local, no key.
- Settings card checked in the browser with the dev mock (Use this saves and shows In use).
- Swift helper compiles in release.

## Not tested
- Real Ollama / LM Studio (none installed here), real microphone recording and the speech-server path in the running app, `locate_local` (needs a screenshot), the Tauri app UI itself, `?local=none` and speech rows visually.
- Model names (qwen3-vl on Ollama verified on ollama.com; the LM Studio key `qwen/qwen3-vl-8b` is from memory).

## Open
- Ollama's OpenAI endpoint cannot set context per request; we only warn when the loaded context is under 8k.
- Call mode still uses Mac dictation. No reasoning-off flag is sent to local servers.
- The speech server takes no API key.
