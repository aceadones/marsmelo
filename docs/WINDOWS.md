# Marsmelo on Windows

Status: **written on a Mac and only compile-checked. Nothing here has run on a Windows PC.**
Treat it as a first draft for a tester, not a release.

## Install

PowerShell, no admin rights:

```
Invoke-WebRequest https://raw.githubusercontent.com/aceadones/marsmelo/main/scripts/install.ps1 -OutFile install.ps1
if ((Get-FileHash -Algorithm SHA256 .\install.ps1).Hash -eq '7B9BFC404699201A361D90ECD5077D264CFAEFD6A9117984766E6B37230873FA') { .\install.ps1 } else { throw 'Installer checksum mismatch' }
```

It downloads the NSIS installer and the `marsmelo` command from the GitHub release, checks both
against the independently pinned Ed25519-signed `SHA256SUMS-windows.txt`, installs for your account only, and adds the command to your
PATH. Options (set before the line above): `$env:MARSMELO_VERSION='v0.2.0'`,
`$env:MARSMELO_CHANNEL='beta'`, `$env:MARSMELO_DRY_RUN='1'`, `$env:MARSMELO_NO_PATH='1'`.

Downloading the `.exe` or `.msi` in a browser works too. The builds are **unsigned**, so Windows
SmartScreen shows "Windows protected your PC". Click **More info**, then **Run anyway**. The
PowerShell installer does not trigger that screen (it does not mark the file as downloaded
from the internet), but it still checks the SHA-256.

Marsmelo lives in the **system tray** (bottom right, near the clock). **Ctrl+Alt+Space** opens the
command bar (Mac: Option+Space). Push-to-talk and call shortcuts default to Ctrl+Alt+Shift+Space
and Ctrl+Alt+Shift+C, but voice input itself is not built for Windows yet. The tray menu has
"Start with Windows".

## What was built

| Piece | Where | How |
| --- | --- | --- |
| Platform seam | `crates/mm-sys` (new) | Shared code plus one `mac.rs` / `win.rs` backend per crate; `cfg(target_os)` picks. macOS behaviour is unchanged. |
| Screen text tree | `mm-ax/src/win.rs`, `uia_map.rs` | UI Automation. Answers the same `AX*` names as the Mac code (roles, actions, values), so the snapshot, watch and prompt code is shared. |
| Mouse, keys, typing | `mm-input/src/win.rs`, `winkeys.rs` | `SendInput` (tagged so Marsmelo ignores its own events). Background mode uses window messages (`PostMessage`), best effort. `cmd` means Ctrl, `option` means Alt, `win`/`meta` is the Windows key. |
| Screenshots | `mm-capture/src/win.rs` | GDI `BitBlt` of the primary screen, shrunk and sent as JPEG. |
| API keys | `mm-sys/src/secrets.rs` | Windows Credential Manager (generic credential `Marsmelo/<name>`). Mac still uses the Keychain. Used by the model key, Telegram token and phone pairing. |
| Open apps | `mm-sys/src/launch.rs`, `startmenu.rs`, `mm-input` | "open Spotify": built-in apps (Settings, Calculator, File Explorer, Edge...), then the Start menu, then the shell's own lookup. |
| Instant commands | `mm-instant` | Start-menu app index plus Windows shortcut table (alt+f4, win+d, alt+tab, win+l, win+shift+s...). Mac-only ones (Dock, Exposé, hide others) go to the model. |
| Volume, media, brightness, quit, minimise | `mm-input/src/system/win.rs` | Core Audio, media keys, PowerShell/WMI for brightness, `WM_CLOSE`, Recycle Bin via the shell. |
| Speech out | `mm-core/src/speech.rs` | Built-in SAPI voices through PowerShell (text passed in an environment variable). |
| Hotkeys, mode | `mm-core/src/lib.rs` | Windows defaults: Ctrl+Alt+Space; Visual mode (real mouse and keyboard). |
| Wording | `mm-core/src/platform.rs`, `app/ui/platform.js` | Mac words become PC words (Cmd to Ctrl, menu bar to system tray, Finder to File Explorer, Keychain to Credential Manager). Mac-only permission rows are hidden and the onboarding permission step is skipped. |
| Safety rules | `mm-core/src/rules.rs`, `tools.rs`, `background.rs` | Windows password managers and shells start as "ask"; UAC and credential dialogs are never touched; alt+f4 and win+l count as risky. |
| Updates | `mm-update` | Windows downloads the installer, verifies it, runs it (`/P /R`: progress only, reopen after). No rollback. |
| App bundle | `app/src-tauri/tauri.windows.conf.json`, `icons/icon.ico` | NSIS (per-user) and MSI, native title bar, no Swift sidecar, autostart plugin. |
| Release | `scripts/install.ps1`, `.github/workflows/release-windows.yml`, a `windows` job in `ci.yml` | x64 on `windows-latest`; the files are added to the same release the Mac workflow creates. |

