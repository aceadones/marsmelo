# harden-app report (branch feat/harden-app)

**Changed:** mm-sys (redact, fsperm), mm-models (exact host match, https-only keys, same-host redirects), mm-store (connector tokens in Keychain, migration, 0600/0700), mm-core (keyguard: key tied to its host), mm-mcp (spawn checks, stderr redaction), mm-cli (`--key-stdin`, `--allow-key-host`, redacted errors), marsmelo-app (strict CSP, per-window capabilities from `build.rs`, `guard.rs` input checks), app/ui (shared `esc.js`, no inline scripts).

**Try:** `node --test app/tests/ui`; `cargo test -p mm-sys -p mm-models -p mm-store -p mm-core -p mm-mcp -p mm-cli -p marsmelo-app`; `marsmelo connect --base-url https://other.example --save` with a saved key now refuses and names both hosts.

**Tested:** all of the above pass (mm-core 287, mm-store 51, mm-models 56, node 14, app 11); clippy -D warnings clean on all touched crates. A wrong permission name in a capability fails the build. `cargo check -p marsmelo-app` needs a placeholder `app/src-tauri/binaries/marsmelo-listen-aarch64-apple-darwin` (gitignored).

**Audit:** real and fixed: M4 (plaintext tokens), M5 (CSP null, all commands on all windows), M9 (key to look-alike host), L6, L7. Wrong: the "UI does not escape" claim (checked ~450 interpolations). Not done: pinning `@latest` in connector presets.

**Not tested:** the running app (no GUI run), Keychain prompts, CSP in a real webview.
