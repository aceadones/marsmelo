# Report: Windows version (branch feat/windows)

**Built, compile-checked only. Never run on Windows.**

- New crate `mm-sys` (secrets via Credential Manager, display scale, processes, Start menu, launch lookup). Windows backends: `mm-ax` (UI Automation, same AX digest), `mm-input` (SendInput, window messages, Core Audio, shell launch), `mm-capture` (GDI + JPEG). Platform split is shared code plus `mac.rs`/`win.rs`; the Mac build is unchanged.
- `mm-core`/`mm-instant`/`mm-bridge`/`mm-update`: Windows wording, shortcut table (alt+f4, win+d...), Start-menu app index, SAPI speech, Ctrl+Alt+Space, Visual mode default, safety rules, installer-based update. Bridges and voice dictation are off on Windows.
- Tauri: `tauri.windows.conf.json` (NSIS/MSI), `icon.ico`, tray, autostart, UI `platform.js`.
- `scripts/install.ps1`, `.github/workflows/release-windows.yml`, a Windows CI job, `docs/WINDOWS.md`.

Tests: Windows-target `cargo check` and clippy `-D warnings` clean for mm-sys, mm-ax, mm-input, mm-capture, mm-bridge, mm-instant. macOS `cargo clippy --workspace --all-targets -D warnings` clean; `cargo test --workspace` green (mm-core 253 pass), except `mm-core/tests/early.rs` order test, which failed once under load and passes alone.

Not verified: mm-core, mm-update, mm-store, mm-models, mm-telegram, mm-remote and the app for Windows (C deps need the Windows SDK); `install.ps1`; the bundle; all runtime behaviour. First run of the new CI `windows` job is the real build test.
