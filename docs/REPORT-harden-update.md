# REPORT: harden-update (branch feat/harden-update)

Re-checked against current code: C1, H4, M8, M10 were all still real. L1, L2 (same area) also real and fixed. L3 (two renames, not atomic) left as is; rollback still works.

**Changed**
- C1: `mm-update` verifies `SHA256SUMS.sig` (OpenSSH SSHSIG, Ed25519, namespace `marsmelo-release`) with a compiled-in key before any hash is believed (macOS and Windows paths). No `.sig`, wrong key, or edited sums: refused before the archive is fetched. Asset names must carry the release tag and be plain names (replay and `../` refused), `force` never downgrades, an unreadable bundle version is refused, updates need https (loopback http for tests). `RELEASE_PUBLIC_KEY` in `sign.rs` and `RELEASE_PUBKEY` in `install.sh` are marked placeholders: builds refuse all updates until `scripts/signing-keygen.sh --apply` sets them. Added `marsmelo verify-release`, `scripts/signing-keygen.sh`, `scripts/sign-release.sh`, workflow signing steps (needs secret `RELEASE_SIGNING_KEY`), `docs/RELEASING.md`. `install.sh` verifies with `/usr/bin/ssh-keygen -Y verify`, then runs the unpacked `marsmelo verify-release` before moving anything; limits are written in RELEASING.md.
- H4: embedded relay listens on 127.0.0.1; new setting `relay_lan` (off) binds one Wi-Fi address only; Settings copy warns; no QR while the link is Mac-only.
- M10: forwarding headers ignored unless `TRUST_PROXY` (cloudflare or forwarded-for, last entry), JWKS refetch at most once a minute, `/auth/google` rate limits.
- M8: 8-digit code, chat lockout (doubling), global pause after 20 wrong codes, status `pairing_paused`.

**Tests** (all pass): `cargo test -p mm-update -p mm-remote -p mm-relay -p mm-telegram -p mm-cli`; `cargo clippy ... --all-targets -D warnings` clean on those and mm-core. install.sh signature path tested against real `ssh-keygen`; keygen/sign scripts run in a temp copy.

**Not tested / open:** workflows never run on GitHub (Windows job signs with the runner's ssh-keygen); `install.ps1` has no signature check; app/src-tauri not rebuilt; existing phone users must turn on "Let phones on my Wi-Fi connect" or use a tunnel; behind a tunnel the embedded relay now counts all clients as one address (16 sockets); no codesign/notarization check; Mac-side approve button for Telegram pairing not added.
