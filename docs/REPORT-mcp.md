# Report: MCP server (feat/mcp)

**Built**
- `marsmelo mcp` now offers 15 `marsmelo_*` tools: observe (element list + screenshot + fence), read_screen, press, set_text, click (id or fenced coordinates), type_text, key, scroll, open_app, open_url, annotate (temporary highlights), run_task, status, stop, resume. Old unprefixed names were renamed.
- Fence: an action passed a stale token (newer observation, stop/resume since, older than 2 min, element or click point changed) is refused and does nothing. Re-checked after a person confirms.
- Gate: every action now goes through the rules gate and the risky-word check; before this, MCP press/key/type_text bypassed both. Risky steps wait for Confirm in the app's pill (new local socket `app.sock`, `crates/mm-core/src/applink.rs`, started by the app). No app running means refused. `marsmelo_run_task` runs as new origin `mcp` (always needs a click).
- Stop: server answers calls concurrently, so stop is handled while another call waits; it withdraws pending questions and blocks everything until resume.
- Screenshots: they did include the overlay (plain `screencapture -R`). Fixed in `mm-capture`: the window server draws every on-screen window except Marsmelo's floating ones; falls back to plain capture and says so.
- `marsmelo mcp --print-config [--client ...]` (Claude Code, Cursor, Codex, OpenCode), `marsmelo doctor --json`, `skills/marsmelo/SKILL.md`, `docs/MCP.md`, `--practice`/`--demo` flags.

**Stop speed:** about 0.3 ms to acknowledge (0.37 ms with a confirmation pending, 0.31 ms against the real binary over stdio; 0.02 ms inside the server).

**Tests:** clippy `-D warnings` clean on mm-capture, mm-mcp, mm-core, mm-cli. `cargo test` on those four: all pass (mm-core 261 unit + 11 protocol tests over a pipe: initialize, tools/list, every tool, gated send declined/unavailable/approved, stale fence, stop; mm-cli 3 stdio tests with the real binary).

**Not tested / open**
- The Tauri app (the 7-line socket hook in `app/src-tauri/src/main.rs`) did not compile here: `cargo check -p marsmelo-app` stops on a missing sidecar binary. The pill/overlay path was tested only with a fake app and a real socket server in mm-core.
- The screenshot without overlay was checked on the window server (JPEG written from a window list), not with the overlay visible and Screen Recording on.
- `run_task` over MCP does not show its cursor/highlights in the app (events stay in the MCP process); only confirmations and annotations reach the app. The overlay window stays shown (invisible) after an annotation.
- OpenCode config uses the current `mcp.servers` form from its docs; older versions differ (noted).