## What was checked, and what was not

Checked on a Mac:
- `cargo check` and `cargo clippy -D warnings` for `--target x86_64-pc-windows-msvc` on `mm-sys`,
  `mm-ax`, `mm-input`, `mm-capture`, `mm-bridge`, `mm-instant`: clean. This proves the Windows API
  calls type-check, not that they work.
- Normal macOS `cargo clippy --workspace --all-targets -D warnings`, the app compiles, and
  `cargo test --workspace`: green (one timing test in `mm-core/tests/early.rs` failed once under
  load and passes alone; it does not touch this work).
- The pure logic has unit tests that run on a Mac: role mapping, key parsing, launch lookup,
  Start-menu matching, Windows shortcut table, image scaling, secret names, SAPI rate/voices,
  wording rewrite, release asset picking.

**Not checked at all:**
- Anything at runtime on Windows.
- `mm-core`, `mm-models`, `mm-store`, `mm-update`, `mm-telegram`, `mm-remote` and the Tauri app for
  the Windows target. Their C dependencies (TLS, SQLite) need the Windows SDK headers, which a
  Mac does not have. Those `cfg(windows)` edits were only read by eye. The new `windows` job in CI
  compiles all of it on a real Windows runner: **its first run is the real test of the build.**
- `install.ps1` (no PowerShell here), the NSIS/MSI bundle, the installer flags `/P /R`, autostart.

## Try this first (Windows 10 or 11, x64)

1. Run the installer. Does Marsmelo appear in the tray and Start menu? Does Ctrl+Alt+Space open the bar?
2. Settings: paste a key. Close and reopen. Is it remembered (Credential Manager entry "Marsmelo/...")?
3. `marsmelo run "click New Message, then type hello" --practice --demo` in a terminal.
4. Say "open Calculator", then "open Spotify" (or any installed app), "volume up", "minimize", "show desktop".
5. A real task in Notepad: "type hello world". This exercises UI Automation, SendInput and the screenshot.
6. Look at the cursor overlay: is it transparent, click-through, over the whole screen, and does it
   leave the taskbar usable?
7. Tray menu: "Start with Windows", Check for updates.

## Known gaps

- **No voice dictation or call mode.** The Swift speech helper is Mac-only. The mic button is hidden.
  Spoken replies work (SAPI).
- **No app bridges** (Mail, Notes, Calendar, Music via AppleScript). The tool is removed on Windows.
- **Elevated apps.** Windows does not let a normal process control an app running as administrator
  (UIPI). Marsmelo does not run elevated. Task Manager, Registry Editor, installers asking for
  admin will not respond.
- **Screenshots (GDI)** miss protected video (Netflix etc.) and exclusive full-screen games.
  Windows Graphics Capture would fix that; not done.
- **Several monitors with different scaling.** Only the primary monitor's scale is used; clicks on
  a second screen with another DPI can land wrong. The overlay covers the primary monitor only.
- **Background mode** (work without moving your pointer) leans on window messages and UI
  Automation patterns; many apps ignore them. That is why Visual mode is the default here.
- **Browsers** that hide their address bar from UI Automation make the per-website rules read the page as unknown.
- **"Apps" rules picker** lists running programs only (no tidy installed-app list with program names).
- **Update rollback** is not available; install an older release by hand.
- **Not signed.** No Authenticode certificate, so SmartScreen warns. Signing is the proper fix.
- The island and pills were positioned for a Mac menu bar; their place on Windows is unchecked.
- ARM64 Windows is not built (x64 runs under emulation).
