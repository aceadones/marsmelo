# Live voice report (feat/live)

**Built:** `crates/mm-live` (provider-neutral `Adapter` trait; Gemini Live, OpenAI Realtime, OpenRouter realtime alpha; one WebSocket session driver with reconnect/resume, frame cadence, echo gate and barge-in; cpal mic and speaker). `crates/mm-core/src/live.rs` plus `Agent::live_tool` map function calls onto the normal agent `execute` path, so rules, Local-only, countdown/click, takeover pause, practice mode and audit still apply (a risky action still pauses). App commands in `app/src-tauri/src/live.rs`; UI in `app/ui/call.js`, `call.css`, `bar.html`, `app.js`, `dev-mock.js`: Live switch (only with a Gemini/OpenAI/OpenRouter key), state pill, mute/hush/end, plain messages for no key, no mic (Privacy & Security > Microphone) and no Screen Recording.

**Try:** add a key in Settings, click Live in the call bar, then the call button.

**Tests:** `cargo test -p mm-live -p mm-core -p mm-capture -p marsmelo-app` all pass (mm-live 48 with fake WS servers, mm-core 257). Clippy `-D warnings` clean on mm-live, mm-core, mm-capture, marsmelo-app. UI checked in a browser mock only.

**Not tested:** no real Gemini/OpenAI/OpenRouter calls (no keys used), no real mic/speaker, no real macOS permission prompts. Gemini header auth and model names are unverified live.

**Open:** no echo cancellation (headphones advised); stale audio after OpenAI cancel not dropped; Live cost not counted in the daily cap; `live_model` has no UI; voice cannot approve a countdown (click, or say cancel).
